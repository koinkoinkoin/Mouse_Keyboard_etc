//! Radial menu: contents, pointer logic and drawing. The Windows overlay is in `ring_win.rs`.

use crate::actions::{Action, PRESETS};
use serde::{Deserialize, Serialize};
use tiny_skia::*;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    /// Empty: use the action's own name.
    pub label: String,
    pub action: Action,
}

impl Item {
    pub fn text(&self, menus: &[Menu]) -> String {
        if !self.label.is_empty() {
            return self.label.clone();
        }
        match &self.action {
            Action::Ring(id) => menus.iter().find(|m| m.id == *id).map_or("Missing menu".into(), |m| m.name.clone()),
            Action::Native | Action::Nothing => "Empty".into(),
            a => a.label(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Menu {
    pub id: u32,
    pub name: String,
    /// Program names, separated by commas, in which this menu replaces the one asked for.
    pub apps: String,
    pub items: Vec<Item>,
}

pub const MIN_ITEMS: usize = 2;
pub const MAX_ITEMS: usize = 12;

impl Menu {
    pub fn starter(id: u32, name: &str) -> Self {
        let items = ["Copy", "Paste", "Undo", "Screenshot", "Task view", "Show desktop", "Play or pause", "Mute sound"]
            .iter()
            .map(|n| Item { label: String::new(), action: PRESETS.iter().find(|p| p.0 == *n).unwrap().1.clone() })
            .collect();
        Self { id, name: name.into(), apps: String::new(), items }
    }

    fn wants(&self, exe: &str) -> bool {
        let base = |s: &str| s.trim().to_lowercase().trim_end_matches(".exe").to_string();
        let exe = base(exe);
        !exe.is_empty() && self.apps.split(',').any(|a| base(a) == exe)
    }
}

/// The menu to open: one made for the program in front, or else the one asked for.
pub fn choose<'a>(menus: &'a [Menu], id: u32, exe: &str) -> Option<&'a Menu> {
    menus.iter().find(|m| m.wants(exe)).or_else(|| menus.iter().find(|m| m.id == id)).filter(|m| !m.items.is_empty())
}

pub const INNER: f32 = 48.0;
pub const OUTER: f32 = 168.0;
pub const SIZE: f32 = 352.0;

/// Item under a point given relative to the center, unscaled. The first item is at the top.
/// Beyond the ring the direction still counts, so a quick flick is enough.
pub fn item_at(dx: f32, dy: f32, n: usize) -> Option<usize> {
    if n == 0 || dx.hypot(dy) < INNER {
        return None;
    }
    let step = std::f32::consts::TAU / n as f32;
    let a = dx.atan2(-dy) + step / 2.0;
    Some((a.rem_euclid(std::f32::consts::TAU) / step) as usize % n)
}

/// What the overlay must do next.
#[derive(Debug, PartialEq)]
pub enum Step {
    Stay,
    Close,
    Run(Action),
    /// Show another menu at the pointer.
    Open(u32),
}

pub struct Session {
    pub menu: Menu,
    pub hovered: Option<usize>,
    /// The mouse button that opened the menu is still down.
    held: bool,
}

impl Session {
    pub fn new(menu: Menu, held: bool) -> Self {
        Self { menu, hovered: None, held }
    }

    /// True when another item came under the pointer.
    pub fn moved(&mut self, dx: f32, dy: f32) -> bool {
        let h = item_at(dx, dy, self.menu.items.len());
        std::mem::replace(&mut self.hovered, h) != h
    }

    /// Letting go on an item runs it; letting go in the center leaves the menu open for a click.
    pub fn released(&mut self) -> Step {
        if !std::mem::take(&mut self.held) || self.hovered.is_none() {
            return Step::Stay;
        }
        self.pick()
    }

    pub fn clicked(&self, dx: f32, dy: f32) -> Step {
        if self.hovered.is_none() || dx.hypot(dy) > OUTER + 8.0 { Step::Close } else { self.pick() }
    }

    fn pick(&self) -> Step {
        match self.hovered.map(|i| &self.menu.items[i].action) {
            Some(Action::Ring(id)) => Step::Open(*id),
            None | Some(Action::Native | Action::Nothing) => Step::Close,
            Some(a) => Step::Run(a.clone()),
        }
    }
}

pub struct Painter {
    font: ab_glyph::FontVec,
}

impl Painter {
    pub fn new() -> Self {
        let dir = std::env::var("WINDIR").unwrap_or_default();
        let font = std::fs::read(format!("{dir}\\Fonts\\seguisb.ttf"))
            .ok()
            .and_then(|b| ab_glyph::FontVec::try_from_vec(b).ok())
            .or_else(|| ab_glyph::FontVec::try_from_vec(epaint_default_fonts::UBUNTU_LIGHT.to_vec()).ok())
            .expect("built-in font");
        Self { font }
    }

    /// Premultiplied RGBA, `SIZE * scale` pixels square.
    pub fn draw(&self, menu: &Menu, menus: &[Menu], hovered: Option<usize>, scale: f32) -> Pixmap {
        let px = (SIZE * scale).round().max(1.0) as u32;
        let mut map = Pixmap::new(px, px).expect("ring bitmap");
        let c = px as f32 / 2.0;
        let n = menu.items.len().max(1);
        let step = std::f32::consts::TAU / n as f32;
        let mut paint = Paint { anti_alias: true, ..Default::default() };
        // Almost invisible, so a click in a gap does not reach the window below.
        paint.set_color_rgba8(0, 0, 0, 3);
        if let Some(p) = PathBuilder::from_circle(c, c, OUTER * scale) {
            map.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
        }
        for i in 0..menu.items.len() {
            let mid = i as f32 * step;
            // The same gap in pixels at both radii.
            let gap = 2.0;
            let mut pb = PathBuilder::new();
            let steps = 40.max(240 / n);
            for (r, back) in [(OUTER, false), (INNER, true)] {
                let half = step / 2.0 - gap / r;
                for k in 0..=steps {
                    let f = k as f32 / steps as f32 * 2.0 - 1.0;
                    let a = mid + half * if back { -f } else { f };
                    let (x, y) = (c + a.sin() * r * scale, c - a.cos() * r * scale);
                    if k == 0 && !back { pb.move_to(x, y) } else { pb.line_to(x, y) }
                }
            }
            pb.close();
            let on = hovered == Some(i);
            if on { paint.set_color_rgba8(0x12, 0x76, 0x70, 250) } else { paint.set_color_rgba8(0x27, 0x34, 0x3F, 238) }
            if let Some(p) = pb.finish() {
                map.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
            }
            let r = (INNER + OUTER) / 2.0 + 4.0;
            let width = (2.0 * r * (step / 2.0).min(1.2).sin() - 14.0).clamp(34.0, 104.0);
            let at = (c + mid.sin() * r * scale, c - mid.cos() * r * scale);
            let color = if on { [255, 255, 255] } else { [0xE4, 0xEA, 0xEE] };
            self.text(&mut map, &menu.items[i].text(menus), at, width * scale, 13.5 * scale, color);
            if matches!(menu.items[i].action, Action::Ring(_)) {
                // A dot at the rim marks an item that opens another menu.
                let d = OUTER - 11.0;
                paint.set_color_rgba8(0xF3, 0xB4, 0x5F, 255);
                if let Some(p) = PathBuilder::from_circle(c + mid.sin() * d * scale, c - mid.cos() * d * scale, 3.0 * scale) {
                    map.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
                }
            }
        }
        paint.set_color_rgba8(0xF2, 0xF4, 0xF5, 245);
        if let Some(p) = PathBuilder::from_circle(c, c, (INNER - 6.0) * scale) {
            map.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
        }
        self.text(&mut map, &menu.name, (c, c), 72.0 * scale, 12.5 * scale, [0x1C, 0x26, 0x2E]);
        map
    }

    /// Centered text on at most three lines; shrinks when a word is too wide.
    fn text(&self, map: &mut Pixmap, text: &str, at: (f32, f32), width: f32, size: f32, color: [u8; 3]) {
        use ab_glyph::{Font, ScaleFont};
        let measure = |s: &str, size: f32| -> f32 {
            let f = self.font.as_scaled(size);
            s.chars().map(|ch| f.h_advance(f.glyph_id(ch))).sum()
        };
        let widest = text.split_whitespace().map(|w| measure(w, size)).fold(0.0, f32::max);
        let size = size * (width / widest.max(1.0)).clamp(0.72, 1.0);
        let mut lines: Vec<String> = Vec::new();
        for w in text.split_whitespace() {
            match lines.last_mut() {
                Some(l) if measure(&format!("{l} {w}"), size) <= width => {
                    l.push(' ');
                    l.push_str(w);
                }
                _ => lines.push(w.into()),
            }
        }
        lines.truncate(3);
        for l in &mut lines {
            if measure(l, size) > width {
                while l.chars().count() > 1 && measure(&format!("{l}…"), size) > width {
                    l.pop();
                }
                l.push('…');
            }
        }
        let f = self.font.as_scaled(size);
        let pitch = size * 1.12;
        let top = at.1 - pitch * lines.len() as f32 / 2.0;
        let (w, h) = (map.width() as i32, map.height() as i32);
        let data = map.data_mut();
        for (n, l) in lines.iter().enumerate() {
            let mut x = at.0 - measure(l, size) / 2.0;
            let y = top + pitch * n as f32 + (pitch - f.height()) / 2.0 + f.ascent();
            for ch in l.chars() {
                let g = f.glyph_id(ch).with_scale_and_position(size, ab_glyph::point(x, y));
                x += f.h_advance(g.id);
                let Some(o) = self.font.outline_glyph(g) else { continue };
                let b = o.px_bounds();
                o.draw(|gx, gy, cover| {
                    let (px, py) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                    if px >= 0 && py >= 0 && px < w && py < h {
                        let i = ((py * w + px) * 4) as usize;
                        let a = cover.clamp(0.0, 1.0);
                        for k in 0..4 {
                            let src = if k < 3 { color[k] as f32 } else { 255.0 };
                            data[i + k] = (src * a + data[i + k] as f32 * (1.0 - a)).round() as u8;
                        }
                    }
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directions_map_to_items() {
        assert_eq!(item_at(0.0, 0.0, 8), None);
        assert_eq!(item_at(0.0, -100.0, 8), Some(0));
        assert_eq!(item_at(100.0, 0.0, 8), Some(2));
        assert_eq!(item_at(0.0, 100.0, 8), Some(4));
        assert_eq!(item_at(-900.0, 0.0, 8), Some(6));
        assert_eq!(item_at(-10.0, -100.0, 8), Some(0));
    }

    #[test]
    fn flick_click_and_submenu() {
        let mut m = Menu::starter(1, "Main");
        m.items[2].action = Action::Ring(2);
        m.items[4].action = Action::Nothing;
        let copy = m.items[0].action.clone();
        // Hold, flick up, let go.
        let mut s = Session::new(m.clone(), true);
        assert!(s.moved(0.0, -90.0));
        assert!(!s.moved(5.0, -95.0));
        assert_eq!(s.released(), Step::Run(copy.clone()));
        // Tap, then click.
        let mut s = Session::new(m, true);
        assert_eq!(s.released(), Step::Stay);
        s.moved(0.0, -90.0);
        assert_eq!(s.released(), Step::Stay);
        assert_eq!(s.clicked(0.0, -90.0), Step::Run(copy));
        s.moved(90.0, 0.0);
        assert_eq!(s.clicked(90.0, 0.0), Step::Open(2));
        s.moved(0.0, 90.0);
        assert_eq!(s.clicked(0.0, 90.0), Step::Close);
        s.moved(500.0, 0.0);
        assert_eq!(s.clicked(500.0, 0.0), Step::Close);
    }

    #[test]
    fn program_specific_menu_wins() {
        let menus = [Menu::starter(1, "Main"), Menu { apps: "Photoshop.exe, code".into(), ..Menu::starter(2, "Edit") }];
        assert_eq!(choose(&menus, 1, "explorer.exe").unwrap().id, 1);
        assert_eq!(choose(&menus, 1, "Code.exe").unwrap().id, 2);
        assert_eq!(choose(&menus, 1, "").unwrap().id, 1);
        assert!(choose(&menus, 9, "x.exe").is_none());
    }
}
