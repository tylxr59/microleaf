//! GTK 4 / libadwaita desktop app.

mod canvas;
mod device;
mod editor;
mod effects;
mod home;
mod paint;
mod pair;
mod scene;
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
    switcher: adw::ViewSwitcher,
    device_menu: gtk::MenuButton,
    device_action: gtk::gio::SimpleAction,
    refresh_btn: gtk::Button,
    power: gtk::Switch,
    bri: gtk::Scale,
    bri_bar: gtk::Box,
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
    /// Bumped on every device switch so stale replies can be dropped.
    generation: Cell<u64>,

    pub home: home::HomePage,
    pub effects_page: effects::EffectsPage,
    pub paint: paint::PaintPage,
    pub editor: editor::EffectEditor,
    pub device_settings: device::DeviceSettings,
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
                .default_height(800)
                .content(&toasts)
                .build();
            let tv = adw::ToolbarView::new();
            toasts.set_child(Some(&tv));

            let stack = adw::ViewStack::new();
            let header = adw::HeaderBar::new();
            let switcher = adw::ViewSwitcher::builder().stack(&stack).policy(adw::ViewSwitcherPolicy::Wide).build();
            header.set_title_widget(Some(&switcher));
            let device_menu = gtk::MenuButton::builder()
                .label("microleaf")
                .tooltip_text("Devices and settings")
                .always_show_arrow(true)
                .build();
            device_menu.add_css_class("flat");
            header.pack_start(&device_menu);
            let power = gtk::Switch::builder().valign(gtk::Align::Center).tooltip_text("Power").build();
            header.pack_end(&power);
            let refresh_btn = gtk::Button::builder().icon_name("view-refresh-symbolic").tooltip_text("Refresh").build();
            header.pack_end(&refresh_btn);
            tv.add_top_bar(&header);

            let bri_bar = gtk::Box::builder().spacing(12).margin_start(18).margin_end(18).margin_bottom(6).build();
            bri_bar.append(
                &gtk::Image::builder().icon_name("display-brightness-symbolic").tooltip_text("Brightness").build(),
            );
            let (bri_box, bri) = util::value_scale(0.0, 100.0, 1.0);
            bri_bar.append(&bri_box);
            tv.add_top_bar(&bri_bar);

            let home = home::HomePage::new(weak);
            let effects_page = effects::EffectsPage::new(weak);
            let paint = paint::PaintPage::new(weak);
            for (widget, name, title, icon) in [
                (home.root.upcast_ref::<gtk::Widget>(), "home", "Home", "go-home-symbolic"),
                (effects_page.root.upcast_ref(), "effects", "Effects", "starred-symbolic"),
                (paint.root.upcast_ref(), "paint", "Paint", "applications-graphics-symbolic"),
            ] {
                stack.add_titled_with_icon(widget, Some(name), title, icon);
            }

            // Window actions behind the device menu. `device` is a radio
            // action whose state is the current device's host.
            let device_action =
                gtk::gio::SimpleAction::new_stateful("device", Some(glib::VariantTy::STRING), &"".to_variant());
            let w = weak.clone();
            device_action.connect_change_state(move |_, value| {
                let (Some(ui), Some(host)) = (w.upgrade(), value.and_then(|v| v.get::<String>())) else { return };
                let dev = ui.store.borrow().devices.iter().find(|d| d.host == host).cloned();
                if let Some(dev) = dev {
                    ui.use_device(dev);
                }
            });
            window.add_action(&device_action);
            let simple = |name: &str, f: fn(&Rc<Ui>)| {
                let action = gtk::gio::SimpleAction::new(name, None);
                let w = weak.clone();
                action.connect_activate(move |_, _| {
                    if let Some(ui) = w.upgrade() {
                        f(&ui);
                    }
                });
                window.add_action(&action);
            };
            simple("pair", pair::open);
            simple("settings", |ui| ui.device_settings.open(ui));
            simple("about", |ui| about(&ui.window));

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
            refresh_btn.connect_clicked(move |_| {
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
                if !on {
                    ui.home.show_off();
                }
                ui.run(move |ctx| ctx.nl()?.set_power(on), |ui, _| ui.refresh(false, false));
            });
            let w = weak.clone();
            bri.connect_value_changed(move |s| {
                let Some(ui) = w.upgrade() else { return };
                if ui.syncing.get() {
                    return;
                }
                ui.home.set_brightness(s.value());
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
                switcher,
                device_menu,
                device_action,
                refresh_btn,
                power,
                bri,
                bri_bar,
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
                generation: Cell::new(0),
                editor: editor::EffectEditor::new(weak),
                device_settings: device::DeviceSettings::new(weak),
                home,
                effects_page,
                paint,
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

    /// Show a toast where it can be seen: dialogs cover the window's toasts.
    pub fn toast(&self, text: &str) {
        let toast = adw::Toast::new(&glib::markup_escape_text(text));
        toast.set_timeout(3);
        let dialog = self.window.visible_dialog();
        match &dialog {
            Some(d) if self.editor.is(d) => self.editor.add_toast(toast),
            Some(d) if let Some(prefs) = d.downcast_ref::<adw::PreferencesDialog>() => prefs.add_toast(toast),
            _ => self.toasts.add_toast(toast),
        }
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

    /// Show or hide everything that needs a device.
    fn set_connected(&self, connected: bool) {
        self.content.set_visible_child_name(if connected { "main" } else { "empty" });
        for w in [self.switcher.upcast_ref::<gtk::Widget>(), self.power.upcast_ref(), self.refresh_btn.upcast_ref()] {
            w.set_visible(connected);
        }
        self.bri_bar.set_visible(connected);
    }

    fn show_empty(self: &Rc<Self>) {
        *self.device.borrow_mut() = None;
        self.device_settings.close();
        self.paint.stop_streaming();
        self.worker.submit(|ctx| *ctx = Ctx::default());
        self.set_connected(false);
        self.sync_devices();
    }

    pub fn use_device(self: &Rc<Self>, dev: Device) {
        if let Err(e) = self.store.borrow_mut().set_default(&dev.host) {
            self.toast(&format!("Couldn't save settings: {e}"));
        }
        let client = dev.client();
        *self.device.borrow_mut() = Some(dev);
        *self.device_plugins.borrow_mut() = None;
        self.generation.set(self.generation.get() + 1);
        self.paint.stop_streaming();
        self.set_connected(true);
        self.sync_devices();
        self.worker.submit(move |ctx| {
            ctx.nl = Some(client);
            ctx.stream = None;
        });
        self.refresh(true, true);
    }

    /// Rebuild the device menu and the settings dialog's device list.
    pub fn sync_devices(self: &Rc<Self>) {
        let current = self.device.borrow().as_ref().map(|d| (d.host.clone(), d.name.clone()));
        let (host, name) = current.unwrap_or_else(|| (String::new(), "microleaf".into()));
        self.device_menu.set_label(&name);
        self.device_action.set_state(&host.to_variant());

        let menu = gtk::gio::Menu::new();
        let devices = gtk::gio::Menu::new();
        for d in &self.store.borrow().devices {
            let item = gtk::gio::MenuItem::new(Some(&d.name), None);
            item.set_action_and_target_value(Some("win.device"), Some(&d.host.to_variant()));
            devices.append_item(&item);
        }
        menu.append_section(None, &devices);
        let manage = gtk::gio::Menu::new();
        manage.append(Some("Pair a Device…"), Some("win.pair"));
        if self.device.borrow().is_some() {
            manage.append(Some("Device Settings"), Some("win.settings"));
        }
        menu.append_section(None, &manage);
        let about = gtk::gio::Menu::new();
        about.append(Some("About microleaf"), Some("win.about"));
        menu.append_section(None, &about);
        self.device_menu.set_menu_model(Some(&menu));

        self.device_settings.sync_devices(self);
    }

    pub fn forget_device(self: &Rc<Self>, host: &str) {
        let saved = self.store.borrow_mut().remove(host);
        let current = self.device.borrow().as_ref().is_some_and(|d| d.host == host);
        if current {
            let next = self.store.borrow().get(None).cloned();
            match next {
                Some(d) => self.use_device(d),
                None => self.show_empty(),
            }
        } else {
            self.sync_devices();
        }
        // Toast last: forgetting the last device closes Device Settings.
        if let Err(e) = saved {
            self.toast(&format!("Couldn't save settings: {e}"));
        }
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
        let generation = self.generation.get();
        self.run(
            move |ctx| {
                let nl = ctx.nl()?;
                let info = nl.info()?;
                let effs = if effects { Some(nl.request_all()?) } else { None };
                Ok((info, effs, want_plugins.then(|| nl.request_plugins())))
            },
            move |ui, (info, effs, plug)| {
                if ui.generation.get() != generation {
                    return; // answered by a device we've since switched away from
                }
                *ui.layout.borrow_mut() = Layout::from_value(&info["panelLayout"]);
                *ui.info.borrow_mut() = info;
                if let Some(p) = plug {
                    *ui.device_plugins.borrow_mut() = Some(p);
                }
                if let Some(effs) = effs {
                    let catalog = plugins::catalog(ui.device_plugins.borrow().as_deref().unwrap_or(&[]), &effs);
                    *ui.effects.borrow_mut() = effs;
                    *ui.plugins.borrow_mut() = catalog;
                    ui.editor.set_plugins(ui);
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
        if layout || !self.home.has_layout() {
            self.home.set_layout(self);
            self.paint.canvas.set_layout(&self.layout.borrow());
        }
        self.home.sync(self);
        self.syncing.set(false);
        self.effects_page.populate(self);
        self.device_settings.sync(self);
    }
}

fn about(window: &adw::ApplicationWindow) {
    adw::AboutDialog::builder()
        .application_name("microleaf")
        .application_icon("microleaf")
        .version(env!("CARGO_PKG_VERSION"))
        .comments("Control Nanoleaf panels on your local network, no cloud account.")
        .website(env!("CARGO_PKG_REPOSITORY"))
        .issue_url(concat!(env!("CARGO_PKG_REPOSITORY"), "/issues"))
        .license_type(gtk::License::MitX11)
        .build()
        .present(Some(window));
}
