//! QMK keycodes: names, picker groups and labels in the PC's own keyboard language.

pub const MOD_CTRL: u16 = 0x0100;
pub const MOD_SHIFT: u16 = 0x0200;
pub const MOD_ALT: u16 = 0x0400;
pub const MOD_WIN: u16 = 0x0800;

const NAMED: &[(u16, &str)] = &[
    (0x0000, "None"), (0x0001, "Lower layer"),
    (0x28, "Enter"), (0x29, "Esc"), (0x2A, "Backspace"), (0x2B, "Tab"), (0x2C, "Space"),
    (0x39, "Caps"), (0x46, "PrtSc"), (0x47, "ScrLk"), (0x48, "Pause"), (0x49, "Ins"), (0x4A, "Home"),
    (0x4B, "PgUp"), (0x4C, "Del"), (0x4D, "End"), (0x4E, "PgDn"), (0x4F, "Right"), (0x50, "Left"),
    (0x51, "Down"), (0x52, "Up"), (0x65, "Menu"),
    (0x53, "Num lock"), (0x54, "Num /"), (0x55, "Num *"), (0x56, "Num -"), (0x57, "Num +"), (0x58, "Num Enter"),
    (0xE0, "Ctrl"), (0xE1, "Shift"), (0xE2, "Alt"), (0xE3, "Win"),
    (0xE4, "R Ctrl"), (0xE5, "R Shift"), (0xE6, "Alt Gr"), (0xE7, "R Win"),
    (0xA8, "Mute"), (0xA9, "Vol +"), (0xAA, "Vol -"), (0xAB, "Next"), (0xAC, "Prev"), (0xAD, "Stop"),
    (0xAE, "Play"), (0xB1, "Mail"), (0xB2, "Calc"), (0xB3, "My PC"), (0xB4, "Search"), (0xB5, "Browser"),
    (0xB6, "Web back"), (0xB7, "Web fwd"), (0xB9, "Refresh"), (0xBD, "Bright +"), (0xBE, "Bright -"),
    (0xCD, "Ptr up"), (0xCE, "Ptr down"), (0xCF, "Ptr left"), (0xD0, "Ptr right"),
    (0xD1, "Click"), (0xD2, "R click"), (0xD3, "Mid click"), (0xD4, "Back"), (0xD5, "Forward"),
    (0xD9, "Wheel up"), (0xDA, "Wheel down"),
    (0x5221, "Fn Mac"), (0x5223, "Fn Win"),
    (0x7013, "N-key"),
    (0x7820, "Light"), (0x7821, "Effect +"), (0x7822, "Effect -"), (0x7823, "Hue +"), (0x7824, "Hue -"),
    (0x7825, "Sat +"), (0x7826, "Sat -"), (0x7827, "Light +"), (0x7828, "Light -"), (0x7829, "Speed +"),
    (0x782A, "Speed -"),
    (0x7E00, "L Option"), (0x7E01, "R Option"), (0x7E02, "L Cmd"), (0x7E03, "R Cmd"),
    (0x7E04, "Mission"), (0x7E05, "Launchpad"), (0x7E06, "Task view"), (0x7E07, "Explorer"),
    (0x7E08, "Mac shot"), (0x7E09, "Cortana"), (0x7E0A, "Siri"),
    (0x7E0B, "BT 1"), (0x7E0C, "BT 2"), (0x7E0D, "BT 3"), (0x7E0E, "2.4 GHz"), (0x7E0F, "Battery"),
    (0x7E10, "Profile 1"), (0x7E11, "Profile 2"), (0x7E12, "Profile 3"),
];

/// Picker groups as inclusive keycode ranges.
pub const GROUPS: &[(&str, &[(u16, u16)])] = &[
    ("Letters and symbols", &[(0x04, 0x27), (0x2D, 0x38), (0x64, 0x64)]),
    ("Editing and navigation", &[(0x28, 0x2C), (0x39, 0x39), (0x46, 0x52), (0x65, 0x65)]),
    ("Modifiers and layers", &[(0xE0, 0xE7), (0x5221, 0x5221), (0x5223, 0x5223), (0x0000, 0x0001)]),
    ("Function keys", &[(0x3A, 0x45), (0x68, 0x73)]),
    ("Number pad", &[(0x53, 0x63)]),
    ("Media and system", &[(0xA8, 0xAE), (0xB1, 0xB7), (0xB9, 0xB9), (0xBD, 0xBE), (0x7E06, 0x7E07)]),
    ("Mouse", &[(0xCD, 0xD5), (0xD9, 0xDA)]),
    ("Lighting", &[(0x7820, 0x782A)]),
    ("Keyboard", &[(0x7E0B, 0x7E12), (0x7013, 0x7013)]),
    ("Mac", &[(0x7E00, 0x7E05), (0x7E08, 0x7E08), (0x7E0A, 0x7E0A)]),
];

const US: &str = "abcdefghijklmnopqrstuvwxyz1234567890";
const US_SYMBOLS: &str = "-=[]\\#;'`,./";

/// Character printed by a HID usage in the current Windows layout, or on a US keyboard.
fn character(code: u16) -> Option<String> {
    #[cfg(windows)]
    if let Some(c) = crate::win::layout_char(scancode(code)?) {
        return Some(c.to_uppercase().collect());
    }
    let c = match code {
        0x04..=0x27 => US.chars().nth(code as usize - 4)?,
        0x2D..=0x38 => US_SYMBOLS.chars().nth(code as usize - 0x2D)?,
        0x64 => '<',
        _ => return None,
    };
    Some(c.to_uppercase().collect())
}

/// PC scan code (set 1) of a character key.
#[cfg_attr(not(windows), allow(dead_code))]
fn scancode(code: u16) -> Option<u16> {
    const LETTERS: [u8; 26] = [
        0x1E, 0x30, 0x2E, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32, 0x31, 0x18, 0x19, 0x10, 0x13,
        0x1F, 0x14, 0x16, 0x2F, 0x11, 0x2D, 0x15, 0x2C,
    ];
    const SYMBOLS: [u8; 12] = [0x0C, 0x0D, 0x1A, 0x1B, 0x2B, 0x2B, 0x27, 0x28, 0x29, 0x33, 0x34, 0x35];
    Some(match code {
        0x04..=0x1D => LETTERS[code as usize - 4] as u16,
        0x1E..=0x27 => code - 0x1E + 2,
        0x2D..=0x38 => SYMBOLS[code as usize - 0x2D] as u16,
        0x64 => 0x56,
        _ => return None,
    })
}

pub fn label(code: u16) -> String {
    if (0x0100..0x2000).contains(&code) {
        let right = code & 0x1000 != 0;
        let mut s = String::new();
        for (bit, n) in [(MOD_CTRL, "Ctrl"), (MOD_SHIFT, "Shift"), (MOD_ALT, if right { "Alt Gr" } else { "Alt" }), (MOD_WIN, "Win")] {
            if code & bit != 0 {
                s += n;
                s += "+";
            }
        }
        return s + &label(code & 0xFF);
    }
    if let Some(c) = character(code) {
        return c;
    }
    if let Some((_, n)) = NAMED.iter().find(|(c, _)| *c == code) {
        return n.to_string();
    }
    match code {
        0x3A..=0x45 => format!("F{}", code - 0x39),
        0x68..=0x73 => format!("F{}", code - 0x68 + 13),
        0x59..=0x61 => format!("Num {}", code - 0x58),
        0x62 => "Num 0".into(),
        0x63 => "Num .".into(),
        0x5220..=0x523F => format!("Layer {}", code - 0x5220),
        _ => format!("{code:04X}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_offered_key_has_a_name() {
        for (group, ranges) in GROUPS {
            for code in ranges.iter().flat_map(|&(a, b)| a..=b) {
                assert_ne!(label(code), format!("{code:04X}"), "{group}");
            }
        }
        assert_eq!(label(0x0100 | 0x06), "Ctrl+C");
        assert_eq!(scancode(0x14), Some(0x10));
    }
}
