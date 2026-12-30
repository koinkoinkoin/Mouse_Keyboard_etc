//! Shows the radial menu above every window without taking the focus.
#![cfg(windows)]

use crate::actions::Action;
use crate::ring::*;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::Duration;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub enum Msg {
    /// Open menu `id`, or close whatever is open.
    Press(Vec<Menu>, u32),
    Release,
}

pub enum Out {
    Run(Action),
    /// Another item is under the pointer.
    Tick,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn cursor() -> POINT {
    let mut p = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut p) };
    p
}

fn down(vk: u16) -> bool {
    unsafe { GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0 }
}

/// File name of the program in front.
fn front_program() -> String {
    use windows_sys::Win32::System::Threading::*;
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(h);
        let path = if ok != 0 { String::from_utf16_lossy(&buf[..len as usize]) } else { String::new() };
        path.rsplit('\\').next().unwrap_or("").to_string()
    }
}

unsafe extern "system" fn window_proc(w: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    match m {
        // Clicks land on the ring, but the program below keeps the focus.
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        _ => DefWindowProcW(w, m, a, b),
    }
}

struct Overlay {
    hwnd: HWND,
}

impl Overlay {
    fn new() -> Self {
        let class = wide("DeskTunerRing");
        unsafe {
            let mut wc: WNDCLASSW = std::mem::zeroed();
            wc.lpfnWndProc = Some(window_proc);
            wc.lpszClassName = class.as_ptr();
            wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
            RegisterClassW(&wc);
            let ex = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let title = wide("DeskTuner menu");
            let hwnd = CreateWindowExW(ex, class.as_ptr(), title.as_ptr(), WS_POPUP, 0, 0, 1, 1, null_mut(), null_mut(), null_mut(), null());
            Self { hwnd }
        }
    }

    fn show(&self, image: &tiny_skia::Pixmap, center: POINT) {
        let n = image.width() as i32;
        unsafe {
            let screen = GetDC(null_mut());
            let dc = CreateCompatibleDC(screen);
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: n,
                biHeight: -n, // top row first
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            let mut bits = null_mut();
            let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if !bmp.is_null() && !bits.is_null() {
                let out = std::slice::from_raw_parts_mut(bits as *mut u8, (n * n * 4) as usize);
                for (o, i) in out.chunks_exact_mut(4).zip(image.data().chunks_exact(4)) {
                    o.copy_from_slice(&[i[2], i[1], i[0], i[3]]);
                }
                let old = SelectObject(dc, bmp);
                let at = POINT { x: center.x - n / 2, y: center.y - n / 2 };
                let size = SIZE { cx: n, cy: n };
                let zero = POINT { x: 0, y: 0 };
                let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
                UpdateLayeredWindow(self.hwnd, screen, &at, &size, dc, &zero, 0, &blend, ULW_ALPHA);
                SelectObject(dc, old);
            }
            DeleteObject(bmp);
            DeleteDC(dc);
            ReleaseDC(null_mut(), screen);
            SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
    }

    fn hide(&self) {
        unsafe { ShowWindow(self.hwnd, SW_HIDE) };
    }
}

struct Open {
    session: Session,
    center: POINT,
    scale: f32,
}

impl Open {
    /// Center on the pointer, moved just enough to fit on its screen.
    fn new(menu: Menu, held: bool) -> Self {
        let p = cursor();
        let (mut center, mut scale) = (p, 1.0);
        unsafe {
            let mon = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
            let (mut dx, mut dy) = (96, 96);
            if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) == 0 {
                scale = dx as f32 / 96.0;
            }
            let mut i: MONITORINFO = std::mem::zeroed();
            i.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(mon, &mut i) != 0 {
                let r = (crate::ring::SIZE * scale / 2.0) as i32;
                let fit = |v: i32, lo: i32, hi: i32| if hi - lo > 2 * r { v.clamp(lo + r, hi - r) } else { (lo + hi) / 2 };
                center = POINT { x: fit(p.x, i.rcMonitor.left, i.rcMonitor.right), y: fit(p.y, i.rcMonitor.top, i.rcMonitor.bottom) };
            }
            if (center.x, center.y) != (p.x, p.y) {
                SetCursorPos(center.x, center.y);
            }
        }
        Self { session: Session::new(menu, held), center, scale }
    }

    fn offset(&self) -> (f32, f32) {
        let p = cursor();
        ((p.x - self.center.x) as f32 / self.scale, (p.y - self.center.y) as f32 / self.scale)
    }
}

pub fn spawn(rx: Receiver<Msg>, out: Sender<crate::mouse::Cmd>) {
    std::thread::spawn(move || {
        let overlay = Overlay::new();
        let painter = Painter::new();
        let mut open: Option<Open> = None;
        let mut menus: Vec<Menu> = Vec::new();
        let mut was_down = false;
        let emit = |o: Out| drop(out.send(crate::mouse::Cmd::Ring(o)));
        loop {
            // Idle costs nothing; an open menu follows the pointer every 10 ms.
            let msg = if open.is_some() { rx.recv_timeout(Duration::from_millis(10)) } else { rx.recv_timeout(Duration::from_millis(500)) };
            unsafe {
                let mut m: MSG = std::mem::zeroed();
                while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&m);
                }
            }
            let mut step = Step::Stay;
            match msg {
                Ok(Msg::Press(list, id)) => {
                    menus = list;
                    if open.is_some() {
                        step = Step::Close;
                    } else if let Some(menu) = choose(&menus, id, &front_program()) {
                        let o = Open::new(menu.clone(), true);
                        overlay.show(&painter.draw(menu, &menus, None, o.scale), o.center);
                        open = Some(o);
                        was_down = down(VK_LBUTTON);
                    }
                }
                Ok(Msg::Release) => {
                    if let Some(o) = &mut open {
                        let (x, y) = o.offset();
                        o.session.moved(x, y);
                        step = o.session.released();
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
            if let (Some(o), Step::Stay) = (&mut open, &step) {
                let (x, y) = o.offset();
                if o.session.moved(x, y) {
                    overlay.show(&painter.draw(&o.session.menu, &menus, o.session.hovered, o.scale), o.center);
                    if o.session.hovered.is_some() {
                        emit(Out::Tick);
                    }
                }
                let now = down(VK_LBUTTON);
                if now && !was_down {
                    step = o.session.clicked(x, y);
                } else if down(VK_RBUTTON) || down(VK_ESCAPE) {
                    step = Step::Close;
                }
                was_down = now;
            }
            match step {
                Step::Stay => {}
                Step::Close => {
                    overlay.hide();
                    open = None;
                }
                Step::Run(a) => {
                    // Wait for the click to end, so the shortcut is not sent with the button down.
                    let mut tries = 0;
                    while down(VK_LBUTTON) && tries < 100 {
                        std::thread::sleep(Duration::from_millis(5));
                        tries += 1;
                    }
                    overlay.hide();
                    open = None;
                    emit(Out::Run(a));
                }
                Step::Open(id) => {
                    open = menus.iter().find(|m| m.id == id && !m.items.is_empty()).map(|m| Open::new(m.clone(), false));
                    was_down = down(VK_LBUTTON);
                    match &open {
                        Some(o) => overlay.show(&painter.draw(&o.session.menu, &menus, None, o.scale), o.center),
                        None => overlay.hide(),
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Opens a real window; run it by hand or under Wine.
    #[test]
    #[ignore]
    fn overlay_follows_the_pointer() {
        let (tx, rx) = std::sync::mpsc::channel();
        let (out, got) = std::sync::mpsc::channel();
        spawn(rx, out);
        let pause = |ms| std::thread::sleep(Duration::from_millis(ms));
        let mut menus = vec![Menu::starter(1, "Main"), Menu::starter(2, "More")];
        menus[0].items[2].action = Action::Ring(2);
        let visible = || unsafe { IsWindowVisible(FindWindowW(wide("DeskTunerRing").as_ptr(), null())) != 0 };
        unsafe { SetCursorPos(400, 400) };
        let front = unsafe { GetForegroundWindow() };
        tx.send(Msg::Press(menus.clone(), 1)).unwrap();
        pause(700);
        assert!(visible());
        assert_eq!(unsafe { GetForegroundWindow() }, front, "the focus moved");
        unsafe { SetCursorPos(400, 300) };
        pause(1500); // time for a screenshot
        tx.send(Msg::Release).unwrap();
        pause(300);
        assert!(!visible());
        assert!(matches!(got.try_recv(), Ok(crate::mouse::Cmd::Ring(Out::Tick))));
        assert!(matches!(got.try_recv(), Ok(crate::mouse::Cmd::Ring(Out::Run(a))) if a == menus[0].items[0].action));
        // Near a corner the menu stays on the screen and the pointer goes to its center.
        unsafe { SetCursorPos(2, 2) };
        tx.send(Msg::Press(menus.clone(), 1)).unwrap();
        pause(300);
        assert_eq!((cursor().x, cursor().y), (176, 176));
        // A second press closes it.
        tx.send(Msg::Press(menus, 1)).unwrap();
        pause(200);
        assert!(!visible());
    }
}
