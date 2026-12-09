//! Development hook for README screenshots and headless UI checks.
//!
//! `MICROLEAF_SCREENSHOTS=<dir>:<page>,<page>` renders each listed page
//! (effects, color, paint, create, device) to `<dir>/<page>.png` once the
//! first refresh has had time to land, then quits. The paint page gets the
//! Rainbow fill so it shows color. Pair with `GDK_BACKEND=broadway` to run
//! without a display.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::{gdk, glib};

use super::Ui;

const VAR: &str = "MICROLEAF_SCREENSHOTS";

pub fn requested() -> bool {
    std::env::var_os(VAR).is_some()
}

pub fn maybe_start(ui: &Rc<Ui>) {
    let Ok(spec) = std::env::var(VAR) else { return };
    let Some((dir, pages)) = spec.rsplit_once(':') else {
        eprintln!("MICROLEAF_SCREENSHOTS must look like <dir>:<page>,<page>");
        return;
    };
    let dir = PathBuf::from(dir);
    let pages: VecDeque<String> = pages.split(',').map(str::trim).filter(|p| !p.is_empty()).map(String::from).collect();
    let w = Rc::downgrade(ui);
    glib::timeout_add_local_once(Duration::from_secs(3), move || {
        if let Some(ui) = w.upgrade() {
            next(ui, dir, pages);
        }
    });
}

fn next(ui: Rc<Ui>, dir: PathBuf, mut pages: VecDeque<String>) {
    let Some(page) = pages.pop_front() else {
        if let Some(app) = ui.window.application() {
            app.quit();
        }
        return;
    };
    ui.stack.set_visible_child_name(&page);
    if page == "paint" {
        ui.paint.rainbow(&ui);
    }
    let w = Rc::downgrade(&ui);
    glib::timeout_add_local(Duration::from_millis(2000), move || {
        let Some(ui) = w.upgrade() else { return glib::ControlFlow::Break };
        let path = dir.join(format!("{page}.png"));
        if !snapshot(&ui.window, &path) {
            return glib::ControlFlow::Continue; // not drawn yet; retry
        }
        println!("saved {}", path.display());
        next(ui, dir.clone(), pages.clone());
        glib::ControlFlow::Break
    });
}

fn snapshot(window: &adw::ApplicationWindow, path: &std::path::Path) -> bool {
    let (w, h) = (window.width(), window.height());
    if w == 0 || h == 0 {
        return false;
    }
    let paintable = gtk::WidgetPaintable::new(Some(window));
    let snap = gtk::Snapshot::new();
    paintable.snapshot(snap.upcast_ref::<gdk::Snapshot>(), w as f64, h as f64);
    let (Some(node), Some(renderer)) = (snap.to_node(), window.renderer()) else { return false };
    renderer.render_texture(&node, None).save_to_png(path).is_ok()
}
