//! Effects library: play, rename, delete, edit (motion effects in the editor
//! dialog, static ones in Paint), and create new ones.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use adw::prelude::*;
use serde_json::Value;

use super::Ui;
use super::util::{confirm, effect_colors, effect_kind, flat_icon_button, icon, prompt, swatch};

pub struct EffectsPage {
    pub root: gtk::Box,
    list: gtk::ListBox,
    /// What the list was last built from: (active effect, effects).
    shown: RefCell<(String, Vec<Value>)>,
}

impl EffectsPage {
    pub fn new(weak: &Weak<Ui>) -> EffectsPage {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let search = gtk::SearchEntry::builder().placeholder_text("Search effects").hexpand(true).build();
        let new = gtk::Button::builder()
            .child(&adw::ButtonContent::builder().icon_name("list-add-symbolic").label("New effect").build())
            .tooltip_text("Design a motion effect")
            .build();
        new.add_css_class("suggested-action");
        let w = weak.clone();
        new.connect_clicked(move |_| {
            if let Some(ui) = w.upgrade() {
                ui.editor.open_new(&ui);
            }
        });
        let bar = gtk::Box::builder().spacing(6).build();
        bar.append(&search);
        bar.append(&new);
        root.append(
            &adw::Clamp::builder()
                .maximum_size(760)
                .child(&bar)
                .margin_top(12)
                .margin_bottom(6)
                .margin_start(12)
                .margin_end(12)
                .build(),
        );
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).valign(gtk::Align::Start).build();
        list.add_css_class("boxed-list");
        let s = search.clone();
        list.set_filter_func(move |row| {
            let q = s.text().trim().to_lowercase();
            q.is_empty() || row.downcast_ref::<adw::ActionRow>().is_some_and(|r| r.title().to_lowercase().contains(&q))
        });
        let l = list.clone();
        search.connect_search_changed(move |_| l.invalidate_filter());
        let w = weak.clone();
        list.connect_row_activated(move |_, row| {
            let (Some(ui), Some(row)) = (w.upgrade(), row.downcast_ref::<adw::ActionRow>()) else { return };
            let name = row.title().to_string();
            let n = name.clone();
            ui.run(
                move |ctx| ctx.nl()?.select_effect(&n),
                move |ui, _| {
                    ui.toast(&format!("Playing “{name}”"));
                    ui.refresh(false, false);
                },
            );
        });
        let clamp = adw::Clamp::builder()
            .maximum_size(760)
            .child(&list)
            .margin_top(6)
            .margin_bottom(24)
            .margin_start(12)
            .margin_end(12)
            .build();
        root.append(&gtk::ScrolledWindow::builder().vexpand(true).child(&clamp).build());
        EffectsPage { root, list, shown: RefCell::default() }
    }

    /// Rebuild the list if the effects or the active one changed.
    pub fn populate(&self, ui: &Rc<Ui>) {
        let current = ui.info.borrow()["effects"]["select"].as_str().unwrap_or_default().to_string();
        let state = (current.clone(), ui.effects.borrow().clone());
        if *self.shown.borrow() == state {
            return;
        }
        let mut effects = state.1.clone();
        *self.shown.borrow_mut() = state;
        self.list.remove_all();
        effects.sort_by_key(|e| e["animName"].as_str().unwrap_or_default().to_lowercase());
        for eff in effects {
            let name = eff["animName"].as_str().unwrap_or("?").to_string();
            let row = adw::ActionRow::builder()
                .title(&name)
                .subtitle(effect_kind(&eff, |u| ui.plugin_name(u)))
                .activatable(true)
                .use_markup(false)
                .build();
            row.add_prefix(&swatch(effect_colors(&eff), 64, 28));
            if name == current {
                row.add_suffix(
                    &gtk::Image::builder().icon_name("object-select-symbolic").tooltip_text("Active").build(),
                );
            }
            let w = Rc::downgrade(ui);
            match eff["animType"].as_str() {
                Some("plugin") => {
                    let b = flat_icon_button(icon(&["configure-symbolic", "emblem-system-symbolic"]), "Edit");
                    let e = eff.clone();
                    b.connect_clicked(move |_| {
                        if let Some(ui) = w.upgrade() {
                            ui.editor.open_edit(&ui, &e);
                        }
                    });
                    row.add_suffix(&b);
                }
                Some("static" | "custom") => {
                    let b = flat_icon_button("applications-graphics-symbolic", "Open in Paint");
                    let e = eff.clone();
                    b.connect_clicked(move |_| {
                        if let Some(ui) = w.upgrade() {
                            ui.paint_effect(&e);
                        }
                    });
                    row.add_suffix(&b);
                }
                _ => {}
            }
            let ren = flat_icon_button(icon(&["edit-rename-symbolic", "document-edit-symbolic"]), "Rename");
            let (w, n) = (Rc::downgrade(ui), name.clone());
            ren.connect_clicked(move |_| {
                let Some(ui) = w.upgrade() else { return };
                let (w, old) = (Rc::downgrade(&ui), n.clone());
                prompt(&ui.window, "Rename effect", &n, "", "Rename", move |new| {
                    let Some(ui) = w.upgrade() else { return };
                    if new != old {
                        let old = old.clone();
                        ui.run(move |ctx| ctx.nl()?.rename_effect(&old, &new), |ui, _| ui.refresh(true, false));
                    }
                });
            });
            row.add_suffix(&ren);
            let del = flat_icon_button("user-trash-symbolic", "Delete");
            let (w, n) = (Rc::downgrade(ui), name.clone());
            del.connect_clicked(move |_| {
                let Some(ui) = w.upgrade() else { return };
                let (w, n2) = (Rc::downgrade(&ui), n.clone());
                confirm(
                    &ui.window,
                    &format!("Delete “{n}”?"),
                    "This removes it from the controller.",
                    "Delete",
                    move || {
                        let Some(ui) = w.upgrade() else { return };
                        let (name, msg) = (n2.clone(), format!("Deleted “{n2}”"));
                        ui.run(
                            move |ctx| ctx.nl()?.delete_effect(&name),
                            move |ui, _| {
                                ui.toast(&msg);
                                ui.refresh(true, false);
                            },
                        );
                    },
                );
            });
            row.add_suffix(&del);
            self.list.append(&row);
        }
    }
}
