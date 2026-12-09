//! Paint individual panels, preview or stream them live, save as a static effect.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};
use std::time::{SystemTime, UNIX_EPOCH};

use adw::prelude::*;
use serde_json::Value;

use super::Ui;
use super::canvas::LayoutCanvas;
use super::util::{PRESETS, from_rgba, prompt, rgba, swatch_button};
use crate::api::{self, Nanoleaf};
use crate::colors::{Rgb, hsb_to_rgb};

pub struct PaintPage {
    pub root: gtk::Box,
    pub canvas: LayoutCanvas,
    brush: Rc<Cell<Rgb>>,
    brush_btn: gtk::ColorDialogButton,
    live: adw::SwitchRow,
    trans: adw::SpinRow,
    load_row: adw::ComboRow,
    static_names: RefCell<Vec<String>>,
    pub streaming: Cell<bool>,
    pending: Cell<bool>,
}

/// Tiny xorshift so "Random" needs no extra dependency.
fn random_u32() -> u32 {
    thread_local!(static SEED: Cell<u32> = Cell::new(
        SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.subsec_nanos() | 1).unwrap_or(0x9E37_79B9)
    ));
    SEED.with(|s| {
        let mut x = s.get();
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        s.set(x);
        x
    })
}

/// A canvas button: label and what it does.
type CanvasAction = (&'static str, fn(&Rc<Ui>));

/// A random hue in degrees.
pub fn random_hue() -> f64 {
    (random_u32() % 360) as f64
}

impl PaintPage {
    pub fn new(weak: &Weak<Ui>) -> PaintPage {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let canvas = LayoutCanvas::new();
        let frame = gtk::Box::builder().margin_top(12).margin_bottom(12).margin_start(12).margin_end(6).build();
        frame.add_css_class("canvas-frame");
        frame.append(&canvas.area);
        root.append(&frame);

        let side = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).width_request(300).build();
        side.add_css_class("sidebar");
        root.append(&gtk::ScrolledWindow::builder().child(&side).hscrollbar_policy(gtk::PolicyType::Never).build());

        let brush: Rc<Cell<Rgb>> = Rc::new(Cell::new((255, 96, 0)));
        let g = adw::PreferencesGroup::builder()
            .title("Brush")
            .description("Click or drag to paint. Right-click picks a color.")
            .build();
        side.append(&g);
        let brush_row = adw::ActionRow::builder().title("Color").build();
        let brush_btn = gtk::ColorDialogButton::new(Some(gtk::ColorDialog::builder().with_alpha(false).build()));
        brush_btn.set_rgba(&rgba(brush.get()));
        brush_btn.set_valign(gtk::Align::Center);
        let b = brush.clone();
        brush_btn.connect_rgba_notify(move |btn| b.set(from_rgba(&btn.rgba())));
        brush_row.add_suffix(&brush_btn);
        g.add(&brush_row);
        let flow = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .max_children_per_line(8)
            .min_children_per_line(5)
            .column_spacing(4)
            .row_spacing(4)
            .margin_top(6)
            .build();
        for c in PRESETS {
            let bb = brush_btn.clone();
            flow.append(&swatch_button(c, move |rgb| bb.set_rgba(&rgba(rgb))));
        }
        g.add(&flow);

        let tools = adw::PreferencesGroup::builder().title("Canvas").build();
        side.append(&tools);
        let grid = gtk::Grid::builder().column_spacing(6).row_spacing(6).column_homogeneous(true).build();
        let actions: [CanvasAction; 4] = [
            ("Fill all", |ui| ui.paint.fill(ui)),
            ("Clear", |ui| ui.paint.set(ui, BTreeMap::new())),
            ("Random", |ui| ui.paint.random(ui)),
            ("Rainbow", |ui| ui.paint.rainbow(ui)),
        ];
        for (i, (label, f)) in actions.into_iter().enumerate() {
            let b = gtk::Button::with_label(label);
            let w = weak.clone();
            b.connect_clicked(move |_| {
                if let Some(ui) = w.upgrade() {
                    f(&ui);
                }
            });
            grid.attach(&b, (i % 2) as i32, (i / 2) as i32, 1, 1);
        }
        tools.add(&grid);
        let live =
            adw::SwitchRow::builder().title("Live on panels").subtitle("Streams every stroke (UDP 60222)").build();
        tools.add(&live);
        let ids = adw::SwitchRow::builder().title("Show panel IDs").build();
        let c = canvas.clone();
        ids.connect_active_notify(move |r| c.set_show_ids(r.is_active()));
        tools.add(&ids);
        let trans = adw::SpinRow::with_range(0.0, 50.0, 1.0);
        trans.set_title("Fade time");
        trans.set_subtitle("tenths of a second");
        trans.set_value(10.0);
        tools.add(&trans);

        let out = adw::PreferencesGroup::builder().title("Effect").build();
        side.append(&out);
        let load_row =
            adw::ComboRow::builder().title("Load static effect").model(&gtk::StringList::new(&["(none)"])).build();
        let load_btn = gtk::Button::builder().label("Load").valign(gtk::Align::Center).build();
        load_row.add_suffix(&load_btn);
        out.add(&load_row);
        let bx = gtk::Box::builder().spacing(6).homogeneous(true).margin_top(6).build();
        let prev = gtk::Button::with_label("Preview");
        let save = gtk::Button::with_label("Save as…");
        save.add_css_class("suggested-action");
        bx.append(&prev);
        bx.append(&save);
        out.add(&bx);

        let w = weak.clone();
        canvas.connect_panel(move |pid, button| {
            if let Some(ui) = w.upgrade() {
                ui.paint.clicked(&ui, pid, button);
            }
        });
        let w = weak.clone();
        live.connect_active_notify(move |_| {
            if let Some(ui) = w.upgrade() {
                ui.paint.live_toggled(&ui);
            }
        });
        let w = weak.clone();
        load_btn.connect_clicked(move |_| {
            if let Some(ui) = w.upgrade() {
                ui.paint.load_selected(&ui);
            }
        });
        let w = weak.clone();
        prev.connect_clicked(move |_| {
            if let Some(ui) = w.upgrade() {
                let eff = ui.paint.effect(&ui, "microleaf preview");
                ui.run_msg(move |ctx| ctx.nl()?.display_effect(&eff), "Previewing on panels".into());
            }
        });
        let w = weak.clone();
        save.connect_clicked(move |_| {
            let Some(ui) = w.upgrade() else { return };
            let w = Rc::downgrade(&ui);
            prompt(&ui.window, "Save static effect", "", "Effect name", "Save", move |name| {
                let Some(ui) = w.upgrade() else { return };
                let eff = ui.paint.effect(&ui, &name);
                let msg = format!("Saved “{name}”");
                ui.run(
                    move |ctx| {
                        let nl = ctx.nl()?;
                        nl.add_effect(&eff)?;
                        nl.select_effect(&name)
                    },
                    move |ui, _| {
                        ui.toast(&msg);
                        ui.refresh(true, false);
                    },
                );
            });
        });

        PaintPage {
            root,
            canvas,
            brush,
            brush_btn,
            live,
            trans,
            load_row,
            static_names: RefCell::default(),
            streaming: Cell::new(false),
            pending: Cell::new(false),
        }
    }

    pub fn refresh_effects(&self, ui: &Rc<Ui>) {
        let mut names: Vec<String> = ui
            .effects
            .borrow()
            .iter()
            .filter(|e| matches!(e["animType"].as_str(), Some("static" | "custom")) && e["animData"].is_string())
            .filter_map(|e| e["animName"].as_str().map(str::to_string))
            .collect();
        names.sort();
        let labels: Vec<&str> =
            if names.is_empty() { vec!["(none)"] } else { names.iter().map(String::as_str).collect() };
        self.load_row.set_model(Some(&gtk::StringList::new(&labels)));
        *self.static_names.borrow_mut() = names;
    }

    pub fn load_effect(&self, ui: &Rc<Ui>, eff: &Value) {
        match eff["animData"].as_str().and_then(api::parse_anim_data) {
            Some(frames) => {
                let colors = frames.into_iter().filter_map(|(id, seq)| Some((id, seq.first()?.0))).collect();
                self.set(ui, colors);
            }
            None => ui.toast("Couldn't read that effect's panel data"),
        }
    }

    fn load_selected(&self, ui: &Rc<Ui>) {
        let name = self.static_names.borrow().get(self.load_row.selected() as usize).cloned();
        let eff = name.and_then(|n| ui.effects.borrow().iter().find(|e| e["animName"] == n.as_str()).cloned());
        if let Some(eff) = eff {
            self.load_effect(ui, &eff);
        }
    }

    fn clicked(&self, ui: &Rc<Ui>, pid: u32, button: u32) {
        let mut colors = self.canvas.colors();
        if button == 3 {
            if let Some(c) = colors.get(&pid) {
                self.brush_btn.set_rgba(&rgba(*c));
            }
            return;
        }
        colors.insert(pid, self.brush.get());
        self.set(ui, colors);
    }

    fn set(&self, ui: &Rc<Ui>, colors: BTreeMap<u32, Rgb>) {
        self.canvas.set_colors(colors);
        self.push(ui);
    }

    fn fill(&self, ui: &Rc<Ui>) {
        let brush = self.brush.get();
        self.set(ui, ui.layout.borrow().lit_ids().into_iter().map(|id| (id, brush)).collect());
    }

    fn random(&self, ui: &Rc<Ui>) {
        let ids = ui.layout.borrow().lit_ids();
        self.set(ui, ids.into_iter().map(|id| (id, hsb_to_rgb(random_hue(), 100.0, 100.0))).collect());
    }

    pub fn rainbow(&self, ui: &Rc<Ui>) {
        let mut shapes: Vec<_> = self.canvas.shapes().into_iter().filter(|s| s.panel.has_light()).collect();
        shapes.sort_by(|a, b| a.center.0.total_cmp(&b.center.0).then(a.center.1.total_cmp(&b.center.1)));
        let n = shapes.len().max(1) as f64;
        let colors = shapes
            .iter()
            .enumerate()
            .map(|(i, s)| (s.panel.id, hsb_to_rgb(i as f64 * 300.0 / n, 100.0, 100.0)))
            .collect();
        self.set(ui, colors);
    }

    /// Every lit panel, unpainted ones black.
    fn full_frame(&self, ui: &Rc<Ui>) -> BTreeMap<u32, Rgb> {
        let colors = self.canvas.colors();
        ui.layout.borrow().lit_ids().into_iter().map(|id| (id, colors.get(&id).copied().unwrap_or((0, 0, 0)))).collect()
    }

    fn effect(&self, ui: &Rc<Ui>, name: &str) -> Value {
        api::static_effect(name, &self.full_frame(ui), self.trans.value() as u32)
    }

    /// Send the canvas to the panels if live mode is on (one frame in flight at a time).
    fn push(&self, ui: &Rc<Ui>) {
        if !self.streaming.get() || self.pending.replace(true) {
            return;
        }
        let frame = self.full_frame(ui);
        ui.run_full(
            move |ctx| match &ctx.stream {
                Some(sock) => Nanoleaf::send_frame(sock, &frame, 1),
                None => Ok(()),
            },
            |ui, _| ui.paint.pending.set(false),
            |ui, _| ui.paint.pending.set(false),
        );
    }

    fn live_toggled(&self, ui: &Rc<Ui>) {
        let on = self.live.is_active();
        if on == self.streaming.get() {
            return;
        }
        if on {
            ui.run_full(
                |ctx| {
                    let sock = ctx.nl()?.start_stream()?;
                    ctx.stream = Some(sock);
                    Ok(())
                },
                |ui, _| {
                    ui.paint.streaming.set(true);
                    ui.paint.push(ui);
                },
                |ui, _| ui.paint.live.set_active(false),
            );
        } else {
            self.streaming.set(false);
            let prev = ui.info.borrow()["effects"]["select"].as_str().map(str::to_string);
            ui.run(
                move |ctx| {
                    ctx.stream = None;
                    match prev {
                        Some(p) if !p.is_empty() => ctx.nl()?.select_effect(&p),
                        _ => Ok(()),
                    }
                },
                |ui, _| ui.refresh(false, false),
            );
        }
    }
}
