//! Keychron K2 HE: raw HID commands of the stock firmware (VIA plus Keychron's 0xA9 analog set).

use crate::hid::{self, Link};
use anyhow::{bail, ensure, Result};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

pub const KEYCHRON: u16 = 0x3434;
pub const ROWS: usize = 6;
pub const COLS: usize = 16;
const NAME_LEN: usize = 30;

mod cmd {
    pub const KEY_GET: u8 = 0x04;
    pub const KEY_SET: u8 = 0x05;
    pub const VALUE_SET: u8 = 0x07;
    pub const VALUE_GET: u8 = 0x08;
    pub const VALUE_SAVE: u8 = 0x09;
    pub const LAYERS: u8 = 0x11;
    pub const KEYMAP_READ: u8 = 0x12;
    pub const FIRMWARE: u8 = 0xA1;
    pub const DEFAULT_LAYER: u8 = 0xA3;
    pub const FEATURES: u8 = 0xA2;
    pub const RGB: u8 = 0xA8;
    pub const ANALOG: u8 = 0xA9;
    pub const VALUE_KEYBOARD: u8 = 0x02;
}

mod rgb {
    pub const INDICATOR_GET: u8 = 3;
    pub const INDICATOR_SET: u8 = 4;
    pub const LED_COUNT: u8 = 5;
    pub const LED_INDEX: u8 = 6;
    pub const TYPE_GET: u8 = 7;
    pub const TYPE_SET: u8 = 8;
    pub const COLOR_GET: u8 = 9;
    pub const COLOR_SET: u8 = 10;
}

mod analog {
    pub const INFO: u8 = 0x10;
    pub const SELECT: u8 = 0x11;
    pub const READ: u8 = 0x12;
    pub const NAME: u8 = 0x13;
    pub const TRAVEL: u8 = 0x14;
    pub const ADVANCED: u8 = 0x15;
    pub const SOCD: u8 = 0x16;
    pub const RESET: u8 = 0x1E;
    pub const SAVE: u8 = 0x1F;
    pub const LIVE: u8 = 0x30;
    pub const CALIBRATE: u8 = 0x40;
    pub const CALIBRATION: u8 = 0x41;
}

/// How one key (or the whole profile) triggers. Distances are tenths of a millimetre.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Travel {
    /// 0: follow the profile (keys only), 1: fixed point, 2: rapid trigger.
    pub mode: u8,
    pub actuation: u8,
    pub press: u8,
    pub release: u8,
}

pub const FOLLOW: u8 = 0;
pub const FIXED: u8 = 1;
pub const RAPID: u8 = 2;
pub const MAX_ACTUATION: u8 = 39;

pub const ADV_DKS: u8 = 3;
pub const ADV_GAMEPAD: u8 = 4;
pub const ADV_TOGGLE: u8 = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyConfig {
    pub travel: Travel,
    pub adv_mode: u8,
    pub adv_data: u8,
}

/// Dynamic keystroke slot, kept as raw data so backups preserve it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dks {
    pub travel: [u8; 4],
    pub keycodes: [u8; 8],
    pub actions: [u8; 8],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Socd {
    pub a: (u8, u8),
    pub b: (u8, u8),
    /// 0: slot unused.
    pub rule: u8,
}

pub const SOCD_RULES: &[(u8, &str)] = &[
    (3, "Last key pressed wins"),
    (1, "Deeper key wins"),
    (2, "Deeper key wins, one key only"),
    (4, "First key always wins"),
    (5, "Second key always wins"),
    (6, "Neither key registers"),
];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub global: Travel,
    /// ROWS * COLS entries, row by row.
    pub keys: Vec<KeyConfig>,
    pub dks: Vec<Dks>,
    pub socd: Vec<Socd>,
}

impl Profile {
    pub fn key(&self, k: (u8, u8)) -> KeyConfig {
        self.keys.get(k.0 as usize * COLS + k.1 as usize).copied().unwrap_or_default()
    }

    /// What the key really does once inheritance is resolved.
    pub fn effective(&self, k: (u8, u8)) -> Travel {
        let (t, g) = (self.key(k).travel, self.global);
        let or = |v: u8, d: u8| if v == 0 { d } else { v };
        Travel {
            mode: or(t.mode, g.mode),
            actuation: or(t.actuation, g.actuation),
            press: or(t.press, g.press),
            release: or(t.release, or(g.release, g.press)),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AnalogInfo {
    pub current: u8,
    pub profiles: u8,
    pub size: usize,
    pub dks: usize,
    pub socd: usize,
}

impl AnalogInfo {
    /// The profile layout this app knows how to read.
    pub fn supported(&self) -> bool {
        self.profiles > 0 && self.size == profile_size(self.dks, self.socd)
    }
}

fn profile_size(dks: usize, socd: usize) -> usize {
    4 * (ROWS * COLS + 1) + 19 * dks + 3 * socd + NAME_LEN + 2
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Light {
    pub brightness: u8,
    pub effect: u8,
    pub speed: u8,
    pub hue: u8,
    pub sat: u8,
}

pub const EFFECTS: &[&str] = &[
    "Off", "Solid color", "Breathing", "Band spiral", "Cycle all", "Cycle left to right", "Cycle up and down",
    "Rainbow chevron", "Cycle out and in", "Cycle out and in, dual", "Pinwheel", "Spiral", "Dual beacon",
    "Rainbow beacon", "Jellybean raindrops", "Pixel rain", "Typing heatmap", "Digital rain", "Reactive",
    "Reactive wide", "Reactive nexus", "Splash", "Solid splash", "Per-key colors", "Mixed zones",
];

/// Effects that only firmware with per-key colors has.
pub const PER_KEY_EFFECT: u8 = 23;

/// Hue and saturation. The firmware applies one brightness to the whole keyboard.
pub type Hs = (u8, u8);

/// Lock-key indicator, which the firmware paints over every effect.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Indicator {
    /// Bit 1 turns the Caps Lock indicator off.
    pub disabled: u8,
    pub hue: u8,
    pub sat: u8,
    pub val: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Live {
    pub key: (u8, u8),
    pub mm: f32,
    pub pressed: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Calibration {
    pub running: bool,
    /// One bit per column for keys already measured.
    pub done: [u32; ROWS],
}

pub fn decode_key(b: &[u8]) -> KeyConfig {
    let w = u16::from_le_bytes([b[1], b[2]]);
    KeyConfig {
        travel: Travel {
            mode: b[0] & 3,
            actuation: b[0] >> 2,
            press: (w & 0x3F) as u8,
            release: (w >> 6 & 0x3F) as u8,
        },
        adv_mode: (w >> 12) as u8,
        adv_data: b[3],
    }
}

fn decode_dks(b: &[u8]) -> Dks {
    let w = u32::from_le_bytes([b[0], b[1], b[2], 0]);
    Dks {
        travel: std::array::from_fn(|i| (w >> (6 * i) & 0x3F) as u8),
        keycodes: b[3..11].try_into().unwrap(),
        actions: b[11..19].try_into().unwrap(),
    }
}

fn decode_socd(b: &[u8]) -> Socd {
    Socd { a: (b[0] & 7, b[0] >> 3), b: (b[1] & 7, b[1] >> 3), rule: b[2] }
}

pub fn decode_profile(b: &[u8], info: &AnalogInfo) -> Result<Profile> {
    ensure!(info.supported() && b.len() == info.size, "unknown profile format ({} bytes)", b.len());
    let (head, rest) = b.split_at(4);
    let (keys, rest) = rest.split_at(4 * ROWS * COLS);
    let (dks, rest) = rest.split_at(19 * info.dks);
    let (socd, rest) = rest.split_at(3 * info.socd);
    let name = &rest[..NAME_LEN];
    let end = name.iter().position(|&c| c == 0).unwrap_or(NAME_LEN);
    Ok(Profile {
        name: String::from_utf8_lossy(&name[..end]).into(),
        global: decode_key(head).travel,
        keys: keys.chunks_exact(4).map(decode_key).collect(),
        dks: dks.chunks_exact(19).map(decode_dks).collect(),
        socd: socd.chunks_exact(3).map(decode_socd).collect(),
    })
}

pub struct K2He {
    link: Box<dyn Link>,
}

impl K2He {
    pub fn new(link: Box<dyn Link>) -> Self {
        Self { link }
    }

    /// One 32-byte exchange. `echo` leading bytes must match, which skips stray reports.
    fn xfer(&mut self, req: &[u8], echo: usize) -> Result<[u8; 32]> {
        let mut out = [0u8; 33];
        out[1..=req.len()].copy_from_slice(req);
        self.link.write(&out)?;
        let deadline = Instant::now() + Duration::from_millis(600);
        let mut buf = [0u8; 64];
        while Instant::now() < deadline {
            let n = self.link.read(&mut buf, 50)?;
            if n < 32 {
                continue;
            }
            if buf[..echo] == req[..echo] {
                return Ok(buf[..32].try_into().unwrap());
            }
            if buf[0] == 0xFF && buf[1..echo] == req[1..echo] {
                bail!("keyboard does not support command {:02X}", req[0]);
            }
        }
        bail!("keyboard did not answer")
    }

    fn analog(&mut self, sub: u8, data: &[u8]) -> Result<[u8; 32]> {
        let mut req = vec![cmd::ANALOG, sub];
        req.extend_from_slice(data);
        self.xfer(&req, 2)
    }

    /// Analog command whose reply carries a status byte.
    fn analog_ok(&mut self, sub: u8, data: &[u8]) -> Result<[u8; 32]> {
        let r = self.analog(sub, data)?;
        ensure!(r[2] == 0, "keyboard refused the change (command {sub:02X})");
        Ok(r)
    }

    pub fn firmware(&mut self) -> Result<String> {
        let r = self.xfer(&[cmd::FIRMWARE], 1)?;
        let end = r[1..].iter().position(|&c| c == 0).map_or(32, |p| p + 1);
        Ok(String::from_utf8_lossy(&r[1..end]).trim().into())
    }

    pub fn default_layer(&mut self) -> Result<u8> {
        Ok(self.xfer(&[cmd::DEFAULT_LAYER], 1)?[1])
    }

    pub fn info(&mut self) -> Result<AnalogInfo> {
        let r = self.analog(analog::INFO, &[])?;
        Ok(AnalogInfo {
            current: r[2],
            profiles: r[3],
            size: u16::from_le_bytes([r[4], r[5]]) as usize,
            dks: r[6] as usize,
            socd: r[7] as usize,
        })
    }

    pub fn profile(&mut self, i: u8, info: &AnalogInfo) -> Result<Profile> {
        ensure!(info.supported(), "this firmware uses an unknown profile format ({} bytes)", info.size);
        let mut raw = Vec::with_capacity(info.size);
        while raw.len() < info.size {
            let n = 26.min(info.size - raw.len());
            let o = (raw.len() as u16).to_le_bytes();
            let req = [cmd::ANALOG, analog::READ, i, o[0], o[1], n as u8];
            let r = self.xfer(&req, 6)?;
            raw.extend_from_slice(&r[6..6 + n]);
        }
        decode_profile(&raw, info)
    }

    pub fn select_profile(&mut self, i: u8) -> Result<()> {
        self.analog_ok(analog::SELECT, &[i]).map(|_| ())
    }

    pub fn save_profile(&mut self, i: u8) -> Result<()> {
        self.analog_ok(analog::SAVE, &[i]).map(|_| ())
    }

    pub fn reset_profile(&mut self, i: u8) -> Result<()> {
        self.analog_ok(analog::RESET, &[i]).map(|_| ())
    }

    pub fn name_profile(&mut self, i: u8, name: &str) -> Result<()> {
        let mut end = name.len().min(28);
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        let mut d = vec![i, end as u8];
        d.extend_from_slice(&name.as_bytes()[..end]);
        self.analog_ok(analog::NAME, &d).map(|_| ())
    }

    pub fn set_global(&mut self, i: u8, t: Travel) -> Result<()> {
        ensure!(t.mode != FOLLOW && (1..=MAX_ACTUATION).contains(&t.actuation), "invalid profile setting");
        self.analog_ok(analog::TRAVEL, &[i, t.mode, t.actuation, t.press, t.release, 1]).map(|_| ())
    }

    pub fn set_keys(&mut self, i: u8, t: Travel, keys: &[(u8, u8)]) -> Result<()> {
        let mut rows = [0u32; ROWS];
        for &(r, c) in keys {
            rows[r as usize] |= 1 << c;
        }
        let mut d = vec![i, t.mode, t.actuation, t.press, t.release, 0];
        for r in rows {
            d.extend_from_slice(&r.to_le_bytes()[..3]);
        }
        self.analog_ok(analog::TRAVEL, &d).map(|_| ())
    }

    /// Send again each key's own settings, one command per distinct setting.
    ///
    /// The firmware stores a new profile-wide setting without recomputing the live
    /// thresholds; it recomputes them only for keys written individually.
    pub fn refresh_keys(&mut self, i: u8, p: &Profile) -> Result<()> {
        let mut groups = std::collections::BTreeMap::<Travel, Vec<(u8, u8)>>::new();
        for (n, k) in p.keys.iter().enumerate() {
            groups.entry(k.travel).or_default().push(((n / COLS) as u8, (n % COLS) as u8));
        }
        for (t, keys) in groups {
            self.set_keys(i, t, &keys)?;
        }
        Ok(())
    }

    pub fn set_advanced(&mut self, i: u8, k: (u8, u8), adv_mode: u8, data: u8, dks: &[Dks]) -> Result<()> {
        // The command numbers modes differently from the stored profile.
        let mode = match adv_mode {
            0 => 0,
            ADV_DKS => 1,
            ADV_GAMEPAD => 2,
            ADV_TOGGLE => 3,
            m => bail!("unknown key mode {m}"),
        };
        let mut d = vec![i, mode, k.0, k.1, data];
        if adv_mode == ADV_DKS {
            let Some(s) = dks.get(data as usize) else { bail!("missing dynamic keystroke data") };
            d.extend_from_slice(&s.travel);
            d.extend_from_slice(&s.keycodes);
            d.extend_from_slice(&s.actions);
        }
        self.analog_ok(analog::ADVANCED, &d).map(|_| ())
    }

    pub fn set_socd(&mut self, i: u8, slot: u8, s: Socd) -> Result<()> {
        self.analog_ok(analog::SOCD, &[i, s.a.0, s.a.1, s.b.0, s.b.1, slot, s.rule]).map(|_| ())
    }

    pub fn live(&mut self, k: (u8, u8)) -> Result<Live> {
        let r = self.analog_ok(analog::LIVE, &[k.0, k.1])?;
        Ok(Live { key: (r[3], r[4]), mm: r[6] as f32 / 60.0, pressed: r[13] & 1 != 0 })
    }

    pub fn calibrate(&mut self, start: bool) -> Result<()> {
        self.analog_ok(analog::CALIBRATE, &[if start { 2 } else { 4 }]).map(|_| ())
    }

    pub fn calibration(&mut self) -> Result<Calibration> {
        let r = self.analog(analog::CALIBRATION, &[])?;
        Ok(Calibration {
            running: r[3] != 0,
            done: std::array::from_fn(|i| u32::from_le_bytes([r[4 + i * 3], r[5 + i * 3], r[6 + i * 3], 0])),
        })
    }

    pub fn layers(&mut self) -> Result<u8> {
        Ok(self.xfer(&[cmd::LAYERS], 1)?[1])
    }

    /// Keycodes for every layer, `ROWS * COLS` per layer.
    pub fn keymap(&mut self, layers: u8) -> Result<Vec<Vec<u16>>> {
        let total = layers as usize * ROWS * COLS * 2;
        let mut raw = Vec::with_capacity(total);
        while raw.len() < total {
            let n = 28.min(total - raw.len());
            let o = (raw.len() as u16).to_be_bytes();
            let r = self.xfer(&[cmd::KEYMAP_READ, o[0], o[1], n as u8], 4)?;
            raw.extend_from_slice(&r[4..4 + n]);
        }
        let codes: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        Ok(codes.chunks(ROWS * COLS).map(|c| c.to_vec()).collect())
    }

    pub fn set_keycode(&mut self, layer: u8, k: (u8, u8), code: u16) -> Result<()> {
        let c = code.to_be_bytes();
        self.xfer(&[cmd::KEY_SET, layer, k.0, k.1, c[0], c[1]], 4)?;
        let r = self.xfer(&[cmd::KEY_GET, layer, k.0, k.1], 4)?;
        ensure!(r[4..6] == c, "keyboard did not store the new key");
        Ok(())
    }

    pub fn light(&mut self) -> Result<Light> {
        let mut get = |id: u8| self.xfer(&[cmd::VALUE_GET, 3, id], 3).map(|r| (r[3], r[4]));
        let (hue, sat) = get(4)?;
        Ok(Light { brightness: get(1)?.0, effect: get(2)?.0, speed: get(3)?.0, hue, sat })
    }

    pub fn set_light(&mut self, old: Light, new: Light) -> Result<()> {
        let mut set = |id: u8, a: u8, b: u8| self.xfer(&[cmd::VALUE_SET, 3, id, a, b], 3).map(|_| ());
        if old.effect != new.effect {
            set(2, new.effect, 0)?;
        }
        if old.brightness != new.brightness {
            set(1, new.brightness, 0)?;
        }
        if old.speed != new.speed {
            set(3, new.speed, 0)?;
        }
        if (old.hue, old.sat) != (new.hue, new.sat) {
            set(4, new.hue, new.sat)?;
        }
        Ok(())
    }

    fn rgb(&mut self, sub: u8, data: &[u8]) -> Result<[u8; 32]> {
        let mut req = vec![cmd::RGB, sub];
        req.extend_from_slice(data);
        let r = self.xfer(&req, 2)?;
        ensure!(r[2] == 0, "keyboard refused the lighting change (command {sub})");
        Ok(r)
    }

    /// Whether the firmware accepts a color for each key.
    pub fn has_per_key(&mut self) -> bool {
        // Bit 7 of the second feature byte.
        self.xfer(&[cmd::FEATURES], 1).is_ok_and(|r| r[2] & 0x80 != 0) && self.rgb(rgb::LED_COUNT, &[]).is_ok()
    }

    /// Matrix position of every light, by light number.
    pub fn led_map(&mut self) -> Result<Vec<Option<(u8, u8)>>> {
        let n = self.rgb(rgb::LED_COUNT, &[])?[3] as usize;
        let mut map = vec![None; n];
        for r in 0..ROWS as u8 {
            // The reply has no status byte of its own: the first index follows it.
            let a = self.rgb(rgb::LED_INDEX, &[r, 0xFF, 0xFF, 0])?;
            for c in 0..COLS {
                if let Some(slot) = map.get_mut(a[3 + c] as usize) {
                    *slot = Some((r, c as u8));
                }
            }
        }
        Ok(map)
    }

    pub fn colors(&mut self, count: usize) -> Result<Vec<Hs>> {
        let mut v = Vec::with_capacity(count);
        while v.len() < count {
            let n = 9.min(count - v.len());
            let r = self.rgb(rgb::COLOR_GET, &[v.len() as u8, n as u8])?;
            v.extend((0..n).map(|i| (r[3 + 3 * i], r[4 + 3 * i])));
        }
        Ok(v)
    }

    /// Change up to nine lights in a row. Kept in memory only, so it causes no flash wear.
    pub fn set_colors(&mut self, first: usize, c: &[Hs]) -> Result<()> {
        let mut d = vec![first as u8, c.len() as u8];
        for &(h, s) in c {
            d.extend_from_slice(&[h, s, 255]);
        }
        self.rgb(rgb::COLOR_SET, &d).map(|_| ())
    }

    pub fn per_key_type(&mut self) -> Result<u8> {
        Ok(self.rgb(rgb::TYPE_GET, &[])?[3])
    }

    pub fn set_per_key_type(&mut self, t: u8) -> Result<()> {
        self.rgb(rgb::TYPE_SET, &[t]).map(|_| ())
    }

    pub fn indicator(&mut self) -> Result<Indicator> {
        let r = self.rgb(rgb::INDICATOR_GET, &[])?;
        Ok(Indicator { disabled: r[4], hue: r[5], sat: r[6], val: r[7] })
    }

    pub fn set_indicator(&mut self, i: Indicator) -> Result<()> {
        self.rgb(rgb::INDICATOR_SET, &[i.disabled, i.hue, i.sat, i.val]).map(|_| ())
    }

    pub fn brightness(&mut self) -> Result<u8> {
        Ok(self.xfer(&[cmd::VALUE_GET, 3, 1], 3)?[3])
    }

    pub fn effect(&mut self) -> Result<u8> {
        Ok(self.xfer(&[cmd::VALUE_GET, 3, 2], 3)?[3])
    }

    /// Keys held down, one bit per column. Read from the keyboard, so no Windows keyboard hook is needed.
    pub fn pressed(&mut self) -> Result<[u16; ROWS]> {
        let r = self.xfer(&[cmd::VALUE_KEYBOARD, 3, 0], 2)?;
        Ok(std::array::from_fn(|i| u16::from_be_bytes([r[3 + 2 * i], r[4 + 2 * i]])))
    }

    pub fn save_light(&mut self) -> Result<()> {
        self.xfer(&[cmd::VALUE_SAVE, 3], 2).map(|_| ())
    }
}

/// Find a K2 HE connected by cable; raw HID is not available over Bluetooth or 2.4 GHz.
pub fn find() -> Result<Option<(K2He, u16)>> {
    for i in hid::enumerate(KEYCHRON)? {
        if i.usage_page == 0xFF60 && i.usage == 0x61 && crate::layout::for_pid(i.pid).is_some() {
            return Ok(Some((K2He::new(hid::open(&i)?), i.pid)));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Bytes produced by compiling the structs in Keychron's own analog_matrix_type.h.
    #[test]
    fn matches_firmware_struct_layout() {
        let k = decode_key(&[0x3E, 0x43, 0x59, 0x09]);
        assert_eq!(k.travel, Travel { mode: 2, actuation: 15, press: 3, release: 37 });
        assert_eq!((k.adv_mode, k.adv_data), (5, 9));
        assert_eq!(decode_socd(&[0x0B, 0x6B, 0x03]), Socd { a: (3, 1), b: (3, 13), rule: 3 });
        let mut d = [0u8; 19];
        d[..5].copy_from_slice(&[0x4A, 0x32, 0x86, 0x34, 0x12]);
        d[11..13].copy_from_slice(&[0x21, 0x43]);
        let d = decode_dks(&d);
        assert_eq!(d.travel, [10, 9, 35, 33]);
        assert_eq!(d.keycodes[..2], [0x34, 0x12]);
        assert_eq!(d.actions[..2], [0x21, 0x43]);
        assert_eq!(profile_size(20, 20), 860);
    }
}
