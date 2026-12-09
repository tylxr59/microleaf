//! Small widget helpers shared by the pages.

use std::cell::Cell;
use std::f64::consts::PI;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use adw::prelude::*;
use gtk::{gdk, glib};
use serde_json::Value;

use crate::api;
use crate::colors::{Rgb, palette_rgb};

pub const PRESETS: [Rgb; 15] = [
    (255, 0, 0),
    (255, 96, 0),
    (255, 180, 0),
    (255, 255, 0),
    (120, 255, 0),
    (0, 255, 80),
    (0, 255, 220),
    (0, 160, 255),
    (0, 40, 255),
    (120, 0, 255),
    (220, 0, 255),
    (255, 0, 140),
    (255, 255, 255),
    (255, 200, 140),
    (0, 0, 0),
];

pub fn rgba((r, g, b): Rgb) -> gdk::RGBA {
    gdk::RGBA::new(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
}

pub fn from_rgba(c: &gdk::RGBA) -> Rgb {
    let to = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    (to(c.red()), to(c.green()), to(c.blue()))
}

/// First icon name the current theme provides (Breeze and Adwaita differ).
pub fn icon(names: &[&'static str]) -> &'static str {
    let theme = gdk::Display::default().map(|d| gtk::IconTheme::for_display(&d));
    names.iter().copied().find(|n| theme.as_ref().is_none_or(|t| t.has_icon(n))).unwrap_or(names[names.len() - 1])
}

/// A rounded strip of color stripes.
pub fn swatch(colors: Vec<Rgb>, width: i32, height: i32) -> gtk::DrawingArea {
    let area =
        gtk::DrawingArea::builder().content_width(width).content_height(height).valign(gtk::Align::Center).build();
    area.set_draw_func(move |_, cr, w, h| {
        let (w, h, r) = (w as f64, h as f64, 5.0);
        cr.new_sub_path();
        cr.arc(w - r, r, r, -PI / 2.0, 0.0);
        cr.arc(w - r, h - r, r, 0.0, PI / 2.0);
        cr.arc(r, h - r, r, PI / 2.0, PI);
        cr.arc(r, r, r, PI, 3.0 * PI / 2.0);
        cr.close_path();
        cr.clip();
        let cols: &[Rgb] = if colors.is_empty() { &[(60, 60, 60)] } else { &colors };
        let step = w / cols.len() as f64;
        for (i, (rr, gg, bb)) in cols.iter().enumerate() {
            cr.set_source_rgb(*rr as f64 / 255.0, *gg as f64 / 255.0, *bb as f64 / 255.0);
            cr.rectangle(i as f64 * step, 0.0, step + 1.0, h);
            let _ = cr.fill();
        }
    });
    area
}

pub fn swatch_button(rgb: Rgb, on_click: impl Fn(Rgb) + 'static) -> gtk::Button {
    let b = gtk::Button::builder().tooltip_text(crate::colors::to_hex(rgb)).child(&swatch(vec![rgb], 32, 32)).build();
    b.add_css_class("swatch-button");
    b.connect_clicked(move |_| on_click(rgb));
    b
}

/// A slider with its value in a fixed-width label beside it. GTK's built-in
/// value label (`draw_value`) has no reserved space, so it collides with the
/// knob at the ends of the range.
pub fn value_scale(lo: f64, hi: f64, step: f64) -> (gtk::Box, gtk::Scale) {
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, lo, hi, step);
    scale.set_hexpand(true);
    let width = (hi.abs().max(lo.abs()) as i64).to_string().len() as i32;
    let label = gtk::Label::builder().width_chars(width).xalign(1.0).build();
    label.add_css_class("numeric");
    label.add_css_class("dim-label");
    let show = |l: &gtk::Label, v: f64| l.set_text(&format!("{}", v.round() as i64));
    show(&label, scale.value());
    let l = label.clone();
    scale.connect_value_changed(move |s| show(&l, s.value()));
    let bx = gtk::Box::builder().spacing(12).hexpand(true).valign(gtk::Align::Center).build();
    bx.append(&scale);
    bx.append(&label);
    (bx, scale)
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

/// A random hue in degrees.
pub fn random_hue() -> f64 {
    (random_u32() % 360) as f64
}

pub fn flat_icon_button(icon_name: &str, tooltip: &str) -> gtk::Button {
    let b = gtk::Button::builder().icon_name(icon_name).tooltip_text(tooltip).valign(gtk::Align::Center).build();
    b.add_css_class("flat");
    b
}

/// Trailing-edge debounce for slider spam.
#[derive(Clone, Default)]
pub struct Debounce(Rc<Cell<Option<glib::SourceId>>>);

impl Debounce {
    pub fn run(&self, ms: u64, f: impl FnOnce() + 'static) {
        if let Some(id) = self.0.take() {
            id.remove();
        }
        let cell = self.0.clone();
        let id = glib::timeout_add_local_once(Duration::from_millis(ms), move || {
            cell.set(None); // this source is finishing; don't remove it later
            f();
        });
        self.0.set(Some(id));
    }
}

pub fn effect_kind(eff: &Value, plugin_name: impl Fn(&str) -> Option<String>) -> String {
    match eff["animType"].as_str().unwrap_or_default() {
        "plugin" => {
            let name = eff["pluginUuid"].as_str().and_then(&plugin_name).unwrap_or_else(|| "Motion".into());
            let kind = if eff["pluginType"] == "rhythm" { "Rhythm" } else { "Color" };
            format!("{kind} · {name}")
        }
        "static" => "Static".into(),
        "custom" => "Custom animation".into(),
        "" => "Effect".into(),
        other => {
            let mut c = other.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
        }
    }
}

pub fn effect_colors(eff: &Value) -> Vec<Rgb> {
    if eff["palette"].as_array().is_some_and(|p| !p.is_empty()) {
        return palette_rgb(&eff["palette"]).into_iter().take(8).collect();
    }
    let Some(frames) = eff["animData"].as_str().and_then(api::parse_anim_data) else { return Vec::new() };
    let mut seen: Vec<Rgb> = Vec::new();
    for (rgb, _) in frames.values().flatten() {
        if !seen.contains(rgb) {
            seen.push(*rgb);
            if seen.len() == 8 {
                break;
            }
        }
    }
    seen
}

/// Ask for a line of text.
pub fn prompt(
    parent: &impl IsA<gtk::Widget>,
    heading: &str,
    initial: &str,
    placeholder: &str,
    action: &str,
    on_ok: impl Fn(String) + 'static,
) {
    let entry = gtk::Entry::builder().text(initial).placeholder_text(placeholder).activates_default(true).build();
    let dlg = adw::AlertDialog::builder().heading(heading).extra_child(&entry).build();
    dlg.add_response("cancel", "Cancel");
    dlg.add_response("ok", action);
    dlg.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    dlg.set_default_response(Some("ok"));
    dlg.set_close_response("cancel");
    dlg.connect_response(None, move |_, resp| {
        let text = entry.text().trim().to_string();
        if resp == "ok" && !text.is_empty() {
            on_ok(text);
        }
    });
    dlg.present(Some(parent));
}

/// Ask for confirmation of a destructive action.
pub fn confirm(parent: &impl IsA<gtk::Widget>, heading: &str, body: &str, action: &str, on_ok: impl Fn() + 'static) {
    let dlg = adw::AlertDialog::builder().heading(heading).body(body).build();
    dlg.add_response("cancel", "Cancel");
    dlg.add_response("ok", action);
    dlg.set_response_appearance("ok", adw::ResponseAppearance::Destructive);
    dlg.set_close_response("cancel");
    dlg.connect_response(None, move |_, resp| {
        if resp == "ok" {
            on_ok();
        }
    });
    dlg.present(Some(parent));
}
