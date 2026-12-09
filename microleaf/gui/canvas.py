"""Drawing area that renders the panel layout and lets you paint panels."""

from __future__ import annotations

import math

import gi

gi.require_version("Gtk", "4.0")
from gi.repository import Gdk, GObject, Gtk  # noqa: E402

from ..api import Layout  # noqa: E402
from ..geometry import PanelShape, ViewTransform, build_shapes, panel_at  # noqa: E402

RGB = tuple[int, int, int]
INSET = 0.9  # shrink polygons toward their centre so panels read as separate tiles


class LayoutCanvas(Gtk.DrawingArea):
    __gsignals__ = {
        # panel id, mouse button (1 = paint, 3 = pick)
        "panel-clicked": (GObject.SignalFlags.RUN_FIRST, None, (int, int)),
    }

    def __init__(self, interactive: bool = True):
        super().__init__()
        self.set_hexpand(True)
        self.set_vexpand(True)
        self.set_content_width(320)
        self.set_content_height(320)
        self.shapes: list[PanelShape] = []
        self.colors: dict[int, RGB] = {}
        self.hover: int | None = None
        self.show_ids = False
        self._xf: ViewTransform | None = None
        self._drag_origin = (0.0, 0.0)
        self._last_painted: int | None = None
        self.set_draw_func(self._draw)
        if interactive:
            drag = Gtk.GestureDrag(button=Gdk.BUTTON_PRIMARY)
            drag.connect("drag-begin", self._drag_begin)
            drag.connect("drag-update", self._drag_update)
            self.add_controller(drag)
            pick = Gtk.GestureClick(button=Gdk.BUTTON_SECONDARY)
            pick.connect("pressed", self._on_pick)
            self.add_controller(pick)
            motion = Gtk.EventControllerMotion()
            motion.connect("motion", self._on_motion)
            motion.connect("leave", self._on_leave)
            self.add_controller(motion)
            self.set_cursor(Gdk.Cursor.new_from_name("crosshair"))

    # -- data --------------------------------------------------------------

    def set_layout(self, layout: Layout | None) -> None:
        self.shapes = build_shapes(layout) if layout else []
        self.queue_draw()

    def set_colors(self, colors: dict[int, RGB]) -> None:
        self.colors = dict(colors)
        self.queue_draw()

    # -- input -------------------------------------------------------------

    def _panel_at_view(self, x: float, y: float) -> int | None:
        if not self._xf:
            return None
        p = panel_at(self.shapes, *self._xf.to_layout(x, y))
        return p.id if p else None

    def _drag_begin(self, gesture, x, y):
        self._drag_origin = (x, y)
        self._last_painted = None
        self._paint_at(x, y)

    def _drag_update(self, gesture, dx, dy):
        self._paint_at(self._drag_origin[0] + dx, self._drag_origin[1] + dy)

    def _paint_at(self, x: float, y: float) -> None:
        pid = self._panel_at_view(x, y)
        if pid is not None and pid != self._last_painted:
            self._last_painted = pid
            self.emit("panel-clicked", pid, 1)

    def _on_pick(self, gesture, n, x, y):
        pid = self._panel_at_view(x, y)
        if pid is not None:
            self.emit("panel-clicked", pid, 3)

    def _on_motion(self, ctl, x, y):
        pid = self._panel_at_view(x, y)
        if pid != self.hover:
            self.hover = pid
            self.queue_draw()

    def _on_leave(self, ctl):
        if self.hover is not None:
            self.hover = None
            self.queue_draw()

    # -- drawing -----------------------------------------------------------

    def _draw(self, area, cr, width, height):
        if not self.shapes:
            return
        self._xf = xf = ViewTransform(self.shapes, width, height, margin=28)
        fg = self.get_color()
        for s in self.shapes:
            pts = [xf.to_view(p) for p in s.points]
            cx, cy = xf.to_view(s.center)
            if not s.panel.has_light:
                cr.arc(cx, cy, max(4.0, 10 * xf.scale / 2), 0, 2 * math.pi)
                cr.set_source_rgba(fg.red, fg.green, fg.blue, 0.35)
                cr.fill()
                continue
            rgb = self.colors.get(s.panel.id)
            if s.is_segment:
                cr.set_line_width(max(6.0, 14 * xf.scale))
                cr.set_line_cap(1)  # round
                cr.move_to(*pts[0])
                cr.line_to(*pts[1])
                self._source(cr, rgb, fg)
                cr.stroke()
                continue
            pts = [(cx + (x - cx) * INSET, cy + (y - cy) * INSET) for x, y in pts]
            cr.move_to(*pts[0])
            for p in pts[1:]:
                cr.line_to(*p)
            cr.close_path()
            self._source(cr, rgb, fg)
            cr.fill_preserve()
            hovered = s.panel.id == self.hover
            cr.set_line_join(1)
            cr.set_line_width(3.0 if hovered else 1.5)
            cr.set_source_rgba(fg.red, fg.green, fg.blue, 0.9 if hovered else 0.25)
            cr.stroke()
            if self.show_ids:
                label = str(s.panel.id)
                cr.set_font_size(max(9.0, 11 * min(1.0, xf.scale * 1.5)))
                ext = cr.text_extents(label)
                lum = (0.3 * rgb[0] + 0.59 * rgb[1] + 0.11 * rgb[2]) / 255 if rgb else 0.2
                cr.set_source_rgba(*((0, 0, 0, 0.8) if lum > 0.55 else (1, 1, 1, 0.85)))
                cr.move_to(cx - ext.width / 2 - ext.x_bearing, cy - ext.height / 2 - ext.y_bearing)
                cr.show_text(label)

    @staticmethod
    def _source(cr, rgb: RGB | None, fg) -> None:
        if rgb is None:
            cr.set_source_rgba(fg.red, fg.green, fg.blue, 0.08)
        else:
            cr.set_source_rgb(rgb[0] / 255, rgb[1] / 255, rgb[2] / 255)


class Swatch(Gtk.DrawingArea):
    """A row of color stripes (palette preview)."""

    def __init__(self, colors: list[RGB], width: int = 56, height: int = 24):
        super().__init__()
        self.colors = colors
        self.set_content_width(width)
        self.set_content_height(height)
        self.set_valign(Gtk.Align.CENTER)
        self.set_draw_func(self._draw)

    def set_colors(self, colors: list[RGB]) -> None:
        self.colors = colors
        self.queue_draw()

    def _draw(self, area, cr, w, h):
        r = 5.0
        cr.new_sub_path()
        cr.arc(w - r, r, r, -math.pi / 2, 0)
        cr.arc(w - r, h - r, r, 0, math.pi / 2)
        cr.arc(r, h - r, r, math.pi / 2, math.pi)
        cr.arc(r, r, r, math.pi, 3 * math.pi / 2)
        cr.close_path()
        cr.clip()
        cols = self.colors or [(60, 60, 60)]
        step = w / len(cols)
        for i, (rr, gg, bb) in enumerate(cols):
            cr.set_source_rgb(rr / 255, gg / 255, bb / 255)
            cr.rectangle(i * step, 0, step + 1, h)
            cr.fill()
