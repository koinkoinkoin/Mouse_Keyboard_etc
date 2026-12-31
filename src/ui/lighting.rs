//! Lighting tab: the keyboard's own effects, or layers blended by DeskTuner.

use super::{cell, hint, slider, theme::*, title, Engines};
use crate::k2he::*;
use crate::keyboard::{Cmd, Layered, State};
use crate::layout::Key;
use crate::stack::{Kind, Layer, Led, Renderer, Stack};
use eframe::egui::*;
use std::time::{Duration, Instant};

pub struct Panel {
    start: Instant,
    preview: Renderer,
    busy_until: Instant,
}

impl Default for Panel {
    fn default() -> Self {
        Self { start: Instant::now(), preview: Renderer::default(), busy_until: Instant::now() }
    }
}

fn color(h: u8, s: u8) -> Color32 {
    ecolor::Hsva::new(h as f32 / 255.0, s as f32 / 255.0, 1.0, 1.0).into()
}

fn swatch(ui: &mut Ui, c: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(34.0, 18.0), Sense::hover());
    ui.painter().rect_filled(r, 4.0, c);
}

/// A slider that takes effect while it moves.
fn live<T: emath::Numeric>(ui: &mut Ui, label: &str, v: &mut T, range: std::ops::RangeInclusive<T>, suffix: &str, show: Option<Color32>) {
    ui.horizontal(|ui| {
        cell(ui, 90.0, label);
        ui.add(Slider::new(v, range).suffix(suffix));
        if let Some(c) = show {
            swatch(ui, c);
        }
    });
}

fn of(h: u16, s: u8) -> Color32 {
    let (h, s) = crate::stack::hs(h, s);
    color(h, s)
}

impl Panel {
    pub fn show(&mut self, ui: &mut Ui, s: &State, keys: &[Key], e: &Engines, stack: &mut Stack) {
        ui.horizontal(|ui| {
            if ui.selectable_label(!stack.enabled, "Keyboard effect").clicked() {
                stack.enabled = false;
            }
            if ui.add_enabled(s.per_key, SelectableLabel::new(stack.enabled, "Layered effects")).clicked() {
                stack.enabled = true;
            }
        });
        if !s.per_key {
            hint(ui, "Layered effects need a Keychron firmware with per-key colors, which this keyboard does not have. Make a backup in the last tab, then update the firmware at launcher.keychron.com.");
        }
        ui.add_space(12.0);
        let mut l = s.light;
        let pct = |v: u8| (v as f32 / 2.55).round();
        let raw = |v: f32| (v * 2.55).round() as u8;
        if let Some(v) = slider(ui, "Brightness", pct(l.brightness), 0.0..=100.0, 1.0, 0, "%") {
            l.brightness = raw(v);
        }
        if !(stack.enabled && s.per_key) {
            onboard(ui, &mut l, s.per_key);
        }
        if l != s.light {
            e.keyboard_state.lock().unwrap().light = l;
            let _ = e.keyboard.send(Cmd::Light(l));
        }
        if stack.enabled && s.per_key {
            self.layers(ui, s, keys, e, stack);
        }
    }

    fn layers(&mut self, ui: &mut Ui, s: &State, keys: &[Key], e: &Engines, stack: &mut Stack) {
        if s.layered == Layered::Paused {
            ui.horizontal(|ui| {
                ui.label("Paused, because another effect was chosen on the keyboard.");
                if ui.button("Resume").clicked() {
                    let _ = e.keyboard.send(Cmd::Stack(Box::new(stack.clone())));
                }
            });
        }
        self.preview(ui, keys, &stack.layers);
        hint(ui, "Move the pointer over the drawing to see it move, and click a key to try the reactive layers.");
        ui.add_space(12.0);

        let mut up = None;
        let mut remove = None;
        let n = stack.layers.len();
        // The top layer comes first, as it covers the others.
        for i in (0..n).rev() {
            let layer = &mut stack.layers[i];
            ui.push_id(i, |ui| {
                ui.horizontal(|ui| {
                    title(ui, if layer.kind.reactive() { "Reactive" } else { "Background" });
                    ComboBox::from_id_salt("kind").height(420.0).selected_text(layer.kind.name()).show_ui(ui, |ui| {
                        for (k, name) in if layer.kind.reactive() { Kind::REACTIVE } else { Kind::BACKGROUND } {
                            ui.selectable_value(&mut layer.kind, *k, *name);
                        }
                    });
                    if ui.add_enabled(i + 1 < n, Button::new("Move up")).clicked() {
                        up = Some(i);
                    }
                    if ui.add_enabled(i > 0, Button::new("Move down")).clicked() {
                        up = Some(i - 1);
                    }
                    if ui.button("Remove").clicked() {
                        remove = Some(i);
                    }
                });
                if layer.kind.uses_color() {
                    let c = of(layer.hue, layer.sat);
                    live(ui, "Hue", &mut layer.hue, 0..=360, "°", Some(c));
                    if layer.kind == Kind::TwoColors {
                        let c = of(layer.hue2, layer.sat);
                        live(ui, "Second hue", &mut layer.hue2, 0..=360, "°", Some(c));
                    }
                }
                live(ui, "Saturation", &mut layer.sat, 0..=100, "%", None);
                if !matches!(layer.kind, Kind::Solid | Kind::TwoColors) {
                    live(ui, "Speed", &mut layer.speed, 1..=100, "%", None);
                }
                if i > 0 {
                    live(ui, "Strength", &mut layer.strength, 0..=100, "%", None);
                }
            });
            ui.add_space(12.0);
        }
        if let Some(i) = up {
            stack.layers.swap(i, i + 1);
        }
        if let Some(i) = remove {
            stack.layers.remove(i);
        }
        ui.horizontal(|ui| {
            let room = stack.layers.len() < 6;
            if ui.add_enabled(room, Button::new("Add a reactive layer")).clicked() {
                stack.layers.push(Layer::new(Kind::KeyFade));
            }
            if ui.add_enabled(room, Button::new("Add a background layer")).clicked() {
                // Above the other backgrounds, below what reacts to keys; half strength keeps both visible.
                let at = stack.layers.iter().position(|l| l.kind.reactive()).unwrap_or(stack.layers.len());
                stack.layers.insert(at, Layer { strength: 50, ..Layer::new(Kind::Solid) });
            }
        });
        ui.add_space(14.0);

        title(ui, "Caps Lock light");
        let mut own = stack.caps.is_some();
        if ui.checkbox(&mut own, "Choose its color").changed() {
            stack.caps = own.then_some((0, 100));
        }
        if let Some((h, sat)) = &mut stack.caps {
            let c = of(*h, *sat);
            live(ui, "Hue", h, 0..=360, "°", Some(c));
            live(ui, "Saturation", sat, 0..=100, "%", None);
        }
        hint(ui, "The keyboard draws this light itself, above every layer.");
        ui.add_space(14.0);
        hint(ui, "Layers run while DeskTuner is open or in the tray and the USB cable is connected. Otherwise the keyboard uses its own effect. All keys share one brightness, so a layer changes color, not intensity.");
    }

    fn preview(&mut self, ui: &mut Ui, keys: &[Key], layers: &[Layer]) {
        let u = 36.0;
        let w = keys.iter().map(|k| k.2 + k.4).fold(0.0, f32::max);
        let h = keys.iter().map(|k| k.3 + k.5).fold(0.0, f32::max);
        let (rect, r) = ui.allocate_exact_size(vec2(w * u + 12.0, h * u + 12.0), Sense::click_and_drag());
        let origin = rect.min + vec2(6.0, 6.0);
        let cap = |k: &Key| Rect::from_min_size(origin + vec2(k.2, k.3) * u, vec2(k.4, k.5) * u).shrink(1.5);
        let mut down = [0u16; ROWS];
        if let Some(k) = r.interact_pointer_pos().filter(|_| r.is_pointer_button_down_on()).and_then(|p| keys.iter().find(|k| cap(k).contains(p))) {
            down[k.0 as usize] |= 1 << k.1;
        }
        let t = self.start.elapsed().as_secs_f32();
        self.preview.keys(down, t);
        let leds: Vec<Led> = keys.iter().map(|k| Led { key: (k.0, k.1), x: k.2 + k.4 / 2.0, y: k.3 + k.5 / 2.0 }).collect();
        ui.painter().rect_filled(rect, 8.0, SLATE);
        for (k, c) in keys.iter().zip(self.preview.render(layers, &leds, t)) {
            ui.painter().rect_filled(cap(k), 4.0, color(c.0, c.1));
        }
        // At the screen's own pace, and only under the pointer: a steady trickle of frames
        // makes some variable refresh rate screens flicker.
        if ui.rect_contains_pointer(rect) || self.busy_until > Instant::now() {
            if ui.rect_contains_pointer(rect) {
                self.busy_until = Instant::now() + Duration::from_secs(1);
            }
            ui.ctx().request_repaint();
        }
    }
}

fn onboard(ui: &mut Ui, l: &mut Light, per_key: bool) {
    ui.horizontal(|ui| {
        cell(ui, 150.0, "Effect");
        ComboBox::from_id_salt("effect").height(420.0).selected_text(*EFFECTS.get(l.effect as usize).unwrap_or(&"Other")).show_ui(ui, |ui| {
            for (i, n) in EFFECTS.iter().enumerate().filter(|(i, _)| per_key || *i < PER_KEY_EFFECT as usize) {
                ui.selectable_value(&mut l.effect, i as u8, *n);
            }
        });
    });
    let pct = |v: u8| (v as f32 / 2.55).round();
    let raw = |v: f32| (v * 2.55).round() as u8;
    if l.effect > 1 && l.effect != PER_KEY_EFFECT {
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
        ui.horizontal(|ui| {
            ui.add_space(158.0);
            let (r, _) = ui.allocate_exact_size(vec2(230.0, 22.0), Sense::hover());
            ui.painter().rect_filled(r, 5.0, color(l.hue, l.sat));
        });
    }
}
