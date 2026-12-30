//! Slate and two-tone grey from the K2 HE's keycaps; amber always means travel depth.

use eframe::egui::{self, *};

pub const DESK: Color32 = Color32::from_rgb(0xDD, 0xE2, 0xE5);
pub const CAP: Color32 = Color32::from_rgb(0xF2, 0xF4, 0xF5);
pub const CAP_DARK: Color32 = Color32::from_rgb(0xC3, 0xCC, 0xD2);
pub const SLATE: Color32 = Color32::from_rgb(0x27, 0x34, 0x3F);
pub const SLATE_UP: Color32 = Color32::from_rgb(0x3A, 0x4A, 0x57);
pub const ON_SLATE: Color32 = Color32::from_rgb(0xB4, 0xC1, 0xCA);
pub const INK: Color32 = Color32::from_rgb(0x1C, 0x26, 0x2E);
pub const MUTED: Color32 = Color32::from_rgb(0x4F, 0x5E, 0x69);
pub const AMBER: Color32 = Color32::from_rgb(0xD9, 0x82, 0x1B);
pub const AMBER_LIGHT: Color32 = Color32::from_rgb(0xF3, 0xB4, 0x5F);
pub const AMBER_PALE: Color32 = Color32::from_rgb(0xF6, 0xDF, 0xB9);
pub const TEAL: Color32 = Color32::from_rgb(0x12, 0x76, 0x70);

pub fn display() -> FontFamily {
    FontFamily::Name("display".into())
}

pub fn install(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let dir = std::env::var("WINDIR").unwrap_or_default() + "\\Fonts\\";
    let mut add = |name: &str, file: &str| -> bool {
        let Ok(bytes) = std::fs::read(format!("{dir}{file}")) else { return false };
        fonts.font_data.insert(name.into(), std::sync::Arc::new(FontData::from_owned(bytes)));
        true
    };
    let body = add("body", "segoeui.ttf");
    let head = add("head", "bahnschrift.ttf");
    let base = fonts.families[&FontFamily::Proportional].clone();
    let with = |on: bool, name: &str| -> Vec<String> { on.then(|| name.to_string()).into_iter().chain(base.clone()).collect() };
    let display_list = if head { with(true, "head") } else { with(body, "body") };
    fonts.families.insert(FontFamily::Proportional, with(body, "body"));
    fonts.families.insert(display(), display_list);
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Light);

    ctx.style_mut(|s| {
        s.text_styles.insert(TextStyle::Body, FontId::proportional(14.5));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(14.5));
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(11.0, 5.0);
        s.spacing.slider_width = 230.0;
        s.spacing.interact_size.y = 26.0;
        s.spacing.combo_width = 190.0;
        let v = &mut s.visuals;
        v.panel_fill = DESK;
        v.window_fill = CAP;
        v.extreme_bg_color = Color32::WHITE;
        v.slider_trailing_fill = true;
        v.selection.bg_fill = TEAL;
        v.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
        let w = &mut v.widgets;
        w.inactive.weak_bg_fill = CAP;
        w.inactive.bg_fill = CAP_DARK;
        w.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0x87, 0x98, 0xA3));
        w.hovered.weak_bg_fill = Color32::WHITE;
        w.hovered.bg_stroke = Stroke::new(1.0_f32, TEAL);
        w.active.weak_bg_fill = CAP_DARK;
        w.active.bg_stroke = Stroke::new(1.5_f32, TEAL);
        w.open.weak_bg_fill = Color32::WHITE;
        w.noninteractive.fg_stroke.color = INK;
        for x in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
            x.corner_radius = CornerRadius::same(5);
            x.fg_stroke.color = INK;
        }
    });
}
