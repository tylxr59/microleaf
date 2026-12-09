"""microleaf GTK4 / libadwaita application."""

from __future__ import annotations

import random
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from typing import Any, Callable

import gi

gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")
from gi.repository import Adw, Gdk, Gio, GLib, Gtk  # noqa: E402

from .. import api, discovery, plugins  # noqa: E402
from ..colors import RGB, hsb_to_rgb, kelvin_to_rgb, palette_rgb, rgb_to_hsb  # noqa: E402
from ..store import Device, Store  # noqa: E402
from .canvas import LayoutCanvas, Swatch  # noqa: E402

APP_ID = "dev.microleaf.Microleaf"
PRESETS: list[RGB] = [
    (255, 0, 0), (255, 96, 0), (255, 180, 0), (255, 255, 0), (120, 255, 0), (0, 255, 80),
    (0, 255, 220), (0, 160, 255), (0, 40, 255), (120, 0, 255), (220, 0, 255), (255, 0, 140),
    (255, 255, 255), (255, 200, 140), (0, 0, 0),
]

CSS = """
.swatch-button { min-width: 32px; min-height: 32px; padding: 0; border-radius: 8px; }
.canvas-frame { border-radius: 12px; background: alpha(@view_fg_color, 0.04); }
.sidebar { padding: 12px; }
"""


# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------


class Worker:
    """Runs device calls one at a time off the UI thread; callbacks on the UI thread."""

    def __init__(self) -> None:
        self.pool = ThreadPoolExecutor(max_workers=1, thread_name_prefix="nanoleaf")

    def run(self, fn: Callable[[], Any], ok: Callable[[Any], None] | None = None,
            err: Callable[[Exception], None] | None = None) -> None:
        fut = self.pool.submit(fn)

        def done(f):
            try:
                res = f.result()
            except Exception as e:  # noqa: BLE001
                if err:
                    GLib.idle_add(_once, err, e)
                return
            if ok:
                GLib.idle_add(_once, ok, res)

        fut.add_done_callback(done)


def _once(cb, arg):
    cb(arg)
    return GLib.SOURCE_REMOVE


class Debounce:
    def __init__(self, ms: int, fn: Callable[..., None]):
        self.ms, self.fn, self.src, self.args = ms, fn, 0, ()

    def __call__(self, *args) -> None:
        self.args = args
        if self.src:
            GLib.source_remove(self.src)
        self.src = GLib.timeout_add(self.ms, self._fire)

    def _fire(self):
        self.src = 0
        self.fn(*self.args)
        return GLib.SOURCE_REMOVE


def icon(*names: str) -> str:
    """First icon name the current theme provides (themes differ, e.g. Breeze vs Adwaita)."""
    display = Gdk.Display.get_default()
    theme = Gtk.IconTheme.get_for_display(display) if display else None
    for n in names:
        if theme is None or theme.has_icon(n):
            return n
    return names[-1]


def rgba(rgb: RGB) -> Gdk.RGBA:
    c = Gdk.RGBA()
    c.red, c.green, c.blue, c.alpha = rgb[0] / 255, rgb[1] / 255, rgb[2] / 255, 1.0
    return c


def from_rgba(c: Gdk.RGBA) -> RGB:
    return round(c.red * 255), round(c.green * 255), round(c.blue * 255)


def swatch_button(rgb: RGB, on_click: Callable[[RGB], None], tooltip: str = "") -> Gtk.Button:
    b = Gtk.Button(tooltip_text=tooltip or "#{:02x}{:02x}{:02x}".format(*rgb))
    b.add_css_class("swatch-button")
    b.set_child(Swatch([rgb], 32, 32))
    b.connect("clicked", lambda *_: on_click(rgb))
    return b


def scale_row(title: str, lo: float, hi: float, step: float, subtitle: str = "") -> tuple[Adw.ActionRow, Gtk.Scale]:
    row = Adw.ActionRow(title=title, subtitle=subtitle)
    sc = Gtk.Scale.new_with_range(Gtk.Orientation.HORIZONTAL, lo, hi, step)
    sc.set_hexpand(True)
    sc.set_size_request(260, -1)
    sc.set_draw_value(True)
    sc.set_value_pos(Gtk.PositionType.RIGHT)
    row.add_suffix(sc)
    return row, sc


def effect_kind(eff: dict, plugin_names: dict[str, str]) -> str:
    t = eff.get("animType", "")
    if t == "plugin":
        name = plugin_names.get(eff.get("pluginUuid", ""), "Motion")
        return f"{'Rhythm' if eff.get('pluginType') == 'rhythm' else 'Color'} · {name}"
    return {"static": "Static", "custom": "Custom animation", "random": "Random", "flow": "Flow",
            "wheel": "Wheel", "fade": "Fade", "highlight": "Highlight", "explode": "Explode"}.get(t, t or "Effect")


def effect_colors(eff: dict) -> list[RGB]:
    if eff.get("palette"):
        return palette_rgb(eff["palette"])[:8]
    data = eff.get("animData")
    if data:
        try:
            frames = api.parse_anim_data(data)
        except (ValueError, IndexError):
            return []
        seen: list[RGB] = []
        for seq in frames.values():
            for rgb, _ in seq:
                if rgb not in seen:
                    seen.append(rgb)
        return seen[:8]
    return []


# ---------------------------------------------------------------------------
# Pages
# ---------------------------------------------------------------------------


class EffectsPage(Gtk.Box):
    def __init__(self, win: "MainWindow"):
        super().__init__(orientation=Gtk.Orientation.VERTICAL)
        self.win = win
        self.search = Gtk.SearchEntry(placeholder_text="Search effects")
        self.search.connect("search-changed", lambda *_: self.listbox.invalidate_filter())
        top = Adw.Clamp(maximum_size=760, child=self.search, margin_top=12, margin_bottom=6,
                        margin_start=12, margin_end=12)
        self.append(top)
        self.listbox = Gtk.ListBox(selection_mode=Gtk.SelectionMode.NONE)
        self.listbox.add_css_class("boxed-list")
        self.listbox.set_filter_func(self._filter)
        self.listbox.connect("row-activated", self._activated)
        clamp = Adw.Clamp(maximum_size=760, child=self.listbox, margin_top=6, margin_bottom=24,
                          margin_start=12, margin_end=12)
        sw = Gtk.ScrolledWindow(vexpand=True, child=clamp)
        self.append(sw)

    def _filter(self, row) -> bool:
        q = self.search.get_text().strip().lower()
        return not q or q in row.effect_name.lower()

    def populate(self) -> None:
        self.listbox.remove_all()
        names = {p.uuid: p.name for p in self.win.plugins}
        current = self.win.info.get("effects", {}).get("select")
        for eff in sorted(self.win.effects, key=lambda e: e.get("animName", "").lower()):
            name = eff.get("animName", "?")
            row = Adw.ActionRow(title=name, subtitle=effect_kind(eff, names), activatable=True)
            row.set_use_markup(False)
            row.effect_name = name
            row.add_prefix(Swatch(effect_colors(eff), 64, 28))
            if name == current:
                row.add_suffix(Gtk.Image(icon_name="object-select-symbolic", tooltip_text="Active"))
            if eff.get("animType") == "plugin":
                edit = Gtk.Button(icon_name=icon("configure-symbolic", "emblem-system-symbolic"), tooltip_text="Edit in Create",
                                  valign=Gtk.Align.CENTER)
                edit.add_css_class("flat")
                edit.connect("clicked", lambda _b, e=eff: self.win.edit_effect(e))
                row.add_suffix(edit)
            elif eff.get("animType") in ("static", "custom"):
                edit = Gtk.Button(icon_name="applications-graphics-symbolic", tooltip_text="Open in Paint",
                                  valign=Gtk.Align.CENTER)
                edit.add_css_class("flat")
                edit.connect("clicked", lambda _b, e=eff: self.win.paint_effect(e))
                row.add_suffix(edit)
            ren = Gtk.Button(icon_name=icon("edit-rename-symbolic", "document-edit-symbolic"), tooltip_text="Rename", valign=Gtk.Align.CENTER)
            ren.add_css_class("flat")
            ren.connect("clicked", lambda _b, n=name: self._rename(n))
            row.add_suffix(ren)
            dele = Gtk.Button(icon_name="user-trash-symbolic", tooltip_text="Delete", valign=Gtk.Align.CENTER)
            dele.add_css_class("flat")
            dele.connect("clicked", lambda _b, n=name: self._delete(n))
            row.add_suffix(dele)
            self.listbox.append(row)

    def _activated(self, _lb, row) -> None:
        name = row.effect_name
        self.win.run(lambda: self.win.nl.select_effect(name), lambda _: self.win.refresh(effects=False),
                     toast=f"Playing “{name}”")

    def _rename(self, name: str) -> None:
        entry = Gtk.Entry(text=name, activates_default=True)
        dlg = Adw.AlertDialog(heading="Rename effect", extra_child=entry)
        dlg.add_response("cancel", "Cancel")
        dlg.add_response("rename", "Rename")
        dlg.set_response_appearance("rename", Adw.ResponseAppearance.SUGGESTED)
        dlg.set_default_response("rename")

        def resp(_d, r):
            new = entry.get_text().strip()
            if r == "rename" and new and new != name:
                self.win.run(lambda: self.win.nl.rename_effect(name, new), lambda _: self.win.refresh())

        dlg.connect("response", resp)
        dlg.present(self.win)

    def _delete(self, name: str) -> None:
        dlg = Adw.AlertDialog(heading=f"Delete “{name}”?", body="This removes it from the controller.")
        dlg.add_response("cancel", "Cancel")
        dlg.add_response("delete", "Delete")
        dlg.set_response_appearance("delete", Adw.ResponseAppearance.DESTRUCTIVE)
        dlg.connect("response", lambda _d, r: r == "delete" and self.win.run(
            lambda: self.win.nl.delete_effect(name), lambda _: self.win.refresh(), toast=f"Deleted “{name}”"))
        dlg.present(self.win)


class ColorPage(Adw.PreferencesPage):
    def __init__(self, win: "MainWindow"):
        super().__init__()
        self.win = win
        g = Adw.PreferencesGroup(title="Solid color", description="Sets every panel to one color.")
        self.add(g)
        pick_row = Adw.ActionRow(title="Color")
        self.picker = Gtk.ColorDialogButton(dialog=Gtk.ColorDialog(with_alpha=False), valign=Gtk.Align.CENTER)
        self.picker.connect("notify::rgba", self._picked)
        pick_row.add_suffix(self.picker)
        g.add(pick_row)
        row, self.hue = scale_row("Hue", 0, 359, 1)
        g.add(row)
        row, self.sat = scale_row("Saturation", 0, 100, 1)
        g.add(row)
        self._send_hs = Debounce(120, self._apply_hs)
        self.hue.connect("value-changed", lambda *_: self._hs_changed())
        self.sat.connect("value-changed", lambda *_: self._hs_changed())

        pg = Adw.PreferencesGroup(title="Presets")
        self.add(pg)
        flow = Gtk.FlowBox(selection_mode=Gtk.SelectionMode.NONE, max_children_per_line=15, column_spacing=6,
                           row_spacing=6, homogeneous=True)
        for c in PRESETS:
            flow.append(swatch_button(c, self._preset))
        pg.add(flow)

        wg = Adw.PreferencesGroup(title="White", description="Color temperature in kelvin.")
        self.add(wg)
        row, self.ct = scale_row("Temperature", 1200, 6500, 50)
        self.ct.connect("value-changed", lambda *_: None if win.syncing else self._send_ct(int(self.ct.get_value())))
        self._send_ct = Debounce(120, lambda k: win.run(lambda: win.nl.set_ct(k)))
        wg.add(row)
        box = Gtk.Box(spacing=6, halign=Gtk.Align.START, margin_top=6)
        for k, label in ((2200, "Candle"), (2700, "Warm"), (3500, "Soft"), (4500, "Neutral"), (6500, "Daylight")):
            b = Gtk.Button()
            inner = Gtk.Box(spacing=6)
            inner.append(Swatch([kelvin_to_rgb(k)], 16, 16))
            inner.append(Gtk.Label(label=label))
            b.set_child(inner)
            b.connect("clicked", lambda _b, k=k: self.ct.set_value(k))
            box.append(b)
        wg.add(box)

    def sync(self, state: dict) -> None:
        self.hue.set_value(state.get("hue", {}).get("value", 0))
        self.sat.set_value(state.get("sat", {}).get("value", 0))
        ct = state.get("ct", {})
        if "min" in ct and "max" in ct:
            self.ct.set_range(ct["min"], ct["max"])
        self.ct.set_value(ct.get("value", 4000))
        self._update_picker()

    def _update_picker(self) -> None:
        rgb = hsb_to_rgb(self.hue.get_value(), self.sat.get_value(), 100)
        self.picker.set_rgba(rgba(rgb))

    def _hs_changed(self) -> None:
        if self.win.syncing:
            return
        self.win.syncing = True
        self._update_picker()
        self.win.syncing = False
        self._send_hs()

    def _apply_hs(self) -> None:
        h, s = int(self.hue.get_value()), int(self.sat.get_value())
        self.win.run(lambda: self.win.nl.set_hsb(hue=h, sat=s))

    def _picked(self, *_):
        if self.win.syncing:
            return
        h, s, _b = rgb_to_hsb(from_rgba(self.picker.get_rgba()))
        self.win.syncing = True
        self.hue.set_value(h)
        self.sat.set_value(s)
        self.win.syncing = False
        self._send_hs()

    def _preset(self, rgb: RGB) -> None:
        if rgb == (0, 0, 0):
            self.win.power.set_active(False)
            return
        h, s, _b = rgb_to_hsb(rgb)
        self.win.syncing = True
        self.hue.set_value(h)
        self.sat.set_value(s)
        self._update_picker()
        self.win.syncing = False
        self._apply_hs()


class PaintPage(Gtk.Box):
    def __init__(self, win: "MainWindow"):
        super().__init__(orientation=Gtk.Orientation.HORIZONTAL, spacing=0)
        self.win = win
        self.colors: dict[int, RGB] = {}
        self.brush: RGB = (255, 96, 0)
        self.streaming = False
        self._stream_pending = False

        self.canvas = LayoutCanvas()
        self.canvas.connect("panel-clicked", self._clicked)
        frame = Gtk.Box(margin_top=12, margin_bottom=12, margin_start=12, margin_end=6)
        frame.add_css_class("canvas-frame")
        frame.append(self.canvas)
        self.append(frame)

        side = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12, width_request=300)
        side.add_css_class("sidebar")
        sw = Gtk.ScrolledWindow(child=side, hscrollbar_policy=Gtk.PolicyType.NEVER)
        self.append(sw)

        g = Adw.PreferencesGroup(title="Brush", description="Click or drag to paint. Right-click picks a color.")
        side.append(g)
        brush_row = Adw.ActionRow(title="Color")
        self.brush_btn = Gtk.ColorDialogButton(dialog=Gtk.ColorDialog(with_alpha=False), rgba=rgba(self.brush),
                                               valign=Gtk.Align.CENTER)
        self.brush_btn.connect("notify::rgba", lambda *_: setattr(self, "brush", from_rgba(self.brush_btn.get_rgba())))
        brush_row.add_suffix(self.brush_btn)
        g.add(brush_row)
        flow = Gtk.FlowBox(selection_mode=Gtk.SelectionMode.NONE, max_children_per_line=8, min_children_per_line=5,
                           column_spacing=4, row_spacing=4, margin_top=6)
        for c in PRESETS:
            flow.append(swatch_button(c, lambda rgb: self.brush_btn.set_rgba(rgba(rgb))))
        g.add(flow)

        tools = Adw.PreferencesGroup(title="Canvas")
        side.append(tools)
        grid = Gtk.Grid(column_spacing=6, row_spacing=6, column_homogeneous=True)
        for i, (label, fn) in enumerate((("Fill all", self._fill), ("Clear", self._clear),
                                         ("Random", self._random), ("Rainbow", self._rainbow))):
            b = Gtk.Button(label=label)
            b.connect("clicked", lambda *_, f=fn: f())
            grid.attach(b, i % 2, i // 2, 1, 1)
        tools.add(grid)
        self.live = Adw.SwitchRow(title="Live on panels", subtitle="Streams every stroke (UDP 60222)")
        self.live.connect("notify::active", self._live_toggled)
        tools.add(self.live)
        self.ids = Adw.SwitchRow(title="Show panel IDs")
        self.ids.connect("notify::active", lambda *_: (setattr(self.canvas, "show_ids", self.ids.get_active()),
                                                        self.canvas.queue_draw()))
        tools.add(self.ids)
        self.trans = Adw.SpinRow.new_with_range(0, 50, 1)
        self.trans.set_title("Fade time")
        self.trans.set_subtitle("tenths of a second")
        self.trans.set_value(10)
        tools.add(self.trans)

        out = Adw.PreferencesGroup(title="Effect")
        side.append(out)
        self.load_row = Adw.ComboRow(title="Load static effect", model=Gtk.StringList())
        out.add(self.load_row)
        load_btn = Gtk.Button(label="Load", valign=Gtk.Align.CENTER)
        load_btn.connect("clicked", lambda *_: self._load_selected())
        self.load_row.add_suffix(load_btn)
        box = Gtk.Box(spacing=6, homogeneous=True, margin_top=6)
        prev = Gtk.Button(label="Preview")
        prev.connect("clicked", lambda *_: self._preview())
        save = Gtk.Button(label="Save as…")
        save.add_css_class("suggested-action")
        save.connect("clicked", lambda *_: self._save())
        box.append(prev)
        box.append(save)
        out.add(box)
        self._static_names: list[str] = []

    # -- external ----------------------------------------------------------

    def set_layout(self, layout: api.Layout | None) -> None:
        self.canvas.set_layout(layout)

    def refresh_effects(self) -> None:
        self._static_names = sorted(e["animName"] for e in self.win.effects
                                    if e.get("animType") in ("static", "custom") and e.get("animData"))
        self.load_row.set_model(Gtk.StringList.new(self._static_names or ["(none)"]))

    def load_effect(self, eff: dict) -> None:
        try:
            frames = api.parse_anim_data(eff.get("animData", ""))
        except (ValueError, IndexError):
            self.win.toast("Couldn't read that effect's panel data")
            return
        self.colors = {pid: seq[0][0] for pid, seq in frames.items() if seq}
        self.canvas.set_colors(self.colors)
        self._push()

    # -- actions -----------------------------------------------------------

    def _lit_ids(self) -> list[int]:
        return [p.id for p in self.win.layout.lit_panels] if self.win.layout else []

    def _clicked(self, _c, pid: int, button: int) -> None:
        if button == 3:
            if pid in self.colors:
                self.brush_btn.set_rgba(rgba(self.colors[pid]))
            return
        self.colors[pid] = self.brush
        self.canvas.set_colors(self.colors)
        self._push()

    def _fill(self) -> None:
        self.colors = {pid: self.brush for pid in self._lit_ids()}
        self.canvas.set_colors(self.colors)
        self._push()

    def _clear(self) -> None:
        self.colors = {}
        self.canvas.set_colors(self.colors)
        self._push()

    def _random(self) -> None:
        self.colors = {pid: hsb_to_rgb(random.randrange(360), 100, 100) for pid in self._lit_ids()}
        self.canvas.set_colors(self.colors)
        self._push()

    def _rainbow(self) -> None:
        shapes = sorted((s for s in self.canvas.shapes if s.panel.has_light), key=lambda s: (s.center[0], s.center[1]))
        n = max(len(shapes), 1)
        self.colors = {s.panel.id: hsb_to_rgb(i * 300 / n, 100, 100) for i, s in enumerate(shapes)}
        self.canvas.set_colors(self.colors)
        self._push()

    def _full_frame(self) -> dict[int, RGB]:
        return {pid: self.colors.get(pid, (0, 0, 0)) for pid in self._lit_ids()}

    def _push(self) -> None:
        """Send the canvas to the panels if live mode is on (coalesced)."""
        if not self.streaming or self._stream_pending:
            return
        self._stream_pending = True
        frame = self._full_frame()

        def send():
            self.win.nl.stream(frame, 1)

        def done(_):
            self._stream_pending = False

        def fail(e):
            self._stream_pending = False
            self.win.toast(f"Live update failed: {e}")

        self.win.worker.run(send, done, fail)

    def _live_toggled(self, *_):
        on = self.live.get_active()
        if on == self.streaming:
            return
        nl = self.win.nl
        if nl is None:
            self.live.set_active(False)
            return
        if on:
            def started(_):
                self.streaming = True
                self._push()

            self.win.run(nl.start_stream, started, on_error=lambda e: self.live.set_active(False))
        else:
            self.streaming = False
            prev = self.win.info.get("effects", {}).get("select")
            self.win.run(lambda: (nl.stop_stream(), prev and nl.select_effect(prev)),
                         lambda _: self.win.refresh(effects=False))

    def _effect(self, name: str) -> dict:
        return self.win.nl.static_effect(name, self._full_frame(), int(self.trans.get_value()))

    def _preview(self) -> None:
        if self.win.nl:
            eff = self._effect("microleaf preview")
            self.win.run(lambda: self.win.nl.display_effect(eff), toast="Previewing on panels")

    def _save(self) -> None:
        if not self.win.nl:
            return
        entry = Gtk.Entry(placeholder_text="Effect name", activates_default=True)
        dlg = Adw.AlertDialog(heading="Save static effect", extra_child=entry)
        dlg.add_response("cancel", "Cancel")
        dlg.add_response("save", "Save")
        dlg.set_response_appearance("save", Adw.ResponseAppearance.SUGGESTED)
        dlg.set_default_response("save")

        def resp(_d, r):
            name = entry.get_text().strip()
            if r != "save" or not name:
                return
            eff = self._effect(name)
            self.win.run(lambda: (self.win.nl.add_effect(eff), self.win.nl.select_effect(name)),
                         lambda _: self.win.refresh(), toast=f"Saved “{name}”")

        dlg.connect("response", resp)
        dlg.present(self.win)

    def _load_selected(self) -> None:
        idx = self.load_row.get_selected()
        if not self._static_names or idx >= len(self._static_names):
            return
        name = self._static_names[idx]
        eff = next((e for e in self.win.effects if e.get("animName") == name), None)
        if eff:
            self.load_effect(eff)


class CreatePage(Adw.PreferencesPage):
    """Design motion (plugin) effects: pick a motion, a palette and options."""

    def __init__(self, win: "MainWindow"):
        super().__init__()
        self.win = win
        self.palette: list[RGB] = [(255, 0, 80), (255, 140, 0), (0, 120, 255)]
        self.option_rows: list[tuple[str, plugins.OptionSpec, Gtk.Widget]] = []
        self._plugin_list: list[plugins.PluginInfo] = []

        g = Adw.PreferencesGroup(title="Effect")
        self.add(g)
        self.name = Adw.EntryRow(title="Name", text="My effect")
        g.add(self.name)
        self.plugin_row = Adw.ComboRow(title="Motion", model=Gtk.StringList())
        self.plugin_row.connect("notify::selected", lambda *_: self._plugin_changed())
        g.add(self.plugin_row)
        self.desc = Gtk.Label(wrap=True, xalign=0, margin_top=6)
        self.desc.add_css_class("dim-label")
        g.add(self.desc)

        self.pal_group = Adw.PreferencesGroup(title="Palette", description="Colors the motion cycles through.")
        self.add(self.pal_group)
        self.pal_box = Gtk.FlowBox(selection_mode=Gtk.SelectionMode.NONE, max_children_per_line=12,
                                   column_spacing=6, row_spacing=6)
        self.pal_group.add(self.pal_box)
        hb = Gtk.Box(spacing=6, margin_top=6)
        add = Gtk.Button(label="Add color")
        add.connect("clicked", lambda *_: self._add_color())
        shuffle = Gtk.Button(label="Random palette")
        shuffle.connect("clicked", lambda *_: self._random_palette())
        hb.append(add)
        hb.append(shuffle)
        self.pal_group.add(hb)

        self.opt_group = Adw.PreferencesGroup(title="Options")
        self.add(self.opt_group)

        ag = Adw.PreferencesGroup()
        self.add(ag)
        box = Gtk.Box(spacing=6, halign=Gtk.Align.END)
        prev = Gtk.Button(label="Preview on panels")
        prev.connect("clicked", lambda *_: self._preview())
        save = Gtk.Button(label="Save effect")
        save.add_css_class("suggested-action")
        save.connect("clicked", lambda *_: self._save())
        box.append(prev)
        box.append(save)
        ag.add(box)
        self._render_palette()

    def set_plugins(self, plugin_list: list[plugins.PluginInfo]) -> None:
        keep = self._current_plugin().uuid if self._current_plugin() else None
        self._plugin_list = plugin_list
        labels = [f"{p.name}{'  (music)' if p.type == 'rhythm' else ''}" for p in plugin_list]
        self.plugin_row.set_model(Gtk.StringList.new(labels))
        if keep:
            self._select_plugin(keep)
        self._plugin_changed()

    def _select_plugin(self, uuid: str) -> None:
        for i, p in enumerate(self._plugin_list):
            if p.uuid == uuid:
                self.plugin_row.set_selected(i)
                return

    def _current_plugin(self) -> plugins.PluginInfo | None:
        i = self.plugin_row.get_selected()
        return self._plugin_list[i] if 0 <= i < len(self._plugin_list) else None

    def _plugin_changed(self, options: list[dict] | None = None) -> None:
        p = self._current_plugin()
        self.desc.set_text(p.description if p else "")
        for _n, _s, w in self.option_rows:
            self.opt_group.remove(w)
        self.option_rows = []
        if not p:
            return
        for opt in options if options is not None else p.options:
            name, value = opt["name"], opt["value"]
            spec = plugins.spec_for(name, value)
            if spec.kind == "bool":
                w = Adw.SwitchRow(title=spec.label, active=bool(value))
            elif spec.kind == "choice":
                choices = list(spec.choices) if value in spec.choices else [str(value), *spec.choices]
                w = Adw.ComboRow(title=spec.label, model=Gtk.StringList.new(choices))
                w.set_selected(choices.index(str(value)))
                w.choices = choices
            else:
                w = Adw.SpinRow.new_with_range(spec.minimum, spec.maximum, 1 if spec.kind == "int" else 0.5)
                w.set_title(spec.label)
                if spec.kind == "float":
                    w.set_digits(1)
                w.set_value(float(value))
            if spec.hint:
                w.set_subtitle(spec.hint)
            self.opt_group.add(w)
            self.option_rows.append((name, spec, w))
        self.opt_group.set_visible(bool(self.option_rows))

    def _options(self) -> list[dict]:
        out = []
        for name, spec, w in self.option_rows:
            if spec.kind == "bool":
                v: Any = w.get_active()
            elif spec.kind == "choice":
                v = w.choices[w.get_selected()]
            elif spec.kind == "int":
                v = int(w.get_value())
            else:
                v = float(w.get_value())
            out.append({"name": name, "value": v})
        return out

    def _render_palette(self) -> None:
        self.pal_box.remove_all()
        for i, rgb in enumerate(self.palette):
            box = Gtk.Box(spacing=0)
            box.add_css_class("linked")
            btn = Gtk.ColorDialogButton(dialog=Gtk.ColorDialog(with_alpha=False), rgba=rgba(rgb))
            btn.connect("notify::rgba", lambda b, _p, i=i: self.palette.__setitem__(i, from_rgba(b.get_rgba())))
            rm = Gtk.Button(icon_name="window-close-symbolic", tooltip_text="Remove")
            rm.connect("clicked", lambda *_, i=i: self._remove_color(i))
            rm.set_sensitive(len(self.palette) > 1)
            box.append(btn)
            box.append(rm)
            self.pal_box.append(box)

    def _add_color(self) -> None:
        self.palette.append(hsb_to_rgb(random.randrange(360), 100, 100))
        self._render_palette()

    def _remove_color(self, i: int) -> None:
        if len(self.palette) > 1:
            del self.palette[i]
            self._render_palette()

    def _random_palette(self) -> None:
        base = random.randrange(360)
        n = max(3, len(self.palette))
        spread = random.choice((30, 60, 120, 360 / n))
        self.palette = [hsb_to_rgb(base + i * spread, random.choice((80, 100)), 100) for i in range(n)]
        self._render_palette()

    def load_effect(self, eff: dict) -> None:
        self.name.set_text(eff.get("animName", ""))
        if eff.get("palette"):
            self.palette = palette_rgb(eff["palette"])
            self._render_palette()
        self._select_plugin(eff.get("pluginUuid", ""))
        self._plugin_changed(eff.get("pluginOptions"))

    def _build(self) -> dict | None:
        p = self._current_plugin()
        name = self.name.get_text().strip()
        if not p or not name:
            self.win.toast("Pick a motion and a name first")
            return None
        palette = [dict(zip(("hue", "saturation", "brightness"), rgb_to_hsb(c)), probability=0) for c in self.palette]
        return plugins.new_plugin_effect(name, p, palette, self._options())

    def _preview(self) -> None:
        eff = self._build()
        if eff and self.win.nl:
            self.win.run(lambda: self.win.nl.display_effect(eff), toast="Previewing on panels")

    def _save(self) -> None:
        eff = self._build()
        if not eff or not self.win.nl:
            return
        name = eff["animName"]
        exists = any(e.get("animName") == name for e in self.win.effects)

        def do_save():
            self.win.run(lambda: (self.win.nl.add_effect(eff), self.win.nl.select_effect(name)),
                         lambda _: self.win.refresh(), toast=f"Saved “{name}”")

        if not exists:
            do_save()
            return
        dlg = Adw.AlertDialog(heading=f"Replace “{name}”?", body="An effect with this name already exists.")
        dlg.add_response("cancel", "Cancel")
        dlg.add_response("replace", "Replace")
        dlg.set_response_appearance("replace", Adw.ResponseAppearance.DESTRUCTIVE)
        dlg.connect("response", lambda _d, r: r == "replace" and do_save())
        dlg.present(self.win)


class DevicePage(Adw.PreferencesPage):
    def __init__(self, win: "MainWindow"):
        super().__init__()
        self.win = win
        self.info_group = Adw.PreferencesGroup(title="Controller")
        self.add(self.info_group)
        self.rows: dict[str, Adw.ActionRow] = {}
        for key, title in (("name", "Name"), ("model", "Model"), ("firmwareVersion", "Firmware"),
                           ("address", "Address"), ("panels", "Panels")):
            r = Adw.ActionRow(title=title, subtitle="—")
            r.add_css_class("property")
            r.set_subtitle_selectable(True)
            self.rows[key] = r
            self.info_group.add(r)

        og = Adw.PreferencesGroup(title="Layout")
        self.add(og)
        self.orient = Adw.SpinRow.new_with_range(0, 359, 1)
        self.orient.set_title("Global orientation")
        self.orient.set_subtitle("Rotates effects to match how the panels are mounted")
        apply_btn = Gtk.Button(label="Apply", valign=Gtk.Align.CENTER)
        apply_btn.connect("clicked", lambda *_: self._apply_orientation())
        self.orient.add_suffix(apply_btn)
        og.add(self.orient)
        ident = Adw.ActionRow(title="Identify", subtitle="Flash the panels")
        b = Gtk.Button(label="Flash", valign=Gtk.Align.CENTER)
        b.connect("clicked", lambda *_: win.run(lambda: win.nl.identify()))
        ident.add_suffix(b)
        og.add(ident)

        self.dev_group = Adw.PreferencesGroup(title="Paired devices")
        add = Gtk.Button(icon_name="list-add-symbolic", tooltip_text="Pair a device", valign=Gtk.Align.CENTER)
        add.add_css_class("flat")
        add.connect("clicked", lambda *_: win.open_pairing())
        self.dev_group.set_header_suffix(add)
        self.add(self.dev_group)
        self._dev_rows: list[Gtk.Widget] = []

    def sync(self) -> None:
        info, dev = self.win.info, self.win.device
        self.rows["name"].set_subtitle(info.get("name", "—"))
        self.rows["model"].set_subtitle(info.get("model", "—"))
        self.rows["firmwareVersion"].set_subtitle(info.get("firmwareVersion", "—"))
        self.rows["address"].set_subtitle(f"{dev.host}:{dev.port}" if dev else "—")
        n = len(self.win.layout.lit_panels) if self.win.layout else 0
        self.rows["panels"].set_subtitle(str(n))
        if self.win.layout:
            self.orient.set_value(self.win.layout.global_orientation)
        self.sync_devices()

    def sync_devices(self) -> None:
        for r in self._dev_rows:
            self.dev_group.remove(r)
        self._dev_rows = []
        for d in self.win.store.devices:
            r = Adw.ActionRow(title=d.name, subtitle=f"{d.host} · {d.model}")
            r.set_use_markup(False)
            if self.win.device and d.host == self.win.device.host:
                r.add_suffix(Gtk.Image(icon_name="object-select-symbolic", tooltip_text="Current"))
            else:
                use = Gtk.Button(label="Use", valign=Gtk.Align.CENTER)
                use.connect("clicked", lambda *_, d=d: self.win.use_device(d))
                r.add_suffix(use)
            forget = Gtk.Button(icon_name="user-trash-symbolic", tooltip_text="Forget", valign=Gtk.Align.CENTER)
            forget.add_css_class("flat")
            forget.connect("clicked", lambda *_, d=d: self.win.forget_device(d))
            r.add_suffix(forget)
            self.dev_group.add(r)
            self._dev_rows.append(r)

    def _apply_orientation(self) -> None:
        deg = int(self.orient.get_value())
        self.win.run(lambda: self.win.nl.set_global_orientation(deg), lambda _: self.win.refresh(effects=False),
                     toast=f"Orientation set to {deg}°")


# ---------------------------------------------------------------------------
# Pairing dialog
# ---------------------------------------------------------------------------


class PairDialog(Adw.Dialog):
    def __init__(self, win: "MainWindow"):
        super().__init__(title="Pair a Nanoleaf", content_width=460, content_height=520)
        self.win = win
        self._cancel = threading.Event()
        tv = Adw.ToolbarView()
        tv.add_top_bar(Adw.HeaderBar())
        page = Adw.PreferencesPage()
        tv.set_content(page)
        self.set_child(tv)

        g = Adw.PreferencesGroup(title="Found on the network",
                                 description="Only works if mDNS reaches this computer. Otherwise enter the IP below.")
        self.scan_btn = Gtk.Button(icon_name="view-refresh-symbolic", tooltip_text="Scan again", valign=Gtk.Align.CENTER)
        self.scan_btn.add_css_class("flat")
        self.scan_btn.connect("clicked", lambda *_: self._scan())
        g.set_header_suffix(self.scan_btn)
        self.found = Gtk.ListBox(selection_mode=Gtk.SelectionMode.NONE)
        self.found.add_css_class("boxed-list")
        g.add(self.found)
        page.add(g)

        g2 = Adw.PreferencesGroup(title="Address")
        self.host = Adw.EntryRow(title="IP address")
        g2.add(self.host)
        page.add(g2)

        g3 = Adw.PreferencesGroup()
        self.status = Gtk.Label(wrap=True, xalign=0,
                                label="Click Pair, then hold the controller's power button for 5–7 seconds "
                                      "until the lights flash.")
        g3.add(self.status)
        self.pair_btn = Gtk.Button(label="Pair", halign=Gtk.Align.END, margin_top=12)
        self.pair_btn.add_css_class("suggested-action")
        self.pair_btn.connect("clicked", lambda *_: self._pair())
        g3.add(self.pair_btn)
        page.add(g3)
        self.connect("closed", lambda *_: self._cancel.set())
        self._scan()

    def _scan(self) -> None:
        self.found.remove_all()
        self.scan_btn.set_sensitive(False)
        placeholder = Adw.ActionRow(title="Scanning…")
        self.found.append(placeholder)

        def work():
            return discovery.discover(3.0)

        def done(found):
            self.found.remove_all()
            self.scan_btn.set_sensitive(True)
            if not found:
                self.found.append(Adw.ActionRow(title="Nothing found", subtitle="Enter the IP address instead"))
            for f in found:
                r = Adw.ActionRow(title=f.name, subtitle=f"{f.ip} · {f.model}", activatable=True)
                r.set_use_markup(False)
                r.connect("activated", lambda _r, ip=f.ip: self.host.set_text(ip))
                self.found.append(r)

        threading.Thread(target=lambda: GLib.idle_add(_once, done, work()), daemon=True).start()

    def _pair(self) -> None:
        host = self.host.get_text().strip()
        if not host:
            self.status.set_text("Enter the controller's IP address.")
            return
        self.pair_btn.set_sensitive(False)
        self.status.set_text("Waiting… hold the power button for 5–7 seconds until the lights flash.")

        def work():
            deadline = time.monotonic() + 60
            while not self._cancel.is_set():
                try:
                    token = api.pair(host)
                    break
                except api.PairingNotActive:
                    if time.monotonic() > deadline:
                        raise api.NanoleafError("Timed out waiting for pairing mode.")
                    time.sleep(1)
            else:
                return None
            info = api.Nanoleaf(host, token).info()
            return Device(name=info.get("name", host), host=host, token=token, model=info.get("model", ""))

        def done(dev):
            if dev is None:
                return
            self.win.store.upsert(dev)
            self.win.use_device(dev)
            self.win.toast(f"Paired {dev.name}")
            self.close()

        def fail(e):
            self.pair_btn.set_sensitive(True)
            self.status.set_text(str(e))

        def runner():
            try:
                res = work()
            except Exception as e:  # noqa: BLE001
                GLib.idle_add(_once, fail, e)
                return
            GLib.idle_add(_once, done, res)

        threading.Thread(target=runner, daemon=True).start()


# ---------------------------------------------------------------------------
# Window
# ---------------------------------------------------------------------------


class MainWindow(Adw.ApplicationWindow):
    def __init__(self, app: Adw.Application):
        super().__init__(application=app, title="microleaf", default_width=1060, default_height=760)
        self.store = Store()
        self.worker = Worker()
        self.device: Device | None = None
        self.nl: api.Nanoleaf | None = None
        self.info: dict = {}
        self.layout: api.Layout | None = None
        self.effects: list[dict] = []
        self.plugins: list[plugins.PluginInfo] = []
        self._device_plugins: list[dict] | None = None
        self.syncing = False

        self.toasts = Adw.ToastOverlay()
        self.set_content(self.toasts)
        tv = Adw.ToolbarView()
        self.toasts.set_child(tv)

        header = Adw.HeaderBar()
        self.stack = Adw.ViewStack()
        header.set_title_widget(Adw.ViewSwitcher(stack=self.stack, policy=Adw.ViewSwitcherPolicy.WIDE))
        self.subtitle = Gtk.Label()
        self.subtitle.add_css_class("dim-label")
        header.pack_start(self.subtitle)
        self.power = Gtk.Switch(valign=Gtk.Align.CENTER, tooltip_text="Power")
        self.power.connect("notify::active", self._on_power)
        header.pack_end(self.power)
        refresh = Gtk.Button(icon_name="view-refresh-symbolic", tooltip_text="Refresh")
        refresh.connect("clicked", lambda *_: self.refresh())
        header.pack_end(refresh)
        tv.add_top_bar(header)

        bar = Gtk.Box(spacing=10, margin_start=16, margin_end=16, margin_bottom=4)
        bar.append(Gtk.Image(icon_name="display-brightness-symbolic"))
        self.bri = Gtk.Scale.new_with_range(Gtk.Orientation.HORIZONTAL, 0, 100, 1)
        self.bri.set_hexpand(True)
        self.bri.set_draw_value(True)
        self.bri.set_value_pos(Gtk.PositionType.RIGHT)
        self._send_bri = Debounce(120, lambda v: self.run(lambda: self.nl.set_brightness(v)))
        self.bri.connect("value-changed", lambda *_: None if self.syncing else self._send_bri(int(self.bri.get_value())))
        bar.append(self.bri)
        self.bri_bar = bar
        tv.add_top_bar(bar)

        self.effects_page = EffectsPage(self)
        self.color_page = ColorPage(self)
        self.paint_page = PaintPage(self)
        self.create_page = CreatePage(self)
        self.device_page = DevicePage(self)
        for widget, name, title, icon in (
            (self.effects_page, "effects", "Effects", "starred-symbolic"),
            (self.color_page, "color", "Color", "preferences-color-symbolic"),
            (self.paint_page, "paint", "Paint", "applications-graphics-symbolic"),
            (self.create_page, "create", "Create", "list-add-symbolic"),
            (self.device_page, "device", "Device", "preferences-system-symbolic"),
        ):
            self.stack.add_titled_with_icon(widget, name, title, icon)

        empty = Adw.StatusPage(icon_name="weather-clear-night-symbolic", title="No Nanoleaf paired",
                               description="Pair a controller to get started. microleaf talks to it directly "
                                           "on your network — no cloud account needed.")
        b = Gtk.Button(label="Pair a device", halign=Gtk.Align.CENTER)
        b.add_css_class("pill")
        b.add_css_class("suggested-action")
        b.connect("clicked", lambda *_: self.open_pairing())
        empty.set_child(b)
        self.content = Gtk.Stack(transition_type=Gtk.StackTransitionType.CROSSFADE)
        self.content.add_named(empty, "empty")
        self.content.add_named(self.stack, "main")
        tv.set_content(self.content)

        dev = self.store.get()
        if dev:
            self.use_device(dev)
        else:
            self._show_empty()
        GLib.timeout_add_seconds(15, self._poll)

    # -- plumbing ----------------------------------------------------------

    def toast(self, text: str) -> None:
        self.toasts.add_toast(Adw.Toast(title=GLib.markup_escape_text(text), timeout=3))

    def run(self, fn, ok=None, toast: str | None = None, on_error=None) -> None:
        if self.nl is None:
            return

        def _ok(res):
            if toast:
                self.toast(toast)
            if ok:
                ok(res)

        def _err(e):
            self.toast(str(e))
            if on_error:
                on_error(e)

        self.worker.run(fn, _ok, _err)

    def _show_empty(self) -> None:
        self.content.set_visible_child_name("empty")
        self.power.set_visible(False)
        self.bri_bar.set_visible(False)
        self.subtitle.set_text("")

    def use_device(self, dev: Device) -> None:
        self.device = dev
        self.nl = dev.client(timeout=8)
        self.store.default = dev.host
        self.store.save()
        self._device_plugins = None
        self.content.set_visible_child_name("main")
        self.power.set_visible(True)
        self.bri_bar.set_visible(True)
        self.subtitle.set_text(dev.name)
        self.refresh(layout=True)

    def forget_device(self, dev: Device) -> None:
        self.store.remove(dev.host)
        nxt = self.store.get()
        if self.device and dev.host == self.device.host:
            self.device, self.nl = None, None
            if nxt:
                self.use_device(nxt)
            else:
                self._show_empty()
        self.device_page.sync_devices()

    def open_pairing(self) -> None:
        PairDialog(self).present(self)

    def edit_effect(self, eff: dict) -> None:
        self.create_page.load_effect(eff)
        self.stack.set_visible_child_name("create")

    def paint_effect(self, eff: dict) -> None:
        self.paint_page.load_effect(eff)
        self.stack.set_visible_child_name("paint")

    # -- state -------------------------------------------------------------

    def refresh(self, effects: bool = True, layout: bool = False) -> None:
        nl = self.nl
        if nl is None:
            return
        want_plugins = self._device_plugins is None

        def work():
            info = nl.info()
            effs = nl.request_all() if effects else None
            plug = nl.request_plugins() if want_plugins else None
            return info, effs, plug

        def done(res):
            info, effs, plug = res
            self.info = info
            self.layout = api.Layout.from_info(info.get("panelLayout", {}))
            if plug is not None:
                self._device_plugins = plug
            if effs is not None:
                self.effects = effs
                self.plugins = plugins.catalog(self._device_plugins or [], effs)
                self.create_page.set_plugins(self.plugins)
                self.paint_page.refresh_effects()
            self._sync_ui(layout)

        self.run(work, done)

    def _sync_ui(self, layout: bool) -> None:
        st = self.info.get("state", {})
        self.syncing = True
        try:
            self.power.set_active(bool(st.get("on", {}).get("value")))
            self.bri.set_value(st.get("brightness", {}).get("value", 0))
            self.color_page.sync(st)
        finally:
            self.syncing = False
        if layout or not self.paint_page.canvas.shapes:
            self.paint_page.set_layout(self.layout)
        self.effects_page.populate()
        self.device_page.sync()

    def _poll(self) -> bool:
        if self.nl is not None and self.is_active() and not self.paint_page.streaming:
            self.refresh(effects=False)
        return GLib.SOURCE_CONTINUE

    def _on_power(self, *_):
        if self.syncing or self.nl is None:
            return
        on = self.power.get_active()
        self.run(lambda: self.nl.set_power(on))


class App(Adw.Application):
    def __init__(self):
        super().__init__(application_id=APP_ID, flags=Gio.ApplicationFlags.DEFAULT_FLAGS)

    def do_startup(self):
        Adw.Application.do_startup(self)
        css = Gtk.CssProvider()
        css.load_from_string(CSS)
        Gtk.StyleContext.add_provider_for_display(Gdk.Display.get_default(), css,
                                                  Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)
        quit_action = Gio.SimpleAction.new("quit", None)
        quit_action.connect("activate", lambda *_: self.quit())
        self.add_action(quit_action)
        self.set_accels_for_action("app.quit", ["<Control>q"])

    def do_activate(self):
        win = self.get_active_window() or MainWindow(self)
        win.present()


def main() -> None:
    sys.exit(App().run(sys.argv))


if __name__ == "__main__":
    main()
