//! MX Master 4: a background thread that owns the mouse, applies settings and runs button actions.

use crate::actions::{Action, Click, Output, Shortcut};
use crate::config::{MouseConfig, SmartShift};
use crate::hidpp::{self, feature as f, Event, Hidpp};
use anyhow::Result;
use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub type Repaint = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Debug, PartialEq)]
pub struct Button {
    pub cid: u16,
    pub divertable: bool,
    pub raw_xy: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Force {
    pub current: u16,
    pub default: u16,
    pub min: u16,
    pub max: u16,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Haptic {
    /// 0 is off.
    pub level: u8,
    /// Only 25, 50, 75 and 100 are accepted.
    pub four_levels: bool,
    pub waveforms: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hosts {
    pub current: u8,
    pub names: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub connected: bool,
    pub name: String,
    pub link: &'static str,
    pub firmware: String,
    pub battery: Option<(u8, bool)>,
    pub dpi: Option<u16>,
    pub dpi_range: Option<(u16, u16, u16)>,
    pub smart_shift: Option<SmartShift>,
    pub torque_supported: bool,
    /// (high resolution, inverted)
    pub wheel: Option<(bool, bool)>,
    pub thumb_invert: Option<bool>,
    pub haptic: Option<Haptic>,
    pub force: Option<Force>,
    pub hosts: Hosts,
    pub buttons: Vec<Button>,
    /// Buttons currently handled by this app, with raw movement on or off.
    pub diverted: BTreeMap<u16, bool>,
    pub pressed: Vec<u16>,
    pub error: Option<String>,
}

pub enum Cmd {
    Apply(Box<MouseConfig>),
    PlayHaptic(u8),
    SwitchHost(u8),
    /// From the radial menu.
    #[cfg(windows)]
    Ring(crate::ring_win::Out),
    /// Hand the buttons back to the mouse and stop.
    Quit,
}

pub const WAVEFORMS: &[(u8, &str)] = &[
    (0x00, "Sharp change"), (0x01, "Soft change"), (0x02, "Sharp bump"), (0x03, "Soft bump"),
    (0x04, "Subtle bump"), (0x05, "Happy alert"), (0x06, "Angry alert"), (0x07, "Completed"),
    (0x08, "Square"), (0x09, "Wave"), (0x0A, "Firework"), (0x0B, "Mad"), (0x0C, "Knock"),
    (0x0D, "Jingle"), (0x0E, "Ringing"), (0x1B, "Whisper"),
];

pub fn button_name(cid: u16) -> String {
    match cid {
        0x50 => "Left button".into(),
        0x51 => "Right button".into(),
        0x52 => "Wheel click".into(),
        0x53 => "Back button".into(),
        0x56 => "Forward button".into(),
        0xC3 => "Gesture button".into(),
        0xC4 => "Wheel mode button".into(),
        0x1A0 => "Haptic thumb pad".into(),
        _ => format!("Button {cid:04X}"),
    }
}

fn be(a: u8, b: u8) -> u16 {
    u16::from_be_bytes([a, b])
}

/// Read everything the interface shows. Missing features stay `None`.
pub fn read_state(h: &mut Hidpp, name: String) -> Result<State> {
    let mut s = State {
        connected: true,
        name,
        link: if h.via_receiver { "Logi Bolt receiver" } else { "Bluetooth" },
        ..Default::default()
    };
    s.battery = read_battery(h);
    if let Ok(r) = h.call(f::FIRMWARE, 0, &[]) {
        for i in 0..r[0] {
            let e = h.call(f::FIRMWARE, 1, &[i])?;
            if e[0] & 0x0F == 0 {
                let prefix = String::from_utf8_lossy(&e[1..4]).trim().to_string();
                s.firmware = format!("{prefix} {:02X}.{:02X}.B{:04X}", e[4], e[5], be(e[6], e[7])).trim().into();
                break;
            }
        }
    }
    if h.has(f::DPI) {
        s.dpi_range = hidpp::parse_dpi_range(&h.call(f::DPI, 1, &[0])?[1..]);
        let r = h.call(f::DPI, 2, &[0])?;
        let cur = be(r[1], r[2]);
        s.dpi = Some(if cur == 0 { be(r[3], r[4]) } else { cur });
    }
    if h.has(f::SMART_SHIFT) {
        s.torque_supported = h.call(f::SMART_SHIFT, 0, &[])?[0] & 1 != 0;
        let r = h.call(f::SMART_SHIFT, 1, &[])?;
        s.smart_shift = Some(SmartShift { ratchet: r[0] != 1, threshold: r[1], torque: r[2] });
    }
    if h.has(f::HIRES_WHEEL) {
        let m = h.call(f::HIRES_WHEEL, 1, &[])?[0];
        s.wheel = Some((m & 2 != 0, m & 4 != 0));
    }
    if h.has(f::THUMB_WHEEL) {
        s.thumb_invert = Some(h.call(f::THUMB_WHEEL, 1, &[])?[1] & 1 != 0);
    }
    if h.has(f::HAPTIC) {
        let caps = h.call(f::HAPTIC, 0, &[])?;
        let r = h.call(f::HAPTIC, 1, &[])?;
        s.haptic = Some(Haptic {
            level: if r[0] & 1 != 0 { r[1] } else { 0 },
            four_levels: r[2] & 1 != 0,
            waveforms: u32::from_be_bytes(caps[4..8].try_into().unwrap()),
        });
    }
    if h.has(f::FORCE_BUTTON) && h.call(f::FORCE_BUTTON, 0, &[])?[0] > 0 {
        let d = h.call(f::FORCE_BUTTON, 1, &[0])?;
        let c = h.call(f::FORCE_BUTTON, 2, &[0])?;
        if d[1] & 1 != 0 {
            s.force = Some(Force {
                current: be(c[0], c[1]),
                default: be(d[2], d[3]),
                max: be(d[4], d[5]),
                min: be(d[6], d[7]),
            });
        }
    }
    if h.has(f::BUTTONS) {
        let n = h.call(f::BUTTONS, 0, &[])?[0];
        for i in 0..n {
            let r = h.call(f::BUTTONS, 1, &[i])?;
            let (flags, extra) = (r[4], r[8]);
            if flags & 0x80 != 0 {
                continue; // virtual control, no physical button
            }
            let cid = be(r[0], r[1]);
            s.buttons.push(Button { cid, divertable: flags & 0x20 != 0, raw_xy: extra & 1 != 0 });
            let rep = h.call(f::BUTTONS, 2, &[r[0], r[1]])?;
            if rep[2] & 1 != 0 {
                s.diverted.insert(cid, rep[2] & 0x10 != 0);
            }
        }
    }
    if h.has(f::CHANGE_HOST) {
        let r = h.call(f::CHANGE_HOST, 0, &[])?;
        s.hosts.current = r[1];
        for i in 0..r[0] {
            s.hosts.names.push(host_name(h, i).unwrap_or_default());
        }
    }
    Ok(s)
}

fn host_name(h: &mut Hidpp, host: u8) -> Result<String> {
    let info = h.call(f::HOSTS_INFO, 1, &[host])?;
    let len = info[4] as usize;
    let mut out = Vec::new();
    while info[1] != 0 && out.len() < len {
        let r = h.call(f::HOSTS_INFO, 3, &[host, out.len() as u8])?;
        out.extend_from_slice(&r[2..2 + 14.min(len - out.len())]);
    }
    Ok(String::from_utf8_lossy(&out).trim_end_matches('\0').to_string())
}

fn read_battery(h: &mut Hidpp) -> Option<(u8, bool)> {
    let r = h.call(f::BATTERY, 1, &[]).ok()?;
    // 1: charging, 2: charging slowly, 3: full
    Some((r[0], matches!(r[2], 1..=3)))
}

/// Whether the button must be routed through this app, and whether it also needs movement.
fn routing(b: &Button, a: Option<&Action>) -> Option<bool> {
    match a {
        None | Some(Action::Native) => None,
        _ if !b.divertable => None,
        Some(Action::Gestures(_)) => Some(b.raw_xy),
        Some(_) => Some(false),
    }
}

/// Write only what differs from the mouse's present state.
pub fn apply(h: &mut Hidpp, s: &mut State, c: &MouseConfig) -> Result<()> {
    if let (Some(v), Some(cur)) = (c.dpi, s.dpi) {
        if v != cur {
            set_dpi(h, s, v)?;
        }
    }
    if let (Some(v), Some(cur)) = (c.smart_shift, s.smart_shift) {
        if v != cur {
            set_smart_shift(h, s, v)?;
        }
    }
    if let Some((hires, inv)) = s.wheel {
        let want = (c.hires.unwrap_or(hires), c.invert.unwrap_or(inv));
        if want != (hires, inv) {
            h.call(f::HIRES_WHEEL, 2, &[(want.0 as u8) << 1 | (want.1 as u8) << 2])?;
            s.wheel = Some(want);
        }
    }
    if let (Some(v), Some(cur)) = (c.thumb_invert, s.thumb_invert) {
        if v != cur {
            h.call(f::THUMB_WHEEL, 2, &[0, v as u8])?;
            s.thumb_invert = Some(v);
        }
    }
    if let (Some(v), Some(cur)) = (c.haptic, s.haptic.as_mut()) {
        if v != cur.level {
            h.call(f::HAPTIC, 2, &if v == 0 { [0, 50] } else { [1, v] })?;
            cur.level = v;
        }
    }
    if let (Some(v), Some(cur)) = (c.force, s.force.as_mut()) {
        let v = v.clamp(cur.min, cur.max);
        if v != cur.current {
            h.call(f::FORCE_BUTTON, 3, &[0, (v >> 8) as u8, v as u8])?;
            cur.current = v;
        }
    }
    for b in s.buttons.clone() {
        let want = routing(&b, c.buttons.get(&b.cid));
        // Leave a button alone if this app never touched it: another program may own it.
        if want != s.diverted.get(&b.cid).copied() && (want.is_some() || c.buttons.contains_key(&b.cid)) {
            divert(h, s, b.cid, want)?;
        }
    }
    Ok(())
}

fn divert(h: &mut Hidpp, s: &mut State, cid: u16, want: Option<bool>) -> Result<()> {
    // Bits 1 and 5 mark the divert and movement bits as valid.
    let flags = 0x22 | want.is_some() as u8 | (want == Some(true)) as u8 * 0x10;
    h.call(f::BUTTONS, 3, &[(cid >> 8) as u8, cid as u8, flags, 0, 0])?;
    match want {
        Some(xy) => s.diverted.insert(cid, xy),
        None => s.diverted.remove(&cid),
    };
    Ok(())
}

fn set_dpi(h: &mut Hidpp, s: &mut State, dpi: u16) -> Result<()> {
    h.call(f::DPI, 3, &[0, (dpi >> 8) as u8, dpi as u8])?;
    s.dpi = Some(dpi);
    Ok(())
}

fn set_smart_shift(h: &mut Hidpp, s: &mut State, v: SmartShift) -> Result<()> {
    h.call(f::SMART_SHIFT, 2, &[if v.ratchet { 2 } else { 1 }, v.threshold, v.torque])?;
    s.smart_shift = Some(v);
    Ok(())
}

/// Turns button notifications into actions.
#[derive(Default)]
struct Runner {
    held: BTreeMap<u16, Held>,
}

enum Held {
    Keys(Shortcut),
    Click(Click),
    Gesture { dx: i32, dy: i32, done: bool },
    Ring,
    Other,
}

impl Runner {
    fn buttons(&mut self, now: &[u16], h: &mut Hidpp, s: &mut State, c: &MouseConfig, out: &mut dyn Output) {
        let gone: Vec<u16> = self.held.keys().copied().filter(|k| !now.contains(k)).collect();
        for cid in gone {
            let held = self.held.remove(&cid).unwrap();
            let tap = matches!(held, Held::Gesture { done: false, .. });
            release(held, out);
            if let (true, Some(Action::Gestures(g))) = (tap, c.buttons.get(&cid)) {
                self.once(&g.tap, h, s, c, out);
            }
        }
        for &cid in now {
            if self.held.contains_key(&cid) {
                continue;
            }
            let Some(a) = c.buttons.get(&cid) else { continue };
            let held = match a {
                Action::Shortcut(sc) => {
                    for k in sc.keys() {
                        out.key(k, true);
                    }
                    Held::Keys(*sc)
                }
                Action::Click(k) => {
                    out.click(*k, true);
                    Held::Click(*k)
                }
                Action::Gestures(_) => Held::Gesture { dx: 0, dy: 0, done: false },
                Action::Ring(id) => {
                    out.ring(&c.menus, *id, true);
                    Held::Ring
                }
                other => {
                    self.once(other, h, s, c, out);
                    Held::Other
                }
            };
            if c.haptic_on_action && !matches!(held, Held::Gesture { .. }) && *a != Action::Nothing {
                pulse(h, s);
            }
            self.held.insert(cid, held);
        }
        s.pressed = now.to_vec();
    }

    fn movement(&mut self, mx: i16, my: i16, h: &mut Hidpp, s: &mut State, c: &MouseConfig, out: &mut dyn Output) {
        // About 4 mm of travel, whatever the DPI.
        let limit = s.dpi.unwrap_or(1000) as i32 * 4 / 25;
        let mut fire = None;
        for (cid, held) in self.held.iter_mut() {
            if let Held::Gesture { dx, dy, done } = held {
                *dx += mx as i32;
                *dy += my as i32;
                if !*done && dx.abs().max(dy.abs()) >= limit {
                    *done = true;
                    fire = Some((*cid, *dx, *dy));
                }
            }
        }
        let Some((cid, dx, dy)) = fire else { return };
        let Some(Action::Gestures(g)) = c.buttons.get(&cid) else { return };
        let a = match (dx.abs() > dy.abs(), dx > 0, dy > 0) {
            (true, true, _) => &g.right,
            (true, false, _) => &g.left,
            (false, _, true) => &g.down,
            (false, _, false) => &g.up,
        };
        self.once(a, h, s, c, out);
        if c.haptic_on_action && !matches!(a, Action::Native | Action::Nothing) {
            pulse(h, s);
        }
    }

    /// Press and release in one go.
    fn once(&mut self, a: &Action, h: &mut Hidpp, s: &mut State, c: &MouseConfig, out: &mut dyn Output) {
        match a {
            Action::Shortcut(sc) => {
                for k in sc.keys() {
                    out.key(k, true);
                }
                release(Held::Keys(*sc), out);
            }
            Action::Click(k) => {
                out.click(*k, true);
                out.click(*k, false);
            }
            Action::Open(p) if !p.is_empty() => out.open(p),
            // Opened by a gesture: it stays until an item is clicked.
            Action::Ring(id) => {
                out.ring(&c.menus, *id, true);
                out.ring(&c.menus, *id, false);
            }
            Action::NextDpi => {
                let cur = s.dpi.unwrap_or(0);
                let mut p = c.dpi_presets.clone();
                p.sort_unstable();
                if let Some(&next) = p.iter().find(|&&d| d > cur).or(p.first()) {
                    s.error = set_dpi(h, s, next).err().map(|e| e.to_string());
                }
            }
            Action::ToggleWheel => {
                if let Some(mut v) = s.smart_shift {
                    v.ratchet = !v.ratchet;
                    s.error = set_smart_shift(h, s, v).err().map(|e| e.to_string());
                }
            }
            _ => {}
        }
    }

    /// Never leave a key stuck when the mouse disappears.
    fn release_all(&mut self, out: &mut dyn Output) {
        for (_, held) in std::mem::take(&mut self.held) {
            release(held, out);
        }
    }
}

fn release(held: Held, out: &mut dyn Output) {
    match held {
        Held::Keys(sc) => {
            for k in sc.keys().into_iter().rev() {
                out.key(k, false);
            }
        }
        Held::Click(k) => out.click(k, false),
        Held::Ring => out.ring(&[], 0, false),
        _ => {}
    }
}

fn pulse(h: &mut Hidpp, s: &State) {
    if s.haptic.as_ref().is_some_and(|x| x.level > 0) {
        let _ = h.send_only(f::HAPTIC, 4, &[0x04]);
    }
}

pub type Finder = Box<dyn FnMut() -> Result<Option<(Hidpp, String)>> + Send>;

pub fn run(rx: Receiver<Cmd>, shared: Arc<Mutex<State>>, mut cfg: MouseConfig, mut find: Finder, mut out: Box<dyn Output>, repaint: Repaint) {
    // The window writes its own edits to `shared`; see `keyboard::run`.
    let published = std::cell::RefCell::new(State::default());
    let publish = |s: &State| {
        let mut last = published.borrow_mut();
        if *last != *s {
            *last = s.clone();
            *shared.lock().unwrap() = s.clone();
            repaint();
        }
    };
    'search: loop {
        let mut error = None;
        let found = find().unwrap_or_else(|e| {
            error = Some(e.to_string());
            None
        });
        let opened = found.and_then(|(mut h, name)| match read_state(&mut h, name) {
            Ok(s) => Some((h, s)),
            Err(e) => {
                error = Some(e.to_string());
                None
            }
        });
        let Some((mut h, mut s)) = opened else {
            publish(&State { error, ..Default::default() });
            // Wait before searching again, but keep accepting settings.
            let until = Instant::now() + Duration::from_secs(3);
            while let Some(left) = until.checked_duration_since(Instant::now()) {
                match rx.recv_timeout(left) {
                    Ok(Cmd::Apply(c)) => cfg = *c,
                    Ok(Cmd::Quit) | Err(RecvTimeoutError::Disconnected) => return,
                    Ok(_) => {}
                    Err(RecvTimeoutError::Timeout) => break,
                }
            }
            continue;
        };

        let mut runner = Runner::default();
        let buttons_index = h.index(f::BUTTONS).ok().flatten();
        let status_index = h.index(f::WIRELESS_STATUS).ok().flatten();
        let battery_index = h.index(f::BATTERY).ok().flatten();
        s.error = apply(&mut h, &mut s, &cfg).err().map(|e| e.to_string());
        publish(&s);
        let mut battery_at = Instant::now();

        loop {
            // Only the newest settings matter while a slider is moving.
            let mut newest = None;
            loop {
                match rx.try_recv() {
                    Ok(Cmd::Apply(c)) => newest = Some(*c),
                    Ok(Cmd::PlayHaptic(w)) => s.error = h.call(f::HAPTIC, 4, &[w]).err().map(|e| e.to_string()),
                    #[cfg(windows)]
                    Ok(Cmd::Ring(crate::ring_win::Out::Tick)) => {
                        if cfg.haptic_menu {
                            pulse(&mut h, &s);
                        }
                    }
                    #[cfg(windows)]
                    Ok(Cmd::Ring(crate::ring_win::Out::Run(a))) => runner.once(&a, &mut h, &mut s, &cfg, &mut *out),
                    Ok(Cmd::SwitchHost(n)) => {
                        runner.release_all(&mut *out);
                        let _ = h.send_only(f::CHANGE_HOST, 1, &[n]);
                    }
                    Ok(Cmd::Quit) | Err(TryRecvError::Disconnected) => {
                        runner.release_all(&mut *out);
                        for cid in s.diverted.clone().into_keys().filter(|c| cfg.buttons.contains_key(c)) {
                            let _ = divert(&mut h, &mut s, cid, None);
                        }
                        return;
                    }
                    Err(TryRecvError::Empty) => break,
                }
            }
            if let Some(c) = newest {
                cfg = c;
                s.error = apply(&mut h, &mut s, &cfg).err().map(|e| e.to_string());
            }

            match h.poll(20) {
                Err(_) => {
                    // The receiver was unplugged or Bluetooth dropped.
                    runner.release_all(&mut *out);
                    continue 'search;
                }
                Ok(Some(Event { index, event, data })) => {
                    if Some(index) == buttons_index && event == 0 {
                        let now: Vec<u16> = data[..8].chunks_exact(2).map(|c| be(c[0], c[1])).filter(|&c| c != 0).collect();
                        runner.buttons(&now, &mut h, &mut s, &cfg, &mut *out);
                    } else if Some(index) == buttons_index && event == 1 {
                        let (x, y) = (be(data[0], data[1]) as i16, be(data[2], data[3]) as i16);
                        runner.movement(x, y, &mut h, &mut s, &cfg, &mut *out);
                    } else if Some(index) == status_index && event == 0 {
                        // Back from sleep or another computer: volatile settings are gone.
                        runner.release_all(&mut *out);
                        if let Ok(fresh) = read_state(&mut h, s.name.clone()) {
                            s = fresh;
                            s.error = apply(&mut h, &mut s, &cfg).err().map(|e| e.to_string());
                        }
                    } else if Some(index) == battery_index && event == 0 {
                        s.battery = Some((data[0], matches!(data[2], 1..=3)));
                    }
                }
                Ok(None) => {
                    if battery_at.elapsed() > Duration::from_secs(300) {
                        battery_at = Instant::now();
                        s.battery = read_battery(&mut h).or(s.battery);
                    }
                }
            }
            publish(&s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::Gestures;
    use crate::sim::{MouseSim, Recorder};
    use std::sync::mpsc;

    fn setup() -> (Hidpp, State, MouseSim) {
        let sim = MouseSim::new();
        let mut h = sim.connect();
        let name = h.name().unwrap();
        let s = read_state(&mut h, name).unwrap();
        (h, s, sim)
    }

    #[test]
    fn reads_device() {
        let (_, s, _) = setup();
        assert_eq!(s.name, "MX Master 4");
        assert_eq!(s.dpi, Some(1000));
        assert_eq!(s.dpi_range, Some((200, 8000, 50)));
        assert_eq!(s.battery, Some((72, false)));
        assert_eq!(s.buttons.len(), 8);
        assert_eq!(s.hosts.names[0], "OFFICE-PC");
        assert_eq!(s.force.unwrap().max, 0x1800);
    }

    #[test]
    fn applies_only_differences_and_reads_back() {
        let (mut h, mut s, sim) = setup();
        let c = MouseConfig {
            dpi: Some(1600),
            smart_shift: Some(SmartShift { ratchet: true, threshold: 25, torque: 80 }),
            hires: Some(true),
            thumb_invert: Some(true),
            haptic: Some(0),
            buttons: [(0xC3, Action::Gestures(Box::default())), (0x53, Action::Nothing)].into(),
            ..Default::default()
        };
        apply(&mut h, &mut s, &c).unwrap();
        let mut again = read_state(&mut h, s.name.clone()).unwrap();
        assert_eq!(again, s);
        assert_eq!(s.diverted, [(0xC3, true), (0x53, false)].into());
        let writes = sim.writes();
        apply(&mut h, &mut again, &c).unwrap();
        assert_eq!(sim.writes(), writes);
        // Back to the mouse default.
        let c = MouseConfig { buttons: [(0xC3, Action::Native)].into(), ..c };
        apply(&mut h, &mut s, &c).unwrap();
        assert_eq!(s.diverted.get(&0xC3), None);
    }

    #[test]
    fn buttons_run_actions_and_quit_restores() {
        let sim = MouseSim::new();
        let rec = Recorder::default();
        let ctrl_c = Action::Shortcut(Shortcut { ctrl: true, vk: 0x43, ..Default::default() });
        let g = Gestures { up: ctrl_c.clone(), tap: Action::Click(Click::Middle), ..Default::default() };
        let cfg = MouseConfig {
            buttons: [(0xC3, Action::Gestures(Box::new(g))), (0x53, ctrl_c), (0x56, Action::NextDpi), (0x1A0, Action::Ring(1))].into(),
            ..Default::default()
        };
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Mutex::new(State::default()));
        let (s2, sim2, out) = (shared.clone(), sim.clone(), rec.clone());
        let t = std::thread::spawn(move || {
            let find: Finder = Box::new(move || Ok(Some((sim2.connect(), "MX Master 4".into()))));
            run(rx, s2, cfg, find, Box::new(out), Arc::new(|| {}))
        });
        let wait = |what: &str, test: &dyn Fn() -> bool| {
            let end = Instant::now() + Duration::from_secs(5);
            while !test() {
                assert!(Instant::now() < end, "timed out: {what}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        wait("diverted", &|| shared.lock().unwrap().diverted.len() == 4);
        sim.press(&[0x53]);
        wait("down", &|| rec.log() == ["+11", "+43"]);
        sim.press(&[]);
        wait("up", &|| rec.log() == ["+11", "+43", "-43", "-11"]);
        rec.clear();
        sim.press(&[0xC3]);
        sim.press(&[]);
        wait("tap", &|| rec.log() == ["+Middle", "-Middle"]);
        rec.clear();
        sim.press(&[0xC3]);
        sim.moved(10, -200);
        sim.moved(10, -200);
        sim.press(&[]);
        wait("swipe", &|| rec.log() == ["+11", "+43", "-43", "-11"]);
        sim.press(&[0x56]);
        wait("dpi", &|| shared.lock().unwrap().dpi == Some(1600));
        rec.clear();
        sim.press(&[0x1A0]);
        sim.press(&[]);
        wait("ring", &|| rec.log() == ["+ring1", "-ring0"]);
        // Settings survive a sleep that wipes the mouse.
        sim.sleep_and_wake();
        wait("restored", &|| sim.diverted() == 4);
        tx.send(Cmd::Quit).unwrap();
        t.join().unwrap();
        assert_eq!(sim.diverted(), 0);
    }
}
