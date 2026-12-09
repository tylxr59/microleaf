"""A small fake Nanoleaf Shapes controller implementing the OpenAPI subset
microleaf uses. Run standalone:  python tests/mock_nanoleaf.py [port]
"""

from __future__ import annotations

import copy
import json
import math
import socket
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

TOKEN = "mocktoken0123456789abcdef0123456"

HEX_IN = 67 / (2 * math.tan(math.pi / 6))  # 58.02
MINI_IN = 67 / (2 * math.tan(math.pi / 3))  # 19.34


def _layout() -> list[dict]:
    d = 2 * HEX_IN
    hexes = [(0.0, 0.0), (d * math.cos(math.radians(30)), d * math.sin(math.radians(30)))]
    hexes.append((hexes[1][0] + d * math.cos(math.radians(-30)), hexes[1][1] + d * math.sin(math.radians(-30))))
    hexes.append((hexes[1][0], hexes[1][1] + d))
    pos = [{"panelId": 1001 + i, "x": round(x), "y": round(y), "o": 0, "shapeType": 7} for i, (x, y) in enumerate(hexes)]
    # mini triangles hanging below hex 1 and hex 3
    for i, (x, y) in enumerate([hexes[0], hexes[2]]):
        pos.append({"panelId": 2001 + i, "x": round(x), "y": round(y - HEX_IN - MINI_IN), "o": 60, "shapeType": 9})
    pos.append({"panelId": 0, "x": round(hexes[0][0]), "y": round(hexes[0][1] - 30), "o": 0, "shapeType": 12})
    return pos


FLOW = "027842e4-e1d6-4a4c-a731-be74a1ebd4cf"
WHEEL = "6970681a-20b5-4c5e-8813-bdaebc4ee4fa"


def _effects() -> dict[str, dict]:
    pal = [{"hue": h, "saturation": 100, "brightness": 100, "probability": 0} for h in (0, 120, 240)]
    return {
        "Northern Lights": {
            "animName": "Northern Lights", "animType": "plugin", "colorType": "HSB", "palette": pal,
            "pluginType": "color", "pluginUuid": FLOW, "version": "2.0",
            "pluginOptions": [{"name": "transTime", "value": 24}, {"name": "linDirection", "value": "right"},
                              {"name": "loop", "value": True}],
        },
        "Prism": {
            "animName": "Prism", "animType": "plugin", "colorType": "HSB", "palette": pal,
            "pluginType": "color", "pluginUuid": WHEEL, "version": "2.0",
            "pluginOptions": [{"name": "transTime", "value": 10}, {"name": "linDirection", "value": "left"},
                              {"name": "loop", "value": True}, {"name": "nColorsPerFrame", "value": 2}],
        },
        "Warm White": {
            "animName": "Warm White", "animType": "static", "colorType": "HSB", "palette": [],
            "animData": "6 1001 1 255 180 100 0 10 1002 1 255 180 100 0 10 1003 1 255 180 100 0 10 "
                        "1004 1 255 180 100 0 10 2001 1 255 180 100 0 10 2002 1 255 180 100 0 10",
            "loop": False, "version": "2.0",
        },
    }


class MockState:
    def __init__(self) -> None:
        self.lock = threading.Lock()
        self.pairing_open = True
        self.on = True
        self.brightness = 80
        self.hue = 30
        self.sat = 60
        self.ct = 4000
        self.color_mode = "effect"
        self.effects = _effects()
        self.selected = "Northern Lights"
        self.orientation = 0
        self.layout = _layout()
        self.identified = 0
        self.displayed: dict | None = None
        self.udp_packets: list[bytes] = []

    def info(self) -> dict:
        lit = [p for p in self.layout if p["shapeType"] != 12]
        return {
            "name": "Shapes 1234", "serialNo": "S12345", "manufacturer": "Nanoleaf", "firmwareVersion": "12.4.1",
            "hardwareVersion": "1.0", "model": "NL42",
            "state": {
                "on": {"value": self.on}, "brightness": {"value": self.brightness, "max": 100, "min": 0},
                "hue": {"value": self.hue, "max": 360, "min": 0}, "sat": {"value": self.sat, "max": 100, "min": 0},
                "ct": {"value": self.ct, "max": 6500, "min": 1200}, "colorMode": self.color_mode,
            },
            "effects": {"select": self.selected, "effectsList": list(self.effects)},
            "panelLayout": self.panel_layout(),
            "rhythm": {"rhythmConnected": False},
            "numPanels": len(lit),
        }

    def panel_layout(self) -> dict:
        return {
            "layout": {"numPanels": len(self.layout), "sideLength": 0, "positionData": copy.deepcopy(self.layout)},
            "globalOrientation": {"value": self.orientation, "max": 360, "min": 0},
        }


def make_handler(state: MockState):
    class H(BaseHTTPRequestHandler):
        def log_message(self, *a):  # quiet
            pass

        def _send(self, code: int, body=None):
            raw = b"" if body is None else json.dumps(body).encode()
            self.send_response(code)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(raw)))
            self.end_headers()
            self.wfile.write(raw)

        def _route(self):
            parts = [p for p in self.path.split("/") if p]
            if parts[:2] != ["api", "v1"]:
                return None, None
            if len(parts) >= 3 and parts[2] == "new":
                return "new", []
            if len(parts) < 3 or parts[2] != TOKEN:
                return "unauth", []
            return "ok", parts[3:]

        def _body(self):
            n = int(self.headers.get("Content-Length") or 0)
            return json.loads(self.rfile.read(n)) if n else {}

        def do_POST(self):
            kind, _ = self._route()
            if kind == "new":
                with state.lock:
                    if state.pairing_open:
                        return self._send(200, {"auth_token": TOKEN})
                return self._send(403)
            self._send(404)

        def do_GET(self):
            kind, rest = self._route()
            if kind == "unauth":
                return self._send(401)
            if kind != "ok":
                return self._send(404)
            with state.lock:
                info = state.info()
            node = info
            alias = {"effectsList": "effectsList"}
            for key in rest:
                key = alias.get(key, key)
                if isinstance(node, dict) and key in node:
                    node = node[key]
                else:
                    return self._send(404)
            self._send(200, node)

        def do_PUT(self):
            kind, rest = self._route()
            if kind == "unauth":
                return self._send(401)
            if kind != "ok":
                return self._send(404)
            body = self._body()
            with state.lock:
                if rest == ["state"]:
                    if "on" in body:
                        state.on = bool(body["on"]["value"])
                    if "brightness" in body:
                        state.brightness = int(body["brightness"]["value"])
                    if "hue" in body:
                        state.hue, state.color_mode = int(body["hue"]["value"]), "hs"
                    if "sat" in body:
                        state.sat, state.color_mode = int(body["sat"]["value"]), "hs"
                    if "ct" in body:
                        state.ct, state.color_mode = int(body["ct"]["value"]), "ct"
                    return self._send(204)
                if rest == ["identify"]:
                    state.identified += 1
                    return self._send(204)
                if rest == ["panelLayout"]:
                    state.orientation = int(body["globalOrientation"]["value"])
                    return self._send(204)
                if rest == ["effects"]:
                    if "select" in body:
                        if body["select"] not in state.effects:
                            return self._send(404)
                        state.selected, state.color_mode = body["select"], "effect"
                        return self._send(204)
                    w = body.get("write", {})
                    cmd = w.get("command")
                    if cmd == "requestAll":
                        return self._send(200, {"animations": copy.deepcopy(list(state.effects.values()))})
                    if cmd == "request":
                        e = state.effects.get(w.get("animName"))
                        return self._send(200, copy.deepcopy(e)) if e else self._send(404)
                    if cmd == "requestPlugins":
                        return self._send(200, {"plugins": [
                            {"uuid": FLOW, "name": "Flow", "type": "color", "description": "Colors flow across"},
                            {"uuid": WHEEL, "name": "Wheel", "type": "color", "description": "Rotating colors"},
                        ]})
                    if cmd == "add":
                        e = {k: v for k, v in w.items() if k != "command"}
                        state.effects[e["animName"]] = e
                        return self._send(204)
                    if cmd == "display":
                        state.displayed = {k: v for k, v in w.items() if k != "command"}
                        return self._send(204)
                    if cmd == "delete":
                        if state.effects.pop(w.get("animName"), None) is None:
                            return self._send(404)
                        return self._send(204)
                    if cmd == "rename":
                        e = state.effects.pop(w.get("animName"), None)
                        if e is None:
                            return self._send(404)
                        e["animName"] = w["newName"]
                        state.effects[w["newName"]] = e
                        if state.selected == w["animName"]:
                            state.selected = w["newName"]
                        return self._send(204)
                    return self._send(400)
            self._send(404)

    return H


class MockNanoleaf:
    def __init__(self, host: str = "127.0.0.1", port: int = 0):
        self.state = MockState()
        self.httpd = ThreadingHTTPServer((host, port), make_handler(self.state))
        self.host, self.port = self.httpd.server_address[:2]
        self.udp = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.udp.bind((host, 0))
        self.udp_port = self.udp.getsockname()[1]
        self._threads: list[threading.Thread] = []

    def _udp_loop(self):
        while True:
            try:
                data, _ = self.udp.recvfrom(4096)
            except OSError:
                return
            with self.state.lock:
                self.state.udp_packets.append(data)

    def start(self) -> "MockNanoleaf":
        for target in (self.httpd.serve_forever, self._udp_loop):
            t = threading.Thread(target=target, daemon=True)
            t.start()
            self._threads.append(t)
        return self

    def stop(self) -> None:
        self.httpd.shutdown()
        self.httpd.server_close()
        self.udp.close()


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 16021
    m = MockNanoleaf("127.0.0.1", port).start()
    print(f"mock Nanoleaf on http://{m.host}:{m.port}  token={TOKEN}  udp={m.udp_port}", flush=True)
    threading.Event().wait()
