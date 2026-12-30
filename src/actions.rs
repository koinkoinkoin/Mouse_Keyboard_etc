//! What a mouse button can do, and the Windows calls that do it.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shortcut {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub win: bool,
    /// Windows virtual key; 0 sends only the modifiers.
    pub vk: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Click {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gestures {
    pub tap: Action,
    pub up: Action,
    pub down: Action,
    pub left: Action,
    pub right: Action,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Action {
    /// The mouse handles the button itself.
    #[default]
    Native,
    Nothing,
    Shortcut(Shortcut),
    Click(Click),
    Open(String),
    NextDpi,
    ToggleWheel,
    Gestures(Box<Gestures>),
    /// Radial menu, by id.
    Ring(u32),
}

pub const VK_NAMES: &[(u16, &str)] = &[
    (0x08, "Backspace"), (0x09, "Tab"), (0x0D, "Enter"), (0x13, "Pause"), (0x14, "Caps Lock"), (0x1B, "Esc"),
    (0x20, "Space"), (0x21, "Page Up"), (0x22, "Page Down"), (0x23, "End"), (0x24, "Home"),
    (0x25, "Left"), (0x26, "Up"), (0x27, "Right"), (0x28, "Down"), (0x2C, "Print Screen"),
    (0x2D, "Insert"), (0x2E, "Delete"),
    (0xAD, "Mute"), (0xAE, "Volume down"), (0xAF, "Volume up"),
    (0xB0, "Next track"), (0xB1, "Previous track"), (0xB2, "Stop"), (0xB3, "Play or pause"),
    (0xB7, "Calculator"),
];

pub fn vk_name(vk: u16) -> String {
    match vk {
        0 => String::new(),
        0x30..=0x39 | 0x41..=0x5A => (vk as u8 as char).to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        _ => VK_NAMES.iter().find(|(v, _)| *v == vk).map(|(_, n)| n.to_string()).unwrap_or(format!("Key {vk:02X}")),
    }
}

/// Every key offered in the shortcut editor.
pub fn vk_choices() -> impl Iterator<Item = u16> {
    (0x41..=0x5A).chain(0x30..=0x39).chain(0x70..=0x87).chain(VK_NAMES.iter().map(|(v, _)| *v))
}

const fn sc(ctrl: bool, shift: bool, alt: bool, win: bool, vk: u16) -> Action {
    Action::Shortcut(Shortcut { ctrl, shift, alt, win, vk })
}

/// Ready-made actions, in menu order.
pub const PRESETS: &[(&str, Action)] = &[
    ("Copy", sc(true, false, false, false, 0x43)),
    ("Paste", sc(true, false, false, false, 0x56)),
    ("Cut", sc(true, false, false, false, 0x58)),
    ("Undo", sc(true, false, false, false, 0x5A)),
    ("Task view", sc(false, false, false, true, 0x09)),
    ("Show desktop", sc(false, false, false, true, 0x44)),
    ("Desktop to the left", sc(true, false, false, true, 0x25)),
    ("Desktop to the right", sc(true, false, false, true, 0x27)),
    ("Snap window left", sc(false, false, false, true, 0x25)),
    ("Snap window right", sc(false, false, false, true, 0x27)),
    ("Close window", sc(false, false, true, false, 0x73)),
    ("Screenshot", sc(false, true, false, true, 0x53)),
    ("Mute sound", sc(false, false, false, false, 0xAD)),
    ("Volume up", sc(false, false, false, false, 0xAF)),
    ("Volume down", sc(false, false, false, false, 0xAE)),
    ("Play or pause", sc(false, false, false, false, 0xB3)),
    ("Next track", sc(false, false, false, false, 0xB0)),
    ("Previous track", sc(false, false, false, false, 0xB1)),
    ("Middle click", Action::Click(Click::Middle)),
    ("Back", Action::Click(Click::Back)),
    ("Forward", Action::Click(Click::Forward)),
    ("Next DPI preset", Action::NextDpi),
    ("Toggle free-spin wheel", Action::ToggleWheel),
];

impl Shortcut {
    pub fn label(&self) -> String {
        let mut p: Vec<String> = Vec::new();
        for (on, n) in [(self.ctrl, "Ctrl"), (self.shift, "Shift"), (self.alt, "Alt"), (self.win, "Win")] {
            if on {
                p.push(n.into());
            }
        }
        if self.vk != 0 {
            p.push(vk_name(self.vk));
        }
        if p.is_empty() { "Choose a key".into() } else { p.join(" + ") }
    }

    pub fn keys(&self) -> Vec<u16> {
        let mut v = Vec::new();
        for (on, vk) in [(self.ctrl, 0x11), (self.shift, 0x10), (self.alt, 0x12), (self.win, 0x5B)] {
            if on {
                v.push(vk);
            }
        }
        if self.vk != 0 {
            v.push(self.vk);
        }
        v
    }
}

impl Action {
    pub fn label(&self) -> String {
        if let Some((n, _)) = PRESETS.iter().find(|(_, a)| a == self) {
            return n.to_string();
        }
        match self {
            Action::Native => "Mouse default".into(),
            Action::Nothing => "Do nothing".into(),
            Action::Shortcut(s) => s.label(),
            Action::Open(p) if p.is_empty() => "Open an app or file".into(),
            Action::Open(p) => format!("Open {}", p.rsplit(['\\', '/']).next().unwrap_or(p)),
            Action::Gestures(_) => "Gestures".into(),
            Action::Ring(_) => "Radial menu".into(),
            Action::Click(c) => format!("{c:?} click"),
            Action::NextDpi | Action::ToggleWheel => unreachable!("covered by presets"),
        }
    }
}

/// Performs input. Tests replace it with a recorder.
pub trait Output: Send {
    fn key(&mut self, vk: u16, down: bool);
    fn click(&mut self, c: Click, down: bool);
    fn open(&mut self, target: &str);
    /// Show a radial menu, or tell it that the button was let go.
    fn ring(&mut self, menus: &[crate::ring::Menu], id: u32, down: bool);
}

/// The real thing. The sender reaches the radial menu's window.
pub struct System {
    #[cfg(windows)]
    pub ring: std::sync::mpsc::Sender<crate::ring_win::Msg>,
}

#[cfg(windows)]
impl Output for System {
    fn key(&mut self, vk: u16, down: bool) {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
        // Navigation, Windows and media keys live on the extended scan-code page.
        let extended = matches!(vk, 0x21..=0x28 | 0x2C..=0x2E | 0x5B | 0xAD..=0xB7);
        let mut flags = if down { 0 } else { KEYEVENTF_KEYUP };
        if extended {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        unsafe { SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) };
    }

    fn click(&mut self, c: Click, down: bool) {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
        let (d, u, data) = match c {
            Click::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0),
            Click::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, 0),
            Click::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, 0),
            Click::Back => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, 1),
            Click::Forward => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, 2),
        };
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: data, dwFlags: if down { d } else { u }, time: 0, dwExtraInfo: 0 },
            },
        };
        unsafe { SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) };
    }

    fn open(&mut self, target: &str) {
        crate::win::shell_open(target);
    }

    fn ring(&mut self, menus: &[crate::ring::Menu], id: u32, down: bool) {
        use crate::ring_win::Msg;
        let _ = self.ring.send(if down { Msg::Press(menus.to_vec(), id) } else { Msg::Release });
    }
}

#[cfg(not(windows))]
impl Output for System {
    fn key(&mut self, _vk: u16, _down: bool) {}
    fn click(&mut self, _c: Click, _down: bool) {}
    fn open(&mut self, _target: &str) {}
    fn ring(&mut self, _: &[crate::ring::Menu], _: u32, _: bool) {}
}
