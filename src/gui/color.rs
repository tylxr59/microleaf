//! Solid color and white temperature.

use std::rc::{Rc, Weak};

use adw::prelude::*;
use serde_json::Value;

use super::Ui;
use super::util::{Debounce, PRESETS, from_rgba, rgba, scale_row, swatch, swatch_button};
use crate::colors::{hsb_to_rgb, kelvin_to_rgb, rgb_to_hsb};

pub struct ColorPage {
    pub root: adw::PreferencesPage,
    picker: gtk::ColorDialogButton,
    hue: gtk::Scale,
    sat: gtk::Scale,
    ct: gtk::Scale,
}

impl ColorPage {
    pub fn new(weak: &Weak<Ui>) -> ColorPage {
        let root = adw::PreferencesPage::new();
        let group =
            adw::PreferencesGroup::builder().title("Solid color").description("Sets every panel to one color.").build();
        root.add(&group);
        let pick_row = adw::ActionRow::builder().title("Color").build();
        let picker = gtk::ColorDialogButton::new(Some(gtk::ColorDialog::builder().with_alpha(false).build()));
        picker.set_valign(gtk::Align::Center);
        pick_row.add_suffix(&picker);
        group.add(&pick_row);
        let (row, hue) = scale_row("Hue", 0.0, 359.0, 1.0);
        group.add(&row);
        let (row, sat) = scale_row("Saturation", 0.0, 100.0, 1.0);
        group.add(&row);

        let presets = adw::PreferencesGroup::builder().title("Presets").build();
        root.add(&presets);
        let flow = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .max_children_per_line(15)
            .column_spacing(6)
            .row_spacing(6)
            .homogeneous(true)
            .build();
        presets.add(&flow);

        let white = adw::PreferencesGroup::builder().title("White").description("Color temperature in kelvin.").build();
        root.add(&white);
        let (row, ct) = scale_row("Temperature", 1200.0, 6500.0, 50.0);
        white.add(&row);
        let kbox = gtk::Box::builder().spacing(6).halign(gtk::Align::Start).margin_top(6).build();
        for (k, label) in [(2200, "Candle"), (2700, "Warm"), (3500, "Soft"), (4500, "Neutral"), (6500, "Daylight")] {
            let inner = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            inner.append(&swatch(vec![kelvin_to_rgb(k as f64)], 16, 16));
            inner.append(&gtk::Label::new(Some(label)));
            let b = gtk::Button::builder().child(&inner).build();
            let c = ct.clone();
            b.connect_clicked(move |_| c.set_value(k as f64));
            kbox.append(&b);
        }
        white.add(&kbox);

        let page = ColorPage { root, picker, hue, sat, ct };
        let hs_debounce = Debounce::default();
        let send_hs = {
            let (w, h, s, d) = (weak.clone(), page.hue.clone(), page.sat.clone(), hs_debounce.clone());
            Rc::new(move || {
                let (h, s, w) = (h.value() as u32, s.value() as u32, w.clone());
                d.run(120, move || {
                    if let Some(ui) = w.upgrade() {
                        ui.run(move |ctx| ctx.nl()?.set_hsb(Some(h), Some(s), None), |_, _| {});
                    }
                });
            })
        };
        for scale in [&page.hue, &page.sat] {
            let (w, send) = (weak.clone(), send_hs.clone());
            scale.connect_value_changed(move |_| {
                let Some(ui) = w.upgrade() else { return };
                if ui.syncing.get() {
                    return;
                }
                ui.syncing.set(true);
                ui.color_page.update_picker();
                ui.syncing.set(false);
                send();
            });
        }
        let (w, send) = (weak.clone(), send_hs.clone());
        page.picker.connect_rgba_notify(move |p| {
            let Some(ui) = w.upgrade() else { return };
            if ui.syncing.get() {
                return;
            }
            let (h, s, _) = rgb_to_hsb(from_rgba(&p.rgba()));
            ui.syncing.set(true);
            ui.color_page.hue.set_value(h as f64);
            ui.color_page.sat.set_value(s as f64);
            ui.syncing.set(false);
            send();
        });
        for c in PRESETS {
            let (w, send) = (weak.clone(), send_hs.clone());
            flow.append(&swatch_button(c, move |rgb| {
                let Some(ui) = w.upgrade() else { return };
                if rgb == (0, 0, 0) {
                    ui.power.set_active(false);
                    return;
                }
                let (h, s, _) = rgb_to_hsb(rgb);
                ui.syncing.set(true);
                ui.color_page.hue.set_value(h as f64);
                ui.color_page.sat.set_value(s as f64);
                ui.color_page.update_picker();
                ui.syncing.set(false);
                send();
            }));
        }
        let (w, d) = (weak.clone(), Debounce::default());
        page.ct.connect_value_changed(move |s| {
            let Some(ui) = w.upgrade() else { return };
            if ui.syncing.get() {
                return;
            }
            let (k, w) = (s.value() as u32, w.clone());
            d.run(120, move || {
                if let Some(ui) = w.upgrade() {
                    ui.run(move |ctx| ctx.nl()?.set_ct(k), |_, _| {});
                }
            });
        });
        page
    }

    fn update_picker(&self) {
        self.picker.set_rgba(&rgba(hsb_to_rgb(self.hue.value(), self.sat.value(), 100.0)));
    }

    /// Mirror the device state (caller sets `syncing`).
    pub fn sync(&self, state: &Value) {
        self.hue.set_value(state["hue"]["value"].as_f64().unwrap_or(0.0));
        self.sat.set_value(state["sat"]["value"].as_f64().unwrap_or(0.0));
        let ct = &state["ct"];
        if let (Some(lo), Some(hi)) = (ct["min"].as_f64(), ct["max"].as_f64())
            && lo < hi
        {
            self.ct.set_range(lo, hi);
        }
        self.ct.set_value(ct["value"].as_f64().unwrap_or(4000.0));
        self.update_picker();
    }
}
