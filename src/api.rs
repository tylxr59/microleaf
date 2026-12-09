//! Client for the Nanoleaf local OpenAPI (HTTP on port 16021, UDP extControl
//! streaming on port 60222).

use std::collections::BTreeMap;
use std::fmt;
use std::net::{ToSocketAddrs, UdpSocket};
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::colors::Rgb;

pub const API_PORT: u16 = 16021;
pub const STREAM_PORT: u16 = 60222;
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub enum Error {
    /// Network failure (refused, timed out, DNS, ...).
    Unreachable { host: String, reason: String },
    /// POST /new was refused: the controller isn't in pairing mode.
    PairingNotActive,
    /// The auth token was rejected.
    Unauthorized,
    /// Any other non-2xx status.
    Http { status: u16, what: String },
    /// The controller answered with something we couldn't understand.
    Protocol(String),
    /// Local failure (sockets, files) outside an HTTP call.
    Io(std::io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Unreachable { host, reason } => write!(f, "Cannot reach {host}: {reason}"),
            Error::PairingNotActive => f.write_str(
                "Controller is not in pairing mode. Hold its power button for 5-7 seconds until \
                 the lights flash, then try again within 30 seconds.",
            ),
            Error::Unauthorized => f.write_str("Auth token rejected; pair the device again."),
            Error::Http { status, what } => write!(f, "{what} failed (HTTP {status})"),
            Error::Protocol(msg) => write!(f, "Unexpected reply from controller: {msg}"),
            Error::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Method {
    Get,
    Post,
    Put,
}

struct Reply {
    status: u16,
    body: Option<Value>,
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(timeout)).http_status_as_error(false).build().into()
}

fn request(agent: &ureq::Agent, host: &str, method: Method, url: &str, body: Option<&Value>) -> Result<Reply> {
    let res = match (method, body) {
        (Method::Get, _) => agent.get(url).call(),
        (Method::Post, Some(b)) => agent.post(url).send_json(b),
        (Method::Post, None) => agent.post(url).send_empty(),
        (Method::Put, Some(b)) => agent.put(url).send_json(b),
        (Method::Put, None) => agent.put(url).send_empty(),
    };
    let mut resp = res.map_err(|e| Error::Unreachable { host: host.to_string(), reason: e.to_string() })?;
    let status = resp.status().as_u16();
    let text = resp.body_mut().read_to_string().unwrap_or_default();
    let body = if text.trim().is_empty() { None } else { serde_json::from_str(&text).ok() };
    Ok(Reply { status, body })
}

/// Request an auth token. The controller must be in pairing mode (hold the
/// power button 5-7 s until the LEDs flash; the window lasts ~30 s).
pub fn pair(host: &str, port: u16, timeout: Duration) -> Result<String> {
    let url = format!("http://{}/api/v1/new", host_port(host, port));
    let reply = request(&agent(timeout), host, Method::Post, &url, None)?;
    match reply.status {
        403 => Err(Error::PairingNotActive),
        200 => reply
            .body
            .as_ref()
            .and_then(|b| b.get("auth_token"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| Error::Protocol("pairing reply had no auth_token".into())),
        status => Err(Error::Http { status, what: "Pairing".into() }),
    }
}

fn host_port(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}") // bare IPv6
    } else {
        format!("{host}:{port}")
    }
}

// ---------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeInfo {
    pub name: &'static str,
    /// Side length in layout units.
    pub side: f64,
    /// Polygon sides; 0 = no LEDs (connector/controller) or unknown, 2 = line segment.
    pub sides: u32,
    pub has_light: bool,
}

const fn shape(name: &'static str, side: f64, sides: u32, has_light: bool) -> ShapeInfo {
    ShapeInfo { name, side, sides, has_light }
}

/// shapeType values from the Nanoleaf OpenAPI documentation.
pub fn shape_info(shape_type: u32) -> ShapeInfo {
    match shape_type {
        0 => shape("Light Panels Triangle", 150.0, 3, true),
        1 => shape("Rhythm Module", 0.0, 0, false),
        2 => shape("Canvas Square", 100.0, 4, true),
        3 => shape("Canvas Control Square (master)", 100.0, 4, true),
        4 => shape("Canvas Control Square (passive)", 100.0, 4, true),
        7 => shape("Shapes Hexagon", 67.0, 6, true),
        8 => shape("Shapes Triangle", 134.0, 3, true),
        9 => shape("Shapes Mini Triangle", 67.0, 3, true),
        12 => shape("Shapes Controller", 0.0, 0, false),
        14 => shape("Elements Hexagon", 134.0, 6, true),
        15 => shape("Elements Hexagon Corner", 33.5, 0, true),
        16 => shape("Lines Connector", 11.0, 0, false),
        17 => shape("Light Lines", 154.0, 2, true),
        18 => shape("Light Lines Single Zone", 77.0, 2, true),
        19 => shape("Controller Cap", 11.0, 0, false),
        20 => shape("Power Connector", 11.0, 0, false),
        _ => shape("Unknown", 50.0, 0, true),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub id: u32,
    pub x: f64,
    pub y: f64,
    pub o: f64,
    pub shape_type: u32,
}

impl Panel {
    pub fn shape(&self) -> ShapeInfo {
        shape_info(self.shape_type)
    }

    pub fn has_light(&self) -> bool {
        self.shape().has_light
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub panels: Vec<Panel>,
    pub side_length: f64,
    pub global_orientation: f64,
}

impl Layout {
    /// Parse the `panelLayout` object of the info reply.
    pub fn from_value(panel_layout: &Value) -> Layout {
        let layout = &panel_layout["layout"];
        let num = |v: &Value| v.as_f64().unwrap_or(0.0);
        let panels = layout["positionData"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|p| {
                        Some(Panel {
                            id: u32::try_from(p.get("panelId")?.as_u64()?).ok()?,
                            x: num(&p["x"]),
                            y: num(&p["y"]),
                            o: num(&p["o"]),
                            shape_type: p["shapeType"].as_u64().unwrap_or(0) as u32,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Layout {
            panels,
            side_length: num(&layout["sideLength"]),
            global_orientation: num(&panel_layout["globalOrientation"]["value"]),
        }
    }

    pub fn lit_panels(&self) -> impl Iterator<Item = &Panel> {
        self.panels.iter().filter(|p| p.has_light())
    }

    pub fn lit_ids(&self) -> Vec<u32> {
        self.lit_panels().map(|p| p.id).collect()
    }
}

// ---------------------------------------------------------------------------
// Animation data
// ---------------------------------------------------------------------------

/// Per-panel frames: panel id -> [(color, transition in 1/10 s)].
pub type Frames = BTreeMap<u32, Vec<(Rgb, u32)>>;

/// animData for a static effect: one frame per panel.
pub fn static_anim_data(colors: &BTreeMap<u32, Rgb>, transition: u32) -> String {
    let frames: Frames = colors.iter().map(|(&id, &c)| (id, vec![(c, transition)])).collect();
    custom_anim_data(&frames)
}

/// animData for an animated custom effect.
pub fn custom_anim_data(frames: &Frames) -> String {
    let mut parts = vec![frames.len().to_string()];
    for (id, seq) in frames {
        parts.push(id.to_string());
        parts.push(seq.len().to_string());
        for ((r, g, b), t) in seq {
            parts.extend([r.to_string(), g.to_string(), b.to_string(), "0".into(), t.to_string()]);
        }
    }
    parts.join(" ")
}

/// Inverse of [`custom_anim_data`]; also reads static effects.
pub fn parse_anim_data(anim_data: &str) -> Option<Frames> {
    let toks: Vec<u32> = anim_data.split_whitespace().map(str::parse).collect::<std::result::Result<_, _>>().ok()?;
    let mut it = toks.into_iter();
    let n = it.next()?;
    let mut out = Frames::new();
    let byte = |v: u32| u8::try_from(v).ok();
    for _ in 0..n {
        let id = it.next()?;
        let nframes = it.next()?;
        let mut seq = Vec::with_capacity((nframes as usize).min(it.len() / 5));
        for _ in 0..nframes {
            let (r, g, b, _w, t) = (it.next()?, it.next()?, it.next()?, it.next()?, it.next()?);
            seq.push(((byte(r)?, byte(g)?, byte(b)?), t));
        }
        out.insert(id, seq);
    }
    Some(out)
}

/// A static-effect definition ready for [`Nanoleaf::add_effect`] / [`Nanoleaf::display_effect`].
pub fn static_effect(name: &str, colors: &BTreeMap<u32, Rgb>, transition: u32) -> Value {
    json!({
        "animName": name,
        "animType": "static",
        "animData": static_anim_data(colors, transition),
        "loop": false,
        "palette": [],
        "colorType": "HSB",
        "version": "2.0",
    })
}

/// One extControl v2 UDP frame. `transition` is in 1/10 s.
pub fn stream_packet(colors: &BTreeMap<u32, Rgb>, transition: u16) -> Vec<u8> {
    let entries: Vec<_> = colors.iter().filter_map(|(&id, &c)| Some((u16::try_from(id).ok()?, c))).collect();
    let mut pkt = Vec::with_capacity(2 + entries.len() * 8);
    pkt.extend_from_slice(&(entries.len() as u16).to_be_bytes());
    for (id, (r, g, b)) in entries {
        pkt.extend_from_slice(&id.to_be_bytes());
        pkt.extend_from_slice(&[r, g, b, 0]);
        pkt.extend_from_slice(&transition.to_be_bytes());
    }
    pkt
}

// ---------------------------------------------------------------------------
// Device
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Nanoleaf {
    pub host: String,
    pub token: String,
    pub port: u16,
    pub stream_port: u16,
    agent: ureq::Agent,
}

impl Nanoleaf {
    pub fn new(host: &str, token: &str, port: u16) -> Self {
        Self::with_timeout(host, token, port, DEFAULT_TIMEOUT)
    }

    pub fn with_timeout(host: &str, token: &str, port: u16, timeout: Duration) -> Self {
        Nanoleaf {
            host: host.to_string(),
            token: token.to_string(),
            port,
            stream_port: STREAM_PORT,
            agent: agent(timeout),
        }
    }

    fn url(&self, path: &str) -> String {
        let base = format!("http://{}/api/v1/{}", host_port(&self.host, self.port), self.token);
        if path.is_empty() { base } else { format!("{base}/{path}") }
    }

    fn call(&self, method: Method, path: &str, body: Option<&Value>) -> Result<Option<Value>> {
        let reply = request(&self.agent, &self.host, method, &self.url(path), body)?;
        match reply.status {
            401 => Err(Error::Unauthorized),
            s if s >= 400 => Err(Error::Http { status: s, what: format!("{method:?} /{path}").to_uppercase() }),
            _ => Ok(reply.body),
        }
    }

    fn put(&self, path: &str, body: Value) -> Result<()> {
        self.call(Method::Put, path, Some(&body)).map(|_| ())
    }

    fn get(&self, path: &str) -> Result<Value> {
        Ok(self.call(Method::Get, path, None)?.unwrap_or(Value::Null))
    }

    /// PUT /effects {"write": {"command": .., ..fields}}.
    fn write(&self, command: &str, fields: Value) -> Result<Option<Value>> {
        let mut cmd = match fields {
            Value::Object(m) => m,
            _ => Map::new(),
        };
        cmd.insert("command".into(), command.into());
        self.call(Method::Put, "effects", Some(&json!({ "write": cmd })))
    }

    // -- info -------------------------------------------------------------

    pub fn info(&self) -> Result<Value> {
        self.get("")
    }

    pub fn layout(&self) -> Result<Layout> {
        Ok(Layout::from_value(&self.get("panelLayout")?))
    }

    pub fn identify(&self) -> Result<()> {
        self.call(Method::Put, "identify", None).map(|_| ())
    }

    // -- state ------------------------------------------------------------

    pub fn set_power(&self, on: bool) -> Result<()> {
        self.put("state", json!({ "on": { "value": on } }))
    }

    pub fn set_brightness(&self, value: u32, duration: Option<u32>) -> Result<()> {
        let mut v = json!({ "value": value.min(100) });
        if let Some(d) = duration.filter(|&d| d > 0) {
            v["duration"] = d.into();
        }
        self.put("state", json!({ "brightness": v }))
    }

    pub fn set_hsb(&self, hue: Option<u32>, sat: Option<u32>, bri: Option<u32>) -> Result<()> {
        let mut body = Map::new();
        if let Some(h) = hue {
            body.insert("hue".into(), json!({ "value": h % 360 }));
        }
        if let Some(s) = sat {
            body.insert("sat".into(), json!({ "value": s.min(100) }));
        }
        if let Some(b) = bri {
            body.insert("brightness".into(), json!({ "value": b.min(100) }));
        }
        if body.is_empty() { Ok(()) } else { self.put("state", Value::Object(body)) }
    }

    pub fn set_ct(&self, kelvin: u32) -> Result<()> {
        self.put("state", json!({ "ct": { "value": kelvin } }))
    }

    pub fn set_global_orientation(&self, degrees: i32) -> Result<()> {
        self.put("panelLayout", json!({ "globalOrientation": { "value": degrees.rem_euclid(360) } }))
    }

    // -- effects ----------------------------------------------------------

    pub fn effects_list(&self) -> Result<Vec<String>> {
        Ok(self
            .get("effects/effectsList")?
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default())
    }

    pub fn current_effect(&self) -> Result<String> {
        Ok(self.get("effects/select")?.as_str().unwrap_or_default().to_string())
    }

    pub fn select_effect(&self, name: &str) -> Result<()> {
        self.put("effects", json!({ "select": name }))
    }

    /// Full definitions of every saved effect.
    pub fn request_all(&self) -> Result<Vec<Value>> {
        let res = self.write("requestAll", json!({}))?.unwrap_or_default();
        Ok(res["animations"].as_array().cloned().unwrap_or_default())
    }

    pub fn request_effect(&self, name: &str) -> Result<Value> {
        Ok(self.write("request", json!({ "animName": name }))?.unwrap_or_default())
    }

    /// Plugins installed on the controller. Older firmware lacks the command,
    /// in which case this returns an empty list.
    pub fn request_plugins(&self) -> Vec<Value> {
        match self.write("requestPlugins", json!({})) {
            Ok(Some(res)) => res["plugins"].as_array().cloned().unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    /// Save an effect (an animation object as returned by `request_effect`).
    pub fn add_effect(&self, effect: &Value) -> Result<()> {
        self.write("add", without_command(effect)).map(|_| ())
    }

    /// Show an effect without saving it.
    pub fn display_effect(&self, effect: &Value) -> Result<()> {
        self.write("display", without_command(effect)).map(|_| ())
    }

    pub fn delete_effect(&self, name: &str) -> Result<()> {
        self.write("delete", json!({ "animName": name })).map(|_| ())
    }

    pub fn rename_effect(&self, name: &str, new_name: &str) -> Result<()> {
        self.write("rename", json!({ "animName": name, "newName": new_name })).map(|_| ())
    }

    // -- streaming (extControl v2) -----------------------------------------

    /// Switch the controller to external control and open a UDP socket for frames.
    pub fn start_stream(&self) -> Result<UdpSocket> {
        self.write("display", json!({ "animType": "extControl", "extControlVersion": "v2" }))?;
        let target = (self.host.trim_start_matches('[').trim_end_matches(']'), self.stream_port);
        let addr = target
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| Error::Unreachable { host: self.host.clone(), reason: "no address found".into() })?;
        let sock = UdpSocket::bind(if addr.is_ipv6() { "[::]:0" } else { "0.0.0.0:0" })?;
        sock.connect(addr)?;
        Ok(sock)
    }

    /// Send one frame on a socket from [`Nanoleaf::start_stream`].
    pub fn send_frame(sock: &UdpSocket, colors: &BTreeMap<u32, Rgb>, transition: u16) -> Result<()> {
        sock.send(&stream_packet(colors, transition))?;
        Ok(())
    }
}

fn without_command(effect: &Value) -> Value {
    let mut e = effect.clone();
    if let Some(m) = e.as_object_mut() {
        m.remove("command");
    }
    e
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anim_data_roundtrip() {
        let mut frames = Frames::new();
        frames.insert(5, vec![((1, 2, 3), 4), ((5, 6, 7), 8)]);
        frames.insert(9, vec![((0, 0, 0), 1)]);
        assert_eq!(parse_anim_data(&custom_anim_data(&frames)), Some(frames));
        assert_eq!(parse_anim_data("2 1 1 0 0"), None, "truncated data is rejected");
        assert_eq!(parse_anim_data("1 1 1 300 0 0 0 1"), None, "out-of-range colors are rejected");
    }

    #[test]
    fn packet_layout() {
        let colors = BTreeMap::from([(1001, (255, 0, 0)), (1002, (0, 0, 255))]);
        let pkt = stream_packet(&colors, 2);
        assert_eq!(&pkt[..2], &[0, 2]);
        assert_eq!(&pkt[2..10], &[0x03, 0xE9, 255, 0, 0, 0, 0, 2]);
        assert_eq!(pkt.len(), 18);
    }

    #[test]
    fn ipv6_hosts_are_bracketed() {
        assert_eq!(host_port("fe80::1", 16021), "[fe80::1]:16021");
        assert_eq!(host_port("192.168.1.2", 16021), "192.168.1.2:16021");
    }
}
