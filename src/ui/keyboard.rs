use super::{banner, cell, heading, hint, slider, tabs, theme::*, title, Engines};
use crate::k2he::*;
use crate::keyboard::{Backup, Cmd, State};
use crate::keycodes::{self as kc, label};
use crate::layout::{self, Key};
use eframe::egui::*;
use std::collections::BTreeSet;

type Pos = (u8, u8);

pub struct View {
    tab: usize,
    selected: BTreeSet<Pos>,
    drag_from: Option<Pos2>,
    layer: Option<usize>,
    group: usize,
    mods: u16,
    socd_rule: u8,
    watching: Option<Pos>,
    name: Option<String>,
    confirm_reset: bool,
    pending: Option<Box<Backup>>,
    file_error: Option<String>,
}

/// How one keycap is drawn.
struct Cap {
    label: String,
    sub: String,
    /// 0..=1 of the full travel, filled from the top.
    depth: f32,
    strong: bool,
    fill: Option<Color32>,
}

impl View {
    pub fn new(tab: usize) -> Self {
        Self {
            tab,
            selected: BTreeSet::new(),
            drag_from: None,
            layer: None,
            group: 0,
            mods: 0,
            socd_rule: 3,
            watching: None,
            name: None,
            confirm_reset: false,
            pending: None,
            file_error: None,
        }
    }

    pub fn watch(&mut self, k: Option<Pos>, e: &Engines) {
        if self.watching != k {
            self.watching = k;
            let _ = e.keyboard.send(Cmd::Watch(k));
        }
    }

    pub fn show(&mut self, ui: &mut Ui, s: &State, e: &Engines) {
        heading(ui, "Keychron K2 HE");
        for err in [&s.error, &self.file_error].into_iter().flatten() {
            ui.add_space(6.0);
            banner(ui, err);
        }
        let Some((_, keys)) = layout::for_pid(s.pid).filter(|_| s.connected) else {
            self.watching = None;
            ui.add_space(14.0);
            ui.label("DeskTuner cannot reach the keyboard.");
            hint(ui, "Connect it with its USB cable and set the side switch to Cable. The keyboard accepts settings only over the cable, then keeps them for Bluetooth and 2.4 GHz.");
            return;
        };
        tabs(ui, &mut self.tab, &["Key travel", "Key assignments", "Opposing keys", "Lighting", "Calibrate and back up"]);
        let analog = !s.profiles.is_empty();
        if self.tab != 0 || s.calibration.is_some_and(|c| c.running) {
            self.watch(None, e);
        }
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| match self.tab {
            0 | 2 if !analog => {
                ui.label("Not available with this keyboard firmware.");
            }
            0 => self.travel(ui, s, keys, e),
            1 => self.assignments(ui, s, keys, e),
            2 => self.opposing(ui, s, keys, e),
            3 => lighting(ui, s, e),
            _ => self.maintenance(ui, s, keys, e),
        });
    }

    fn profiles(&mut self, ui: &mut Ui, s: &State, e: &Engines) -> u8 {
        let cur = s.info.current.min(s.profiles.len() as u8 - 1);
        ui.horizontal(|ui| {
            for (i, p) in s.profiles.iter().enumerate() {
                let i = i as u8;
                let name = if p.name.is_empty() { format!("Profile {}", i + 1) } else { p.name.clone() };
                if ui.selectable_label(cur == i, name).clicked() && cur != i {
                    let _ = e.keyboard.send(Cmd::SelectProfile(i));
                    self.name = None;
                    self.confirm_reset = false;
                }
            }
            ui.add_space(10.0);
            if let Some(n) = &mut self.name {
                ui.add(TextEdit::singleline(n).desired_width(150.0).char_limit(28));
                if ui.button("Save name").clicked() {
                    let _ = e.keyboard.send(Cmd::NameProfile(cur, n.trim().into()));
                    self.name = None;
                }
            } else if ui.button("Rename").clicked() {
                self.name = Some(s.profiles[cur as usize].name.clone());
            }
            if self.confirm_reset {
                if ui.button("Erase this profile's settings").clicked() {
                    let _ = e.keyboard.send(Cmd::ResetProfile(cur));
                    self.confirm_reset = false;
                }
                if ui.button("Cancel").clicked() {
                    self.confirm_reset = false;
                }
            } else if ui.button("Reset").clicked() {
                self.confirm_reset = true;
            }
        });
        ui.add_space(8.0);
        cur
    }

    fn travel(&mut self, ui: &mut Ui, s: &State, keys: &[Key], e: &Engines) {
        let i = self.profiles(ui, s, e);
        let p = &s.profiles[i as usize];
        let base = base_layer(s);
        self.board(ui, keys, true, |k| {
            let t = p.effective(k);
            let own = p.key(k);
            Cap {
                label: key_label(s, base, k),
                sub: match own.adv_mode {
                    0 => format!("{:.1}", t.actuation as f32 / 10.0),
                    ADV_TOGGLE => "toggle".into(),
                    ADV_DKS => "multi".into(),
                    _ => "pad".into(),
                },
                depth: t.actuation as f32 / 40.0,
                strong: own.travel.mode != FOLLOW || own.travel.actuation != 0,
                fill: None,
            }
        });
        let one = self.selected.iter().next().copied();
        self.watch(one, e);

        let whole = self.selected.is_empty();
        let shown = one.map_or(p.global, |k| p.effective(k));
        let own = one.map(|k| p.key(k));
        let follows = own.is_some_and(|o| o.travel.mode == FOLLOW && o.travel.actuation == 0);
        let mut new = None;
        ui.add_space(14.0);
        ui.horizontal_top(|ui| {
            let live = s.live.filter(|l| Some(l.key) == one);
            if let Some(a) = gauge(ui, shown, live) {
                new = Some(Travel { actuation: a, ..shown });
            }
            ui.add_space(22.0);
            ui.vertical(|ui| {
                match self.selected.len() {
                    0 => title(ui, "All keys in this profile"),
                    1 => title(ui, &format!("Key {}", key_label(s, base, one.unwrap()))),
                    n => title(ui, &format!("{n} keys")),
                }
                hint(ui, if whole { "Click keys, or drag across them, to give them their own settings." } else { "Ctrl+click adds a key. Click an empty spot to go back to all keys." });
                ui.horizontal(|ui| {
                    if !whole && ui.selectable_label(follows, "Same as profile").clicked() {
                        new = Some(Travel::default());
                    }
                    for (m, n) in [(FIXED, "Fixed point"), (RAPID, "Rapid trigger")] {
                        if ui.selectable_label(!follows && shown.mode == m, n).clicked() {
                            new = Some(Travel { mode: m, ..shown });
                        }
                    }
                });
                let mm = |v: u8| v as f32 / 10.0;
                let tenths = |v: f32| (v * 10.0).round() as u8;
                if let Some(v) = slider(ui, "Actuation point", mm(shown.actuation), 0.1..=3.9, 0.1, 1, " mm") {
                    new = Some(Travel { actuation: tenths(v), ..shown });
                }
                if shown.mode == RAPID {
                    if let Some(v) = slider(ui, "Press again after", mm(shown.press), 0.1..=3.8, 0.1, 1, " mm") {
                        new = Some(Travel { press: tenths(v), ..shown });
                    }
                    if let Some(v) = slider(ui, "Release after", mm(shown.release), 0.1..=3.8, 0.1, 1, " mm") {
                        new = Some(Travel { release: tenths(v), ..shown });
                    }
                    hint(ui, "Rapid trigger releases a key as soon as it moves up, and presses it as soon as it moves down.");
                }
                if let Some(o) = own {
                    let mut on = o.adv_mode == ADV_TOGGLE;
                    if matches!(o.adv_mode, ADV_DKS | ADV_GAMEPAD) {
                        hint(ui, "This key has a multi-step or gamepad action made in Keychron Launcher. It is kept until you change it here.");
                    }
                    if ui.checkbox(&mut on, "Press once to hold, again to release").changed() {
                        let _ = e.keyboard.send(Cmd::Toggle(i, self.selected.iter().copied().collect(), on));
                    }
                }
            });
        });
        if let Some(t) = new {
            let mut g = e.keyboard_state.lock().unwrap();
            if let Some(p) = g.profiles.get_mut(i as usize) {
                if whole {
                    p.global = t;
                } else {
                    for k in &self.selected {
                        p.keys[k.0 as usize * COLS + k.1 as usize].travel = t;
                    }
                }
            }
            drop(g);
            let _ = e.keyboard.send(if whole { Cmd::Global(i, t) } else { Cmd::Keys(i, self.selected.iter().copied().collect(), t) });
        }
    }

    fn assignments(&mut self, ui: &mut Ui, s: &State, keys: &[Key], e: &Engines) {
        const NAMES: [&str; 4] = ["Mac", "Mac with Fn", "Windows", "Windows with Fn"];
        let layer = self.layer.unwrap_or(base_layer(s)).min(s.keymap.len().saturating_sub(1));
        ui.horizontal(|ui| {
            for i in 0..s.keymap.len() {
                let n = NAMES.get(i).map_or(format!("Layer {i}"), |n| n.to_string());
                if ui.selectable_label(layer == i, n).clicked() {
                    self.layer = Some(i);
                }
            }
        });
        ui.add_space(8.0);
        self.board(ui, keys, false, |k| Cap { label: key_label(s, layer, k), sub: String::new(), depth: 0.0, strong: false, fill: None });
        ui.add_space(14.0);
        let Some(&k) = self.selected.iter().next() else {
            hint(ui, "Click the key you want to change.");
            return;
        };
        title(ui, &format!("{} now sends {}", key_label(s, base_layer(s), k), key_label(s, layer, k)));
        ui.horizontal_wrapped(|ui| {
            for (i, (n, _)) in kc::GROUPS.iter().enumerate() {
                if ui.selectable_label(self.group == i, *n).clicked() {
                    self.group = i;
                }
            }
        });
        let ranges = kc::GROUPS[self.group].1;
        let basic = ranges.iter().all(|r| r.1 < 0xE0) && self.group < 5;
        if basic {
            ui.horizontal(|ui| {
                ui.label("Together with");
                for (bit, n) in [(kc::MOD_CTRL, "Ctrl"), (kc::MOD_SHIFT, "Shift"), (kc::MOD_ALT, "Alt"), (kc::MOD_WIN, "Win")] {
                    let mut on = self.mods & bit != 0;
                    if ui.checkbox(&mut on, n).changed() {
                        self.mods ^= bit;
                    }
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            for code in ranges.iter().flat_map(|&(a, b)| a..=b) {
                if ui.add(Button::new(label(code)).min_size(vec2(38.0, 30.0))).clicked() {
                    let code = if basic { code | self.mods } else { code };
                    let _ = e.keyboard.send(Cmd::Keycode(layer as u8, k, code));
                }
            }
        });
    }

    fn opposing(&mut self, ui: &mut Ui, s: &State, keys: &[Key], e: &Engines) {
        let i = self.profiles(ui, s, e);
        let p = &s.profiles[i as usize];
        let base = base_layer(s);
        self.board(ui, keys, false, |k| {
            let used = p.socd.iter().any(|x| x.rule != 0 && (x.a == k || x.b == k));
            Cap { label: key_label(s, base, k), sub: String::new(), depth: 0.0, strong: false, fill: used.then_some(AMBER_LIGHT) }
        });
        ui.add_space(14.0);
        title(ui, "Opposing keys");
        hint(ui, "Decide what happens when two opposite keys, such as left and right, are held together. Some competitive games forbid this.");
        let rule_name = |r: u8| SOCD_RULES.iter().find(|x| x.0 == r).map_or("Unknown rule", |x| x.1);
        for (slot, x) in p.socd.iter().enumerate().filter(|(_, x)| x.rule != 0) {
            ui.horizontal(|ui| {
                cell(ui, 160.0, format!("{} and {}", key_label(s, base, x.a), key_label(s, base, x.b)));
                let mut rule = x.rule;
                ComboBox::from_id_salt(("socd", slot)).width(230.0).selected_text(rule_name(rule)).show_ui(ui, |ui| {
                    for (r, n) in SOCD_RULES {
                        ui.selectable_value(&mut rule, *r, *n);
                    }
                });
                if ui.button("Remove").clicked() {
                    rule = 0;
                }
                if rule != x.rule {
                    let _ = e.keyboard.send(Cmd::Socd(i, slot as u8, Socd { rule, ..*x }));
                }
            });
        }
        let free = p.socd.iter().position(|x| x.rule == 0);
        let pair: Vec<Pos> = self.selected.iter().copied().collect();
        ui.add_space(6.0);
        match (pair.as_slice(), free) {
            (&[a, b], Some(slot)) => {
                ui.horizontal(|ui| {
                    ComboBox::from_id_salt("new socd").width(230.0).selected_text(rule_name(self.socd_rule)).show_ui(ui, |ui| {
                        for (r, n) in SOCD_RULES {
                            ui.selectable_value(&mut self.socd_rule, *r, *n);
                        }
                    });
                    if ui.button(format!("Pair {} and {}", key_label(s, base, a), key_label(s, base, b))).clicked() {
                        let _ = e.keyboard.send(Cmd::Socd(i, slot as u8, Socd { a, b, rule: self.socd_rule }));
                        self.selected.clear();
                    }
                });
            }
            (_, None) => hint(ui, "All pairs are in use. Remove one to add another."),
            _ => hint(ui, "To add a pair, click one key, then Ctrl+click the other."),
        }
    }

    fn maintenance(&mut self, ui: &mut Ui, s: &State, keys: &[Key], e: &Engines) {
        let running = s.calibration.filter(|c| c.running);
        title(ui, "Calibrate the switches");
        if let Some(c) = running {
            let left = keys.iter().filter(|k| c.done[k.0 as usize] >> k.1 & 1 == 0).count();
            ui.label(format!("Press every key all the way down, once. {left} left."));
            hint(ui, "The keyboard does not type during calibration. It stops on its own after the last key.");
            if ui.button("Finish now").clicked() {
                let _ = e.keyboard.send(Cmd::Calibrate(false));
            }
            let base = base_layer(s);
            ui.add_space(8.0);
            self.board(ui, keys, false, |k| {
                let done = c.done[k.0 as usize] >> k.1 & 1 != 0;
                Cap { label: key_label(s, base, k), sub: String::new(), depth: 0.0, strong: false, fill: done.then_some(Color32::from_rgb(0x9F, 0xC4, 0xC1)) }
            });
            return;
        }
        hint(ui, "Do this if a key triggers too early or too late. Take your hands off the keys before you start.");
        ui.add_enabled_ui(!s.profiles.is_empty(), |ui| {
            if ui.button("Start calibration").clicked() {
                let _ = e.keyboard.send(Cmd::Calibrate(true));
            }
        });
        ui.add_space(22.0);
        title(ui, "Back up and restore");
        hint(ui, "A backup holds key assignments, all profiles and lighting. DeskTuner made one the first time it saw this keyboard.");
        if s.busy {
            ui.label("Restoring. Keep the cable connected.");
            return;
        }
        if let Some(n) = &s.notice {
            ui.label(n);
        }
        if let Some(b) = &self.pending {
            ui.label("Replace everything in the keyboard with this backup?");
            let b = b.clone();
            ui.horizontal(|ui| {
                if ui.button("Restore").clicked() {
                    let _ = e.keyboard.send(Cmd::Restore(b));
                    self.pending = None;
                }
                if ui.button("Cancel").clicked() {
                    self.pending = None;
                }
            });
            return;
        }
        ui.horizontal(|ui| {
            #[cfg(windows)]
            {
                let dialog = || rfd::FileDialog::new().add_filter("Keyboard backup", &["json"]);
                if ui.button("Save a backup").clicked() {
                    if let Some(f) = dialog().set_file_name("k2he-backup.json").save_file() {
                        let r = serde_json::to_string_pretty(&s.backup()).map_err(anyhow::Error::from).and_then(|t| crate::config::write_atomic(&f, &t));
                        self.file_error = r.err().map(|e| format!("Backup not saved: {e}"));
                    }
                }
                if ui.button("Restore from a file").clicked() {
                    if let Some(f) = dialog().pick_file() {
                        self.load(&f);
                    }
                }
            }
            if ui.button("Restore original settings").clicked() {
                self.load(&crate::keyboard::first_backup(&crate::config::dir(), s.pid));
            }
        });
        ui.add_space(22.0);
        let kind = layout::for_pid(s.pid).map_or("", |l| l.0);
        ui.label(format!("Layout {kind}, firmware {}", s.firmware));
    }

    fn load(&mut self, path: &std::path::Path) {
        let r = std::fs::read_to_string(path).map_err(anyhow::Error::from).and_then(|t| Ok(serde_json::from_str::<Backup>(&t)?));
        match r {
            Ok(b) => (self.pending, self.file_error) = (Some(Box::new(b)), None),
            Err(e) => self.file_error = Some(format!("Cannot read this backup: {e}")),
        }
    }

    /// Draws the keyboard and handles selection by click, Ctrl+click or drag.
    fn board(&mut self, ui: &mut Ui, keys: &[Key], depth: bool, cap: impl Fn(Pos) -> Cap) {
        let unit = ((ui.available_width() - 28.0) / 16.0).clamp(30.0, 58.0);
        let (well, bg) = ui.allocate_exact_size(vec2(unit * 16.0 + 24.0, unit * 6.0 + 24.0), Sense::click_and_drag());
        let p = ui.painter_at(well);
        p.rect_filled(well, 12.0, SLATE);
        let origin = well.min + vec2(12.0, 12.0);
        let add = ui.input(|i| i.modifiers.command || i.modifiers.shift);

        if bg.drag_started() {
            self.drag_from = ui.input(|i| i.pointer.press_origin());
            if !add {
                self.selected.clear();
            }
        }
        let area = self.drag_from.zip(ui.input(|i| i.pointer.latest_pos())).map(|(a, b)| Rect::from_two_pos(a, b));
        if !bg.dragged() {
            self.drag_from = None;
        }
        let click = bg.clicked().then(|| bg.interact_pointer_pos()).flatten();
        if click.is_some() && !add {
            self.selected.clear();
        }

        for &(r, c, x, y, w, h) in keys {
            let k = (r, c);
            let rect = Rect::from_min_size(origin + vec2(x, y) * unit, vec2(w, h) * unit).shrink(2.0);
            if area.is_some_and(|a| a.intersects(rect)) {
                self.selected.insert(k);
            }
            if click.is_some_and(|q| rect.contains(q)) && !self.selected.remove(&k) {
                self.selected.insert(k);
            }
            let on = self.selected.contains(&k);
            let v = cap(k);
            let char_key = v.label.chars().count() == 1;
            let base = v.fill.unwrap_or(if char_key || c == 6 && r == 5 { CAP } else { CAP_DARK });
            p.rect_filled(rect, 5.0, base);
            if depth {
                // The amber level is how far the key goes down before it registers.
                let mut f = rect;
                f.max.y = rect.top() + rect.height() * v.depth;
                let tint = if v.strong { AMBER_LIGHT } else { AMBER_PALE };
                p.rect_filled(f, CornerRadius { nw: 5, ne: 5, sw: 0, se: 0 }, tint);
                p.hline(rect.x_range(), f.max.y, Stroke::new(1.5_f32, AMBER));
            }
            if on {
                p.rect_stroke(rect, 5.0, Stroke::new(3.0_f32, TEAL), StrokeKind::Inside);
            }
            let size = if char_key { unit * 0.31 } else { (unit * 0.235).min(rect.width() * 1.55 / v.label.chars().count().max(1) as f32).max(8.0) };
            let at = if v.sub.is_empty() { rect.center() } else { rect.center() - vec2(0.0, unit * 0.13) };
            p.text(at, Align2::CENTER_CENTER, &v.label, FontId::proportional(size), INK);
            if !v.sub.is_empty() {
                p.text(rect.center_bottom() - vec2(0.0, unit * 0.08), Align2::CENTER_BOTTOM, &v.sub, FontId::proportional((unit * 0.2).max(9.0)), INK);
            }
        }
    }
}

fn base_layer(s: &State) -> usize {
    (s.default_layer as usize).min(s.keymap.len().saturating_sub(1))
}

fn key_label(s: &State, layer: usize, k: Pos) -> String {
    let code = s.keymap.get(layer).and_then(|l| l.get(k.0 as usize * COLS + k.1 as usize)).copied().unwrap_or(0);
    match code {
        0 => String::new(),
        // Transparent: show what the layer below sends.
        1 if layer % 2 == 1 => key_label(s, layer - 1, k),
        c => label(c),
    }
}

/// Side view of a switch. Drag the amber line to move the actuation point.
fn gauge(ui: &mut Ui, t: Travel, live: Option<Live>) -> Option<u8> {
    let (rect, r) = ui.allocate_exact_size(vec2(170.0, 214.0), Sense::drag());
    let r = r.on_hover_cursor(CursorIcon::ResizeVertical);
    let p = ui.painter_at(rect);
    let top = rect.top() + 34.0;
    let per_mm = 40.0;
    let y = |mm: f32| top + mm * per_mm;
    let slot = Rect::from_min_max(pos2(rect.left() + 46.0, top), pos2(rect.left() + 118.0, y(4.0)));
    p.rect_filled(slot.expand2(vec2(8.0, 0.0)), 4.0, SLATE);

    let id = ui.id().with("gauge");
    let mut a = ui.data(|d| d.get_temp::<u8>(id)).unwrap_or(t.actuation);
    let mut out = None;
    if let Some(q) = r.interact_pointer_pos() {
        a = (((q.y - top) / per_mm * 10.0).round()).clamp(1.0, MAX_ACTUATION as f32) as u8;
        ui.data_mut(|d| d.insert_temp(id, a));
    }
    if r.drag_stopped() {
        ui.data_mut(|d| d.remove::<u8>(id));
        out = (a != t.actuation).then_some(a);
    }
    let act = a as f32 / 10.0;
    p.rect_filled(Rect::from_min_max(slot.min, pos2(slot.right(), y(act))), 0.0, AMBER_PALE);

    // The cap follows the real key.
    let mm = live.map_or(0.0, |l| l.mm.min(4.0));
    let down = live.is_some_and(|l| l.pressed);
    let stem = Rect::from_min_max(pos2(slot.center().x - 9.0, y(mm) - 6.0), pos2(slot.center().x + 9.0, y(4.0)));
    p.rect_filled(stem.intersect(Rect::from_min_max(rect.min, pos2(rect.right(), y(4.0)))), 0.0, if down { TEAL } else { ON_SLATE });
    let cap = Rect::from_min_size(pos2(slot.left() + 4.0, y(mm) - 26.0), vec2(slot.width() - 8.0, 22.0));
    p.rect_filled(cap, CornerRadius { nw: 8, ne: 8, sw: 3, se: 3 }, if down { TEAL } else { CAP });

    for i in 0..=4 {
        p.text(pos2(slot.left() - 14.0, y(i as f32)), Align2::RIGHT_CENTER, format!("{i} mm"), FontId::proportional(11.5), MUTED);
    }
    p.hline(slot.left() - 8.0..=slot.right() + 8.0, y(act), Stroke::new(3.0_f32, AMBER));
    p.text(pos2(slot.right() + 12.0, y(act)), Align2::LEFT_CENTER, format!("{act:.1}"), FontId::new(17.0, display()), INK);
    out
}

fn lighting(ui: &mut Ui, s: &State, e: &Engines) {
    let mut l = s.light;
    title(ui, "Backlight");
    ui.horizontal(|ui| {
        cell(ui, 150.0, "Effect");
        ComboBox::from_id_salt("effect").height(420.0).selected_text(*EFFECTS.get(l.effect as usize).unwrap_or(&"Other")).show_ui(ui, |ui| {
            for (i, n) in EFFECTS.iter().enumerate() {
                ui.selectable_value(&mut l.effect, i as u8, *n);
            }
        });
    });
    let pct = |v: u8| (v as f32 / 2.55).round();
    let raw = |v: f32| (v * 2.55).round() as u8;
    if let Some(v) = slider(ui, "Brightness", pct(l.brightness), 0.0..=100.0, 1.0, 0, "%") {
        l.brightness = raw(v);
    }
    if l.effect > 1 {
        if let Some(v) = slider(ui, "Speed", pct(l.speed), 0.0..=100.0, 1.0, 0, "%") {
            l.speed = raw(v);
        }
    }
    // Other effects choose their own colors.
    if matches!(l.effect, 1..=3 | 18..=20 | 22) {
        if let Some(v) = slider(ui, "Hue", (l.hue as f32 / 255.0 * 360.0).round(), 0.0..=360.0, 1.0, 0, "°") {
            l.hue = (v / 360.0 * 255.0).round() as u8;
        }
        if let Some(v) = slider(ui, "Saturation", pct(l.sat), 0.0..=100.0, 1.0, 0, "%") {
            l.sat = raw(v);
        }
        let color: Color32 = ecolor::Hsva::new(l.hue as f32 / 255.0, l.sat as f32 / 255.0, 1.0, 1.0).into();
        ui.horizontal(|ui| {
            ui.add_space(158.0);
            let (r, _) = ui.allocate_exact_size(vec2(230.0, 22.0), Sense::hover());
            ui.painter().rect_filled(r, 5.0, color);
        });
    }
    if l != s.light {
        e.keyboard_state.lock().unwrap().light = l;
        let _ = e.keyboard.send(Cmd::Light(l));
    }
}
