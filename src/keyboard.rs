//! K2 HE: a background thread that owns the keyboard connection.

use crate::k2he::*;
use crate::mouse::Repaint;
use crate::stack::{hs, Led, Renderer, Stack};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Everything stored in the keyboard that this app can put back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Backup {
    pub pid: u16,
    pub keymap: Vec<Vec<u16>>,
    pub profiles: Vec<Profile>,
    pub light: Light,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub connected: bool,
    pub pid: u16,
    pub firmware: String,
    pub info: AnalogInfo,
    pub profiles: Vec<Profile>,
    pub default_layer: u8,
    pub keymap: Vec<Vec<u16>>,
    pub light: Light,
    pub live: Option<Live>,
    pub calibration: Option<Calibration>,
    pub busy: bool,
    pub error: Option<String>,
    pub notice: Option<String>,
    /// The firmware accepts a color for each key.
    pub per_key: bool,
    pub layered: Layered,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layered {
    #[default]
    Off,
    Running,
    /// The effect was changed on the keyboard itself.
    Paused,
}

impl State {
    pub fn backup(&self) -> Backup {
        Backup { pid: self.pid, keymap: self.keymap.clone(), profiles: self.profiles.clone(), light: self.light }
    }
}

pub enum Cmd {
    Global(u8, Travel),
    Keys(u8, Vec<(u8, u8)>, Travel),
    Toggle(u8, Vec<(u8, u8)>, bool),
    Socd(u8, u8, Socd),
    SelectProfile(u8),
    ResetProfile(u8),
    NameProfile(u8, String),
    Keycode(u8, (u8, u8), u16),
    Light(Light),
    Stack(Box<Stack>),
    Watch(Option<(u8, u8)>),
    Calibrate(bool),
    Restore(Box<Backup>),
    Quit,
}

pub fn read_state(k: &mut K2He, pid: u16) -> Result<State> {
    let info = k.info()?;
    let layers = k.layers()?;
    let mut s = State {
        connected: true,
        pid,
        firmware: k.firmware().unwrap_or_default(),
        info,
        default_layer: k.default_layer().unwrap_or(2),
        keymap: k.keymap(layers)?,
        light: k.light().unwrap_or_default(),
        per_key: k.has_per_key(),
        ..Default::default()
    };
    if info.supported() {
        for i in 0..info.profiles {
            s.profiles.push(k.profile(i, &info)?);
        }
    } else {
        s.error = Some("This keyboard firmware stores profiles in a format DeskTuner does not know. Key travel settings are off; keys and lighting still work.".into());
    }
    Ok(s)
}

/// Runs a command. Returns the profile that must be saved, if any.
fn execute(k: &mut K2He, s: &mut State, c: Cmd) -> Result<Option<u8>> {
    match c {
        Cmd::Global(i, t) => {
            k.set_global(i, t)?;
            let p = &mut s.profiles[i as usize];
            p.global = t;
            k.refresh_keys(i, p)?;
            Ok(Some(i))
        }
        Cmd::Keys(i, keys, t) => {
            k.set_keys(i, t, &keys)?;
            for (r, c) in keys {
                s.profiles[i as usize].keys[r as usize * COLS + c as usize].travel = t;
            }
            Ok(Some(i))
        }
        Cmd::Toggle(i, keys, on) => {
            let mode = if on { ADV_TOGGLE } else { 0 };
            for key in keys {
                k.set_advanced(i, key, mode, 0, &[])?;
                let e = &mut s.profiles[i as usize].keys[key.0 as usize * COLS + key.1 as usize];
                (e.adv_mode, e.adv_data) = (mode, 0);
            }
            Ok(Some(i))
        }
        Cmd::Socd(i, slot, v) => {
            k.set_socd(i, slot, v)?;
            s.profiles[i as usize].socd[slot as usize] = if v.rule == 0 { Socd::default() } else { v };
            Ok(Some(i))
        }
        Cmd::SelectProfile(i) => {
            k.select_profile(i)?;
            s.info.current = i;
            Ok(None)
        }
        Cmd::ResetProfile(i) => {
            k.reset_profile(i)?;
            s.profiles[i as usize] = k.profile(i, &s.info)?;
            Ok(None)
        }
        Cmd::NameProfile(i, n) => {
            k.name_profile(i, &n)?;
            s.profiles[i as usize] = k.profile(i, &s.info)?;
            Ok(Some(i))
        }
        Cmd::Keycode(l, key, code) => {
            k.set_keycode(l, key, code)?;
            s.keymap[l as usize][key.0 as usize * COLS + key.1 as usize] = code;
            Ok(None)
        }
        Cmd::Light(l) => {
            k.set_light(s.light, l)?;
            s.light = l;
            Ok(None)
        }
        Cmd::Calibrate(start) => {
            k.calibrate(start)?;
            s.calibration = Some(k.calibration()?);
            Ok(None)
        }
        Cmd::Restore(b) => {
            restore(k, s, &b)?;
            Ok(None)
        }
        Cmd::Watch(_) | Cmd::Stack(_) | Cmd::Quit => Ok(None),
    }
}

fn restore(k: &mut K2He, s: &mut State, b: &Backup) -> Result<()> {
    // Check all of it before writing any of it.
    ensure!(b.pid == s.pid, "this backup belongs to a K2 HE with another key layout");
    ensure!(
        b.keymap.len() == s.keymap.len() && b.keymap.iter().all(|l| l.len() == ROWS * COLS),
        "this backup has a different number of layers"
    );
    ensure!(
        b.profiles.len() == s.profiles.len()
            && b.profiles.iter().all(|p| p.keys.len() == ROWS * COLS && p.dks.len() == s.info.dks && p.socd.len() == s.info.socd),
        "this backup has different profiles"
    );
    for (l, layer) in b.keymap.iter().enumerate() {
        for (n, &code) in layer.iter().enumerate() {
            if s.keymap[l][n] != code {
                k.set_keycode(l as u8, ((n / COLS) as u8, (n % COLS) as u8), code)?;
            }
        }
    }
    for (i, p) in b.profiles.iter().enumerate() {
        let i = i as u8;
        k.set_global(i, p.global)?;
        k.refresh_keys(i, p)?;
        for (n, key) in p.keys.iter().enumerate() {
            let old = &s.profiles[i as usize];
            let same = (key.adv_mode, key.adv_data) == (old.keys[n].adv_mode, old.keys[n].adv_data);
            if !same || key.adv_mode == ADV_DKS {
                k.set_advanced(i, ((n / COLS) as u8, (n % COLS) as u8), key.adv_mode, key.adv_data, &p.dks)?;
            }
        }
        for (n, v) in p.socd.iter().enumerate() {
            k.set_socd(i, n as u8, *v)?;
        }
        k.name_profile(i, &p.name)?;
        k.save_profile(i)?;
    }
    k.set_light(s.light, b.light)?;
    k.save_light()?;
    *s = read_state(k, s.pid)?;
    Ok(())
}

/// Streams layered lighting to the keyboard's memory. Nothing is written to flash, and
/// everything it replaced is put back when it is dropped through `stop`.
struct Painter {
    leds: Vec<Led>,
    /// Light number of each entry in `leds`.
    index: Vec<usize>,
    sent: Vec<Hs>,
    original: Vec<Hs>,
    original_type: u8,
    original_indicator: Indicator,
    renderer: Renderer,
    start: Instant,
    last: Instant,
}

impl Painter {
    fn start(k: &mut K2He, s: &State, stack: &Stack) -> Result<Self> {
        let keys = crate::layout::for_pid(s.pid).map(|l| l.1).unwrap_or_default();
        let map = k.led_map()?;
        let original = k.colors(map.len())?;
        let (mut leds, mut index) = (Vec::new(), Vec::new());
        for (n, key) in map.iter().enumerate() {
            if let Some(q) = keys.iter().find(|q| Some((q.0, q.1)) == *key) {
                leds.push(Led { key: (q.0, q.1), x: q.2 + q.4 / 2.0, y: q.3 + q.5 / 2.0 });
                index.push(n);
            }
        }
        let now = Instant::now();
        let mut p = Self {
            leds,
            index,
            sent: original.clone(),
            original,
            original_type: k.per_key_type()?,
            original_indicator: k.indicator()?,
            renderer: Renderer::default(),
            start: now,
            last: now,
        };
        p.indicator(k, stack)?;
        // Fill the first frame before showing it.
        p.frame(k, stack)?;
        k.set_per_key_type(0)?;
        k.set_light(s.light, Light { effect: PER_KEY_EFFECT, ..s.light })?;
        ensure!(k.effect()? == PER_KEY_EFFECT, "this firmware has no per-key lighting effect");
        Ok(p)
    }

    /// The firmware paints Caps Lock over our colors; only its color is ours to choose.
    fn indicator(&self, k: &mut K2He, stack: &Stack) -> Result<()> {
        let o = self.original_indicator;
        k.set_indicator(match stack.caps {
            Some((h, s)) => {
                let (hue, sat) = hs(h, s);
                Indicator { disabled: o.disabled & !2, hue, sat, val: 255 }
            }
            None => o,
        })
    }

    fn frame(&mut self, k: &mut K2He, stack: &Stack) -> Result<()> {
        self.last = Instant::now();
        let t = self.start.elapsed().as_secs_f32();
        self.renderer.keys(k.pressed()?, t);
        let mut next = self.sent.clone();
        for (c, &n) in self.renderer.render(&stack.layers, &self.leds, t).into_iter().zip(&self.index) {
            next[n] = c;
        }
        self.send(k, &next)
    }

    /// Send only the groups of nine that changed.
    fn send(&mut self, k: &mut K2He, next: &[Hs]) -> Result<()> {
        for at in (0..next.len()).step_by(9) {
            let end = (at + 9).min(next.len());
            if next[at..end] != self.sent[at..end] {
                k.set_colors(at, &next[at..end])?;
                self.sent[at..end].copy_from_slice(&next[at..end]);
            }
        }
        Ok(())
    }

    fn stop(mut self, k: &mut K2He, s: &State, keep_effect: bool) -> Result<()> {
        if !keep_effect {
            k.set_light(Light { effect: PER_KEY_EFFECT, ..s.light }, s.light)?;
        }
        let original = std::mem::take(&mut self.original);
        self.send(k, &original)?;
        k.set_per_key_type(self.original_type)?;
        k.set_indicator(self.original_indicator)
    }
}

pub type Finder = Box<dyn FnMut() -> Result<Option<(K2He, u16)>> + Send>;

/// Path of the copy made the first time a keyboard is seen.
pub fn first_backup(dir: &std::path::Path, pid: u16) -> PathBuf {
    dir.join(format!("k2he-{pid:04X}-original.json"))
}

pub fn run(rx: Receiver<Cmd>, shared: Arc<Mutex<State>>, mut stack: Stack, mut find: Finder, backup_dir: PathBuf, repaint: Repaint) {
    let publish = |s: &State| {
        let mut g = shared.lock().unwrap();
        if *g != *s {
            *g = s.clone();
            drop(g);
            repaint();
        }
    };
    'search: loop {
        let mut error = None;
        let opened = find().and_then(|f| f.map(|(mut k, pid)| read_state(&mut k, pid).map(|s| (k, s))).transpose());
        let opened = opened.unwrap_or_else(|e| {
            error = Some(e.to_string());
            None
        });
        let Some((mut k, mut s)) = opened else {
            publish(&State { error, ..Default::default() });
            let until = Instant::now() + Duration::from_secs(2);
            while let Some(left) = until.checked_duration_since(Instant::now()) {
                match rx.recv_timeout(left) {
                    Ok(Cmd::Quit) | Err(RecvTimeoutError::Disconnected) => return,
                    Ok(Cmd::Stack(new)) => stack = *new,
                    Ok(_) => {}
                    Err(RecvTimeoutError::Timeout) => break,
                }
            }
            continue;
        };

        // Changes are refused until the original state is safe on disk.
        let path = first_backup(&backup_dir, s.pid);
        let mut safe = path.exists();
        if !safe {
            match serde_json::to_string(&s.backup()).map_err(Into::into).and_then(|t| crate::config::write_atomic(&path, &t)) {
                Ok(()) => safe = true,
                Err(e) => s.error = Some(format!("Could not back up the keyboard: {e}")),
            }
        }
        publish(&s);

        let mut watch: Option<(u8, u8)> = None;
        let mut unsaved: Vec<u8> = Vec::new();
        let mut light_unsaved = false;
        let mut changed_at = Instant::now();
        let mut alive_at = Instant::now();
        let mut calibration_at = Instant::now();
        let mut painter: Option<Painter> = None;
        loop {
            let calibrating = s.calibration.is_some_and(|c| c.running);
            let wanted = stack.enabled && s.per_key && safe && !calibrating && s.layered != Layered::Paused;
            if wanted && painter.is_none() {
                match Painter::start(&mut k, &s, &stack) {
                    Ok(p) => {
                        painter = Some(p);
                        s.layered = Layered::Running;
                    }
                    Err(e) => {
                        let _ = k.set_light(Light { effect: PER_KEY_EFFECT, ..s.light }, s.light);
                        s.error = Some(format!("Layered lighting stopped: {e}"));
                        s.layered = Layered::Paused;
                    }
                }
            } else if !wanted {
                if let Some(p) = painter.take() {
                    if let Err(e) = p.stop(&mut k, &s, s.layered == Layered::Paused) {
                        s.error = Some(e.to_string());
                    }
                }
                if s.layered == Layered::Running {
                    s.layered = Layered::Off;
                }
            }
            let wait = match &painter {
                Some(p) => 16u64.saturating_sub(p.last.elapsed().as_millis() as u64),
                None if watch.is_some() && !calibrating => 12,
                None => 150,
            };
            match rx.recv_timeout(Duration::from_millis(wait)) {
                Ok(Cmd::Stack(new)) => {
                    if let Some(p) = painter.as_ref().filter(|_| new.caps != stack.caps) {
                        if let Err(e) = p.indicator(&mut k, &new) {
                            s.error = Some(e.to_string());
                        }
                    }
                    stack = *new;
                    if s.layered == Layered::Paused {
                        s.layered = Layered::Off; // any edit resumes it
                    }
                }
                Ok(Cmd::Watch(w)) => {
                    watch = w;
                    s.live = None;
                }
                Ok(Cmd::Quit) => {
                    if let Some(p) = painter.take() {
                        let _ = p.stop(&mut k, &s, false);
                    }
                    for i in unsaved {
                        let _ = k.save_profile(i);
                    }
                    if light_unsaved {
                        let _ = k.save_light();
                    }
                    return;
                }
                Ok(_) if !safe => s.error = Some("No change made: the keyboard's original settings could not be backed up first.".into()),
                Ok(c) => {
                    s.error = None;
                    s.notice = None;
                    let is_light = matches!(c, Cmd::Light(_));
                    let restoring = matches!(c, Cmd::Restore(_));
                    if restoring {
                        if let Some(p) = painter.take() {
                            let _ = p.stop(&mut k, &s, false);
                        }
                        s.busy = true;
                        publish(&s);
                    }
                    match execute(&mut k, &mut s, c) {
                        Ok(save) => {
                            if let Some(i) = save.filter(|i| !unsaved.contains(i)) {
                                unsaved.push(i);
                            }
                            light_unsaved |= is_light;
                            if restoring {
                                s.notice = Some("Keyboard restored".into());
                            }
                        }
                        Err(e) => s.error = Some(e.to_string()),
                    }
                    s.busy = false;
                    changed_at = Instant::now();
                }
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }

            // Group flash writes: the keyboard's memory wears with each save.
            if changed_at.elapsed() > Duration::from_millis(700) {
                for i in std::mem::take(&mut unsaved) {
                    let checked = k.save_profile(i).and_then(|_| k.profile(i, &s.info));
                    match checked {
                        Ok(p) if p == s.profiles[i as usize] => {}
                        Ok(p) => {
                            s.profiles[i as usize] = p;
                            s.error = Some("The keyboard kept a different value than the one sent. The current values are shown.".into());
                        }
                        Err(e) => s.error = Some(format!("Not saved: {e}")),
                    }
                }
                // Saving stores the running effect too, so wait until ours is gone.
                if painter.is_none() && std::mem::take(&mut light_unsaved) {
                    if let Err(e) = k.save_light() {
                        s.error = Some(format!("Lighting not saved: {e}"));
                    }
                }
            }

            if calibrating {
                if calibration_at.elapsed() > Duration::from_millis(120) {
                    calibration_at = Instant::now();
                    if let Ok(c) = k.calibration() {
                        s.calibration = Some(c);
                    }
                }
            } else if let Some(key) = watch {
                if let Ok(l) = k.live(key) {
                    s.live = Some(l);
                }
            }
            if let Some(p) = &mut painter {
                // A lost cable shows up in the check below.
                if p.frame(&mut k, &stack).is_err() {
                    alive_at -= Duration::from_secs(2);
                }
            }
            if alive_at.elapsed() > Duration::from_secs(2) {
                alive_at = Instant::now();
                if painter.is_some() {
                    match k.light() {
                        Ok(l) if l.effect != PER_KEY_EFFECT => {
                            s.light = l;
                            s.layered = Layered::Paused;
                        }
                        // Brightness keys still work.
                        Ok(l) => s.light.brightness = l.brightness,
                        Err(_) => {}
                    }
                }
                match k.info() {
                    // Fn + P + number also changes the profile.
                    Ok(i) => s.info.current = i.current,
                    Err(_) => {
                        publish(&State::default());
                        continue 'search;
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
    use crate::sim::KeyboardSim;

    fn t(mode: u8, actuation: u8, press: u8, release: u8) -> Travel {
        Travel { mode, actuation, press, release }
    }

    #[test]
    fn global_change_reaches_live_thresholds() {
        let sim = KeyboardSim::new(0x0E21);
        let mut k = sim.connect();
        let mut s = read_state(&mut k, 0x0E21).unwrap();
        assert_eq!(s.profiles[0].global, t(FIXED, 20, 4, 4));
        execute(&mut k, &mut s, Cmd::Keys(0, vec![(2, 2), (3, 1)], t(RAPID, 5, 1, 2))).unwrap();
        execute(&mut k, &mut s, Cmd::Global(0, t(FIXED, 12, 4, 4))).unwrap();
        assert_eq!(sim.live_actuation((0, 0)), 12);
        assert_eq!(sim.live_actuation((3, 1)), 5);
        assert_eq!(k.profile(0, &s.info).unwrap(), s.profiles[0]);
    }

    #[test]
    fn invalid_values_are_refused() {
        let sim = KeyboardSim::new(0x0E21);
        let mut k = sim.connect();
        assert!(k.set_global(0, t(FOLLOW, 10, 1, 1)).is_err());
        assert!(k.set_keys(0, t(FIXED, 40, 1, 1), &[(0, 0)]).is_err());
        assert!(k.set_socd(0, 0, Socd { a: (3, 1), b: (3, 1), rule: 3 }).is_err());
    }

    #[test]
    fn backup_restores_everything() {
        let sim = KeyboardSim::new(0x0E21);
        let mut k = sim.connect();
        let mut s = read_state(&mut k, 0x0E21).unwrap();
        execute(&mut k, &mut s, Cmd::Toggle(1, vec![(4, 0)], true)).unwrap();
        execute(&mut k, &mut s, Cmd::Socd(1, 2, Socd { a: (3, 1), b: (3, 3), rule: 3 })).unwrap();
        execute(&mut k, &mut s, Cmd::NameProfile(1, "Jeux d'été, très rapides à jouer".into())).unwrap();
        let original = s.backup();
        execute(&mut k, &mut s, Cmd::Toggle(1, vec![(4, 0)], false)).unwrap();
        execute(&mut k, &mut s, Cmd::Socd(1, 2, Socd::default())).unwrap();
        execute(&mut k, &mut s, Cmd::Keycode(2, (3, 0), 0x29)).unwrap();
        execute(&mut k, &mut s, Cmd::Global(1, t(RAPID, 10, 2, 2))).unwrap();
        let light = Light { effect: 1, hue: 99, ..s.light };
        execute(&mut k, &mut s, Cmd::Light(light)).unwrap();
        assert_ne!(s.backup(), original);
        let json = serde_json::to_string(&original).unwrap();
        execute(&mut k, &mut s, Cmd::Restore(serde_json::from_str(&json).unwrap())).unwrap();
        assert_eq!(s.backup(), original);
        let other = Backup { pid: 0x0E20, ..original };
        assert!(execute(&mut k, &mut s, Cmd::Restore(Box::new(other))).is_err());
    }

    #[test]
    fn thread_backs_up_saves_and_calibrates() {
        let dir = std::env::temp_dir().join(format!("desktuner-test-{}", std::process::id()));
        let sim = KeyboardSim::new(0x0E21);
        let shared = Arc::new(Mutex::new(State::default()));
        let (tx, rx) = std::sync::mpsc::channel();
        let (s2, sim2, d2) = (shared.clone(), sim.clone(), dir.clone());
        let th = std::thread::spawn(move || run(rx, s2, Stack::default(), Box::new(move || Ok(Some((sim2.connect(), 0x0E21)))), d2, Arc::new(|| {})));
        let wait = |what: &str, test: &dyn Fn(&State) -> bool| {
            let end = Instant::now() + Duration::from_secs(5);
            while !test(&shared.lock().unwrap()) {
                assert!(Instant::now() < end, "timed out: {what}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        wait("connected", &|s| s.connected);
        assert!(first_backup(&dir, 0x0E21).exists());
        for a in 10..20 {
            tx.send(Cmd::Global(0, t(FIXED, a, 4, 4))).unwrap();
        }
        wait("applied", &|s| s.profiles[0].global.actuation == 19);
        wait("saved once", &|_| sim.saves() == 1);
        tx.send(Cmd::Watch(Some((3, 1)))).unwrap();
        wait("live", &|s| s.live.is_some_and(|l| l.key == (3, 1)));
        tx.send(Cmd::Calibrate(true)).unwrap();
        wait("calibrating", &|s| s.calibration.is_some_and(|c| c.running && c.done[0] != 0));
        tx.send(Cmd::Calibrate(false)).unwrap();
        wait("stopped", &|s| s.calibration.is_some_and(|c| !c.running));
        tx.send(Cmd::Quit).unwrap();
        th.join().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn layered_lighting_streams_and_puts_everything_back() {
        use crate::stack::{Kind, Layer};
        let dir = std::env::temp_dir().join(format!("desktuner-stack-{}", std::process::id()));
        let sim = KeyboardSim::new(0x0E2A);
        let before = sim.lighting();
        let shared = Arc::new(Mutex::new(State::default()));
        let (tx, rx) = std::sync::mpsc::channel();
        let blue = Layer { hue: 240, ..Layer::new(Kind::Solid) };
        let stack = Stack { enabled: true, layers: vec![blue, Layer::new(Kind::KeyFade)], caps: Some((0, 100)) };
        let (s2, sim2, d2, st) = (shared.clone(), sim.clone(), dir.clone(), stack.clone());
        let th = std::thread::spawn(move || run(rx, s2, st, Box::new(move || Ok(Some((sim2.connect(), 0x0E2A)))), d2, Arc::new(|| {})));
        let wait = |what: &str, test: &dyn Fn(&State) -> bool| {
            let end = Instant::now() + Duration::from_secs(6);
            while !test(&shared.lock().unwrap()) {
                assert!(Instant::now() < end, "timed out: {what}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let blue = hs(240, 100);
        wait("running", &|s| s.layered == Layered::Running);
        assert_eq!((sim.effect(), sim.color((3, 1))), (PER_KEY_EFFECT, blue));
        assert_eq!(sim.indicator(), [0, 0, 255, 255]);
        sim.hold(Some((3, 1)));
        wait("key lit", &|_| sim.color((3, 1)) == (0, 0));
        assert_eq!(sim.color((3, 2)), blue);
        sim.hold(None);
        wait("key back", &|_| sim.color((3, 1)) == blue);
        // Changing brightness meanwhile must not store the temporary effect.
        let l = shared.lock().unwrap().light;
        tx.send(Cmd::Light(Light { brightness: 90, ..l })).unwrap();
        std::thread::sleep(Duration::from_millis(900));
        assert_eq!(sim.stored_effect(), before.0[2]);
        // The effect key on the keyboard wins until the person edits the layers.
        sim.press_effect_key(7);
        wait("paused", &|s| s.layered == Layered::Paused);
        wait("left alone", &|_| sim.effect() == 7 && sim.lighting().1 == before.1);
        tx.send(Cmd::Stack(Box::new(stack))).unwrap();
        wait("resumed", &|s| s.layered == Layered::Running);
        tx.send(Cmd::Quit).unwrap();
        th.join().unwrap();
        let after = sim.lighting();
        assert_eq!(after.0[2], 7);
        assert_eq!((after.1, after.2, after.3), (before.1, before.2, before.3));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
