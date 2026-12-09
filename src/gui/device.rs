//! Device settings dialog: controller info, orientation, identify and
//! paired-device management. Opened from the header's device menu.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use adw::prelude::*;

use super::util::{confirm, flat_icon_button};
use super::{Ui, pair};

pub struct DeviceSettings {
    dialog: adw::PreferencesDialog,
    rows: Vec<(&'static str, adw::ActionRow)>,
    orient: adw::SpinRow,
    dev_group: adw::PreferencesGroup,
    dev_rows: RefCell<Vec<adw::ActionRow>>,
}

impl DeviceSettings {
    pub fn new(weak: &Weak<Ui>) -> DeviceSettings {
        let root = adw::PreferencesPage::new();
        let dialog = adw::PreferencesDialog::builder().title("Device Settings").content_width(520).build();
        dialog.add(&root);
        let info = adw::PreferencesGroup::builder().title("Controller").build();
        root.add(&info);
        let rows: Vec<_> = [
            ("name", "Name"),
            ("model", "Model"),
            ("firmware", "Firmware"),
            ("address", "Address"),
            ("panels", "Panels"),
        ]
        .into_iter()
        .map(|(key, title)| {
            let r = adw::ActionRow::builder()
                .title(title)
                .subtitle("—")
                .subtitle_selectable(true)
                .use_markup(false)
                .build();
            r.add_css_class("property");
            info.add(&r);
            (key, r)
        })
        .collect();

        let layout = adw::PreferencesGroup::builder().title("Layout").build();
        root.add(&layout);
        let orient = adw::SpinRow::with_range(0.0, 359.0, 1.0);
        orient.set_title("Global orientation");
        orient.set_subtitle("Rotates effects to match how the panels are mounted");
        let apply = gtk::Button::builder().label("Apply").valign(gtk::Align::Center).build();
        orient.add_suffix(&apply);
        layout.add(&orient);
        let ident = adw::ActionRow::builder().title("Identify").subtitle("Flash the panels").build();
        let flash = gtk::Button::builder().label("Flash").valign(gtk::Align::Center).build();
        ident.add_suffix(&flash);
        layout.add(&ident);

        let dev_group = adw::PreferencesGroup::builder().title("Paired devices").build();
        let add = flat_icon_button("list-add-symbolic", "Pair a device");
        dev_group.set_header_suffix(Some(&add));
        root.add(&dev_group);

        let (w, o) = (weak.clone(), orient.clone());
        apply.connect_clicked(move |_| {
            let Some(ui) = w.upgrade() else { return };
            let deg = o.value() as i32;
            ui.run(
                move |ctx| ctx.nl()?.set_global_orientation(deg),
                move |ui, _| {
                    ui.toast(&format!("Orientation set to {deg}°"));
                    ui.refresh(false, true);
                },
            );
        });
        let w = weak.clone();
        flash.connect_clicked(move |_| {
            if let Some(ui) = w.upgrade() {
                ui.run(|ctx| ctx.nl()?.identify(), |_, _| {});
            }
        });
        let w = weak.clone();
        add.connect_clicked(move |_| {
            if let Some(ui) = w.upgrade() {
                pair::open(&ui);
            }
        });

        DeviceSettings { dialog, rows, orient, dev_group, dev_rows: RefCell::default() }
    }

    pub fn open(&self, ui: &Ui) {
        self.dialog.present(Some(&ui.window));
    }

    pub fn close(&self) {
        self.dialog.close();
    }

    fn row(&self, key: &str) -> Option<&adw::ActionRow> {
        self.rows.iter().find(|(k, _)| *k == key).map(|(_, r)| r)
    }

    pub fn sync(&self, ui: &Rc<Ui>) {
        let info = ui.info.borrow();
        let s = |k: &str| info[k].as_str().unwrap_or("—").to_string();
        let set = |key: &str, text: String| {
            if let Some(r) = self.row(key) {
                r.set_subtitle(&text);
            }
        };
        set("name", s("name"));
        set("model", s("model"));
        set("firmware", s("firmwareVersion"));
        set(
            "address",
            ui.device.borrow().as_ref().map(|d| format!("{}:{}", d.host, d.port)).unwrap_or_else(|| "—".into()),
        );
        let layout = ui.layout.borrow();
        set("panels", layout.lit_panels().count().to_string());
        self.orient.set_value(layout.global_orientation);
        drop(layout);
        drop(info);
        self.sync_devices(ui);
    }

    pub fn sync_devices(&self, ui: &Rc<Ui>) {
        for r in self.dev_rows.borrow_mut().drain(..) {
            self.dev_group.remove(&r);
        }
        let current = ui.device.borrow().as_ref().map(|d| d.host.clone());
        let devices = ui.store.borrow().devices.clone();
        for d in devices {
            let r = adw::ActionRow::builder()
                .title(&d.name)
                .subtitle(format!("{} · {}", d.host, d.model))
                .use_markup(false)
                .build();
            if current.as_deref() == Some(d.host.as_str()) {
                r.add_suffix(
                    &gtk::Image::builder().icon_name("object-select-symbolic").tooltip_text("Current").build(),
                );
            } else {
                let use_btn = gtk::Button::builder().label("Use").valign(gtk::Align::Center).build();
                let (w, dev) = (Rc::downgrade(ui), d.clone());
                use_btn.connect_clicked(move |_| {
                    if let Some(ui) = w.upgrade() {
                        ui.use_device(dev.clone());
                    }
                });
                r.add_suffix(&use_btn);
            }
            let forget = flat_icon_button("user-trash-symbolic", "Forget");
            let (w, host, name) = (Rc::downgrade(ui), d.host.clone(), d.name.clone());
            forget.connect_clicked(move |_| {
                let Some(ui) = w.upgrade() else { return };
                let (w, host) = (Rc::downgrade(&ui), host.clone());
                confirm(
                    &ui.device_settings.dialog,
                    &format!("Forget “{name}”?"),
                    "You'll need to pair it again to use it.",
                    "Forget",
                    move || {
                        if let Some(ui) = w.upgrade() {
                            ui.forget_device(&host);
                        }
                    },
                );
            });
            r.add_suffix(&forget);
            self.dev_group.add(&r);
            self.dev_rows.borrow_mut().push(r);
        }
    }
}
