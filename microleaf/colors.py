"""Color conversions between RGB (0-255), Nanoleaf HSB (h 0-359, s/b 0-100) and hex."""

from __future__ import annotations

import colorsys
import math

RGB = tuple[int, int, int]


def hsb_to_rgb(h: float, s: float, b: float) -> RGB:
    r, g, bl = colorsys.hsv_to_rgb((h % 360) / 360, s / 100, b / 100)
    return round(r * 255), round(g * 255), round(bl * 255)


def rgb_to_hsb(rgb: RGB) -> tuple[int, int, int]:
    h, s, v = colorsys.rgb_to_hsv(*(c / 255 for c in rgb))
    return round(h * 360) % 360, round(s * 100), round(v * 100)


def to_hex(rgb: RGB) -> str:
    return "#{:02x}{:02x}{:02x}".format(*rgb)


def from_hex(text: str) -> RGB:
    t = text.strip().lstrip("#")
    if len(t) == 3:
        t = "".join(c * 2 for c in t)
    if len(t) != 6:
        raise ValueError(f"bad color {text!r}")
    return int(t[0:2], 16), int(t[2:4], 16), int(t[4:6], 16)


def kelvin_to_rgb(k: float) -> RGB:
    """Approximate blackbody color (Tanner Helland's fit), for UI swatches."""
    t = k / 100
    if t <= 66:
        r = 255
        g = 99.4708025861 * math.log(t) - 161.1195681661
        b = 0 if t <= 19 else 138.5177312231 * math.log(t - 10) - 305.0447927307
    else:
        r = 329.698727446 * (t - 60) ** -0.1332047592
        g = 288.1221695283 * (t - 60) ** -0.0755148492
        b = 255
    clamp = lambda v: max(0, min(255, round(v)))  # noqa: E731
    return clamp(r), clamp(g), clamp(b)


def palette_rgb(palette: list[dict]) -> list[RGB]:
    return [hsb_to_rgb(p.get("hue", 0), p.get("saturation", 0), p.get("brightness", 100)) for p in palette]
