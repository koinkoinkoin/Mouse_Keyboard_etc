//! Windows-only helpers: tray icon, window visibility, autostart, single instance.
#![cfg(windows)]

use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const TITLE: &str = "DeskTuner";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn window() -> HWND {
    unsafe { FindWindowW(null(), wide(TITLE).as_ptr()) }
}

pub fn show_window() {
    let w = window();
    if !w.is_null() {
        unsafe {
            ShowWindow(w, if IsIconic(w) != 0 { SW_RESTORE } else { SW_SHOW });
            SetForegroundWindow(w);
        }
    }
}

pub fn hide_window() {
    let w = window();
    if !w.is_null() {
        unsafe { ShowWindow(w, SW_HIDE) };
    }
}

/// False when another copy is already running; that copy's window is shown instead.
pub fn claim_single_instance() -> bool {
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let first = unsafe {
        // The handle is kept until the process ends.
        CreateMutexW(null(), 0, wide("Local\\DeskTuner-single-instance").as_ptr());
        GetLastError() != ERROR_ALREADY_EXISTS
    };
    if !first {
        show_window();
    }
    first
}

pub fn shell_open(target: &str) {
    let t = wide(target);
    unsafe { windows_sys::Win32::UI::Shell::ShellExecuteW(null_mut(), null(), t.as_ptr(), null(), null(), SW_SHOWNORMAL) };
}

pub fn autostart() -> bool {
    winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY)
        .and_then(|k| k.get_value::<String, _>(TITLE))
        .is_ok()
}

pub fn set_autostart(on: bool) -> std::io::Result<()> {
    let (k, _) = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).create_subkey(RUN_KEY)?;
    if on {
        k.set_value(TITLE, &format!("\"{}\" --minimized", std::env::current_exe()?.display()))
    } else {
        k.delete_value(TITLE)
    }
}

/// Character typed by a scan code in the layout of the current user.
pub fn layout_char(scan: u16) -> Option<char> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    unsafe {
        let hkl = GetKeyboardLayout(0);
        let vk = MapVirtualKeyExW(scan as u32, MAPVK_VSC_TO_VK, hkl);
        // The high bit marks a dead key, such as the circumflex.
        char::from_u32(MapVirtualKeyExW(vk, MAPVK_VK_TO_CHAR, hkl) & 0xFFFF).filter(|c| !c.is_control())
    }
}

/// Logitech's own software overrides the same settings.
pub fn options_plus_running() -> bool {
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snap, &mut e);
        let mut found = false;
        while more != 0 && !found {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            let name = String::from_utf16_lossy(&e.szExeFile[..len]).to_lowercase();
            found = name == "logioptionsplus_agent.exe" || name == "logioptions.exe";
            more = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
        found
    }
}

/// Tray icon with its own message loop, so it works while the window is hidden.
pub fn spawn_tray(quit: impl Fn() + Send + Sync + 'static) {
    use tray_icon::menu::{Menu, MenuEvent, MenuItem};
    use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
    std::thread::spawn(move || {
        let open = MenuItem::new("Open DeskTuner", true, None);
        let exit = MenuItem::new("Quit", true, None);
        let menu = Menu::new();
        let _ = menu.append_items(&[&open, &exit]);
        let exit_id = exit.id().clone();
        MenuEvent::set_event_handler(Some(move |e: MenuEvent| if e.id == exit_id { quit() } else { show_window() }));
        TrayIconEvent::set_event_handler(Some(|e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                show_window();
            }
        }));
        let icon = Icon::from_rgba(include_bytes!("../assets/icon32.rgba").to_vec(), 32, 32).expect("tray icon");
        let _tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip(TITLE)
            .with_icon(icon)
            .build();
        unsafe {
            let mut m: MSG = std::mem::zeroed();
            while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
                TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
    });
}
