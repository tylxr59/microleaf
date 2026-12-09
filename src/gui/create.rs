//! Design motion (plugin) effects: pick a motion, a palette and options.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use serde_json::{Value, json};

use super::Ui;
use super::paint::random_hue as paint_random_hue;
use super::util::{confirm, from_rgba, rgba};
use crate::colors::{Rgb, hsb_to_rgb, palette_rgb, rgb_to_hsb};
use crate::plugins::{self, OptionKind, PluginInfo};

enum OptWidget {
    Switch(adw::SwitchRow),
    Combo(adw::ComboRow, Vec<String>),
    Spin(adw::SpinRow, OptionKind),
}

impl OptWidget {
    fn widget(&self) -> gtk::Widget {
        match self {
            OptWidget::Switch(w) => w.clone().upcast(),
            OptWidget::Combo(w, _) => w.clone().upcast(),
            OptWidget::Spin(w, _) => w.clone().upcast(),
        }
    }

    fn value(&self) -> Value {
        match self {
            OptWidget::Switch(w) => json!(w.is_active()),
            OptWidget::Combo(w, choices) => json!(choices.get(w.selected() as usize).cloned().unwrap_or_default()),
            OptWidget::Spin(w, OptionKind::Float) => json!(w.value()),
            OptWidget::Spin(w, _) => json!(w.value().round() as i64),
        }
    }
}

pub struct CreatePage {
    pub root: adw::PreferencesPage,
    name: adw::EntryRow,
    plugin_row: adw::ComboRow,
    desc: gtk::Label,
    pal_box: gtk::FlowBox,
    opt_group: adw::PreferencesGroup,
    palette: Rc<RefCell<Vec<Rgb>>>,
    options: RefCell<Vec<(String, OptWidget)>>,
    plugin_list: RefCell<Vec<PluginInfo>>,
    /// Suppresses plugin-changed while the model is being replaced.
    loading: Cell<bool>,
}

impl CreatePage {
    pub fn new(weak: &Weak<Ui>) -> CreatePage {
        let root = adw::PreferencesPage::new();
        let g = adw::PreferencesGroup::builder().title("Effect").build();
        root.add(&g);
        let name = adw::EntryRow::builder().title("Name").text("My effect").build();
        g.add(&name);
        let plugin_row = adw::ComboRow::builder().title("Motion").model(&gtk::StringList::new(&[])).build();
        g.add(&plugin_row);
        let desc = gtk::Label::builder().wrap(true).xalign(0.0).margin_top(6).build();
        desc.add_css_class("dim-label");
        g.add(&desc);

        let pal_group =
            adw::PreferencesGroup::builder().title("Palette").description("Colors the motion cycles through.").build();
        root.add(&pal_group);
        let pal_box = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .max_children_per_line(12)
            .column_spacing(6)
            .row_spacing(6)
            .build();
        pal_group.add(&pal_box);
        let hb = gtk::Box::builder().spacing(6).margin_top(6).build();
        let add = gtk::Button::with_label("Add color");
        let shuffle = gtk::Button::with_label("Random palette");
        hb.append(&add);
        hb.append(&shuffle);
        pal_group.add(&hb);

        let opt_group = adw::PreferencesGroup::builder().title("Options").build();
        root.add(&opt_group);

        let actions = adw::PreferencesGroup::new();
        root.add(&actions);
        let bx = gtk::Box::builder().spacing(6).halign(gtk::Align::End).build();
        let prev = gtk::Button::with_label("Preview on panels");
        let save = gtk::Button::with_label("Save effect");
        save.add_css_class("suggested-action");
        bx.append(&prev);
        bx.append(&save);
        actions.add(&bx);

        let w = weak.clone();
        plugin_row.connect_selected_notify(move |_| {
            if let Some(ui) = w.upgrade()
                && !ui.create.loading.get()
            {
                ui.create.plugin_changed(None);
            }
        });
        let w = weak.clone();
        add.connect_clicked(move |_| {
            if let Some(ui) = w.upgrade() {
                ui.create.palette.borrow_mut().push(hsb_to_rgb(paint_random_hue(), 100.0, 100.0));
                ui.create.render_palette(&ui);
            }
        });
        let w = weak.clone();
        shuffle.connect_clicked(move |_| {
            if let Some(ui) = w.upgrade() {
                let n = ui.create.palette.borrow().len().max(3);
                let base = paint_random_hue();
                let spread = [30.0, 60.0, 120.0, 360.0 / n as f64][(base as usize) % 4];
                *ui.create.palette.borrow_mut() =
                    (0..n).map(|i| hsb_to_rgb(base + i as f64 * spread, 100.0, 100.0)).collect();
                ui.create.render_palette(&ui);
            }
        });
        let w = weak.clone();
        prev.connect_clicked(move |_| {
            if let Some(ui) = w.upgrade()
                && let Some(eff) = ui.create.build(&ui)
            {
                ui.run_msg(move |ctx| ctx.nl()?.display_effect(&eff), "Previewing on panels".into());
            }
        });
        let w = weak.clone();
        save.connect_clicked(move |_| {
            if let Some(ui) = w.upgrade() {
                ui.create.save(&ui);
            }
        });

        CreatePage {
            root,
            name,
            plugin_row,
            desc,
            pal_box,
            opt_group,
            palette: Rc::new(RefCell::new(vec![(255, 0, 80), (255, 140, 0), (0, 120, 255)])),
            options: RefCell::default(),
            plugin_list: RefCell::default(),
            loading: Cell::new(false),
        }
    }

    pub fn set_plugins(&self, ui: &Rc<Ui>) {
        let keep = self.current().map(|p| p.uuid);
        let list = ui.plugins.borrow().clone();
        let labels: Vec<String> =
            list.iter().map(|p| if p.is_rhythm() { format!("{}  (music)", p.name) } else { p.name.clone() }).collect();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        *self.plugin_list.borrow_mut() = list;
        self.loading.set(true);
        self.plugin_row.set_model(Some(&gtk::StringList::new(&labels)));
        if let Some(uuid) = keep {
            self.select_plugin(&uuid);
        }
        self.loading.set(false);
        self.plugin_changed(None);
        if self.pal_box.first_child().is_none() {
            self.render_palette(ui);
        }
    }

    fn select_plugin(&self, uuid: &str) {
        if let Some(i) = self.plugin_list.borrow().iter().position(|p| p.uuid == uuid) {
            self.plugin_row.set_selected(i as u32);
        }
    }

    fn current(&self) -> Option<PluginInfo> {
        self.plugin_list.borrow().get(self.plugin_row.selected() as usize).cloned()
    }

    fn plugin_changed(&self, options: Option<&[Value]>) {
        let p = self.current();
        self.desc.set_text(p.as_ref().map(|p| p.description.as_str()).unwrap_or_default());
        for (_, w) in self.options.borrow_mut().drain(..) {
            self.opt_group.remove(&w.widget());
        }
        let Some(p) = p else { return };
        let opts = options.map(<[Value]>::to_vec).unwrap_or(p.options);
        let mut rows = Vec::new();
        for opt in &opts {
            let (Some(name), value) = (opt["name"].as_str(), &opt["value"]) else { continue };
            let spec = plugins::spec_for(name, value);
            let w = match spec.kind {
                OptionKind::Bool => OptWidget::Switch(
                    adw::SwitchRow::builder().title(&spec.label).active(value.as_bool().unwrap_or(false)).build(),
                ),
                OptionKind::Choice => {
                    let cur = value.as_str().map(str::to_string).unwrap_or_else(|| value.to_string());
                    let mut choices = spec.choices.clone();
                    if !choices.contains(&cur) {
                        choices.insert(0, cur.clone());
                    }
                    let labels: Vec<&str> = choices.iter().map(String::as_str).collect();
                    let row = adw::ComboRow::builder().title(&spec.label).model(&gtk::StringList::new(&labels)).build();
                    row.set_selected(choices.iter().position(|c| *c == cur).unwrap_or(0) as u32);
                    OptWidget::Combo(row, choices)
                }
                kind => {
                    let step = if kind == OptionKind::Float { 0.5 } else { 1.0 };
                    let row = adw::SpinRow::with_range(spec.min, spec.max, step);
                    row.set_title(&spec.label);
                    if kind == OptionKind::Float {
                        row.set_digits(1);
                    }
                    row.set_value(value.as_f64().unwrap_or(0.0));
                    OptWidget::Spin(row, kind)
                }
            };
            if !spec.hint.is_empty() {
                match &w {
                    OptWidget::Switch(r) => r.set_subtitle(spec.hint),
                    OptWidget::Combo(r, _) => r.set_subtitle(spec.hint),
                    OptWidget::Spin(r, _) => r.set_subtitle(spec.hint),
                }
            }
            self.opt_group.add(&w.widget());
            rows.push((name.to_string(), w));
        }
        self.opt_group.set_visible(!rows.is_empty());
        *self.options.borrow_mut() = rows;
    }

    fn render_palette(&self, ui: &Rc<Ui>) {
        self.pal_box.remove_all();
        let palette = self.palette.borrow().clone();
        for (i, rgb) in palette.iter().enumerate() {
            let bx = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            bx.add_css_class("linked");
            let btn = gtk::ColorDialogButton::new(Some(gtk::ColorDialog::builder().with_alpha(false).build()));
            btn.set_rgba(&rgba(*rgb));
            let pal = self.palette.clone();
            btn.connect_rgba_notify(move |b| {
                if let Some(slot) = pal.borrow_mut().get_mut(i) {
                    *slot = from_rgba(&b.rgba());
                }
            });
            let rm = gtk::Button::builder().icon_name("window-close-symbolic").tooltip_text("Remove").build();
            rm.set_sensitive(palette.len() > 1);
            let w = Rc::downgrade(ui);
            rm.connect_clicked(move |_| {
                let Some(ui) = w.upgrade() else { return };
                let mut pal = ui.create.palette.borrow_mut();
                if pal.len() > 1 && i < pal.len() {
                    pal.remove(i);
                    drop(pal);
                    ui.create.render_palette(&ui);
                }
            });
            bx.append(&btn);
            bx.append(&rm);
            self.pal_box.append(&bx);
        }
    }

    pub fn load_effect(&self, ui: &Rc<Ui>, eff: &Value) {
        self.name.set_text(eff["animName"].as_str().unwrap_or_default());
        let pal = palette_rgb(&eff["palette"]);
        if !pal.is_empty() {
            *self.palette.borrow_mut() = pal;
        }
        self.render_palette(ui);
        self.loading.set(true);
        self.select_plugin(eff["pluginUuid"].as_str().unwrap_or_default());
        self.loading.set(false);
        self.plugin_changed(eff["pluginOptions"].as_array().map(Vec::as_slice));
    }

    fn build(&self, ui: &Rc<Ui>) -> Option<Value> {
        let name = self.name.text().trim().to_string();
        let Some(plugin) = self.current().filter(|_| !name.is_empty()) else {
            ui.toast("Pick a motion and a name first");
            return None;
        };
        let palette = self
            .palette
            .borrow()
            .iter()
            .map(|c| {
                let (h, s, b) = rgb_to_hsb(*c);
                json!({ "hue": h, "saturation": s, "brightness": b, "probability": 0 })
            })
            .collect();
        let options = self.options.borrow().iter().map(|(n, w)| json!({ "name": n, "value": w.value() })).collect();
        Some(plugins::new_plugin_effect(&name, &plugin, palette, options))
    }

    fn save(&self, ui: &Rc<Ui>) {
        let Some(eff) = self.build(ui) else { return };
        let name = eff["animName"].as_str().unwrap_or_default().to_string();
        let w = Rc::downgrade(ui);
        let do_save = move || {
            let Some(ui) = w.upgrade() else { return };
            let (eff, n, msg) = (eff.clone(), name.clone(), format!("Saved “{name}”"));
            ui.run(
                move |ctx| {
                    let nl = ctx.nl()?;
                    nl.add_effect(&eff)?;
                    nl.select_effect(&n)
                },
                move |ui, _| {
                    ui.toast(&msg);
                    ui.refresh(true, false);
                },
            );
        };
        let exists = ui.effects.borrow().iter().any(|e| e["animName"] == eff_name(&self.name));
        if exists {
            confirm(
                &ui.window,
                &format!("Replace “{}”?", eff_name(&self.name)),
                "An effect with this name already exists.",
                "Replace",
                do_save,
            );
        } else {
            do_save();
        }
    }
}

fn eff_name(entry: &adw::EntryRow) -> String {
    entry.text().trim().to_string()
}
