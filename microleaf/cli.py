"""microleaf command-line interface."""

from __future__ import annotations

import argparse
import json
import sys
import time

from . import api, discovery
from .colors import from_hex, rgb_to_hsb
from .store import Device, Store


def parse_color(text: str) -> tuple[int, int, int]:
    try:
        return from_hex(text)
    except ValueError as e:
        raise argparse.ArgumentTypeError(f"{e}; use RRGGBB") from e


def _device(store: Store, key: str | None) -> Device:
    dev = store.get(key)
    if dev is None:
        sys.exit("No paired device. Run `microleaf discover` then `microleaf pair <ip>`.")
    return dev


def cmd_discover(args, store):
    found = discovery.discover(args.timeout)
    if not found:
        print("No Nanoleaf controllers answered. If it's on another VLAN, pair by IP: microleaf pair <ip>")
        return
    for f in found:
        print(f"{f.ip:15} {f.name:20} model={f.model or '?'} fw={f.txt.get('srcvers', '?')}")


def cmd_pair(args, store):
    deadline = time.monotonic() + args.wait
    print("Hold the controller's power button for 5-7 s until the lights flash...")
    while True:
        try:
            token = api.pair(args.host, args.port)
            break
        except api.PairingNotActive:
            if time.monotonic() > deadline:
                sys.exit("Timed out waiting for pairing mode.")
            time.sleep(1)
    info = api.Nanoleaf(args.host, token, args.port).info()
    dev = Device(name=args.name or info.get("name", args.host), host=args.host, token=token, port=args.port,
                 model=info.get("model", ""))
    store.upsert(dev)
    print(f"Paired {dev.name} ({dev.model}) at {dev.host}")


def cmd_devices(args, store):
    for d in store.devices:
        mark = "*" if store.default in (d.host, d.name) else " "
        print(f"{mark} {d.name:20} {d.host}:{d.port} {d.model}")


def cmd_forget(args, store):
    print("Removed." if store.remove(args.device_key) else "No such device.")


def cmd_info(args, store):
    nl = _device(store, args.device).client()
    info = nl.info()
    if args.json:
        print(json.dumps(info, indent=2))
        return
    st = info.get("state", {})
    print(f"{info.get('name')}  model={info.get('model')}  firmware={info.get('firmwareVersion')}")
    print(f"power={'on' if st.get('on', {}).get('value') else 'off'}  brightness={st.get('brightness', {}).get('value')}"
          f"  mode={st.get('colorMode')}  hue={st.get('hue', {}).get('value')}  sat={st.get('sat', {}).get('value')}"
          f"  ct={st.get('ct', {}).get('value')}")
    print(f"effect={info.get('effects', {}).get('select')}  panels={len(api.Layout.from_info(info.get('panelLayout', {})).lit_panels)}")


def cmd_power(args, store):
    _device(store, args.device).client().set_power(args.cmd == "on")


def cmd_brightness(args, store):
    _device(store, args.device).client().set_brightness(args.value, args.duration)


def cmd_color(args, store):
    h, s, b = rgb_to_hsb(args.color)
    nl = _device(store, args.device).client()
    nl.set_hsb(hue=h, sat=s, bri=b if args.with_brightness else None)


def cmd_ct(args, store):
    _device(store, args.device).client().set_ct(args.kelvin)


def cmd_effects(args, store):
    nl = _device(store, args.device).client()
    if args.action == "list":
        cur = nl.current_effect()
        for name in nl.effects_list():
            print(("* " if name == cur else "  ") + name)
    elif args.action == "set":
        nl.select_effect(args.name)
    elif args.action == "show":
        print(json.dumps(nl.request_effect(args.name), indent=2))
    elif args.action == "delete":
        nl.delete_effect(args.name)
    elif args.action == "rename":
        nl.rename_effect(args.name, args.new_name)
    elif args.action == "export":
        print(json.dumps(nl.request_all(), indent=2))
    elif args.action == "import":
        data = json.load(sys.stdin if args.name == "-" else open(args.name))
        for eff in data if isinstance(data, list) else [data]:
            nl.add_effect(eff)
            print(f"added {eff.get('animName')}")


def cmd_panels(args, store):
    layout = _device(store, args.device).client().layout()
    print(f"global orientation: {layout.global_orientation:g}°")
    for p in layout.panels:
        print(f"{p.id:6}  {p.shape.name:28} x={p.x:7.1f} y={p.y:7.1f} o={p.o:g}")


def cmd_paint(args, store):
    nl = _device(store, args.device).client()
    layout = nl.layout()
    colors: dict[int, tuple[int, int, int]] = {}
    if args.all:
        colors = {p.id: args.all for p in layout.lit_panels}
    for spec in args.panels:
        pid, _, col = spec.partition("=")
        colors[int(pid)] = parse_color(col)
    if not colors:
        sys.exit("Nothing to paint; give PANEL=RRGGBB pairs or --all RRGGBB")
    eff = nl.static_effect(args.save or "microleaf preview", colors, args.transition)
    (nl.add_effect if args.save else nl.display_effect)(eff)
    if args.save:
        nl.select_effect(args.save)


def cmd_identify(args, store):
    _device(store, args.device).client().identify()


def cmd_orientation(args, store):
    _device(store, args.device).client().set_global_orientation(args.degrees)


def build_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(prog="microleaf", description="Control Nanoleaf panels over the local API.")
    p.add_argument("-d", "--device", help="device name or IP (default: the default paired device)")
    sub = p.add_subparsers(dest="cmd", required=True)

    s = sub.add_parser("discover", help="find controllers via mDNS")
    s.add_argument("--timeout", type=float, default=3.0)
    s.set_defaults(fn=cmd_discover)

    s = sub.add_parser("pair", help="pair with a controller (hold its power button 5-7 s)")
    s.add_argument("host")
    s.add_argument("--port", type=int, default=api.API_PORT)
    s.add_argument("--name")
    s.add_argument("--wait", type=float, default=60.0, help="seconds to keep retrying")
    s.set_defaults(fn=cmd_pair)

    sub.add_parser("devices", help="list paired devices").set_defaults(fn=cmd_devices)
    s = sub.add_parser("forget", help="remove a paired device")
    s.add_argument("device_key")
    s.set_defaults(fn=cmd_forget)

    s = sub.add_parser("info", help="show state")
    s.add_argument("--json", action="store_true")
    s.set_defaults(fn=cmd_info)

    for name in ("on", "off"):
        sub.add_parser(name, help=f"turn {name}").set_defaults(fn=cmd_power)

    s = sub.add_parser("brightness", help="set brightness 0-100")
    s.add_argument("value", type=int)
    s.add_argument("--duration", type=int, help="fade seconds")
    s.set_defaults(fn=cmd_brightness)

    s = sub.add_parser("color", help="set a solid color, e.g. ff8800")
    s.add_argument("color", type=parse_color)
    s.add_argument("--with-brightness", action="store_true", help="also apply the color's value as brightness")
    s.set_defaults(fn=cmd_color)

    s = sub.add_parser("ct", help="set white color temperature in kelvin")
    s.add_argument("kelvin", type=int)
    s.set_defaults(fn=cmd_ct)

    s = sub.add_parser("effects", help="list/set/show/delete/rename/export/import effects")
    s.add_argument("action", choices=["list", "set", "show", "delete", "rename", "export", "import"], nargs="?",
                   default="list")
    s.add_argument("name", nargs="?")
    s.add_argument("new_name", nargs="?")
    s.set_defaults(fn=cmd_effects)

    sub.add_parser("panels", help="show the panel layout").set_defaults(fn=cmd_panels)

    s = sub.add_parser("paint", help="color individual panels: PANEL=RRGGBB ...")
    s.add_argument("panels", nargs="*")
    s.add_argument("--all", type=parse_color, help="color for every panel first")
    s.add_argument("--save", metavar="NAME", help="save as a static effect instead of previewing")
    s.add_argument("--transition", type=int, default=10, help="tenths of a second")
    s.set_defaults(fn=cmd_paint)

    sub.add_parser("identify", help="flash the panels").set_defaults(fn=cmd_identify)
    s = sub.add_parser("orientation", help="set global orientation in degrees")
    s.add_argument("degrees", type=int)
    s.set_defaults(fn=cmd_orientation)
    return p


def main(argv: list[str] | None = None) -> None:
    args = build_parser().parse_args(argv)
    if args.cmd == "effects" and args.action in ("set", "show", "delete", "rename", "import") and not args.name:
        sys.exit(f"effects {args.action} needs a name")
    if args.cmd == "effects" and args.action == "rename" and not args.new_name:
        sys.exit("effects rename needs OLD NEW")
    try:
        args.fn(args, Store())
    except api.NanoleafError as e:
        sys.exit(f"error: {e}")


if __name__ == "__main__":
    main()
