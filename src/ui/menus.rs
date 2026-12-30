//! Editor for the radial menus.

use super::mouse::action_editor;
use super::{cell, hint, title};
use crate::actions::Action;
use crate::config::MouseConfig;
use crate::mouse::{button_name, State};
use crate::ring::{item_at, Item, Menu, Painter, MAX_ITEMS, MIN_ITEMS, SIZE};
use eframe::egui::*;

#[derive(Default)]
pub struct Editor {
    menu: usize,
    item: usize,
    confirm_delete: bool,
    painter: Option<Painter>,
    shown: Option<(Vec<Menu>, usize, usize, f32, TextureHandle)>,
}

impl Editor {
    pub fn show(&mut self, ui: &mut Ui, s: &State, c: &mut MouseConfig) {
        ui.horizontal_wrapped(|ui| {
            for (i, m) in c.menus.iter().enumerate() {
                let name = if m.name.is_empty() { "Unnamed" } else { &m.name };
                if ui.selectable_label(self.menu == i, name).clicked() {
                    (self.menu, self.item, self.confirm_delete) = (i, 0, false);
                }
            }
            if ui.button("Add a menu").clicked() {
                let id = c.menus.iter().map(|m| m.id).max().unwrap_or(0) + 1;
                c.menus.push(Menu::starter(id, &format!("Menu {id}")));
                (self.menu, self.item, self.confirm_delete) = (c.menus.len() - 1, 0, false);
            }
        });
        ui.add_space(10.0);
        self.menu = self.menu.min(c.menus.len().saturating_sub(1));
        if c.menus.is_empty() {
            hint(ui, "A radial menu opens around the pointer when you press a mouse button.");
            return;
        }
        ui.horizontal_top(|ui| {
            self.preview(ui, &c.menus);
            ui.add_space(24.0);
            ui.vertical(|ui| self.fields(ui, s, c));
        });
    }

    /// The menu exactly as it will appear; clicking an item selects it.
    fn preview(&mut self, ui: &mut Ui, menus: &[Menu]) {
        let m = &menus[self.menu];
        self.item = self.item.min(m.items.len().saturating_sub(1));
        let scale = ui.ctx().pixels_per_point();
        if !self.shown.as_ref().is_some_and(|x| x.0 == menus && (x.1, x.2, x.3) == (self.menu, self.item, scale)) {
            let map = self.painter.get_or_insert_with(Painter::new).draw(m, menus, Some(self.item), scale);
            let image = ColorImage::from_rgba_premultiplied([map.width() as usize, map.height() as usize], map.data());
            let texture = ui.ctx().load_texture("ring", image, TextureOptions::LINEAR);
            self.shown = Some((menus.to_vec(), self.menu, self.item, scale, texture));
        }
        let texture = &self.shown.as_ref().unwrap().4;
        let r = ui.add(Image::new((texture.id(), vec2(SIZE, SIZE))).sense(Sense::click()));
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Image, true, "Menu preview. Click an item to edit it."));
        if let Some(p) = r.interact_pointer_pos().filter(|_| r.clicked()) {
            let d = p - r.rect.center();
            if let Some(i) = item_at(d.x, d.y, m.items.len()) {
                self.item = i;
            }
        }
    }

    fn fields(&mut self, ui: &mut Ui, s: &State, c: &mut MouseConfig) {
        let names: Vec<(u32, String)> = c.menus.iter().map(|m| (m.id, m.name.clone())).collect();
        let id = c.menus[self.menu].id;
        ui.horizontal(|ui| {
            cell(ui, 90.0, "Name");
            ui.add(TextEdit::singleline(&mut c.menus[self.menu].name).desired_width(200.0).char_limit(24));
        });
        ui.horizontal(|ui| {
            cell(ui, 90.0, "Opens with");
            let mine: Vec<String> = c.buttons.iter().filter(|b| *b.1 == Action::Ring(id)).map(|b| button_name(*b.0).to_string()).collect();
            let text = if mine.is_empty() { "No button yet".into() } else { mine.join(", ") };
            ComboBox::from_id_salt("opens").width(214.0).selected_text(text).show_ui(ui, |ui| {
                for b in s.buttons.iter().filter(|b| b.divertable) {
                    let on = c.buttons.get(&b.cid) == Some(&Action::Ring(id));
                    if ui.selectable_label(on, button_name(b.cid)).clicked() {
                        c.buttons.values_mut().filter(|a| **a == Action::Ring(id)).for_each(|a| *a = Action::Native);
                        if !on {
                            c.buttons.insert(b.cid, Action::Ring(id));
                        }
                    }
                }
            });
        });
        ui.horizontal(|ui| {
            cell(ui, 90.0, "Only in");
            ui.add(TextEdit::singleline(&mut c.menus[self.menu].apps).hint_text("photoshop.exe, code.exe").desired_width(200.0));
        });
        hint(ui, "With program names here, this menu replaces the others while one of those programs is in front.");
        ui.add_space(14.0);

        let i = self.item;
        let items = &mut c.menus[self.menu].items;
        title(ui, &format!("Item {} of {}", i + 1, items.len()));
        if let Some(item) = items.get_mut(i) {
            ui.push_id((id, i), |ui| {
                ui.horizontal_top(|ui| {
                    cell(ui, 90.0, "Action");
                    ui.vertical(|ui| action_editor(ui, "item", &mut item.action, false, &names));
                });
                ui.horizontal(|ui| {
                    cell(ui, 90.0, "Label");
                    ui.add(TextEdit::singleline(&mut item.label).hint_text("Same as the action").desired_width(200.0).char_limit(40));
                });
            });
        }
        ui.horizontal(|ui| {
            let n = items.len();
            if ui.add_enabled(n > 1, Button::new("Move back")).clicked() {
                self.item = (i + n - 1) % n;
                items.swap(i, self.item);
            }
            if ui.add_enabled(n > 1, Button::new("Move forward")).clicked() {
                self.item = (i + 1) % n;
                items.swap(i, self.item);
            }
            if ui.add_enabled(n > MIN_ITEMS, Button::new("Remove")).clicked() {
                items.remove(i);
            }
            if ui.add_enabled(n < MAX_ITEMS, Button::new("Add an item")).clicked() {
                self.item = (i + 1).min(n);
                items.insert(self.item, Item::default());
            }
        });
        ui.add_space(14.0);
        if s.haptic.is_some() {
            ui.checkbox(&mut c.haptic_menu, "Tap back when the pointer reaches another item");
        }
        hint(ui, "Hold the button, move towards an item and let go. Or press once, then click an item. Esc closes the menu.");
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if !self.confirm_delete {
                self.confirm_delete = ui.button("Delete this menu").clicked();
                return;
            }
            if ui.button("Delete it").clicked() {
                c.menus.remove(self.menu);
                c.buttons.values_mut().filter(|a| **a == Action::Ring(id)).for_each(|a| *a = Action::Native);
                let all = c.menus.iter_mut().flat_map(|m| &mut m.items);
                all.filter(|x| x.action == Action::Ring(id)).for_each(|x| x.action = Action::Nothing);
                (self.menu, self.item, self.confirm_delete) = (0, 0, false);
            }
            if ui.button("Cancel").clicked() {
                self.confirm_delete = false;
            }
        });
    }
}
