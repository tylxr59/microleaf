//! Conversions between RGB (0-255), Nanoleaf HSB (h 0-359, s/b 0-100) and hex.

use serde_json::Value;

pub type Rgb = (u8, u8, u8);

pub fn hsb_to_rgb(h: f64, s: f64, b: f64) -> Rgb {
    let h = h.rem_euclid(360.0) / 60.0;
    let s = (s / 100.0).clamp(0.0, 1.0);
    let v = (b / 100.0).clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
    let (r, g, bl) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    let to = |f: f64| ((f + m) * 255.0).round() as u8;
    (to(r), to(g), to(bl))
}

pub fn rgb_to_hsb((r, g, b): Rgb) -> (u32, u32, u32) {
    let (r, g, b) = (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let s = if max == 0.0 { 0.0 } else { d / max };
    ((h.round() as u32) % 360, (s * 100.0).round() as u32, (max * 100.0).round() as u32)
}

pub fn to_hex((r, g, b): Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

pub fn from_hex(text: &str) -> Option<Rgb> {
    let t = text.trim().trim_start_matches('#');
    let t: String = if t.len() == 3 { t.chars().flat_map(|c| [c, c]).collect() } else { t.to_string() };
    if t.len() != 6 || !t.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&t[i..i + 2], 16).ok();
    Some((byte(0)?, byte(2)?, byte(4)?))
}

/// Approximate blackbody color (Tanner Helland's fit), for UI swatches.
pub fn kelvin_to_rgb(k: f64) -> Rgb {
    let t = k / 100.0;
    let (r, g, b) = if t <= 66.0 {
        let g = 99.470_802_586_1 * t.ln() - 161.119_568_166_1;
        let b = if t <= 19.0 { 0.0 } else { 138.517_731_223_1 * (t - 10.0).ln() - 305.044_792_730_7 };
        (255.0, g, b)
    } else {
        (
            329.698_727_446 * (t - 60.0).powf(-0.133_204_759_2),
            288.122_169_528_3 * (t - 60.0).powf(-0.075_514_849_2),
            255.0,
        )
    };
    let c = |v: f64| v.round().clamp(0.0, 255.0) as u8;
    (c(r), c(g), c(b))
}

/// RGB colors of an effect palette ([{hue, saturation, brightness}, ...]).
pub fn palette_rgb(palette: &Value) -> Vec<Rgb> {
    palette
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|p| {
                    let f = |k: &str, d: f64| p[k].as_f64().unwrap_or(d);
                    hsb_to_rgb(f("hue", 0.0), f("saturation", 0.0), f("brightness", 100.0))
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex() {
        assert_eq!(from_hex("#f80"), Some((255, 136, 0)));
        assert_eq!(from_hex("00ff7f"), Some((0, 255, 127)));
        assert_eq!(from_hex("nope"), None);
        assert_eq!(from_hex("ééé"), None);
        assert_eq!(to_hex((1, 2, 255)), "#0102ff");
    }

    #[test]
    fn hsb_roundtrip() {
        for (h, s, b) in [(200, 50, 100), (0, 100, 100), (120, 100, 50), (359, 10, 90)] {
            let (h2, s2, b2) = rgb_to_hsb(hsb_to_rgb(h as f64, s as f64, b as f64));
            let hue_diff = (h2 as i32 - h).rem_euclid(360).min((h - h2 as i32).rem_euclid(360)); // circular
            assert!(hue_diff <= 1 && (s2 as i32 - s).abs() <= 1 && (b2 as i32 - b).abs() <= 1, "{h},{s},{b}");
        }
        assert_eq!(hsb_to_rgb(120.0, 100.0, 100.0), (0, 255, 0));
    }
}
