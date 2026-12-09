"""Turn a Nanoleaf layout into drawable polygons.

The OpenAPI gives each panel's centre (x, y, y-axis up), an orientation `o`
and a shapeType. Orientation conventions differ between product lines, so the
polygon rotation is inferred from edge-sharing neighbours when possible: for a
regular n-gon whose vertices sit at angle a + k*360/n, edge normals point at
a + 180/n + k*360/n, and a neighbour sharing an edge lies along one of those
normals. Panels with no neighbour fall back to `o`.
"""

from __future__ import annotations

import math
from dataclasses import dataclass

from .api import Layout, Panel

Point = tuple[float, float]


def _inradius(sides: int, side: float) -> float:
    return side / (2 * math.tan(math.pi / sides))


def _circumradius(sides: int, side: float) -> float:
    return side / (2 * math.sin(math.pi / sides))


@dataclass(frozen=True)
class PanelShape:
    panel: Panel
    points: tuple[Point, ...]  # polygon (>=3 pts) or a 2-pt segment
    center: Point

    @property
    def is_segment(self) -> bool:
        return len(self.points) == 2

    def contains(self, x: float, y: float, slack: float = 0.0) -> bool:
        if self.is_segment:
            (x1, y1), (x2, y2) = self.points
            dx, dy = x2 - x1, y2 - y1
            L2 = dx * dx + dy * dy or 1.0
            t = max(0.0, min(1.0, ((x - x1) * dx + (y - y1) * dy) / L2))
            px, py = x1 + t * dx, y1 + t * dy
            return math.hypot(x - px, y - py) <= max(slack, 12.0)
        inside = False
        pts = self.points
        j = len(pts) - 1
        for i in range(len(pts)):
            xi, yi = pts[i]
            xj, yj = pts[j]
            if (yi > y) != (yj > y) and x < (xj - xi) * (y - yi) / (yj - yi) + xi:
                inside = not inside
            j = i
        return inside


def _rotate(p: Point, c: Point, deg: float) -> Point:
    a = math.radians(deg)
    x, y = p[0] - c[0], p[1] - c[1]
    return (c[0] + x * math.cos(a) - y * math.sin(a), c[1] + x * math.sin(a) + y * math.cos(a))


def _vertex_angle(panel: Panel, sides: int, side: float, panels: list[Panel]) -> float:
    my_in = _inradius(sides, side)
    best: tuple[float, float] | None = None  # (error, angle)
    for other in panels:
        if other is panel:
            continue
        s = other.shape
        if s.sides < 3:
            continue
        expected = my_in + _inradius(s.sides, s.side)
        d = math.hypot(other.x - panel.x, other.y - panel.y)
        err = abs(d - expected) / expected
        if err < 0.12 and (best is None or err < best[0]):
            phi = math.degrees(math.atan2(other.y - panel.y, other.x - panel.x))
            best = (err, phi - 180.0 / sides)
    if best is not None:
        return best[1]
    # Fallback: triangles point "up" at o=0, squares axis-aligned, hexes flat-top.
    default = {3: 90.0, 4: 45.0, 6: 0.0}.get(sides, 0.0)
    return default + panel.o


def build_shapes(layout: Layout) -> list[PanelShape]:
    """Polygons in layout coordinates (y up), with global orientation applied."""
    panels = list(layout.panels)
    if not panels:
        return []
    cx = sum(p.x for p in panels) / len(panels)
    cy = sum(p.y for p in panels) / len(panels)
    shapes: list[PanelShape] = []
    for p in panels:
        info = p.shape
        if info.sides >= 3:
            a0 = _vertex_angle(p, info.sides, info.side, panels)
            R = _circumradius(info.sides, info.side)
            pts = tuple(
                (
                    p.x + R * math.cos(math.radians(a0 + k * 360.0 / info.sides)),
                    p.y + R * math.sin(math.radians(a0 + k * 360.0 / info.sides)),
                )
                for k in range(info.sides)
            )
        elif info.sides == 2:
            h = info.side / 2
            a = math.radians(p.o)
            pts = ((p.x - h * math.cos(a), p.y - h * math.sin(a)), (p.x + h * math.cos(a), p.y + h * math.sin(a)))
        else:
            r = max(info.side / 2, 6.0)
            pts = tuple(
                (p.x + r * math.cos(math.radians(k * 45)), p.y + r * math.sin(math.radians(k * 45))) for k in range(8)
            )
        if layout.global_orientation:
            pts = tuple(_rotate(q, (cx, cy), -layout.global_orientation) for q in pts)
            center = _rotate((p.x, p.y), (cx, cy), -layout.global_orientation)
        else:
            center = (p.x, p.y)
        shapes.append(PanelShape(p, pts, center))
    return shapes


def bounds(shapes: list[PanelShape]) -> tuple[float, float, float, float]:
    xs = [x for s in shapes for x, _ in s.points]
    ys = [y for s in shapes for _, y in s.points]
    if not xs:
        return (0.0, 0.0, 1.0, 1.0)
    return (min(xs), min(ys), max(xs), max(ys))


class ViewTransform:
    """Maps layout coords (y up) to widget coords (y down), fitting a box."""

    def __init__(self, shapes: list[PanelShape], width: float, height: float, margin: float = 24.0):
        x0, y0, x1, y1 = bounds(shapes)
        w, h = max(x1 - x0, 1.0), max(y1 - y0, 1.0)
        self.scale = min((width - 2 * margin) / w, (height - 2 * margin) / h)
        self.scale = max(self.scale, 0.01)
        self.ox = (width - w * self.scale) / 2 - x0 * self.scale
        self.oy = (height - h * self.scale) / 2 + y1 * self.scale

    def to_view(self, p: Point) -> Point:
        return (self.ox + p[0] * self.scale, self.oy - p[1] * self.scale)

    def to_layout(self, x: float, y: float) -> Point:
        return ((x - self.ox) / self.scale, (self.oy - y) / self.scale)


def panel_at(shapes: list[PanelShape], x: float, y: float) -> Panel | None:
    """Hit test in layout coordinates; only panels with LEDs are selectable."""
    for s in shapes:
        if s.panel.has_light and s.contains(x, y):
            return s.panel
    return None
