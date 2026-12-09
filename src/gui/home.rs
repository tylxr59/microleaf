//! Home: a live preview of the panels, the active effect, and quick colors.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::glib;

use super::Ui;
use super::canvas::LayoutCanvas;
use super::scene::{Scene, dim};
use super::util::{Debounce, PRESETS, effect_kind, from_rgba, rgba, swatch_button, value_scale};
use crate::colors::{Rgb, hsb_to_rgb, kelvin_to_rgb, rgb_to_hsb, to_hex};

/// White presets: (kelvin, name).
const WHITES: [(u32, &str); 5] =
    [(2200, "Candle"), (2700, "Warm"), (3500, "Soft"), (4500, "Neutral"), (6500, "Daylight")];

/// Redraw interval for animated previews.
const FRAME_US: i64 = 50_000;

pub struct HomePage {
    pub root: gtk::Box,
    preview: Rc<Preview>,
    title: gtk::Label,
    subtitle: gtk::Label,
    device_group: adw::PreferencesGroup,
    effect_row: adw::ComboRow,
    /// Effect names behind `effect_row`'s items (index 0 is the placeholder).
    effect_names: RefCell<Vec<String>>,
    picker: gtk::ColorDialogButton,
    ct: gtk::Scale,
    tick: RefCell<Option<gtk::TickCallbackId>>,
    color_debounce: Debounce,
    white_debounce: Debounce,
}

impl HomePage {
    pub fn new(weak: &Weak<Ui>) -> HomePage {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);

        let frame = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(6)
            .build();
        frame.add_css_class("canvas-frame");
        let canvas = LayoutCanvas::preview();
        canvas.area.set_tooltip_text(Some("Approximate preview of the panels"));
        frame.append(&canvas.area);
        let title =
            gtk::Label::builder().ellipsize(gtk::pango::EllipsizeMode::End).margin_start(12).margin_end(12).build();
        title.add_css_class("title-3");
        let subtitle = gtk::Label::builder()
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .margin_start(12)
            .margin_end(12)
            .margin_bottom(18)
            .build();
        subtitle.add_css_class("dim-label");
        frame.append(&title);
        frame.append(&subtitle);
        root.append(&frame);

        let side = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(18).width_request(340).build();
        side.add_css_class("sidebar");
        root.append(&gtk::ScrolledWindow::builder().child(&side).hscrollbar_policy(gtk::PolicyType::Never).build());

        let device_group = adw::PreferencesGroup::new();
        side.append(&device_group);
        let effect_row = adw::ComboRow::builder()
            .title("Effect")
            .enable_search(true)
            .expression(gtk::PropertyExpression::new(
                gtk::StringObject::static_type(),
                None::<gtk::Expression>,
                "string",
            ))
            .model(&gtk::StringList::new(&["—"]))
            .build();
        device_group.add(&effect_row);

        let swatches = || {
            gtk::FlowBox::builder()
                .selection_mode(gtk::SelectionMode::None)
                .max_children_per_line(6)
                .min_children_per_line(5)
                .column_spacing(4)
                .row_spacing(4)
                .margin_top(12)
                .build()
        };

        let color_group = adw::PreferencesGroup::builder().title("Color").build();
        side.append(&color_group);
        let pick_row = adw::ActionRow::builder().title("Solid color").build();
        let picker = gtk::ColorDialogButton::new(Some(gtk::ColorDialog::builder().with_alpha(false).build()));
        picker.set_valign(gtk::Align::Center);
        pick_row.add_suffix(&picker);
        color_group.add(&pick_row);
        let flow = swatches();
        // Whites and black (off) have their own controls.
        for c in PRESETS.into_iter().filter(|c| !matches!(c, (0, 0, 0) | (255, 255, 255) | (255, 200, 140))) {
            let w = weak.clone();
            flow.append(&swatch_button(c, move |rgb| {
                if let Some(ui) = w.upgrade() {
                    ui.home.set_color(&ui, rgb);
                }
            }));
        }
        color_group.add(&flow);

        let white_group = adw::PreferencesGroup::builder().title("White").build();
        side.append(&white_group);
        let ct_row = adw::ActionRow::builder().title("Temperature").build();
        let (ct_box, ct) = value_scale(1200.0, 6500.0, 50.0);
        ct.set_size_request(150, -1);
        ct_row.add_suffix(&ct_box);
        white_group.add(&ct_row);
        let flow = swatches();
        for (k, name) in WHITES {
            let w = weak.clone();
            let b = swatch_button(kelvin_to_rgb(k as f64), move |_| {
                if let Some(ui) = w.upgrade() {
                    ui.home.set_white(&ui, k);
                }
            });
            b.set_tooltip_text(Some(&format!("{name} ({k} K)")));
            flow.append(&b);
        }
        white_group.add(&flow);

        let w = weak.clone();
        effect_row.connect_selected_notify(move |row| {
            let Some(ui) = w.upgrade() else { return };
            if ui.syncing.get() {
                return;
            }
            let Some(name) = ui.home.effect_names.borrow().get(row.selected() as usize).cloned() else { return };
            if name.is_empty() {
                return; // the placeholder
            }
            ui.run(move |ctx| ctx.nl()?.select_effect(&name), |ui, _| ui.refresh(false, false));
        });

        let w = weak.clone();
        picker.connect_rgba_notify(move |p| {
            if let Some(ui) = w.upgrade()
                && !ui.syncing.get()
            {
                ui.home.set_color(&ui, from_rgba(&p.rgba()));
            }
        });
        let w = weak.clone();
        ct.connect_value_changed(move |s| {
            if let Some(ui) = w.upgrade()
                && !ui.syncing.get()
            {
                ui.home.set_white(&ui, s.value() as u32);
            }
        });

        HomePage {
            root,
            preview: Rc::new(Preview {
                canvas,
                scene: RefCell::new(Scene::Unknown),
                order: RefCell::default(),
                brightness: Cell::new(100.0),
                last_frame: Cell::new(0),
            }),
            title,
            subtitle,
            device_group,
            effect_row,
            effect_names: RefCell::default(),
            picker,
            ct,
            tick: RefCell::default(),
            color_debounce: Debounce::default(),
            white_debounce: Debounce::default(),
        }
    }

    /// Set every panel to `rgb` (hue and saturation; brightness is separate).
    /// Swatches call this directly so picking the same color twice still works.
    fn set_color(&self, ui: &Rc<Ui>, rgb: Rgb) {
        let (h, s, _) = rgb_to_hsb(rgb);
        let shown = hsb_to_rgb(h as f64, s as f64, 100.0);
        ui.syncing.set(true);
        self.picker.set_rgba(&rgba(shown));
        ui.syncing.set(false);
        self.show(Scene::Solid(shown));
        let w = Rc::downgrade(ui);
        self.color_debounce.run(120, move || {
            if let Some(ui) = w.upgrade() {
                ui.run(move |ctx| ctx.nl()?.set_hsb(Some(h), Some(s), None), |ui, _| ui.refresh(false, false));
            }
        });
    }

    /// Set every panel to white at `kelvin`.
    fn set_white(&self, ui: &Rc<Ui>, kelvin: u32) {
        ui.syncing.set(true);
        self.ct.set_value(kelvin as f64);
        ui.syncing.set(false);
        self.show(Scene::Solid(kelvin_to_rgb(kelvin as f64)));
        let w = Rc::downgrade(ui);
        self.white_debounce.run(120, move || {
            if let Some(ui) = w.upgrade() {
                ui.run(move |ctx| ctx.nl()?.set_ct(kelvin), |ui, _| ui.refresh(false, false));
            }
        });
    }

    /// Show the panels as off right away (the next refresh confirms it).
    pub fn show_off(&self) {
        self.title.set_text("Off");
        self.subtitle.set_visible(false);
        self.show(Scene::Off);
    }

    pub fn set_layout(&self, ui: &Ui) {
        let pv = &self.preview;
        pv.canvas.set_layout(&ui.layout.borrow());
        let mut shapes: Vec<_> = pv.canvas.shapes().into_iter().filter(|s| s.panel.has_light()).collect();
        shapes.sort_by(|a, b| a.center.0.total_cmp(&b.center.0).then(a.center.1.total_cmp(&b.center.1)));
        *pv.order.borrow_mut() = shapes.iter().map(|s| s.panel.id).collect();
        pv.render(pv.last_frame.get());
    }

    pub fn has_layout(&self) -> bool {
        self.preview.canvas.has_layout()
    }

    pub fn set_brightness(&self, value: f64) {
        self.preview.brightness.set(value);
        self.preview.render(self.preview.last_frame.get());
    }

    /// Mirror the device state (caller sets `syncing`).
    pub fn sync(&self, ui: &Rc<Ui>) {
        let info = ui.info.borrow();
        let st = &info["state"];
        let effects = ui.effects.borrow();

        self.device_group.set_title(&glib::markup_escape_text(info["name"].as_str().unwrap_or_default()));
        let panels = ui.layout.borrow().lit_panels().count();
        let model = info["model"].as_str().unwrap_or("Nanoleaf");
        self.device_group
            .set_description(Some(&format!("{model} · {panels} panel{}", if panels == 1 { "" } else { "s" })));

        let on = st["on"]["value"].as_bool().unwrap_or(false);
        let mode = st["colorMode"].as_str().unwrap_or_default();
        let select = info["effects"]["select"].as_str().unwrap_or_default();
        let active = (mode == "effect").then(|| effects.iter().find(|e| e["animName"] == select)).flatten();
        let hue = st["hue"]["value"].as_f64().unwrap_or(0.0);
        let sat = st["sat"]["value"].as_f64().unwrap_or(0.0);
        let kelvin = st["ct"]["value"].as_f64().unwrap_or(4000.0);
        let (title, subtitle) = match (on, mode, active) {
            (false, ..) => ("Off".to_string(), String::new()),
            (_, "hs", _) => ("Solid color".into(), to_hex(hsb_to_rgb(hue, sat, 100.0))),
            (_, "ct", _) => ("White".into(), format!("{kelvin:.0} K")),
            (_, _, Some(eff)) => (select.to_string(), effect_kind(eff, |u| ui.plugin_name(u))),
            _ if select.starts_with('*') => ("Temporary effect".into(), "Preview or live stream".into()),
            _ => (select.to_string(), String::new()),
        };
        self.title.set_text(&title);
        self.subtitle.set_text(&subtitle);
        self.subtitle.set_visible(!subtitle.is_empty());

        // Effect picker: a placeholder first, then the saved effects.
        let mut names: Vec<String> = effects.iter().filter_map(|e| e["animName"].as_str().map(String::from)).collect();
        names.sort_by_key(|n| n.to_lowercase());
        names.insert(0, String::new());
        if *self.effect_names.borrow() != names {
            let placeholder = if names.len() > 1 { "Choose an effect" } else { "No saved effects" };
            let labels: Vec<&str> =
                names.iter().enumerate().map(|(i, n)| if i == 0 { placeholder } else { n.as_str() }).collect();
            self.effect_row.set_model(Some(&gtk::StringList::new(&labels)));
            *self.effect_names.borrow_mut() = names;
        }
        let idx = active.and_then(|_| self.effect_names.borrow().iter().position(|n| n == select)).unwrap_or(0);
        self.effect_row.set_selected(idx as u32);

        if mode == "hs" {
            self.picker.set_rgba(&rgba(hsb_to_rgb(hue, sat, 100.0)));
        }
        let ct = &st["ct"];
        if let (Some(lo), Some(hi)) = (ct["min"].as_f64(), ct["max"].as_f64())
            && lo < hi
        {
            self.ct.set_range(lo, hi);
        }
        self.ct.set_value(kelvin);
        self.preview.brightness.set(st["brightness"]["value"].as_f64().unwrap_or(100.0));

        let scene = Scene::from_state(&info, &effects);
        drop((info, effects));
        self.show(scene);
    }

    /// Show `scene` on the preview, animating it while it's mapped.
    fn show(&self, scene: Scene) {
        let animated = scene.animated();
        *self.preview.scene.borrow_mut() = scene;
        let mut tick = self.tick.borrow_mut();
        if animated && tick.is_none() {
            // Weak: the canvas owns this callback and `Preview` owns the canvas.
            let preview = Rc::downgrade(&self.preview);
            *tick = Some(self.preview.canvas.area.add_tick_callback(move |_, clock| {
                let Some(preview) = preview.upgrade() else { return glib::ControlFlow::Break };
                let now = clock.frame_time();
                if now - preview.last_frame.get() >= FRAME_US {
                    preview.render(now);
                }
                glib::ControlFlow::Continue
            }));
        } else if !animated && let Some(id) = tick.take() {
            id.remove();
        }
        drop(tick);
        self.preview.render(self.preview.last_frame.get());
    }
}

/// The preview canvas and what it's showing, shared with its tick callback.
struct Preview {
    canvas: LayoutCanvas,
    scene: RefCell<Scene>,
    /// Lit panel ids, left to right.
    order: RefCell<Vec<u32>>,
    brightness: Cell<f64>,
    last_frame: Cell<i64>,
}

impl Preview {
    fn render(&self, now_us: i64) {
        self.last_frame.set(now_us);
        let colors = self.scene.borrow().colors(&self.order.borrow(), now_us as f64 / 1e6);
        let bri = self.brightness.get();
        self.canvas.set_colors(
            colors
                .map(|c| c.into_iter().map(|(id, rgb): (u32, Rgb)| (id, dim(rgb, bri))).collect())
                .unwrap_or_default(),
        );
    }
}
