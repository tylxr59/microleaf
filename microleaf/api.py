"""Client for the Nanoleaf local OpenAPI (HTTP on port 16021, UDP streaming on 60222).

Only the Python standard library is used so the package has no runtime deps
beyond PyGObject for the GUI.
"""

from __future__ import annotations

import json
import socket
import struct
import urllib.error
import urllib.request
from dataclasses import dataclass
from typing import Any, Iterable

API_PORT = 16021
STREAM_PORT = 60222


class NanoleafError(Exception):
    """Any failure talking to a Nanoleaf controller."""


class PairingNotActive(NanoleafError):
    """POST /new was refused because the controller is not in pairing mode."""


class Unauthorized(NanoleafError):
    """The stored auth token was rejected."""


def _http(method: str, url: str, body: Any = None, timeout: float = 5.0) -> tuple[int, Any]:
    data = json.dumps(body).encode() if body is not None else None
    headers = {"Content-Type": "application/json"} if data is not None else {}
    req = urllib.request.Request(url, data=data, method=method, headers=headers)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            raw = resp.read()
            return resp.status, json.loads(raw) if raw.strip() else None
    except urllib.error.HTTPError as e:
        with e:
            raw = e.read()
        try:
            payload = json.loads(raw) if raw.strip() else None
        except ValueError:
            payload = None
        return e.code, payload
    except (urllib.error.URLError, TimeoutError, socket.timeout, ConnectionError, OSError) as e:
        reason = getattr(e, "reason", e)
        host = url.split("/api/")[0]
        raise NanoleafError(f"Cannot reach {host}: {reason}") from e


def pair(host: str, port: int = API_PORT, timeout: float = 5.0) -> str:
    """Request an auth token. The controller must be in pairing mode
    (hold the power button 5-7 s until the LEDs flash; the window lasts ~30 s)."""
    status, body = _http("POST", f"http://{host}:{port}/api/v1/new", timeout=timeout)
    if status == 403:
        raise PairingNotActive(
            "Controller is not in pairing mode. Hold its power button for 5-7 seconds "
            "until the lights flash, then try again within 30 seconds."
        )
    if status != 200 or not isinstance(body, dict) or "auth_token" not in body:
        raise NanoleafError(f"Pairing failed (HTTP {status})")
    return body["auth_token"]


# ---------------------------------------------------------------------------
# Layout
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class ShapeInfo:
    name: str
    side: float  # side length in layout units
    sides: int  # polygon sides; 0 = no LEDs (connector/controller), 2 = line segment
    has_light: bool = True


# shapeType values from the Nanoleaf OpenAPI documentation.
SHAPES: dict[int, ShapeInfo] = {
    0: ShapeInfo("Light Panels Triangle", 150, 3),
    1: ShapeInfo("Rhythm Module", 0, 0, False),
    2: ShapeInfo("Canvas Square", 100, 4),
    3: ShapeInfo("Canvas Control Square (master)", 100, 4),
    4: ShapeInfo("Canvas Control Square (passive)", 100, 4),
    7: ShapeInfo("Shapes Hexagon", 67, 6),
    8: ShapeInfo("Shapes Triangle", 134, 3),
    9: ShapeInfo("Shapes Mini Triangle", 67, 3),
    12: ShapeInfo("Shapes Controller", 0, 0, False),
    14: ShapeInfo("Elements Hexagon", 134, 6),
    15: ShapeInfo("Elements Hexagon Corner", 33.5, 0),
    16: ShapeInfo("Lines Connector", 11, 0, False),
    17: ShapeInfo("Light Lines", 154, 2),
    18: ShapeInfo("Light Lines Single Zone", 77, 2),
    19: ShapeInfo("Controller Cap", 11, 0, False),
    20: ShapeInfo("Power Connector", 11, 0, False),
}


@dataclass(frozen=True)
class Panel:
    id: int
    x: float
    y: float
    o: float
    shape_type: int

    @property
    def shape(self) -> ShapeInfo:
        return SHAPES.get(self.shape_type, ShapeInfo(f"Unknown ({self.shape_type})", 50, 0))

    @property
    def has_light(self) -> bool:
        return self.shape.has_light


@dataclass(frozen=True)
class Layout:
    panels: tuple[Panel, ...]
    side_length: float
    global_orientation: float

    @property
    def lit_panels(self) -> tuple[Panel, ...]:
        return tuple(p for p in self.panels if p.has_light)

    @classmethod
    def from_info(cls, panel_layout: dict) -> "Layout":
        layout = panel_layout.get("layout", {})
        panels = tuple(
            Panel(
                id=int(p["panelId"]),
                x=float(p["x"]),
                y=float(p["y"]),
                o=float(p.get("o", 0)),
                shape_type=int(p.get("shapeType", 0)),
            )
            for p in layout.get("positionData", [])
        )
        go = panel_layout.get("globalOrientation", {}).get("value", 0)
        return cls(panels, float(layout.get("sideLength", 0) or 0), float(go))


# ---------------------------------------------------------------------------
# Effects helpers
# ---------------------------------------------------------------------------

RGB = tuple[int, int, int]


def static_anim_data(colors: dict[int, RGB], transition: int = 10) -> str:
    """animData string for a static effect: one frame per panel.
    `transition` is in tenths of a second."""
    parts = [str(len(colors))]
    for pid, (r, g, b) in colors.items():
        parts += [str(pid), "1", str(r), str(g), str(b), "0", str(transition)]
    return " ".join(parts)


def custom_anim_data(frames: dict[int, list[tuple[RGB, int]]]) -> str:
    """animData for an animated custom effect: per panel, a list of
    ((r, g, b), transition_tenths) frames."""
    parts = [str(len(frames))]
    for pid, seq in frames.items():
        parts += [str(pid), str(len(seq))]
        for (r, g, b), t in seq:
            parts += [str(r), str(g), str(b), "0", str(t)]
    return " ".join(parts)


def parse_anim_data(anim_data: str) -> dict[int, list[tuple[RGB, int]]]:
    """Inverse of custom_anim_data (works for static effects too)."""
    toks = [int(t) for t in anim_data.split()]
    n, i = toks[0], 1
    out: dict[int, list[tuple[RGB, int]]] = {}
    for _ in range(n):
        pid, nframes = toks[i], toks[i + 1]
        i += 2
        seq = []
        for _ in range(nframes):
            r, g, b, _w, t = toks[i : i + 5]
            seq.append(((r, g, b), t))
            i += 5
        out[pid] = seq
    return out


# ---------------------------------------------------------------------------
# Device
# ---------------------------------------------------------------------------


class Nanoleaf:
    def __init__(
        self, host: str, token: str, port: int = API_PORT, timeout: float = 5.0, stream_port: int = STREAM_PORT
    ):
        self.host = host
        self.token = token
        self.port = port
        self.timeout = timeout
        self.stream_port = stream_port
        self._sock: socket.socket | None = None

    # -- transport ---------------------------------------------------------

    @property
    def base(self) -> str:
        return f"http://{self.host}:{self.port}/api/v1/{self.token}"

    def _call(self, method: str, path: str = "", body: Any = None) -> Any:
        status, payload = _http(method, f"{self.base}/{path}".rstrip("/"), body, self.timeout)
        if status == 401:
            raise Unauthorized("Auth token rejected; pair the device again.")
        if status >= 400:
            raise NanoleafError(f"{method} /{path} failed (HTTP {status})")
        return payload

    def _write(self, **command: Any) -> Any:
        return self._call("PUT", "effects", {"write": command})

    # -- info --------------------------------------------------------------

    def info(self) -> dict:
        return self._call("GET")

    def layout(self) -> Layout:
        return Layout.from_info(self._call("GET", "panelLayout"))

    def identify(self) -> None:
        self._call("PUT", "identify")

    # -- state -------------------------------------------------------------

    def set_power(self, on: bool) -> None:
        self._call("PUT", "state", {"on": {"value": bool(on)}})

    def set_brightness(self, value: int, duration: int | None = None) -> None:
        v: dict[str, Any] = {"value": max(0, min(100, int(value)))}
        if duration:
            v["duration"] = int(duration)
        self._call("PUT", "state", {"brightness": v})

    def set_hsb(self, hue: int | None = None, sat: int | None = None, bri: int | None = None) -> None:
        body: dict[str, Any] = {}
        if hue is not None:
            body["hue"] = {"value": int(hue) % 360}
        if sat is not None:
            body["sat"] = {"value": max(0, min(100, int(sat)))}
        if bri is not None:
            body["brightness"] = {"value": max(0, min(100, int(bri)))}
        if body:
            self._call("PUT", "state", body)

    def set_ct(self, kelvin: int) -> None:
        self._call("PUT", "state", {"ct": {"value": int(kelvin)}})

    def set_global_orientation(self, degrees: int) -> None:
        self._call("PUT", "panelLayout", {"globalOrientation": {"value": int(degrees) % 360}})

    # -- effects -----------------------------------------------------------

    def effects_list(self) -> list[str]:
        return list(self._call("GET", "effects/effectsList") or [])

    def current_effect(self) -> str:
        return self._call("GET", "effects/select") or ""

    def select_effect(self, name: str) -> None:
        self._call("PUT", "effects", {"select": name})

    def request_all(self) -> list[dict]:
        res = self._write(command="requestAll") or {}
        return list(res.get("animations", []))

    def request_effect(self, name: str) -> dict:
        return self._write(command="request", animName=name) or {}

    def request_plugins(self) -> list[dict]:
        """Plugins installed on the controller. Older firmware lacks this
        command; callers should fall back to plugins seen in request_all()."""
        try:
            res = self._write(command="requestPlugins") or {}
        except NanoleafError:
            return []
        return list(res.get("plugins", []))

    def add_effect(self, effect: dict) -> None:
        """Save an effect. `effect` is an animation dict as returned by
        request_effect() (animName, animType, ...)."""
        self._write(command="add", **{k: v for k, v in effect.items() if k != "command"})

    def display_effect(self, effect: dict) -> None:
        """Show an effect without saving it."""
        self._write(command="display", **{k: v for k, v in effect.items() if k != "command"})

    def delete_effect(self, name: str) -> None:
        self._write(command="delete", animName=name)

    def rename_effect(self, name: str, new_name: str) -> None:
        self._write(command="rename", animName=name, newName=new_name)

    def static_effect(self, name: str, colors: dict[int, RGB], transition: int = 10) -> dict:
        return {
            "animName": name,
            "animType": "static",
            "animData": static_anim_data(colors, transition),
            "loop": False,
            "palette": [],
            "colorType": "HSB",
            "version": "2.0",
        }

    # -- rhythm ------------------------------------------------------------

    def rhythm(self) -> dict:
        try:
            return self._call("GET", "rhythm") or {}
        except NanoleafError:
            return {}

    # -- streaming (extControl v2) -----------------------------------------

    def start_stream(self) -> None:
        self._write(command="display", animType="extControl", extControlVersion="v2")
        if self._sock is None:
            self._sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)

    def stream(self, colors: dict[int, RGB], transition: int = 1) -> None:
        """Send one frame. Call start_stream() first. Transition in 1/10 s."""
        if self._sock is None:
            self.start_stream()
        assert self._sock is not None
        self._sock.sendto(stream_packet(colors, transition), (self.host, self.stream_port))

    def stop_stream(self) -> None:
        if self._sock is not None:
            self._sock.close()
            self._sock = None


def stream_packet(colors: dict[int, RGB], transition: int = 1) -> bytes:
    pkt = bytearray(struct.pack(">H", len(colors)))
    for pid, (r, g, b) in colors.items():
        pkt += struct.pack(">HBBBBH", pid, r, g, b, 0, transition)
    return bytes(pkt)


def known_plugins_from_effects(effects: Iterable[dict]) -> dict[str, dict]:
    """Collect plugin UUIDs (with a template effect each) from saved effects."""
    out: dict[str, dict] = {}
    for eff in effects:
        uuid = eff.get("pluginUuid")
        if eff.get("animType") == "plugin" and uuid and uuid not in out:
            out[uuid] = eff
    return out
