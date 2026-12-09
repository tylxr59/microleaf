//! An approximation of what the panels are showing, for the Home preview.
//!
//! The controller doesn't report live panel colors, so this is rebuilt from
//! the device state: solid colors and static effects are exact, custom
//! animations replay their frames, and motion (plugin) effects drift through
//! their palette.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::api::{Frames, parse_anim_data};
use crate::colors::{Rgb, hsb_to_rgb, kelvin_to_rgb, palette_rgb};

/// Seconds for a motion effect to drift through its whole palette.
const PALETTE_PERIOD: f64 = 8.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Scene {
    Off,
    Solid(Rgb),
    /// Per-panel `(color, transition in tenths of a second)` sequences, looped.
    Frames(Frames),
    Palette(Vec<Rgb>),
    /// Something we can't reproduce (a streamed or temporary effect).
    Unknown,
}

impl Scene {
    /// Work out the scene from the `/api/v1/` info and the saved effects.
    pub fn from_state(info: &Value, effects: &[Value]) -> Scene {
        let st = &info["state"];
        if !st["on"]["value"].as_bool().unwrap_or(false) {
            return Scene::Off;
        }
        match st["colorMode"].as_str() {
            Some("hs") => Scene::Solid(hsb_to_rgb(
                st["hue"]["value"].as_f64().unwrap_or(0.0),
                st["sat"]["value"].as_f64().unwrap_or(0.0),
                100.0,
            )),
            Some("ct") => Scene::Solid(kelvin_to_rgb(st["ct"]["value"].as_f64().unwrap_or(4000.0))),
            _ => {
                let name = info["effects"]["select"].as_str().unwrap_or_default();
                effects.iter().find(|e| e["animName"] == name).map_or(Scene::Unknown, Scene::from_effect)
            }
        }
    }

    pub fn from_effect(eff: &Value) -> Scene {
        if let Some(frames) = eff["animData"].as_str().and_then(parse_anim_data) {
            return Scene::Frames(frames);
        }
        match palette_rgb(&eff["palette"]) {
            p if p.is_empty() => Scene::Unknown,
            p if p.len() == 1 => Scene::Solid(p[0]),
            p => Scene::Palette(p),
        }
    }

    /// Whether the colors change over time.
    pub fn animated(&self) -> bool {
        match self {
            Scene::Frames(f) => f.values().any(|seq| seq.len() > 1),
            Scene::Palette(_) => true,
            _ => false,
        }
    }

    /// Panel colors `t` seconds in. `order` is the lit panels left to right,
    /// which spreads a palette across the layout. `None` leaves the panel
    /// undrawn (unknown).
    pub fn colors(&self, order: &[u32], t: f64) -> Option<BTreeMap<u32, Rgb>> {
        let all = |f: &dyn Fn(usize) -> Rgb| order.iter().enumerate().map(|(i, id)| (*id, f(i))).collect();
        match self {
            Scene::Unknown => None,
            Scene::Off => Some(all(&|_| (0, 0, 0))),
            Scene::Solid(c) => Some(all(&|_| *c)),
            Scene::Palette(p) => {
                let n = order.len().max(1) as f64;
                Some(all(&|i| palette_at(p, (t / PALETTE_PERIOD + i as f64 / n) * p.len() as f64)))
            }
            Scene::Frames(frames) => Some(
                order.iter().map(|id| (*id, frames.get(id).map_or((0, 0, 0), |seq| frame_at(seq, t * 10.0)))).collect(),
            ),
        }
    }
}

/// Position `x` along a looped palette, blending between neighbours.
fn palette_at(p: &[Rgb], x: f64) -> Rgb {
    let len = p.len();
    let x = x.rem_euclid(len as f64);
    let i = x.floor() as usize % len;
    lerp(p[i], p[(i + 1) % len], x.fract())
}

/// Color of one panel's looped frame sequence `tenths` into it. Each frame
/// fades in from the previous one over its transition time.
fn frame_at(seq: &[(Rgb, u32)], tenths: f64) -> Rgb {
    match seq {
        [] => (0, 0, 0),
        [(c, _)] => *c,
        _ => {
            let total: u32 = seq.iter().map(|(_, t)| (*t).max(1)).sum();
            let mut t = tenths.rem_euclid(total as f64);
            for (k, (c, dur)) in seq.iter().enumerate() {
                let dur = (*dur).max(1) as f64;
                if t < dur {
                    let prev = seq[(k + seq.len() - 1) % seq.len()].0;
                    return lerp(prev, *c, t / dur);
                }
                t -= dur;
            }
            seq[seq.len() - 1].0
        }
    }
}

fn lerp(a: Rgb, b: Rgb, t: f64) -> Rgb {
    let m = |x: u8, y: u8| (x as f64 + (y as f64 - x as f64) * t.clamp(0.0, 1.0)).round() as u8;
    (m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

/// Dim a color the way the brightness slider would (never fully black, so
/// a low brightness still reads as "on").
pub fn dim((r, g, b): Rgb, brightness: f64) -> Rgb {
    let k = 0.35 + 0.65 * (brightness / 100.0).clamp(0.0, 1.0);
    let f = |v: u8| (v as f64 * k).round() as u8;
    (f(r), f(g), f(b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn info(on: bool, mode: &str, select: &str) -> Value {
        json!({
            "state": {
                "on": {"value": on}, "colorMode": mode,
                "hue": {"value": 120}, "sat": {"value": 100}, "ct": {"value": 6500},
            },
            "effects": {"select": select},
        })
    }

    #[test]
    fn state_maps_to_scene() {
        assert_eq!(Scene::from_state(&info(false, "hs", ""), &[]), Scene::Off);
        assert_eq!(Scene::from_state(&info(true, "hs", ""), &[]), Scene::Solid((0, 255, 0)));
        assert!(matches!(Scene::from_state(&info(true, "ct", ""), &[]), Scene::Solid(_)));
        assert_eq!(Scene::from_state(&info(true, "effect", "*Dynamic*"), &[]), Scene::Unknown);
        let eff = json!({"animName": "Two", "palette": [
            {"hue": 0, "saturation": 100, "brightness": 100},
            {"hue": 240, "saturation": 100, "brightness": 100},
        ]});
        assert!(matches!(Scene::from_state(&info(true, "effect", "Two"), &[eff]), Scene::Palette(p) if p.len() == 2));
    }

    #[test]
    fn static_effect_is_exact() {
        let eff = json!({"animData": "2 1 1 255 0 0 0 10 2 1 0 0 255 0 10"});
        let scene = Scene::from_effect(&eff);
        assert!(!scene.animated());
        let c = scene.colors(&[1, 2, 3], 5.0).unwrap();
        assert_eq!((c[&1], c[&2], c[&3]), ((255, 0, 0), (0, 0, 255), (0, 0, 0)));
    }

    #[test]
    fn frames_fade_and_loop() {
        let seq = [((0, 0, 0), 10), ((200, 0, 0), 10)];
        assert_eq!(frame_at(&seq, 5.0), (100, 0, 0)); // halfway into frame 0 (from red)
        assert_eq!(frame_at(&seq, 15.0), (100, 0, 0)); // halfway into frame 1 (from black)
        assert_eq!(frame_at(&seq, 20.0), frame_at(&seq, 0.0));
    }

    #[test]
    fn palette_spreads_and_wraps() {
        let p = [(255, 0, 0), (0, 0, 255)];
        assert_eq!(palette_at(&p, 0.0), (255, 0, 0));
        assert_eq!(palette_at(&p, 1.0), (0, 0, 255));
        assert_eq!(palette_at(&p, 2.0), (255, 0, 0));
        assert_eq!(palette_at(&p, -1.0), (0, 0, 255));
    }

    #[test]
    fn dim_keeps_some_light() {
        assert_eq!(dim((200, 100, 0), 100.0), (200, 100, 0));
        assert_eq!(dim((200, 100, 0), 0.0), (70, 35, 0));
    }
}
