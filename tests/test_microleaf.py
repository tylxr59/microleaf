import io
import json
import os
import struct
import sys
import tempfile
import time
import unittest
from contextlib import redirect_stdout
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(Path(__file__).resolve().parent))

from microleaf import api, cli, discovery, geometry, plugins  # noqa: E402
from microleaf.colors import from_hex, hsb_to_rgb, rgb_to_hsb  # noqa: E402
from microleaf.store import Device, Store  # noqa: E402
from mock_nanoleaf import TOKEN, MockNanoleaf  # noqa: E402


class MockCase(unittest.TestCase):
    def setUp(self):
        self.mock = MockNanoleaf().start()
        self.nl = api.Nanoleaf(self.mock.host, TOKEN, self.mock.port, stream_port=self.mock.udp_port)

    def tearDown(self):
        self.nl.stop_stream()
        self.mock.stop()


class ApiTests(MockCase):
    def test_pair(self):
        self.assertEqual(api.pair(self.mock.host, self.mock.port), TOKEN)
        self.mock.state.pairing_open = False
        with self.assertRaises(api.PairingNotActive):
            api.pair(self.mock.host, self.mock.port)

    def test_bad_token(self):
        with self.assertRaises(api.Unauthorized):
            api.Nanoleaf(self.mock.host, "nope", self.mock.port).info()

    def test_unreachable(self):
        with self.assertRaises(api.NanoleafError):
            api.Nanoleaf("127.0.0.1", TOKEN, 1, timeout=1).info()

    def test_state(self):
        self.nl.set_power(False)
        self.nl.set_brightness(150)
        self.nl.set_hsb(hue=400, sat=55)
        st = self.nl.info()["state"]
        self.assertFalse(st["on"]["value"])
        self.assertEqual(st["brightness"]["value"], 100)
        self.assertEqual(st["hue"]["value"], 40)
        self.assertEqual(st["sat"]["value"], 55)
        self.nl.set_ct(2700)
        self.assertEqual(self.nl.info()["state"]["colorMode"], "ct")

    def test_effects_roundtrip(self):
        self.assertIn("Prism", self.nl.effects_list())
        self.nl.select_effect("Prism")
        self.assertEqual(self.nl.current_effect(), "Prism")
        eff = self.nl.static_effect("Mine", {1001: (1, 2, 3), 1002: (4, 5, 6)}, 5)
        self.nl.add_effect(eff)
        got = self.nl.request_effect("Mine")
        self.assertEqual(api.parse_anim_data(got["animData"]), {1001: [((1, 2, 3), 5)], 1002: [((4, 5, 6), 5)]})
        self.nl.rename_effect("Mine", "Ours")
        self.nl.delete_effect("Ours")
        self.assertNotIn("Ours", self.nl.effects_list())

    def test_plugins_catalog(self):
        cat = plugins.catalog(self.nl.request_plugins(), self.nl.request_all())
        names = [p.name for p in cat]
        self.assertEqual(names, ["Flow", "Wheel"])
        wheel = cat[1]
        self.assertIn("nColorsPerFrame", [o["name"] for o in wheel.options])

    def test_layout(self):
        lay = self.nl.layout()
        self.assertEqual(len(lay.lit_panels), 6)
        self.nl.set_global_orientation(390)
        self.assertEqual(self.nl.layout().global_orientation, 30)

    def test_stream(self):
        self.nl.start_stream()
        self.assertEqual(self.mock.state.displayed["animType"], "extControl")
        self.nl.stream({1001: (255, 0, 0), 1002: (0, 0, 255)}, 2)
        for _ in range(50):
            if self.mock.state.udp_packets:
                break
            time.sleep(0.02)
        pkt = self.mock.state.udp_packets[-1]
        self.assertEqual(struct.unpack(">H", pkt[:2])[0], 2)
        self.assertEqual(struct.unpack(">HBBBBH", pkt[2:10]), (1001, 255, 0, 0, 0, 2))


class GeometryTests(unittest.TestCase):
    def _layout(self, data):
        return api.Layout.from_info({"layout": {"positionData": data}, "globalOrientation": {"value": 0}})

    def test_real_shapes_triangles_share_edges(self):
        # A Shapes layout: 7 triangles plus the controller.
        data = [
            {"panelId": 101, "x": 67, "y": 89, "o": 0, "shapeType": 8},
            {"panelId": 102, "x": 0, "y": 127, "o": 60, "shapeType": 8},
            {"panelId": 103, "x": 0, "y": 205, "o": 0, "shapeType": 8},
            {"panelId": 104, "x": 67, "y": 243, "o": 300, "shapeType": 8},
            {"panelId": 105, "x": 67, "y": 321, "o": 0, "shapeType": 8},
            {"panelId": 106, "x": 0, "y": 359, "o": 60, "shapeType": 8},
            {"panelId": 107, "x": 134, "y": 359, "o": 60, "shapeType": 8},
            {"panelId": 0, "x": 100, "y": 40, "o": 180, "shapeType": 12},
        ]
        shapes = {s.panel.id: s for s in geometry.build_shapes(self._layout(data))}
        a, b = shapes[101], shapes[102]

        def close(p, q):
            return abs(p[0] - q[0]) < 3 and abs(p[1] - q[1]) < 3

        shared = [p for p in a.points if any(close(p, q) for q in b.points)]
        self.assertEqual(len(shared), 2, "neighbouring triangles should share an edge")
        for s in shapes.values():
            if s.panel.has_light:
                self.assertTrue(s.contains(*s.center))
        self.assertIsNone(geometry.panel_at(list(shapes.values()), 100, 40))  # controller isn't paintable

    def test_view_transform_roundtrip(self):
        shapes = geometry.build_shapes(self._layout([{"panelId": 1, "x": 0, "y": 0, "o": 0, "shapeType": 7}]))
        xf = geometry.ViewTransform(shapes, 400, 300)
        x, y = xf.to_view((10, 20))
        lx, ly = xf.to_layout(x, y)
        self.assertAlmostEqual(lx, 10)
        self.assertAlmostEqual(ly, 20)


class MiscTests(unittest.TestCase):
    def test_colors(self):
        self.assertEqual(from_hex("#f80"), (255, 136, 0))
        self.assertEqual(rgb_to_hsb(hsb_to_rgb(200, 50, 100)), (200, 50, 100))

    def test_anim_data_roundtrip(self):
        frames = {5: [((1, 2, 3), 4), ((5, 6, 7), 8)], 9: [((0, 0, 0), 1)]}
        self.assertEqual(api.parse_anim_data(api.custom_anim_data(frames)), frames)

    def test_mdns_parse(self):
        # Response with PTR, SRV, TXT and A records using name compression.
        def name(n):
            return b"".join(bytes([len(p)]) + p.encode() for p in n.split(".")) + b"\0"

        hdr = struct.pack(">HHHHHH", 0, 0x8400, 0, 4, 0, 0)
        svc = name("_nanoleafapi._tcp.local")
        body = hdr
        svc_off = len(body)
        body += svc + struct.pack(">HHIH", 12, 1, 120, 0)
        inst = bytes([11]) + b"Shapes 1234" + struct.pack(">H", 0xC000 | svc_off)
        body = body[:-2] + struct.pack(">H", len(inst))
        inst_off = len(body)
        body += inst
        host = name("Shapes-1234.local")
        srv = struct.pack(">HHH", 0, 0, 16021) + host
        body += struct.pack(">H", 0xC000 | inst_off) + struct.pack(">HHIH", 33, 1, 120, len(srv)) + srv
        txt = b"\x07md=NL42"
        body += struct.pack(">H", 0xC000 | inst_off) + struct.pack(">HHIH", 16, 1, 120, len(txt)) + txt
        body += host + struct.pack(">HHIH", 1, 1, 120, 4) + bytes([192, 168, 1, 50])
        recs = discovery.parse_records(body)
        types = {t: d for _n, t, d in recs}
        self.assertEqual(types[discovery.T_PTR], "Shapes 1234._nanoleafapi._tcp.local")
        self.assertEqual(types[discovery.T_SRV], (16021, "Shapes-1234.local"))
        self.assertEqual(types[discovery.T_TXT], {"md": "NL42"})
        self.assertEqual(types[discovery.T_A], "192.168.1.50")

    def test_store_permissions(self):
        with tempfile.TemporaryDirectory() as d:
            s = Store(Path(d) / "devices.json")
            s.upsert(Device("A", "10.0.0.2", "tok"))
            self.assertEqual(oct(os.stat(s.path).st_mode & 0o777), "0o600")
            self.assertEqual(Store(s.path).get().token, "tok")
            self.assertTrue(s.remove("A"))
            self.assertIsNone(s.get())


class CliTests(MockCase):
    def setUp(self):
        super().setUp()
        self.tmp = tempfile.TemporaryDirectory()
        os.environ["XDG_CONFIG_HOME"] = self.tmp.name

    def tearDown(self):
        os.environ.pop("XDG_CONFIG_HOME", None)
        self.tmp.cleanup()
        super().tearDown()

    def cli(self, *argv):
        buf = io.StringIO()
        with redirect_stdout(buf):
            cli.main(list(argv))
        return buf.getvalue()

    def test_flow(self):
        out = self.cli("pair", self.mock.host, "--port", str(self.mock.port), "--wait", "2")
        self.assertIn("Paired Shapes 1234", out)
        self.assertIn("Northern Lights", self.cli("effects"))
        self.cli("effects", "set", "Prism")
        self.assertIn("* Prism", self.cli("effects", "list"))
        self.cli("color", "00ff00")
        self.assertEqual(self.mock.state.hue, 120)
        self.cli("paint", "--all", "ff0000", "1001=0000ff", "--save", "Blue One")
        eff = self.mock.state.effects["Blue One"]
        self.assertEqual(api.parse_anim_data(eff["animData"])[1001][0][0], (0, 0, 255))
        self.assertEqual(self.mock.state.selected, "Blue One")
        exported = json.loads(self.cli("effects", "export"))
        self.assertIn("Blue One", [e["animName"] for e in exported])
        self.cli("off")
        self.assertFalse(self.mock.state.on)


if __name__ == "__main__":
    unittest.main()
