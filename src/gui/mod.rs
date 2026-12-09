//! GTK 4 / libadwaita desktop app.

mod canvas;
mod color;
mod create;
mod device;
mod effects;
mod paint;
mod pair;
mod shots;
mod util;
mod worker;

use std::cell::{Cell, RefCell};
use std::process::ExitCode;
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::{gdk, glib};
use serde_json::Value;

use crate::api::{self, Layout};
use crate::plugins::{self, PluginInfo};
use crate::store::{Device, Store};
use util::Debounce;
use worker::{Ctx, Worker};

pub const APP_ID: &str = "dev.microleaf.Microleaf";

const CSS: &str = "
.swatch-button { min-width: 32px; min-height: 32px; padding: 0; border-radius: 8px; }
.canvas-frame { border-radius: 12px; background: alpha(@view_fg_color, 0.04); }
.sidebar { padding: 12px; }
";

pub fn run() -> ExitCode {
    let mut flags = gtk::gio::ApplicationFlags::empty();
    if shots::requested() {
        // Never hand off to (and raise) an instance the user has open.
        flags |= gtk::gio::ApplicationFlags::NON_UNIQUE;
    }
    let app = adw::Application::builder().application_id(APP_ID).flags(flags).build();
    app.connect_startup(|_| {
        let css = gtk::CssProvider::new();
        css.load_from_string(CSS);
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(&display, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        }
    });
    app.connect_activate(|app| {
        if let Some(win) = app.active_window() {
            win.present();
            return;
        }
        let ui = Ui::new(app);
        ui.window.present();
        shots::maybe_start(&ui);
    });
    let quit = gtk::gio::ActionEntry::builder("quit").activate(|app: &adw::Application, _, _| app.quit()).build();
    app.add_action_entries([quit]);
    app.set_accels_for_action("app.quit", &["<Control>q"]);
    // GTK must not parse our CLI arguments.
    if app.run_with_args::<&str>(&[]) == glib::ExitCode::SUCCESS { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

/// Everything the window shows, plus the device state it mirrors.
pub struct Ui {
    pub window: adw::ApplicationWindow,
    toasts: adw::ToastOverlay,
    pub stack: adw::ViewStack,
    content: gtk::Stack,
    power: gtk::Switch,
    bri: gtk::Scale,
    bri_bar: gtk::Box,
    subtitle: gtk::Label,
    bri_debounce: Debounce,

    worker: Worker,
    pub store: RefCell<Store>,
    pub device: RefCell<Option<Device>>,
    pub info: RefCell<Value>,
    pub layout: RefCell<Layout>,
    pub effects: RefCell<Vec<Value>>,
    pub plugins: RefCell<Vec<PluginInfo>>,
    device_plugins: RefCell<Option<Vec<Value>>>,
    /// Set while pushing device state into widgets so handlers don't echo it back.
    pub syncing: Cell<bool>,

    pub effects_page: effects::EffectsPage,
    pub color_page: color::ColorPage,
    pub paint: paint::PaintPage,
    pub create: create::CreatePage,
    pub device_page: device::DevicePage,
}

impl Ui {
    fn new(app: &adw::Application) -> Rc<Ui> {
        let store = Store::open_default().unwrap_or_else(|e| {
            eprintln!("microleaf: couldn't read device list: {e}");
            Store { path: crate::store::config_dir().join("devices.json"), default: None, devices: Vec::new() }
        });

        let ui = Rc::new_cyclic(|weak: &Weak<Ui>| {
            let toasts = adw::ToastOverlay::new();
            let window = adw::ApplicationWindow::builder()
                .application(app)
                .title("microleaf")
                .default_width(1060)
                .default_height(760)
                .content(&toasts)
                .build();
            let tv = adw::ToolbarView::new();
            toasts.set_child(Some(&tv));

            let stack = adw::ViewStack::new();
            let header = adw::HeaderBar::new();
            header.set_title_widget(Some(
                &adw::ViewSwitcher::builder().stack(&stack).policy(adw::ViewSwitcherPolicy::Wide).build(),
            ));
            let subtitle = gtk::Label::builder().margin_start(8).ellipsize(gtk::pango::EllipsizeMode::End).build();
            subtitle.add_css_class("dim-label");
            header.pack_start(&subtitle);
            let power = gtk::Switch::builder().valign(gtk::Align::Center).tooltip_text("Power").build();
            header.pack_end(&power);
            let refresh = gtk::Button::builder().icon_name("view-refresh-symbolic").tooltip_text("Refresh").build();
            header.pack_end(&refresh);
            tv.add_top_bar(&header);

            let bri_bar = gtk::Box::builder().spacing(12).margin_start(18).margin_end(18).margin_bottom(6).build();
            bri_bar.append(
                &gtk::Image::builder().icon_name("display-brightness-symbolic").tooltip_text("Brightness").build(),
            );
            let (bri_box, bri) = util::value_scale(0.0, 100.0, 1.0);
            bri_bar.append(&bri_box);
            tv.add_top_bar(&bri_bar);

            let effects_page = effects::EffectsPage::new(weak);
            let color_page = color::ColorPage::new(weak);
            let paint = paint::PaintPage::new(weak);
            let create = create::CreatePage::new(weak);
            let device_page = device::DevicePage::new(weak);
            for (widget, name, title, icon) in [
                (effects_page.root.upcast_ref::<gtk::Widget>(), "effects", "Effects", "starred-symbolic"),
                (color_page.root.upcast_ref(), "color", "Color", "preferences-color-symbolic"),
                (paint.root.upcast_ref(), "paint", "Paint", "applications-graphics-symbolic"),
                (create.root.upcast_ref(), "create", "Create", "list-add-symbolic"),
                (device_page.root.upcast_ref(), "device", "Device", "preferences-system-symbolic"),
            ] {
                stack.add_titled_with_icon(widget, Some(name), title, icon);
            }

            let pair_btn = gtk::Button::builder().label("Pair a device").halign(gtk::Align::Center).build();
            pair_btn.add_css_class("pill");
            pair_btn.add_css_class("suggested-action");
            let empty = adw::StatusPage::builder()
                .icon_name("weather-clear-night-symbolic")
                .title("No Nanoleaf paired")
                .description(
                    "Pair a controller to get started. microleaf talks to it directly on your network, \
                     with no cloud account.",
                )
                .child(&pair_btn)
                .build();
            let content = gtk::Stack::builder().transition_type(gtk::StackTransitionType::Crossfade).build();
            content.add_named(&empty, Some("empty"));
            content.add_named(&stack, Some("main"));
            tv.set_content(Some(&content));

            let w = weak.clone();
            pair_btn.connect_clicked(move |_| {
                if let Some(ui) = w.upgrade() {
                    pair::open(&ui);
                }
            });
            let w = weak.clone();
            refresh.connect_clicked(move |_| {
                if let Some(ui) = w.upgrade() {
                    ui.refresh(true, false);
                }
            });
            let w = weak.clone();
            power.connect_active_notify(move |sw| {
                let Some(ui) = w.upgrade() else { return };
                if ui.syncing.get() || ui.device.borrow().is_none() {
                    return;
                }
                let on = sw.is_active();
                ui.run(move |ctx| ctx.nl()?.set_power(on), |_, _| {});
            });
            let w = weak.clone();
            bri.connect_value_changed(move |s| {
                let Some(ui) = w.upgrade() else { return };
                if ui.syncing.get() {
                    return;
                }
                let v = s.value() as u32;
                let w2 = Rc::downgrade(&ui);
                ui.bri_debounce.run(120, move || {
                    if let Some(ui) = w2.upgrade() {
                        ui.run(move |ctx| ctx.nl()?.set_brightness(v, None), |_, _| {});
                    }
                });
            });

            Ui {
                window,
                toasts,
                stack,
                content,
                power,
                bri,
                bri_bar,
                subtitle,
                bri_debounce: Debounce::default(),
                worker: Worker::new(),
                store: RefCell::new(store),
                device: RefCell::new(None),
                info: RefCell::new(Value::Null),
                layout: RefCell::new(Layout::default()),
                effects: RefCell::new(Vec::new()),
                plugins: RefCell::new(Vec::new()),
                device_plugins: RefCell::new(None),
                syncing: Cell::new(false),
                effects_page,
                color_page,
                paint,
                create,
                device_page,
            }
        });

        // The window owns the only strong reference.
        let keep = ui.clone();
        ui.window.connect_close_request(move |_| {
            let _ = &keep;
            glib::Propagation::Proceed
        });

        let first = ui.store.borrow().get(None).cloned();
        match first {
            Some(dev) => ui.use_device(dev),
            None => ui.show_empty(),
        }
        let w = Rc::downgrade(&ui);
        glib::timeout_add_seconds_local(15, move || {
            let Some(ui) = w.upgrade() else { return glib::ControlFlow::Break };
            if ui.device.borrow().is_some() && ui.window.is_active() && !ui.paint.streaming.get() {
                ui.refresh(false, false);
            }
            glib::ControlFlow::Continue
        });
        ui
    }

    // -- plumbing ----------------------------------------------------------

    pub fn toast(&self, text: &str) {
        let toast = adw::Toast::new(&glib::markup_escape_text(text));
        toast.set_timeout(3);
        self.toasts.add_toast(toast);
    }

    /// Run a device call on the worker; errors become toasts.
    pub fn run<R: Send + 'static>(
        self: &Rc<Self>,
        job: impl FnOnce(&mut Ctx) -> api::Result<R> + Send + 'static,
        ok: impl FnOnce(&Rc<Ui>, R) + 'static,
    ) {
        self.run_full(job, ok, |_, _| {});
    }

    /// Like `run`, with a toast on success.
    pub fn run_msg(self: &Rc<Self>, job: impl FnOnce(&mut Ctx) -> api::Result<()> + Send + 'static, msg: String) {
        self.run(job, move |ui, _| ui.toast(&msg));
    }

    pub fn run_full<R: Send + 'static>(
        self: &Rc<Self>,
        job: impl FnOnce(&mut Ctx) -> api::Result<R> + Send + 'static,
        ok: impl FnOnce(&Rc<Ui>, R) + 'static,
        err: impl FnOnce(&Rc<Ui>, &api::Error) + 'static,
    ) {
        let fut = self.worker.call(job);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Some(res) = fut.await else { return };
            let Some(ui) = weak.upgrade() else { return };
            match res {
                Ok(v) => ok(&ui, v),
                Err(e) => {
                    ui.toast(&e.to_string());
                    err(&ui, &e);
                }
            }
        });
    }

    fn show_empty(&self) {
        self.content.set_visible_child_name("empty");
        self.power.set_visible(false);
        self.bri_bar.set_visible(false);
        self.subtitle.set_text("");
    }

    pub fn use_device(self: &Rc<Self>, dev: Device) {
        if let Err(e) = self.store.borrow_mut().set_default(&dev.host) {
            self.toast(&format!("Couldn't save settings: {e}"));
        }
        let client = dev.client();
        self.subtitle.set_text(&dev.name);
        *self.device.borrow_mut() = Some(dev);
        *self.device_plugins.borrow_mut() = None;
        self.content.set_visible_child_name("main");
        self.power.set_visible(true);
        self.bri_bar.set_visible(true);
        self.worker.submit(move |ctx| {
            ctx.nl = Some(client);
            ctx.stream = None;
        });
        self.refresh(true, true);
    }

    pub fn forget_device(self: &Rc<Self>, host: &str) {
        if let Err(e) = self.store.borrow_mut().remove(host) {
            self.toast(&format!("Couldn't save settings: {e}"));
        }
        let current = self.device.borrow().as_ref().is_some_and(|d| d.host == host);
        if current {
            *self.device.borrow_mut() = None;
            let next = self.store.borrow().get(None).cloned();
            match next {
                Some(d) => self.use_device(d),
                None => self.show_empty(),
            }
        }
        self.device_page.sync_devices(self);
    }

    pub fn edit_effect(self: &Rc<Self>, eff: &Value) {
        self.create.load_effect(self, eff);
        self.stack.set_visible_child_name("create");
    }

    pub fn paint_effect(self: &Rc<Self>, eff: &Value) {
        self.paint.load_effect(self, eff);
        self.stack.set_visible_child_name("paint");
    }

    pub fn plugin_name(&self, uuid: &str) -> Option<String> {
        self.plugins.borrow().iter().find(|p| p.uuid == uuid).map(|p| p.name.clone())
    }

    // -- state -------------------------------------------------------------

    pub fn refresh(self: &Rc<Self>, effects: bool, layout: bool) {
        if self.device.borrow().is_none() {
            return;
        }
        let want_plugins = self.device_plugins.borrow().is_none();
        self.run(
            move |ctx| {
                let nl = ctx.nl()?;
                let info = nl.info()?;
                let effs = if effects { Some(nl.request_all()?) } else { None };
                Ok((info, effs, want_plugins.then(|| nl.request_plugins())))
            },
            move |ui, (info, effs, plug)| {
                *ui.layout.borrow_mut() = Layout::from_value(&info["panelLayout"]);
                *ui.info.borrow_mut() = info;
                if let Some(p) = plug {
                    *ui.device_plugins.borrow_mut() = Some(p);
                }
                if let Some(effs) = effs {
                    let catalog = plugins::catalog(ui.device_plugins.borrow().as_deref().unwrap_or(&[]), &effs);
                    *ui.effects.borrow_mut() = effs;
                    *ui.plugins.borrow_mut() = catalog;
                    ui.create.set_plugins(ui);
                    ui.paint.refresh_effects(ui);
                }
                ui.sync_ui(layout);
            },
        );
    }

    fn sync_ui(self: &Rc<Self>, layout: bool) {
        let info = self.info.borrow().clone();
        let st = &info["state"];
        self.syncing.set(true);
        self.power.set_active(st["on"]["value"].as_bool().unwrap_or(false));
        self.bri.set_value(st["brightness"]["value"].as_f64().unwrap_or(0.0));
        self.color_page.sync(st);
        self.syncing.set(false);
        if layout || !self.paint.canvas.has_layout() {
            self.paint.canvas.set_layout(&self.layout.borrow());
        }
        self.effects_page.populate(self);
        self.device_page.sync(self);
    }
}
