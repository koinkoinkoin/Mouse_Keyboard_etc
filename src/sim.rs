//! Simulated devices that answer the real protocols. Used by the tests and by `--demo`.

use crate::hid::Link;
use crate::hidpp::Hidpp;
use crate::k2he::{K2He, COLS, ROWS};
use anyhow::Result;
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn take(q: &Mutex<VecDeque<Vec<u8>>>, buf: &mut [u8], timeout_ms: i32) -> usize {
    for i in 0..=timeout_ms.max(0) {
        if let Some(m) = q.lock().unwrap().pop_front() {
            buf[..m.len()].copy_from_slice(&m);
            return m.len();
        }
        if i < timeout_ms {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    0
}

// ---------------------------------------------------------------- mouse

const FEATURES: [u16; 14] = [
    0x0000, 0x0003, 0x0005, 0x1D4B, 0x1004, 0x1814, 0x1815, 0x19B0, 0x19C0, 0x1B04, 0x2111, 0x2121, 0x2150, 0x2201,
];
const CIDS: [u16; 9] = [0x50, 0x51, 0x52, 0x53, 0x56, 0xC3, 0xC4, 0x1A0, 0xD7];

struct MouseRegs {
    dpi: u16,
    shift: [u8; 3],
    wheel: u8,
    thumb: [u8; 2],
    haptic: [u8; 2],
    force: u16,
    reporting: BTreeMap<u16, u8>,
    writes: usize,
}

impl Default for MouseRegs {
    fn default() -> Self {
        Self {
            dpi: 1000,
            shift: [2, 16, 60],
            wheel: 0,
            thumb: [0, 0],
            haptic: [1, 60],
            force: 0x0C00,
            reporting: BTreeMap::new(),
            writes: 0,
        }
    }
}

#[derive(Clone, Default)]
pub struct MouseSim {
    regs: Arc<Mutex<MouseRegs>>,
    queue: Arc<Mutex<VecDeque<Vec<u8>>>>,
}

#[cfg(test)]
fn index_of(id: u16) -> u8 {
    FEATURES.iter().position(|&f| f == id).unwrap() as u8
}

impl MouseSim {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn connect(&self) -> Hidpp {
        Hidpp::new(Box::new(self.clone()), None, 2, true)
    }

    #[cfg(test)]
    fn event(&self, feature: u16, event: u8, data: &[u8]) {
        let mut m = vec![0u8; 20];
        m[..4].copy_from_slice(&[0x11, 2, index_of(feature), event << 4]);
        m[4..4 + data.len()].copy_from_slice(data);
        self.queue.lock().unwrap().push_back(m);
    }

    #[cfg(test)]
    pub fn press(&self, cids: &[u16]) {
        self.event(0x1B04, 0, &cids.iter().flat_map(|c| c.to_be_bytes()).collect::<Vec<_>>());
    }

    #[cfg(test)]
    pub fn moved(&self, x: i16, y: i16) {
        self.event(0x1B04, 1, &[x.to_be_bytes(), y.to_be_bytes()].concat());
    }

    #[cfg(test)]
    pub fn sleep_and_wake(&self) {
        *self.regs.lock().unwrap() = MouseRegs::default();
        self.event(0x1D4B, 0, &[1, 1, 1]);
    }

    #[cfg(test)]
    pub fn diverted(&self) -> usize {
        self.regs.lock().unwrap().reporting.values().filter(|&&f| f & 1 != 0).count()
    }

    #[cfg(test)]
    pub fn writes(&self) -> usize {
        self.regs.lock().unwrap().writes
    }

    fn answer(&self, feature: u16, func: u8, p: &[u8]) -> Option<Vec<u8>> {
        let mut r = self.regs.lock().unwrap();
        let text = |s: &str, from: u8| s.bytes().skip(from as usize).take(16).collect::<Vec<u8>>();
        let names = ["OFFICE-PC", "LAPTOP", ""];
        Some(match (feature, func) {
            (0x0000, 0) => {
                let id = u16::from_be_bytes([p[0], p[1]]);
                vec![FEATURES.iter().position(|&f| f == id).unwrap_or(0) as u8]
            }
            (0x0000, 1) => vec![4, 5, p[2]],
            (0x0005, 0) => vec![11],
            (0x0005, 1) => text("MX Master 4", p[0]),
            (0x0003, 0) => vec![1],
            (0x0003, 1) => vec![0, b'R', b'B', b'M', 0x27, 0x00, 0x00, 0x15],
            (0x1004, 1) => vec![72, 8, 0, 0],
            (0x1814, 0) => vec![3, 0],
            (0x1815, 1) => vec![p[0], !names[p[0] as usize].is_empty() as u8, 0, 0, names[p[0] as usize].len() as u8, 24],
            (0x1815, 3) => [vec![p[0], p[1]], text(names[p[0] as usize], p[1])[..].iter().take(14).copied().collect()].concat(),
            (0x19B0, 0) => vec![0, 0, 0, 0, 0x08, 0x00, 0x7F, 0xFF],
            (0x19B0, 1) => vec![r.haptic[0], r.haptic[1], 0],
            (0x19B0, 2) => {
                r.writes += 1;
                r.haptic = [p[0], p[1]];
                vec![]
            }
            (0x19B0, 4) => vec![],
            (0x19C0, 0) => vec![1],
            (0x19C0, 1) => vec![0, 1, 0x0C, 0, 0x18, 0, 0x04, 0],
            (0x19C0, 2) => r.force.to_be_bytes().to_vec(),
            (0x19C0, 3) => {
                r.writes += 1;
                r.force = u16::from_be_bytes([p[1], p[2]]);
                vec![]
            }
            (0x1B04, 0) => vec![CIDS.len() as u8],
            (0x1B04, 1) => {
                let c = CIDS[p[0] as usize];
                let flags = match c {
                    0x50 | 0x51 => 0x01,
                    0xD7 => 0xA0,
                    _ => 0x31,
                };
                vec![(c >> 8) as u8, c as u8, 0, 0, flags, 0, 2, 3, (flags & 0x20 != 0) as u8]
            }
            (0x1B04, 2) => {
                let c = u16::from_be_bytes([p[0], p[1]]);
                vec![p[0], p[1], r.reporting.get(&c).copied().unwrap_or(0), p[0], p[1]]
            }
            (0x1B04, 3) => {
                r.writes += 1;
                r.reporting.insert(u16::from_be_bytes([p[0], p[1]]), p[2] & 0x11);
                p[..5].to_vec()
            }
            (0x2111, 0) => vec![1],
            (0x2111, 1) => r.shift.to_vec(),
            (0x2111, 2) => {
                r.writes += 1;
                for i in 0..3 {
                    if p[i] != 0 {
                        r.shift[i] = p[i];
                    }
                }
                vec![]
            }
            (0x2121, 1) => vec![r.wheel],
            (0x2121, 2) => {
                r.writes += 1;
                r.wheel = p[0];
                vec![]
            }
            (0x2150, 1) => r.thumb.to_vec(),
            (0x2150, 2) => {
                r.writes += 1;
                r.thumb = [p[0], p[1]];
                vec![]
            }
            (0x2201, 1) => vec![0, 0, 200, 0xE0, 50, 0x1F, 0x40, 0, 0],
            (0x2201, 2) => vec![0, (r.dpi >> 8) as u8, r.dpi as u8, 0x03, 0xE8],
            (0x2201, 3) => {
                r.writes += 1;
                r.dpi = u16::from_be_bytes([p[1], p[2]]);
                vec![]
            }
            _ => return None,
        })
    }
}

impl Link for MouseSim {
    fn write(&mut self, d: &[u8]) -> Result<()> {
        assert_eq!((d.len(), d[0]), (20, 0x11));
        let mut m = vec![0u8; 20];
        m[..4].copy_from_slice(&d[..4]);
        match self.answer(FEATURES[d[2] as usize], d[3] >> 4, &d[4..]) {
            Some(r) => m[4..4 + r.len()].copy_from_slice(&r),
            None => m[2..6].copy_from_slice(&[0xFF, d[2], d[3], 7]),
        }
        self.queue.lock().unwrap().push_back(m);
        Ok(())
    }
    fn read(&mut self, buf: &mut [u8], timeout_ms: i32) -> Result<usize> {
        Ok(take(&self.queue, buf, timeout_ms))
    }
}

/// Records actions instead of performing them.
#[derive(Clone, Default)]
pub struct Recorder(Arc<Mutex<Vec<String>>>);

#[cfg(test)]
impl Recorder {
    pub fn log(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
    pub fn clear(&self) {
        self.0.lock().unwrap().clear();
    }
}

impl crate::actions::Output for Recorder {
    fn key(&mut self, vk: u16, down: bool) {
        self.0.lock().unwrap().push(format!("{}{vk:02X}", if down { '+' } else { '-' }));
    }
    fn click(&mut self, c: crate::actions::Click, down: bool) {
        self.0.lock().unwrap().push(format!("{}{c:?}", if down { '+' } else { '-' }));
    }
    fn open(&mut self, t: &str) {
        self.0.lock().unwrap().push(format!("open {t}"));
    }
    fn ring(&mut self, _: &[crate::ring::Menu], id: u32, down: bool) {
        self.0.lock().unwrap().push(format!("{}ring{id}", if down { '+' } else { '-' }));
    }
}

// ---------------------------------------------------------------- keyboard

const PROFILE: usize = 860;
const KEYS_AT: usize = 4;
const DKS_AT: usize = KEYS_AT + 4 * ROWS * COLS;
const SOCD_AT: usize = DKS_AT + 19 * 20;
const NAME_AT: usize = SOCD_AT + 3 * 20;

struct Board {
    profiles: Vec<Vec<u8>>,
    current: usize,
    /// Actuation the firmware really uses, updated only where the firmware does it.
    live: [[u8; COLS]; ROWS],
    keymap: Vec<u8>,
    light: [u8; 6],
    /// Light settings in flash.
    stored: [u8; 6],
    colors: Vec<[u8; 3]>,
    color_type: u8,
    indicator: [u8; 4],
    leds: Vec<(u8, u8)>,
    held: Option<(u8, u8)>,
    calibration: u8,
    saves: usize,
    /// Time one message takes, in ms, and whether the cable is out.
    slow: u64,
    unplugged: bool,
    ticks: f32,
}

#[derive(Clone)]
pub struct KeyboardSim {
    board: Arc<Mutex<Board>>,
    queue: Arc<Mutex<VecDeque<Vec<u8>>>>,
}

fn pack(mode: u8, act: u8, press: u8, release: u8, adv: u8, data: u8) -> [u8; 4] {
    let w = (press as u16 & 63) | (release as u16 & 63) << 6 | (adv as u16) << 12;
    [mode | act << 2, w as u8, (w >> 8) as u8, data]
}

impl Board {
    fn refresh(&mut self, r: usize, c: usize) {
        let p = &self.profiles[self.current];
        let own = p[KEYS_AT + 4 * (r * COLS + c)] >> 2;
        self.live[r][c] = if own == 0 { p[0] >> 2 } else { own };
    }

    fn blank_profile() -> Vec<u8> {
        let mut p = vec![0; PROFILE];
        p[..4].copy_from_slice(&pack(1, 20, 4, 4, 0, 0));
        p
    }

    fn rgb(&mut self, d: &mut [u8]) {
        let (at, n) = (d[2] as usize, d[3] as usize);
        let mut ok = true;
        match d[1] {
            3 => {
                d[3] = 2;
                d[4..8].copy_from_slice(&self.indicator);
            }
            4 => self.indicator.copy_from_slice(&d[2..6]),
            5 => d[3] = self.leds.len() as u8,
            6 => {
                let r = d[2];
                for c in 0..COLS {
                    d[3 + c] = self.leds.iter().position(|&k| k == (r, c as u8)).map_or(0xFF, |i| i as u8);
                }
            }
            7 => d[3] = self.color_type,
            8 => self.color_type = d[2],
            9 | 10 if n > 9 || at + n > self.colors.len() => ok = false,
            9 => (0..n).for_each(|i| d[3 + 3 * i..6 + 3 * i].copy_from_slice(&self.colors[at + i])),
            10 => (0..n).for_each(|i| self.colors[at + i].copy_from_slice(&d[4 + 3 * i..7 + 3 * i])),
            _ => ok = false,
        }
        d[2] = !ok as u8;
    }

    fn analog(&mut self, d: &mut [u8]) {
        let i = d[2] as usize;
        let status = |ok: bool| !ok as u8;
        match d[1] {
            0x10 => d[2..8].copy_from_slice(&[self.current as u8, 3, 0x5C, 0x03, 20, 20]),
            0x11 => {
                if i < 3 && i != self.current {
                    self.current = i;
                    for r in 0..ROWS {
                        for c in 0..COLS {
                            self.refresh(r, c);
                        }
                    }
                }
                d[2] = status(i < 3);
            }
            0x12 => {
                let o = u16::from_le_bytes([d[3], d[4]]) as usize;
                let n = d[5] as usize;
                d[6..6 + n].copy_from_slice(&self.profiles[i][o..o + n]);
            }
            0x13 => {
                let n = d[3] as usize;
                if i < 3 && n <= 28 {
                    let name = &mut self.profiles[i][NAME_AT..NAME_AT + 30];
                    name.fill(0);
                    name[..n].copy_from_slice(&d[4..4 + n]);
                }
                d[2] = status(i < 3 && n <= 28);
            }
            0x14 => {
                let (mode, act, all) = (d[3], d[4], d[7] != 0);
                let ok = i < 3 && mode <= 2 && act <= 39 && !(all && mode == 0);
                if ok && all {
                    // As in the firmware: stored, but live thresholds stay as they were.
                    self.profiles[i][..4].copy_from_slice(&pack(mode, act, d[5], d[6], 0, 0));
                } else if ok {
                    for r in 0..ROWS {
                        let m = u32::from_le_bytes([d[8 + 3 * r], d[9 + 3 * r], d[10 + 3 * r], 0]);
                        for c in (0..COLS).filter(|c| m >> c & 1 != 0) {
                            let k = &mut self.profiles[i][KEYS_AT + 4 * (r * COLS + c)..][..4];
                            let (adv, data) = (k[2] >> 4, k[3]);
                            k.copy_from_slice(&pack(mode, act, d[5], d[6], adv, data));
                            if i == self.current {
                                self.refresh(r, c);
                            }
                        }
                    }
                }
                d[2] = status(ok);
            }
            0x15 => {
                let (mode, r, c, idx) = (d[3], d[4] as usize, d[5] as usize, d[6]);
                let ok = i < 3 && mode <= 3 && r < ROWS && c < COLS && idx < 20;
                if ok {
                    let k = &mut self.profiles[i][KEYS_AT + 4 * (r * COLS + c)..][..4];
                    k[2] = k[2] & 0x0F | [0, 3, 4, 5][mode as usize] << 4;
                    k[3] = if mode == 3 { 0 } else { idx };
                }
                d[2] = status(ok);
            }
            0x16 => {
                let (a, b, slot, rule) = ((d[3], d[4]), (d[5], d[6]), d[7] as usize, d[8]);
                let ok = i < 3 && slot < 20 && rule < 7 && (rule == 0 || a != b);
                if ok {
                    let v = if rule == 0 { [0; 3] } else { [a.0 | a.1 << 3, b.0 | b.1 << 3, rule] };
                    self.profiles[i][SOCD_AT + 3 * slot..][..3].copy_from_slice(&v);
                }
                d[2] = status(ok);
            }
            0x1E => {
                self.profiles[i] = Self::blank_profile();
                d[2] = 0;
            }
            0x1F => {
                self.saves += 1;
                d[2] = 0;
            }
            0x30 => {
                let (r, c) = (d[2], d[3]);
                self.ticks += 0.06;
                let mm = (self.ticks.sin() * 2.6).clamp(0.0, 4.0);
                let act = self.live[r as usize][c as usize] as f32 / 10.0;
                d[2..7].copy_from_slice(&[0, r, c, (mm * 10.0) as u8, (mm * 60.0) as u8]);
                d[13] = if mm >= act { 0x11 } else { 0x10 };
            }
            0x40 => {
                d[2] = status(d[2] == 2 || d[2] == 4 && self.calibration != 0);
                self.calibration = if self.calibration == 0 { 3 } else { 0 };
            }
            0x41 => {
                d[2] = 3;
                d[3] = self.calibration;
                for r in 0..ROWS {
                    d[4 + 3 * r..7 + 3 * r].copy_from_slice(&[0x1F, 0x00, 0x00]);
                }
            }
            _ => {}
        }
    }
}

impl KeyboardSim {
    pub fn new(pid: u16) -> Self {
        let mut keymap = vec![0u8; 4 * ROWS * COLS * 2];
        for layer in 0..4 {
            for k in crate::layout::for_pid(pid).unwrap().1 {
                let code = DEFAULT_KEYS.iter().find(|x| (x.0, x.1) == (k.0, k.1)).map_or(0, |x| x.2);
                let code = if layer % 2 == 1 { 1 } else { code };
                let at = (layer * ROWS * COLS + k.0 as usize * COLS + k.1 as usize) * 2;
                keymap[at..at + 2].copy_from_slice(&code.to_be_bytes());
            }
        }
        let board = Board {
            profiles: vec![Board::blank_profile(); 3],
            current: 0,
            live: [[20; COLS]; ROWS],
            keymap,
            light: [0, 180, 5, 128, 22, 230],
            stored: [0, 180, 5, 128, 22, 230],
            colors: vec![[10, 20, 30]; crate::layout::for_pid(pid).unwrap().1.len()],
            color_type: 2,
            indicator: [0, 255, 0, 255],
            leds: crate::layout::for_pid(pid).unwrap().1.iter().map(|k| (k.0, k.1)).collect(),
            held: None,
            calibration: 0,
            saves: 0,
            slow: 0,
            unplugged: false,
            ticks: 0.0,
        };
        Self { board: Arc::new(Mutex::new(board)), queue: Arc::default() }
    }

    pub fn connect(&self) -> K2He {
        K2He::new(Box::new(self.clone()))
    }

    #[cfg(test)]
    pub fn live_actuation(&self, k: (u8, u8)) -> u8 {
        self.board.lock().unwrap().live[k.0 as usize][k.1 as usize]
    }

    /// Light registers, key colors, color type, indicator.
    #[cfg(test)]
    pub fn lighting(&self) -> ([u8; 6], Vec<[u8; 2]>, u8, [u8; 4]) {
        let b = self.board.lock().unwrap();
        (b.light, b.colors.iter().map(|c| [c[0], c[1]]).collect(), b.color_type, b.indicator)
    }

    #[cfg(test)]
    pub fn effect(&self) -> u8 {
        self.board.lock().unwrap().light[2]
    }

    #[cfg(test)]
    pub fn cable(&self, slow: u64, unplugged: bool) {
        let mut b = self.board.lock().unwrap();
        (b.slow, b.unplugged) = (slow, unplugged);
    }

    #[cfg(test)]
    pub fn stored_effect(&self) -> u8 {
        self.board.lock().unwrap().stored[2]
    }

    #[cfg(test)]
    pub fn press_effect_key(&self, e: u8) {
        self.board.lock().unwrap().light[2] = e;
    }

    #[cfg(test)]
    pub fn indicator(&self) -> [u8; 4] {
        self.board.lock().unwrap().indicator
    }

    #[cfg(test)]
    pub fn hold(&self, k: Option<(u8, u8)>) {
        self.board.lock().unwrap().held = k;
    }

    #[cfg(test)]
    pub fn color(&self, k: (u8, u8)) -> (u8, u8) {
        let b = self.board.lock().unwrap();
        let c = b.colors[b.leds.iter().position(|&l| l == k).unwrap()];
        (c[0], c[1])
    }

    #[cfg(test)]
    pub fn saves(&self) -> usize {
        self.board.lock().unwrap().saves
    }
}

impl Link for KeyboardSim {
    fn write(&mut self, d: &[u8]) -> Result<()> {
        let (slow, unplugged) = {
            let b = self.board.lock().unwrap();
            (b.slow, b.unplugged)
        };
        std::thread::sleep(Duration::from_millis(slow));
        anyhow::ensure!(!unplugged, "unplugged");
        assert_eq!((d.len(), d[0]), (33, 0));
        let mut d = d[1..].to_vec();
        let mut b = self.board.lock().unwrap();
        let key = |d: &[u8]| (d[1] as usize * ROWS * COLS + d[2] as usize * COLS + d[3] as usize) * 2;
        match d[0] {
            0x01 => d[2] = 0x0C,
            0x04 => {
                let k = key(&d);
                d[4..6].copy_from_slice(&b.keymap[k..k + 2]);
            }
            0x05 => {
                let k = key(&d);
                b.keymap[k..k + 2].copy_from_slice(&d[4..6]);
            }
            0x07 if d[2] == 4 => b.light[4..6].copy_from_slice(&d[3..5]),
            0x07 => b.light[d[2] as usize] = d[3],
            0x08 if d[2] == 4 => d[3..5].copy_from_slice(&b.light[4..6]),
            0x08 => d[3] = b.light[d[2] as usize],
            0x09 => b.stored = b.light,
            0x02 => {
                d[3..15].fill(0);
                if let Some((r, c)) = b.held {
                    d[3 + 2 * r as usize..5 + 2 * r as usize].copy_from_slice(&(1u16 << c).to_be_bytes());
                }
            }
            0xA2 => d[1..3].copy_from_slice(&[0, 0x8F]),
            0xA8 => b.rgb(&mut d),
            0x11 => d[1] = 4,
            0x12 => {
                let o = u16::from_be_bytes([d[1], d[2]]) as usize;
                let n = d[3] as usize;
                d[4..4 + n].copy_from_slice(&b.keymap[o..o + n]);
            }
            0xA1 => d[1..7].copy_from_slice(b"v1.0.0"),
            0xA3 => d[1] = 2,
            0xA9 => b.analog(&mut d),
            _ => d[0] = 0xFF,
        }
        self.queue.lock().unwrap().push_back(d);
        Ok(())
    }
    fn read(&mut self, buf: &mut [u8], timeout_ms: i32) -> Result<usize> {
        Ok(take(&self.queue, buf, timeout_ms))
    }
}

/// Factory Windows layer: (row, column, keycode).
const DEFAULT_KEYS: &[(u8, u8, u16)] = &[
    (0, 0, 0x29), (0, 1, 0x3A), (0, 2, 0x3B), (0, 3, 0x3C), (0, 4, 0x3D), (0, 5, 0x3E), (0, 6, 0x3F), (0, 7, 0x40), (0, 8, 0x41), (0, 9, 0x42), (0, 10, 0x43), (0, 11, 0x44), (0, 12, 0x45), (0, 13, 0x46), (0, 14, 0x4C), (0, 15, 0x7821),
    (1, 0, 0x35), (1, 1, 0x1E), (1, 2, 0x1F), (1, 3, 0x20), (1, 4, 0x21), (1, 5, 0x22), (1, 6, 0x23), (1, 7, 0x24), (1, 8, 0x25), (1, 9, 0x26), (1, 10, 0x27), (1, 11, 0x2D), (1, 12, 0x2E), (1, 13, 0x2A), (1, 14, 0x4B),
    (2, 0, 0x2B), (2, 1, 0x14), (2, 2, 0x1A), (2, 3, 0x8), (2, 4, 0x15), (2, 5, 0x17), (2, 6, 0x1C), (2, 7, 0x18), (2, 8, 0xC), (2, 9, 0x12), (2, 10, 0x13), (2, 11, 0x2F), (2, 12, 0x30), (2, 13, 0x28), (2, 14, 0x4E),
    (3, 0, 0x39), (3, 1, 0x4), (3, 2, 0x16), (3, 3, 0x7), (3, 4, 0x9), (3, 5, 0xA), (3, 6, 0xB), (3, 7, 0xD), (3, 8, 0xE), (3, 9, 0xF), (3, 10, 0x33), (3, 11, 0x34), (3, 12, 0x32), (3, 13, 0x4A),
    (4, 0, 0xE1), (4, 1, 0x64), (4, 2, 0x1D), (4, 3, 0x1B), (4, 4, 0x6), (4, 5, 0x19), (4, 6, 0x5), (4, 7, 0x11), (4, 8, 0x10), (4, 9, 0x36), (4, 10, 0x37), (4, 11, 0x38), (4, 12, 0xE5), (4, 13, 0x52), (4, 14, 0x4D),
    (5, 0, 0xE0), (5, 1, 0xE3), (5, 2, 0xE2), (5, 6, 0x2C), (5, 9, 0xE6), (5, 10, 0x5223), (5, 11, 0xE4), (5, 12, 0x50), (5, 13, 0x51), (5, 14, 0x4F),
];
