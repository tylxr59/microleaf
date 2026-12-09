//! Pairing dialog: mDNS scan or manual IP, then wait for the button press.

use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::glib;

use super::Ui;
use super::worker::background;
use crate::api::{self, API_PORT, Nanoleaf};
use crate::discovery;
use crate::store::Device;

pub fn open(ui: &Rc<Ui>) {
    let cancel = Arc::new(AtomicBool::new(false));
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    let page = adw::PreferencesPage::new();
    tv.set_content(Some(&page));
    let dialog =
        adw::Dialog::builder().title("Pair a Nanoleaf").content_width(460).content_height(520).child(&tv).build();

    let found_group = adw::PreferencesGroup::builder()
        .title("Found on the network")
        .description("Only works if mDNS reaches this computer. Otherwise enter the IP below.")
        .build();
    let scan_btn = gtk::Button::builder()
        .icon_name("view-refresh-symbolic")
        .tooltip_text("Scan again")
        .valign(gtk::Align::Center)
        .build();
    scan_btn.add_css_class("flat");
    found_group.set_header_suffix(Some(&scan_btn));
    let found = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
    found.add_css_class("boxed-list");
    found_group.add(&found);
    page.add(&found_group);

    let addr = adw::PreferencesGroup::builder().title("Address").build();
    let host = adw::EntryRow::builder().title("IP address").build();
    addr.add(&host);
    page.add(&addr);

    let g3 = adw::PreferencesGroup::new();
    let status = gtk::Label::builder()
        .wrap(true)
        .xalign(0.0)
        .label("Click Pair, then hold the controller's power button for 5–7 seconds until the lights flash.")
        .build();
    g3.add(&status);
    let pair_btn = gtk::Button::builder().label("Pair").halign(gtk::Align::End).margin_top(12).build();
    pair_btn.add_css_class("suggested-action");
    g3.add(&pair_btn);
    page.add(&g3);

    let c = cancel.clone();
    dialog.connect_closed(move |_| c.store(true, Ordering::Relaxed));

    let scan = {
        let (found, scan_btn, host) = (found.clone(), scan_btn.clone(), host.clone());
        Rc::new(move || {
            found.remove_all();
            found.append(&adw::ActionRow::builder().title("Scanning…").build());
            scan_btn.set_sensitive(false);
            let (found, scan_btn, host) = (found.clone(), scan_btn.clone(), host.clone());
            glib::spawn_future_local(async move {
                let res = background(|| discovery::discover(Duration::from_secs(3))).await;
                found.remove_all();
                scan_btn.set_sensitive(true);
                let list = res.and_then(Result::ok).unwrap_or_default();
                if list.is_empty() {
                    found.append(
                        &adw::ActionRow::builder()
                            .title("Nothing found")
                            .subtitle("Enter the IP address instead")
                            .build(),
                    );
                }
                for f in list {
                    let row = adw::ActionRow::builder()
                        .title(f.name())
                        .subtitle(format!("{} · {}", f.ip, f.model()))
                        .activatable(true)
                        .use_markup(false)
                        .build();
                    let (h, target) = (host.clone(), format_target(&f.ip, f.port));
                    row.connect_activated(move |_| h.set_text(&target));
                    found.append(&row);
                }
            });
        })
    };
    let s = scan.clone();
    scan_btn.connect_clicked(move |_| s());
    scan();

    let (w, d) = (Rc::downgrade(ui), dialog.clone());
    pair_btn.connect_clicked(move |btn| {
        let target = host.text().trim().to_string();
        if target.is_empty() {
            status.set_text("Enter the controller's IP address.");
            return;
        }
        btn.set_sensitive(false);
        status.set_text("Waiting… hold the power button for 5–7 seconds until the lights flash.");
        let (w, d, btn, status, cancel) = (w.clone(), d.clone(), btn.clone(), status.clone(), cancel.clone());
        glib::spawn_future_local(async move {
            let res = background(move || {
                let (host, port) = parse_target(&target);
                wait_for_token(&host, port, &cancel)
            })
            .await;
            let Some(ui) = w.upgrade() else { return };
            match res {
                Some(Ok(Some(dev))) => {
                    // Close first so toasts land on whatever is underneath.
                    d.close();
                    if let Err(e) = ui.store.borrow_mut().upsert(dev.clone()) {
                        ui.toast(&format!("Couldn't save settings: {e}"));
                    }
                    ui.toast(&format!("Paired {}", dev.name));
                    ui.use_device(dev);
                }
                Some(Ok(None)) | None => {} // dialog closed
                Some(Err(e)) => {
                    btn.set_sensitive(true);
                    status.set_text(&e);
                }
            }
        });
    });

    dialog.present(Some(&ui.window));
}

/// `host` or `host:port` (IPv6 as `[addr]:port`) for the address field.
fn format_target(host: &str, port: u16) -> String {
    match (port, host.contains(':')) {
        (API_PORT, _) => host.to_string(),
        (_, true) => format!("[{host}]:{port}"),
        (_, false) => format!("{host}:{port}"),
    }
}

/// Split the address field into host and port (default [`API_PORT`]).
fn parse_target(text: &str) -> (String, u16) {
    if let Some(rest) = text.strip_prefix('[')
        && let Some((host, tail)) = rest.split_once(']')
    {
        let port = tail.strip_prefix(':').and_then(|p| p.parse().ok()).unwrap_or(API_PORT);
        return (host.to_string(), port);
    }
    match text.split_once(':') {
        // Exactly one colon: IPv4 or a hostname with a port. More is bare IPv6.
        Some((host, port)) if !port.contains(':') => (host.to_string(), port.parse().unwrap_or(API_PORT)),
        _ => (text.to_string(), API_PORT),
    }
}

/// Poll POST /new until the user opens the pairing window (60 s), or cancel.
fn wait_for_token(host: &str, port: u16, cancel: &AtomicBool) -> Result<Option<Device>, String> {
    let deadline = Instant::now() + Duration::from_secs(60);
    let token = loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        match api::pair(host, port, api::DEFAULT_TIMEOUT) {
            Ok(t) => break t,
            Err(api::Error::PairingNotActive) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_secs(1))
            }
            Err(api::Error::PairingNotActive) => {
                return Err("Timed out. Hold the power button until the lights flash, then try again.".into());
            }
            Err(e) => return Err(e.to_string()),
        }
    };
    let info = Nanoleaf::new(host, &token, port).info().map_err(|e| e.to_string())?;
    let s = |k: &str| info[k].as_str().unwrap_or_default().to_string();
    let name = Some(s("name")).filter(|n| !n.is_empty()).unwrap_or_else(|| host.to_string());
    Ok(Some(Device { name, host: host.to_string(), token, port, model: s("model") }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_round_trip() {
        for (host, port) in [("192.0.2.7", API_PORT), ("192.0.2.7", 16999), ("fe80::1", 16999), ("fe80::1", API_PORT)] {
            assert_eq!(parse_target(&format_target(host, port)), (host.to_string(), port));
        }
        assert_eq!(parse_target("nanoleaf.local:8080"), ("nanoleaf.local".into(), 8080));
    }
}
