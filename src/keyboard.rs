//! K2 HE: a background thread that owns the keyboard connection.

use crate::k2he::*;
use crate::mouse::Repaint;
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
        Cmd::Watch(_) | Cmd::Quit => Ok(None),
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

pub type Finder = Box<dyn FnMut() -> Result<Option<(K2He, u16)>> + Send>;

/// Path of the copy made the first time a keyboard is seen.
pub fn first_backup(dir: &std::path::Path, pid: u16) -> PathBuf {
    dir.join(format!("k2he-{pid:04X}-original.json"))
}

pub fn run(rx: Receiver<Cmd>, shared: Arc<Mutex<State>>, mut find: Finder, backup_dir: PathBuf, repaint: Repaint) {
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
        loop {
            let calibrating = s.calibration.is_some_and(|c| c.running);
            let wait = if watch.is_some() && !calibrating { 12 } else { 150 };
            match rx.recv_timeout(Duration::from_millis(wait)) {
                Ok(Cmd::Watch(w)) => {
                    watch = w;
                    s.live = None;
                }
                Ok(Cmd::Quit) => {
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
                if std::mem::take(&mut light_unsaved) {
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
                    alive_at = Instant::now();
                }
            }
            if alive_at.elapsed() > Duration::from_secs(2) {
                alive_at = Instant::now();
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
        let th = std::thread::spawn(move || run(rx, s2, Box::new(move || Ok(Some((sim2.connect(), 0x0E21)))), d2, Arc::new(|| {})));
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
}
