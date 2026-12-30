use super::{banner, cell, heading, hint, slider, tabs, theme::*, title, Engines};
use crate::actions::*;
use crate::config::{MouseConfig, SmartShift};
use crate::mouse::{button_name, Cmd, State, WAVEFORMS};
use eframe::egui::*;

pub struct View {
    tab: usize,
    button: u16,
    confirm_host: Option<u8>,
    menus: super::menus::Editor,
}

impl View {
    pub fn new(tab: usize) -> Self {
        Self { tab, button: 0xC3, confirm_host: None, menus: Default::default() }
    }

    pub fn show(&mut self, ui: &mut Ui, s: &State, c: &mut MouseConfig, e: &Engines) {
        heading(ui, if s.name.is_empty() { "MX Master 4" } else { &s.name });
        if let Some(err) = &s.error {
            ui.add_space(6.0);
            banner(ui, err);
        }
        if !s.connected {
            ui.add_space(14.0);
            ui.label("DeskTuner cannot reach the mouse.");
            hint(ui, "Move it to wake it up, and check that it is set to this computer. It works through a Logi Bolt receiver or Bluetooth. The search continues on its own.");
            return;
        }
        tabs(ui, &mut self.tab, &["Buttons", "Radial menu", "Pointer and wheel", "Haptics", "Computers"]);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| match self.tab {
            0 => self.buttons(ui, s, c),
            1 => self.menus.show(ui, s, c),
            2 => pointer(ui, s, c, e),
            3 => haptics(ui, s, c, e),
            _ => self.computers(ui, s, e),
        });
    }

    fn buttons(&mut self, ui: &mut Ui, s: &State, c: &mut MouseConfig) {
        ui.horizontal_top(|ui| {
            self.drawing(ui, s, c);
            ui.add_space(24.0);
            ui.vertical(|ui| {
                let Some(b) = s.buttons.iter().find(|b| b.cid == self.button) else {
                    hint(ui, "Choose a button on the drawing.");
                    return;
                };
                title(ui, &button_name(b.cid));
                if !b.divertable {
                    hint(ui, "This button always keeps its normal function.");
                    return;
                }
                let mut a = c.buttons.get(&b.cid).cloned().unwrap_or_default();
                let before = a.clone();
                let menus: Vec<(u32, String)> = c.menus.iter().map(|m| (m.id, m.name.clone())).collect();
                action_editor(ui, "main", &mut a, b.raw_xy, &menus);
                if a != before {
                    // Kept even when native, so the thread knows to give the button back.
                    c.buttons.insert(b.cid, a);
                }
                ui.add_space(16.0);
                if s.haptic.is_some() {
                    ui.checkbox(&mut c.haptic_on_action, "Tap back when a custom action runs");
                }
                hint(ui, "Custom actions work while DeskTuner is running, also from the tray.");
            });
        });
    }

    /// Top view of the mouse; each control can be clicked.
    fn drawing(&mut self, ui: &mut Ui, s: &State, c: &MouseConfig) {
        let (rect, _) = ui.allocate_exact_size(vec2(300.0, 430.0), Sense::hover());
        let at = |x: f32, y: f32| rect.min + vec2(x, y);
        let p = ui.painter().clone();
        let blob = |pts: &[(f32, f32)], fill: Color32| {
            p.add(Shape::convex_polygon(smooth(pts).into_iter().map(|q| rect.min + q.to_vec2()).collect(), fill, Stroke::NONE));
        };
        // Thumb rest, then body.
        blob(&[(60., 175.), (28., 230.), (16., 300.), (34., 360.), (90., 390.), (150., 330.), (140., 200.)], SLATE_UP);
        blob(&[(150., 14.), (90., 40.), (74., 130.), (72., 250.), (96., 370.), (170., 416.), (240., 370.), (268., 250.), (258., 120.), (232., 40.)], SLATE);
        p.line_segment([at(166., 32.), at(166., 170.)], Stroke::new(1.5_f32, SLATE_UP));

        let spots: [(u16, Rect, f32); 8] = [
            (0x50, Rect::from_min_size(at(98., 44.), vec2(50., 96.)), 14.0),
            (0x51, Rect::from_min_size(at(188., 44.), vec2(50., 96.)), 14.0),
            (0x52, Rect::from_min_size(at(155., 50.), vec2(23., 62.)), 9.0),
            (0xC4, Rect::from_min_size(at(155., 134.), vec2(23., 26.)), 6.0),
            (0x56, Rect::from_min_size(at(74., 176.), vec2(24., 34.)), 6.0),
            (0x53, Rect::from_min_size(at(72., 216.), vec2(24., 34.)), 6.0),
            (0xC3, Rect::from_min_size(at(74., 136.), vec2(22., 32.)), 6.0),
            (0x1A0, Rect::from_min_size(at(34., 268.), vec2(40., 70.)), 14.0),
        ];
        for (cid, r, round) in spots {
            if !s.buttons.iter().any(|b| b.cid == cid) {
                continue;
            }
            let name = button_name(cid);
            let resp = ui.interact(r, ui.id().with(cid), Sense::click()).on_hover_text(&name);
            resp.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, self.button == cid, &name));
            let custom = c.buttons.get(&cid).is_some_and(|a| *a != Action::Native);
            let fill = if s.pressed.contains(&cid) {
                AMBER
            } else if self.button == cid {
                TEAL
            } else if custom {
                Color32::from_rgb(0x9F, 0xC4, 0xC1)
            } else if resp.hovered() {
                ON_SLATE
            } else {
                Color32::from_rgb(0x5B, 0x6D, 0x7B)
            };
            p.rect_filled(r, round, fill);
            if resp.has_focus() {
                p.rect_stroke(r.expand(2.0), round, Stroke::new(1.5_f32, AMBER), StrokeKind::Outside);
            }
            if resp.clicked() {
                self.button = cid;
            }
        }
    }

    fn computers(&mut self, ui: &mut Ui, s: &State, e: &Engines) {
        title(ui, "Paired computers");
        for (i, n) in s.hosts.names.iter().enumerate() {
            let i = i as u8;
            ui.horizontal(|ui| {
                let name = if n.is_empty() { "No name stored" } else { n };
                cell(ui, 240.0, format!("{}   {name}", i + 1));
                if i == s.hosts.current {
                    ui.label("In use here");
                } else if self.confirm_host == Some(i) {
                    if ui.button("Switch now").clicked() {
                        let _ = e.mouse.send(Cmd::SwitchHost(i));
                        self.confirm_host = None;
                    }
                    if ui.button("Cancel").clicked() {
                        self.confirm_host = None;
                    }
                } else if ui.button("Switch").clicked() {
                    self.confirm_host = Some(i);
                }
            });
        }
        if self.confirm_host.is_some() {
            hint(ui, "The mouse will leave this computer. To come back, use the button under the mouse.");
        }
        ui.add_space(16.0);
        ui.label(format!("Firmware {}", s.firmware));
    }
}

/// Round the corners of a convex outline.
fn smooth(pts: &[(f32, f32)]) -> Vec<Pos2> {
    let mut v: Vec<Pos2> = pts.iter().map(|&(x, y)| pos2(x, y)).collect();
    for _ in 0..4 {
        v = (0..v.len())
            .flat_map(|i| {
                let (a, b) = (v[i], v[(i + 1) % v.len()]);
                [a.lerp(b, 0.25), a.lerp(b, 0.75)]
            })
            .collect();
    }
    v
}

pub fn action_editor(ui: &mut Ui, id: &str, a: &mut Action, gestures: bool, menus: &[(u32, String)]) {
    let menu = |name: &str| format!("Radial menu: {name}");
    let shown = match &*a {
        Action::Native if id != "main" => "Nothing".into(),
        Action::Ring(r) => menus.iter().find(|m| m.0 == *r).map_or("Missing menu".into(), |m| menu(&m.1)),
        a => a.label(),
    };
    ComboBox::from_id_salt(id).selected_text(shown).height(420.0).show_ui(ui, |ui| {
        let native = if id == "main" { "Mouse default" } else { "Nothing" };
        ui.selectable_value(a, Action::Native, native);
        if id == "main" {
            ui.selectable_value(a, Action::Nothing, "Do nothing");
        }
        if gestures && ui.selectable_label(matches!(a, Action::Gestures(_)), "Gestures (hold and move)").clicked() && !matches!(a, Action::Gestures(_)) {
            let pick = |n: &str| PRESETS.iter().find(|p| p.0 == n).unwrap().1.clone();
            *a = Action::Gestures(Box::new(Gestures {
                tap: pick("Task view"),
                up: pick("Task view"),
                down: pick("Show desktop"),
                left: pick("Desktop to the left"),
                right: pick("Desktop to the right"),
            }));
        }
        if ui.selectable_label(false, "Custom shortcut").clicked() {
            *a = Action::Shortcut(Shortcut::default());
        }
        if ui.selectable_label(matches!(a, Action::Open(_)), "Open an app or file").clicked() && !matches!(a, Action::Open(_)) {
            *a = Action::Open(String::new());
        }
        for (n, name) in menus {
            ui.selectable_value(a, Action::Ring(*n), menu(name));
        }
        ui.separator();
        for (n, v) in PRESETS {
            ui.selectable_value(a, v.clone(), *n);
        }
    });
    match a {
        Action::Shortcut(s) => {
            ui.horizontal(|ui| {
                ui.checkbox(&mut s.ctrl, "Ctrl");
                ui.checkbox(&mut s.shift, "Shift");
                ui.checkbox(&mut s.alt, "Alt");
                ui.checkbox(&mut s.win, "Win");
                let name = if s.vk == 0 { "Key".to_string() } else { vk_name(s.vk) };
                ComboBox::from_id_salt((id, "key")).width(120.0).selected_text(name).show_ui(ui, |ui| {
                    for vk in vk_choices() {
                        ui.selectable_value(&mut s.vk, vk, vk_name(vk));
                    }
                });
            });
        }
        Action::Open(path) => {
            ui.horizontal(|ui| {
                ui.add(TextEdit::singleline(path).hint_text("Path or web address").desired_width(280.0));
                #[cfg(windows)]
                if ui.button("Browse").clicked() {
                    if let Some(f) = rfd::FileDialog::new().pick_file() {
                        *path = f.display().to_string();
                    }
                }
            });
        }
        Action::Gestures(g) => {
            ui.add_space(6.0);
            for (name, slot) in [("Press only", &mut g.tap), ("Move up", &mut g.up), ("Move down", &mut g.down), ("Move left", &mut g.left), ("Move right", &mut g.right)] {
                ui.horizontal_top(|ui| {
                    cell(ui, 90.0, name);
                    ui.vertical(|ui| action_editor(ui, name, slot, false, menus));
                });
            }
        }
        _ => {}
    }
}

fn pointer(ui: &mut Ui, s: &State, c: &mut MouseConfig, e: &Engines) {
    if let (Some(dpi), Some((min, max, step))) = (s.dpi, s.dpi_range) {
        title(ui, "Pointer");
        if let Some(v) = slider(ui, "Speed", dpi as f32, min as f32..=max as f32, step as f32, 0, " DPI") {
            let v = v as u16;
            c.dpi = Some(v);
            e.mouse_state.lock().unwrap().dpi = Some(v);
        }
        ui.horizontal(|ui| {
            cell(ui, 150.0, "Presets");
            for p in c.dpi_presets.iter_mut() {
                ui.add(DragValue::new(p).range(min..=max).speed(step as f32 / 4.0).update_while_editing(false));
                *p = *p / step * step;
            }
        });
        hint(ui, "A button set to “Next DPI preset” steps through these.");
        ui.add_space(18.0);
    }
    title(ui, "Scroll wheel");
    if let Some(mut w) = s.smart_shift {
        let before = w;
        let auto = w.threshold <= 50;
        ui.horizontal(|ui| {
            if ui.selectable_label(!w.ratchet, "Always free").clicked() {
                w.ratchet = false;
            }
            if ui.selectable_label(w.ratchet && !auto, "Always ratchet").clicked() {
                w = SmartShift { ratchet: true, threshold: 255, ..w };
            }
            if ui.selectable_label(w.ratchet && auto, "Ratchet, free when spun fast").clicked() {
                w = SmartShift { ratchet: true, threshold: if auto { w.threshold } else { 16 }, ..w };
            }
        });
        if w.ratchet && w.threshold <= 50 {
            if let Some(v) = slider(ui, "Release speed", w.threshold as f32, 1.0..=50.0, 1.0, 0, "") {
                w.threshold = v as u8;
            }
        }
        if s.torque_supported && w.ratchet {
            if let Some(v) = slider(ui, "Ratchet force", w.torque as f32, 1.0..=100.0, 1.0, 0, "%") {
                w.torque = v as u8;
            }
        }
        if w != before {
            c.smart_shift = Some(w);
            e.mouse_state.lock().unwrap().smart_shift = Some(w);
        }
    }
    if let Some((mut hires, mut invert)) = s.wheel {
        if ui.checkbox(&mut hires, "Smooth scrolling").changed() {
            c.hires = Some(hires);
        }
        hint(ui, "Turn this off if pages scroll too fast.");
        if ui.checkbox(&mut invert, "Reverse the scroll wheel").changed() {
            c.invert = Some(invert);
        }
    }
    if let Some(mut t) = s.thumb_invert {
        if ui.checkbox(&mut t, "Reverse the thumb wheel").changed() {
            c.thumb_invert = Some(t);
        }
    }
}

fn haptics(ui: &mut Ui, s: &State, c: &mut MouseConfig, e: &Engines) {
    let Some(h) = &s.haptic else {
        ui.label("This mouse has no haptic motor.");
        return;
    };
    title(ui, "Vibration");
    let mut level = None;
    if h.four_levels {
        ui.horizontal(|ui| {
            for (v, n) in [(0, "Off"), (25, "Low"), (50, "Medium"), (75, "High"), (100, "Maximum")] {
                if ui.selectable_label(h.level == v, n).clicked() {
                    level = Some(v);
                }
            }
        });
    } else {
        level = slider(ui, "Strength", h.level as f32, 0.0..=100.0, 1.0, 0, "%").map(|v| v as u8);
    }
    if let Some(v) = level {
        c.haptic = Some(v);
        if let Some(x) = &mut e.mouse_state.lock().unwrap().haptic {
            x.level = v;
        }
    }
    if let Some(f) = s.force {
        ui.add_space(16.0);
        title(ui, "Thumb pad");
        let span = (f.max - f.min).max(1) as f32;
        let pct = (f.current.saturating_sub(f.min)) as f32 / span * 100.0;
        if let Some(v) = slider(ui, "Press force", pct.round(), 0.0..=100.0, 1.0, 0, "%") {
            let v = f.min + (v / 100.0 * span) as u16;
            c.force = Some(v);
            if let Some(x) = &mut e.mouse_state.lock().unwrap().force {
                x.current = v;
            }
        }
        if f.current != f.default && ui.button("Use factory force").clicked() {
            c.force = Some(f.default);
        }
    }
    ui.add_space(16.0);
    title(ui, "Try a pattern");
    ui.add_enabled_ui(h.level > 0, |ui| {
        ui.horizontal_wrapped(|ui| {
            for (id, name) in WAVEFORMS.iter().filter(|(id, _)| h.waveforms >> id & 1 != 0) {
                if ui.button(*name).clicked() {
                    let _ = e.mouse.send(Cmd::PlayHaptic(*id));
                }
            }
        });
    });
}
