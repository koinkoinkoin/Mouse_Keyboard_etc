//! Settings kept on the PC. The keyboard stores its own settings, so only the mouse needs this.

use crate::actions::Action;
use crate::ring::Menu;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SmartShift {
    /// false: the wheel always spins freely.
    pub ratchet: bool,
    /// 1..=50 in quarter turns per second; 255 keeps the ratchet engaged.
    pub threshold: u8,
    /// Ratchet force in percent.
    pub torque: u8,
}

/// `None` means "never changed here, leave the mouse as it is".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MouseConfig {
    pub dpi: Option<u16>,
    pub dpi_presets: Vec<u16>,
    pub smart_shift: Option<SmartShift>,
    pub hires: Option<bool>,
    pub invert: Option<bool>,
    pub thumb_invert: Option<bool>,
    pub haptic: Option<u8>,
    pub force: Option<u16>,
    pub buttons: BTreeMap<u16, Action>,
    pub haptic_on_action: bool,
    pub menus: Vec<Menu>,
    /// Tap back when the pointer reaches another item of a radial menu.
    pub haptic_menu: bool,
}

impl Default for MouseConfig {
    fn default() -> Self {
        Self {
            dpi: None,
            dpi_presets: vec![800, 1600, 3200],
            smart_shift: None,
            hires: None,
            invert: None,
            thumb_invert: None,
            haptic: None,
            force: None,
            buttons: BTreeMap::new(),
            haptic_on_action: false,
            menus: vec![Menu::starter(1, "Main")],
            haptic_menu: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub mouse: MouseConfig,
    pub lighting: crate::stack::Stack,
    pub close_to_tray: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self { mouse: MouseConfig::default(), lighting: Default::default(), close_to_tray: true }
    }
}

pub fn dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("DeskTuner")
}

impl Config {
    /// A damaged file is set aside rather than overwritten.
    pub fn load() -> Self {
        let path = dir().join("config.json");
        let Ok(text) = std::fs::read_to_string(&path) else { return Self::default() };
        serde_json::from_str(&text).unwrap_or_else(|_| {
            let _ = std::fs::rename(&path, path.with_extension("damaged.json"));
            Self::default()
        })
    }

    pub fn save(&self) -> anyhow::Result<()> {
        write_atomic(&dir().join("config.json"), &serde_json::to_string_pretty(self)?)
    }
}

pub fn write_atomic(path: &std::path::Path, text: &str) -> anyhow::Result<()> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::*;

    #[test]
    fn round_trip_and_missing_fields() {
        let mut c = Config::default();
        c.mouse.buttons.insert(0xC3, Action::Gestures(Box::default()));
        c.mouse.buttons.insert(0x53, Action::Shortcut(Shortcut { ctrl: true, vk: 0x43, ..Default::default() }));
        let s = serde_json::to_string(&c).unwrap();
        assert_eq!(serde_json::from_str::<Config>(&s).unwrap(), c);
        assert_eq!(serde_json::from_str::<Config>("{}").unwrap(), Config::default());
    }
}
