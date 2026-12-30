//! Window: device rail on the left, the chosen device on the right.

mod keyboard;
mod lighting;
mod menus;
mod mouse;
pub mod theme;

use crate::config::Config;
use crate::{keyboard as kb, mouse as ms};
use eframe::egui::*;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use theme::*;

/// Both device threads, as seen from the window and the tray.
pub struct Engines {
    pub mouse: Sender<ms::Cmd>,
    pub mouse_state: Arc<Mutex<ms::State>>,
    pub keyboard: Sender<kb::Cmd>,
    pub keyboard_state: Arc<Mutex<kb::State>>,
    pub threads: Mutex<Vec<std::thread::JoinHandle<()>>>,
}

impl Engines {
    /// Save pending changes and give the buttons back to the mouse.
    pub fn stop(&self) {
        let _ = self.mouse.send(ms::Cmd::Quit);
        let _ = self.keyboard.send(kb::Cmd::Quit);
        let end = Instant::now() + Duration::from_secs(3);
        let threads = std::mem::take(&mut *self.threads.lock().unwrap());
        while Instant::now() < end && !threads.iter().all(|t| t.is_finished()) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    Mouse,
    Keyboard,
    Settings,
}

pub struct App {
    engines: Arc<Engines>,
    config: Config,
    save_error: Option<String>,
    page: Page,
    mouse: mouse::View,
    keyboard: keyboard::View,
    options_plus: bool,
    checked_at: Option<Instant>,
    autostart: bool,
    start_hidden: bool,
    demo: bool,
    frames: u32,
    mouse_changed: bool,
    lighting_changed: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext, engines: Arc<Engines>, config: Config, page: Page, tab: usize, start_hidden: bool, demo: bool) -> Self {
        theme::install(&cc.egui_ctx);
        Self {
            engines,
            config,
            save_error: None,
            page,
            mouse: mouse::View::new(tab),
            keyboard: keyboard::View::new(tab),
            options_plus: false,
            checked_at: None,
            #[cfg(windows)]
            autostart: crate::win::autostart(),
            #[cfg(not(windows))]
            autostart: false,
            start_hidden,
            demo,
            frames: 0,
            mouse_changed: false,
            lighting_changed: false,
        }
    }

    fn save(&mut self) {
        if self.demo {
            return; // never touch the real settings
        }
        self.save_error = self.config.save().err().map(|e| format!("Settings not saved: {e}"));
    }

    /// Apply and store what was edited, once typing or dragging is over.
    fn flush(&mut self) {
        let mouse = std::mem::take(&mut self.mouse_changed);
        if mouse {
            let _ = self.engines.mouse.send(ms::Cmd::Apply(Box::new(self.config.mouse.clone())));
        }
        if std::mem::take(&mut self.lighting_changed) || mouse {
            self.save();
        }
    }

    fn rail(&mut self, ui: &mut Ui, m: &ms::State, k: &kb::State) {
        ui.add_space(18.0);
        let mouse_line = if m.connected { m.link.to_string() } else { "Not connected".into() };
        if device_entry(ui, self.page == Page::Mouse, "MX Master 4", &mouse_line, m.connected, m.battery) {
            self.page = Page::Mouse;
        }
        let kb_line = if k.connected { "USB cable" } else { "Not connected" };
        if device_entry(ui, self.page == Page::Keyboard, "Keychron K2 HE", kb_line, k.connected, None) {
            self.page = Page::Keyboard;
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(14.0);
            if device_entry(ui, self.page == Page::Settings, "App settings", "", true, None) {
                self.page = Page::Settings;
            }
        });
    }

    fn settings(&mut self, ui: &mut Ui) {
        heading(ui, "App settings");
        ui.add_space(12.0);
        if ui.checkbox(&mut self.config.close_to_tray, "Keep running in the tray when the window is closed").changed() {
            self.save();
        }
        hint(ui, "Custom mouse buttons work only while DeskTuner is running.");
        ui.add_space(10.0);
        ui.add_enabled_ui(cfg!(windows), |ui| {
            if ui.checkbox(&mut self.autostart, "Start with Windows").changed() {
                #[cfg(windows)]
                if let Err(e) = crate::win::set_autostart(self.autostart) {
                    self.save_error = Some(format!("Could not change startup: {e}"));
                    self.autostart = crate::win::autostart();
                }
            }
        });
        ui.add_space(18.0);
        ui.label(format!("Settings folder: {}", crate::config::dir().display()));
        ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.frames = self.frames.saturating_add(1);
        #[cfg(windows)]
        if self.start_hidden && self.frames == 2 {
            crate::win::hide_window();
            self.start_hidden = false;
        }
        if self.start_hidden {
            ctx.request_repaint();
        }
        if ctx.input(|i| i.viewport().close_requested()) && self.config.close_to_tray && cfg!(windows) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            #[cfg(windows)]
            crate::win::hide_window();
        }
        if self.checked_at.is_none_or(|t| t.elapsed() > Duration::from_secs(10)) {
            self.checked_at = Some(Instant::now());
            #[cfg(windows)]
            {
                self.options_plus = crate::win::options_plus_running();
            }
        }

        let m = self.engines.mouse_state.lock().unwrap().clone();
        let k = self.engines.keyboard_state.lock().unwrap().clone();

        SidePanel::left("rail")
            .exact_width(208.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(SLATE).inner_margin(Margin::symmetric(10, 0)))
            .show(ctx, |ui| self.rail(ui, &m, &k));

        CentralPanel::default().frame(Frame::new().fill(DESK).inner_margin(Margin::symmetric(26, 20))).show(ctx, |ui| {
            if let Some(e) = &self.save_error {
                banner(ui, e);
            }
            match self.page {
                Page::Mouse => {
                    if self.options_plus {
                        banner(ui, "Logi Options+ is running and changes the same settings. Quit it, or uninstall it, so the two do not fight.");
                    }
                    let before = self.config.mouse.clone();
                    self.mouse.show(ui, &m, &mut self.config.mouse, &self.engines);
                    self.mouse_changed |= before != self.config.mouse;
                }
                Page::Keyboard => {
                    let before = self.config.lighting.clone();
                    self.keyboard.show(ui, &k, &self.engines, &mut self.config.lighting);
                    if before != self.config.lighting {
                        // Shown at once; stored when the slider is let go.
                        let _ = self.engines.keyboard.send(kb::Cmd::Stack(Box::new(self.config.lighting.clone())));
                        self.lighting_changed = true;
                    }
                }
                Page::Settings => self.settings(ui),
            }
            if self.page != Page::Keyboard {
                self.keyboard.watch(None, &self.engines);
            }
        });
        let busy = ctx.input(|i| i.pointer.any_down()) || ctx.wants_keyboard_input();
        if !busy || ctx.input(|i| i.viewport().close_requested()) {
            self.flush();
        }
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.flush();
        self.engines.stop();
    }
}

fn device_entry(ui: &mut Ui, on: bool, name: &str, line: &str, connected: bool, battery: Option<(u8, bool)>) -> bool {
    let height = if line.is_empty() { 38.0 } else { 58.0 };
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    r.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, on, name));
    let p = ui.painter();
    if on || r.hovered() || r.has_focus() {
        p.rect_filled(rect, 7.0, if on { SLATE_UP } else { SLATE_UP.gamma_multiply(0.5) });
    }
    if r.has_focus() {
        p.rect_stroke(rect, 7.0, Stroke::new(1.5_f32, AMBER), StrokeKind::Inside);
    }
    let x = rect.left() + 12.0;
    let ink = if connected { Color32::WHITE } else { ON_SLATE };
    if line.is_empty() {
        p.text(pos2(x, rect.center().y), Align2::LEFT_CENTER, name, FontId::new(14.5, FontFamily::Proportional), ink);
    } else {
        p.text(pos2(x, rect.top() + 19.0), Align2::LEFT_CENTER, name, FontId::new(15.5, display()), ink);
        p.text(pos2(x, rect.top() + 39.0), Align2::LEFT_CENTER, line, FontId::proportional(12.5), ON_SLATE);
    }
    if let Some((pct, charging)) = battery {
        let text = if charging { format!("{pct}% charging") } else { format!("{pct}%") };
        let color = if pct <= 15 && !charging { AMBER_LIGHT } else { ON_SLATE };
        p.text(pos2(rect.right() - 12.0, rect.top() + 39.0), Align2::RIGHT_CENTER, text, FontId::proportional(12.5), color);
    }
    ui.add_space(4.0);
    r.clicked()
}

pub fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(FontId::new(25.0, display())).color(INK));
}

pub fn title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(FontId::new(16.5, display())).color(INK));
}

pub fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(13.0).color(MUTED));
}

pub fn banner(ui: &mut Ui, text: &str) {
    Frame::new().fill(AMBER_PALE).corner_radius(6).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(text).color(INK));
    });
    ui.add_space(10.0);
}

pub fn tabs(ui: &mut Ui, current: &mut usize, names: &[&str]) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 22.0;
        for (i, n) in names.iter().enumerate() {
            let on = *current == i;
            let text = RichText::new(*n).size(15.0).color(if on { INK } else { MUTED });
            let r = ui.add(Label::new(text).selectable(false).sense(Sense::click())).on_hover_cursor(CursorIcon::PointingHand);
            r.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, on, *n));
            if on || r.has_focus() {
                let y = r.rect.bottom() + 5.0;
                ui.painter().hline(r.rect.x_range(), y, Stroke::new(2.5_f32, if on { TEAL } else { MUTED }));
            }
            if r.clicked() {
                *current = i;
            }
        }
    });
    ui.add_space(20.0);
}

/// A label of fixed width, so the controls beside it line up.
pub fn cell(ui: &mut Ui, width: f32, text: impl Into<WidgetText>) {
    ui.allocate_ui_with_layout(vec2(width, 24.0), Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_width(width);
        ui.label(text);
    });
}

/// A slider that reports a value once the person lets go, so devices are not flooded.
pub fn slider(ui: &mut Ui, label: &str, current: f32, range: std::ops::RangeInclusive<f32>, step: f32, decimals: usize, suffix: &str) -> Option<f32> {
    let id = ui.id().with(label);
    let mut v = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(current);
    let r = ui
        .horizontal(|ui| {
            cell(ui, 150.0, label);
            ui.add(Slider::new(&mut v, range).step_by(step as f64).fixed_decimals(decimals).suffix(suffix))
        })
        .inner;
    if r.dragged() {
        ui.data_mut(|d| d.insert_temp(id, v));
        return None;
    }
    ui.data_mut(|d| d.remove::<f32>(id));
    ((r.drag_stopped() || r.changed()) && (v - current).abs() > step / 4.0).then_some(v)
}
