//! A fake Nanoleaf Shapes controller implementing the OpenAPI subset microleaf uses.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::net::UdpSocket;
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::{Value, json};
use tiny_http::{Method, Response, Server};

pub const TOKEN: &str = "mocktoken0123456789abcdef0123456";
pub const FLOW: &str = "027842e4-e1d6-4a4c-a731-be74a1ebd4cf";
pub const WHEEL: &str = "6970681a-20b5-4c5e-8813-bdaebc4ee4fa";

#[derive(Debug)]
pub struct State {
    pub pairing_open: bool,
    pub on: bool,
    pub brightness: i64,
    pub hue: i64,
    pub sat: i64,
    pub ct: i64,
    pub color_mode: String,
    pub effects: BTreeMap<String, Value>,
    pub selected: String,
    pub orientation: i64,
    pub layout: Vec<Value>,
    pub identified: u32,
    pub displayed: Option<Value>,
    pub udp_packets: Vec<Vec<u8>>,
}

fn layout() -> Vec<Value> {
    let hex_in = 67.0 / (2.0 * (PI / 6.0).tan());
    let mini_in = 67.0 / (2.0 * (PI / 3.0).tan());
    let d = 2.0 * hex_in;
    let (c30, s30) = (30f64.to_radians().cos(), 30f64.to_radians().sin());
    let h1 = (d * c30, d * s30);
    let hexes = [(0.0, 0.0), h1, (h1.0 + d * c30, h1.1 - d * s30), (h1.0, h1.1 + d)];
    let mut out: Vec<Value> = hexes
        .iter()
        .enumerate()
        .map(|(i, (x, y))| json!({"panelId": 1001 + i, "x": x.round(), "y": y.round(), "o": 0, "shapeType": 7}))
        .collect();
    for (i, (x, y)) in [hexes[0], hexes[2]].iter().enumerate() {
        out.push(
            json!({"panelId": 2001 + i, "x": x.round(), "y": (y - hex_in - mini_in).round(), "o": 60, "shapeType": 9}),
        );
    }
    out.push(json!({"panelId": 0, "x": 0, "y": -30, "o": 0, "shapeType": 12}));
    out
}

fn effects() -> BTreeMap<String, Value> {
    let pal: Vec<Value> = [0, 120, 240]
        .iter()
        .map(|h| json!({"hue": h, "saturation": 100, "brightness": 100, "probability": 0}))
        .collect();
    let warm = "6 1001 1 255 180 100 0 10 1002 1 255 180 100 0 10 1003 1 255 180 100 0 10 \
                1004 1 255 180 100 0 10 2001 1 255 180 100 0 10 2002 1 255 180 100 0 10";
    BTreeMap::from([
        (
            "Northern Lights".into(),
            json!({
                "animName": "Northern Lights", "animType": "plugin", "colorType": "HSB", "palette": pal,
                "pluginType": "color", "pluginUuid": FLOW, "version": "2.0",
                "pluginOptions": [{"name": "transTime", "value": 24}, {"name": "linDirection", "value": "right"}, {"name": "loop", "value": true}]
            }),
        ),
        (
            "Prism".into(),
            json!({
                "animName": "Prism", "animType": "plugin", "colorType": "HSB", "palette": pal,
                "pluginType": "color", "pluginUuid": WHEEL, "version": "2.0",
                "pluginOptions": [{"name": "transTime", "value": 10}, {"name": "linDirection", "value": "left"},
                                  {"name": "loop", "value": true}, {"name": "nColorsPerFrame", "value": 2}]
            }),
        ),
        (
            "Warm White".into(),
            json!({
                "animName": "Warm White", "animType": "static", "colorType": "HSB", "palette": [],
                "animData": warm, "loop": false, "version": "2.0"
            }),
        ),
    ])
}

impl State {
    fn new() -> Self {
        State {
            pairing_open: true,
            on: true,
            brightness: 80,
            hue: 30,
            sat: 60,
            ct: 4000,
            color_mode: "effect".into(),
            effects: effects(),
            selected: "Northern Lights".into(),
            orientation: 0,
            layout: layout(),
            identified: 0,
            displayed: None,
            udp_packets: Vec::new(),
        }
    }

    fn panel_layout(&self) -> Value {
        json!({
            "layout": {"numPanels": self.layout.len(), "sideLength": 0, "positionData": self.layout},
            "globalOrientation": {"value": self.orientation, "max": 360, "min": 0}
        })
    }

    fn info(&self) -> Value {
        json!({
            "name": "Shapes 1234", "serialNo": "S0000", "manufacturer": "Nanoleaf", "firmwareVersion": "12.4.1",
            "model": "NL42",
            "state": {
                "on": {"value": self.on}, "brightness": {"value": self.brightness, "max": 100, "min": 0},
                "hue": {"value": self.hue, "max": 360, "min": 0}, "sat": {"value": self.sat, "max": 100, "min": 0},
                "ct": {"value": self.ct, "max": 6500, "min": 1200}, "colorMode": self.color_mode
            },
            "effects": {"select": self.selected, "effectsList": self.effects.keys().collect::<Vec<_>>()},
            "panelLayout": self.panel_layout(),
        })
    }

    /// Returns (status, body).
    fn handle(&mut self, method: &Method, path: &str, body: Value) -> (u16, Option<Value>) {
        let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        if parts.len() < 3 || parts[..2] != ["api", "v1"] {
            return (404, None);
        }
        if parts[2] == "new" {
            return if self.pairing_open { (200, Some(json!({"auth_token": TOKEN}))) } else { (403, None) };
        }
        if parts[2] != TOKEN {
            return (401, None);
        }
        let rest = &parts[3..];
        match method {
            Method::Get => {
                let mut node = self.info();
                for key in rest {
                    node = match node.get(*key) {
                        Some(v) => v.clone(),
                        None => return (404, None),
                    };
                }
                (200, Some(node))
            }
            Method::Put => self.put(rest, body),
            _ => (404, None),
        }
    }

    fn put(&mut self, rest: &[&str], body: Value) -> (u16, Option<Value>) {
        let int = |v: &Value| v["value"].as_i64().unwrap_or(0);
        match rest {
            ["state"] => {
                if let Some(v) = body.get("on") {
                    self.on = v["value"].as_bool().unwrap_or(false);
                }
                if let Some(v) = body.get("brightness") {
                    self.brightness = int(v);
                }
                if let Some(v) = body.get("hue") {
                    (self.hue, self.color_mode) = (int(v), "hs".into());
                }
                if let Some(v) = body.get("sat") {
                    (self.sat, self.color_mode) = (int(v), "hs".into());
                }
                if let Some(v) = body.get("ct") {
                    (self.ct, self.color_mode) = (int(v), "ct".into());
                }
                (204, None)
            }
            ["identify"] => {
                self.identified += 1;
                (204, None)
            }
            ["panelLayout"] => {
                self.orientation = int(&body["globalOrientation"]);
                (204, None)
            }
            ["effects"] => self.effects_put(body),
            _ => (404, None),
        }
    }

    fn effects_put(&mut self, body: Value) -> (u16, Option<Value>) {
        if let Some(name) = body["select"].as_str() {
            if !self.effects.contains_key(name) {
                return (404, None);
            }
            (self.selected, self.color_mode) = (name.into(), "effect".into());
            return (204, None);
        }
        let w = &body["write"];
        let name = w["animName"].as_str().unwrap_or_default().to_string();
        let mut fields = w.clone();
        if let Some(m) = fields.as_object_mut() {
            m.remove("command");
        }
        match w["command"].as_str().unwrap_or_default() {
            "requestAll" => (200, Some(json!({"animations": self.effects.values().collect::<Vec<_>>()}))),
            "request" => match self.effects.get(&name) {
                Some(e) => (200, Some(e.clone())),
                None => (404, None),
            },
            "requestPlugins" => (
                200,
                Some(json!({"plugins": [
                    {"uuid": FLOW, "name": "Flow", "type": "color", "description": "Colors flow across"},
                    {"uuid": WHEEL, "name": "Wheel", "type": "color", "description": "Rotating colors"},
                ]})),
            ),
            "add" => {
                self.effects.insert(name, fields);
                (204, None)
            }
            "display" => {
                self.displayed = Some(fields);
                (204, None)
            }
            "delete" => {
                if self.effects.remove(&name).is_some() {
                    (204, None)
                } else {
                    (404, None)
                }
            }
            "rename" => {
                let Some(mut e) = self.effects.remove(&name) else { return (404, None) };
                let new = w["newName"].as_str().unwrap_or_default().to_string();
                e["animName"] = new.clone().into();
                if self.selected == name {
                    self.selected = new.clone();
                }
                self.effects.insert(new, e);
                (204, None)
            }
            _ => (400, None),
        }
    }
}

pub struct Mock {
    pub port: u16,
    pub udp_port: u16,
    pub state: Arc<Mutex<State>>,
}

impl Mock {
    pub fn start() -> Mock {
        Mock::start_on("127.0.0.1:0")
    }

    pub fn start_on(addr: &str) -> Mock {
        let server = Server::http(addr).expect("bind mock");
        let port = server.server_addr().to_ip().expect("ip addr").port();
        let udp = UdpSocket::bind("127.0.0.1:0").expect("bind udp");
        let udp_port = udp.local_addr().unwrap().port();
        let state = Arc::new(Mutex::new(State::new()));

        let st = state.clone();
        thread::spawn(move || {
            for mut req in server.incoming_requests() {
                let mut text = String::new();
                let _ = req.as_reader().read_to_string(&mut text);
                let body = serde_json::from_str(&text).unwrap_or(Value::Null);
                let (status, reply) = st.lock().unwrap().handle(req.method(), req.url(), body);
                let data = reply.map(|v| v.to_string()).unwrap_or_default();
                let _ = req.respond(Response::from_string(data).with_status_code(status));
            }
        });
        let st = state.clone();
        thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = udp.recv(&mut buf) {
                st.lock().unwrap().udp_packets.push(buf[..n].to_vec());
            }
        });
        Mock { port, udp_port, state }
    }

    pub fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }
}
