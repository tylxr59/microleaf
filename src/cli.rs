//! Command-line interface.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::thread::sleep;
use std::time::{Duration, Instant};

use clap::{Parser, Subcommand};
use serde_json::Value;

use crate::api::{self, API_PORT, Layout, Nanoleaf};
use crate::colors::{Rgb, from_hex, rgb_to_hsb};
use crate::discovery;
use crate::store::{Device, Store};

#[derive(Parser, Debug)]
#[command(name = "microleaf", version, about = "Control Nanoleaf panels over the local API.")]
pub struct Cli {
    /// Device name or IP (default: the default paired device)
    #[arg(short, long, global = true)]
    pub device: Option<String>,

    #[command(subcommand)]
    pub command: Option<Command>,
}

/// A duration in seconds: finite and not negative (`Duration` panics otherwise).
fn seconds(text: &str) -> Result<f64, String> {
    match text.parse::<f64>() {
        Ok(s) if s.is_finite() && s >= 0.0 => Ok(s),
        _ => Err(format!("expected a number of seconds, got '{text}'")),
    }
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Open the desktop app (the default with no command)
    Gui,
    /// Find controllers via mDNS
    Discover {
        #[arg(long, default_value_t = 3.0, value_parser = seconds)]
        timeout: f64,
    },
    /// Pair with a controller (hold its power button 5-7 s)
    Pair {
        host: String,
        #[arg(long, default_value_t = API_PORT)]
        port: u16,
        #[arg(long)]
        name: Option<String>,
        /// Seconds to keep retrying while you hold the button
        #[arg(long, default_value_t = 60.0, value_parser = seconds)]
        wait: f64,
    },
    /// List paired devices
    Devices,
    /// Remove a paired device
    Forget { device_key: String },
    /// Show state
    Info {
        #[arg(long)]
        json: bool,
    },
    /// Turn on
    On,
    /// Turn off
    Off,
    /// Set brightness 0-100
    Brightness {
        value: u32,
        /// Fade duration in seconds
        #[arg(long)]
        duration: Option<u32>,
    },
    /// Set a solid color, e.g. ff8800
    Color {
        #[arg(value_parser = parse_color)]
        color: Rgb,
        /// Also apply the color's value as brightness
        #[arg(long)]
        with_brightness: bool,
    },
    /// Set white color temperature in kelvin
    Ct { kelvin: u32 },
    /// List, play, show, delete, rename, export or import effects
    Effects {
        #[command(subcommand)]
        action: Option<EffectsCommand>,
    },
    /// Show the panel layout
    Panels,
    /// Color individual panels: PANEL=RRGGBB ...
    Paint {
        panels: Vec<String>,
        /// Color for every panel first
        #[arg(long, value_parser = parse_color)]
        all: Option<Rgb>,
        /// Save as a static effect instead of previewing
        #[arg(long, value_name = "NAME")]
        save: Option<String>,
        /// Fade time in tenths of a second
        #[arg(long, default_value_t = 10)]
        transition: u32,
    },
    /// Flash the panels
    Identify,
    /// Set global orientation in degrees
    Orientation {
        #[arg(allow_negative_numbers = true)]
        degrees: i32,
    },
}

#[derive(Subcommand, Debug)]
pub enum EffectsCommand {
    /// List effects (* marks the active one)
    List,
    /// Play an effect
    Set { name: String },
    /// Print an effect's definition as JSON
    Show { name: String },
    /// Delete an effect
    Delete { name: String },
    /// Rename an effect
    Rename { name: String, new_name: String },
    /// Print all effect definitions as JSON
    Export,
    /// Add effects from a JSON file ("-" for stdin)
    Import { file: String },
}

fn parse_color(s: &str) -> Result<Rgb, String> {
    from_hex(s).ok_or_else(|| format!("bad color {s:?}; use RRGGBB"))
}

type CliResult = Result<(), String>;

/// `println!` that exits quietly when stdout is closed (e.g. piped into `head`)
/// instead of panicking.
macro_rules! out {
    ($($arg:tt)*) => {
        if writeln!(std::io::stdout(), $($arg)*).is_err() {
            std::process::exit(0);
        }
    };
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn device(store: &Store, key: Option<&str>) -> Result<Nanoleaf, String> {
    store
        .get(key)
        .map(Device::client)
        .ok_or_else(|| "No paired device. Run `microleaf discover`, then `microleaf pair <ip>`.".to_string())
}

/// Run a non-GUI command.
pub fn run(command: Command, device_key: Option<&str>) -> CliResult {
    let mut store = Store::open_default().map_err(err)?;
    let nl = || device(&store, device_key);
    match command {
        Command::Gui => unreachable!("handled by main"),
        Command::Discover { timeout } => {
            let found = discovery::discover(Duration::from_secs_f64(timeout)).map_err(err)?;
            if found.is_empty() {
                out!("No Nanoleaf controllers answered. If it's on another VLAN, pair by IP: microleaf pair <ip>");
            }
            for f in found {
                let fw = f.txt.get("srcvers").map(String::as_str).unwrap_or("?");
                out!(
                    "{:15} {:20} model={} fw={fw}",
                    f.ip,
                    f.name(),
                    if f.model().is_empty() { "?" } else { f.model() }
                );
            }
        }
        Command::Pair { host, port, name, wait } => {
            out!("Hold the controller's power button for 5-7 s until the lights flash...");
            let deadline = Instant::now() + Duration::from_secs_f64(wait);
            let token = loop {
                match api::pair(&host, port, api::DEFAULT_TIMEOUT) {
                    Ok(t) => break t,
                    Err(api::Error::PairingNotActive) if Instant::now() < deadline => sleep(Duration::from_secs(1)),
                    Err(api::Error::PairingNotActive) => return Err("Timed out waiting for pairing mode.".into()),
                    Err(e) => return Err(e.to_string()),
                }
            };
            let info = Nanoleaf::new(&host, &token, port).info().map_err(err)?;
            let s = |k: &str| info[k].as_str().unwrap_or_default().to_string();
            let dev = Device { name: name.unwrap_or_else(|| s("name")), host, token, port, model: s("model") };
            out!("Paired {} ({}) at {}", dev.name, dev.model, dev.host);
            store.upsert(dev).map_err(err)?;
        }
        Command::Devices => {
            for d in &store.devices {
                let mark = if store.default.as_deref().is_some_and(|k| k == d.host || k == d.name) { "*" } else { " " };
                out!("{mark} {:20} {}:{} {}", d.name, d.host, d.port, d.model);
            }
        }
        Command::Forget { device_key } => {
            out!("{}", if store.remove(&device_key).map_err(err)? { "Removed." } else { "No such device." });
        }
        Command::Info { json } => {
            let info = nl()?.info().map_err(err)?;
            if json {
                out!("{}", serde_json::to_string_pretty(&info).map_err(err)?);
                return Ok(());
            }
            let st = &info["state"];
            let v = |k: &str| st[k]["value"].to_string();
            out!("{}  model={}  firmware={}", s(&info["name"]), s(&info["model"]), s(&info["firmwareVersion"]));
            out!(
                "power={}  brightness={}  mode={}  hue={}  sat={}  ct={}",
                if st["on"]["value"].as_bool().unwrap_or(false) { "on" } else { "off" },
                v("brightness"),
                s(&st["colorMode"]),
                v("hue"),
                v("sat"),
                v("ct")
            );
            let panels = Layout::from_value(&info["panelLayout"]).lit_panels().count();
            out!("effect={}  panels={panels}", s(&info["effects"]["select"]));
        }
        Command::On => nl()?.set_power(true).map_err(err)?,
        Command::Off => nl()?.set_power(false).map_err(err)?,
        Command::Brightness { value, duration } => nl()?.set_brightness(value, duration).map_err(err)?,
        Command::Color { color, with_brightness } => {
            let (h, s, b) = rgb_to_hsb(color);
            nl()?.set_hsb(Some(h), Some(s), with_brightness.then_some(b)).map_err(err)?;
        }
        Command::Ct { kelvin } => nl()?.set_ct(kelvin).map_err(err)?,
        Command::Effects { action } => effects(&nl()?, action.unwrap_or(EffectsCommand::List))?,
        Command::Panels => {
            let layout = nl()?.layout().map_err(err)?;
            out!("global orientation: {}°", layout.global_orientation);
            for p in &layout.panels {
                out!("{:6}  {:28} x={:7.1} y={:7.1} o={}", p.id, p.shape().name, p.x, p.y, p.o);
            }
        }
        Command::Paint { panels, all, save, transition } => {
            let nl = nl()?;
            let mut colors: BTreeMap<u32, Rgb> = BTreeMap::new();
            if let Some(c) = all {
                colors.extend(nl.layout().map_err(err)?.lit_ids().into_iter().map(|id| (id, c)));
            }
            for spec in &panels {
                let (id, col) = spec.split_once('=').ok_or_else(|| format!("expected PANEL=RRGGBB, got {spec:?}"))?;
                let id: u32 = id.parse().map_err(|_| format!("bad panel id {id:?}"))?;
                colors.insert(id, parse_color(col)?);
            }
            if colors.is_empty() {
                return Err("Nothing to paint; give PANEL=RRGGBB pairs or --all RRGGBB".into());
            }
            match save {
                Some(name) => {
                    nl.add_effect(&api::static_effect(&name, &colors, transition)).map_err(err)?;
                    nl.select_effect(&name).map_err(err)?;
                }
                None => {
                    nl.display_effect(&api::static_effect("microleaf preview", &colors, transition)).map_err(err)?
                }
            }
        }
        Command::Identify => nl()?.identify().map_err(err)?,
        Command::Orientation { degrees } => nl()?.set_global_orientation(degrees).map_err(err)?,
    }
    Ok(())
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("?")
}

fn effects(nl: &Nanoleaf, action: EffectsCommand) -> CliResult {
    match action {
        EffectsCommand::List => {
            let current = nl.current_effect().map_err(err)?;
            for name in nl.effects_list().map_err(err)? {
                out!("{}{name}", if name == current { "* " } else { "  " });
            }
        }
        EffectsCommand::Set { name } => nl.select_effect(&name).map_err(err)?,
        EffectsCommand::Show { name } => {
            out!("{}", serde_json::to_string_pretty(&nl.request_effect(&name).map_err(err)?).map_err(err)?)
        }
        EffectsCommand::Delete { name } => nl.delete_effect(&name).map_err(err)?,
        EffectsCommand::Rename { name, new_name } => nl.rename_effect(&name, &new_name).map_err(err)?,
        EffectsCommand::Export => {
            out!("{}", serde_json::to_string_pretty(&nl.request_all().map_err(err)?).map_err(err)?)
        }
        EffectsCommand::Import { file } => {
            let text = if file == "-" {
                let mut t = String::new();
                std::io::stdin().read_to_string(&mut t).map_err(err)?;
                t
            } else {
                std::fs::read_to_string(&file).map_err(err)?
            };
            let data: Value = serde_json::from_str(&text).map_err(err)?;
            let list = match data {
                Value::Array(a) => a,
                other => vec![other],
            };
            for eff in list {
                if !eff.is_object() || !eff["animName"].is_string() {
                    return Err("each effect must be an object with an animName".into());
                }
                nl.add_effect(&eff).map_err(err)?;
                out!("added {}", s(&eff["animName"]));
            }
        }
    }
    Ok(())
}
