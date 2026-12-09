//! Turn a Nanoleaf layout into drawable polygons.
//!
//! The OpenAPI gives each panel's centre (x, y, y-axis up), an orientation `o`
//! and a shapeType. Orientation conventions differ between product lines, so
//! polygon rotation is inferred from edge-sharing neighbours when possible:
//! for a regular n-gon with vertices at a + k*360/n, edge normals point at
//! a + 180/n + k*360/n, and a neighbour sharing an edge lies along one of
//! them. Panels with no neighbour fall back to `o`.

use std::f64::consts::PI;

use crate::api::{Layout, Panel};

pub type Point = (f64, f64);

fn inradius(sides: u32, side: f64) -> f64 {
    side / (2.0 * (PI / sides as f64).tan())
}

fn circumradius(sides: u32, side: f64) -> f64 {
    side / (2.0 * (PI / sides as f64).sin())
}

#[derive(Clone, Debug, PartialEq)]
pub struct PanelShape {
    pub panel: Panel,
    /// Polygon (>= 3 points) or a 2-point segment.
    pub points: Vec<Point>,
    pub center: Point,
}

impl PanelShape {
    pub fn is_segment(&self) -> bool {
        self.points.len() == 2
    }

    pub fn contains(&self, (x, y): Point) -> bool {
        if self.is_segment() {
            let ((x1, y1), (x2, y2)) = (self.points[0], self.points[1]);
            let (dx, dy) = (x2 - x1, y2 - y1);
            let len2 = (dx * dx + dy * dy).max(1.0);
            let t = (((x - x1) * dx + (y - y1) * dy) / len2).clamp(0.0, 1.0);
            return (x - (x1 + t * dx)).hypot(y - (y1 + t * dy)) <= 12.0;
        }
        let pts = &self.points;
        let mut inside = false;
        let mut j = pts.len() - 1;
        for i in 0..pts.len() {
            let ((xi, yi), (xj, yj)) = (pts[i], pts[j]);
            if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
                inside = !inside;
            }
            j = i;
        }
        inside
    }
}

fn rotate((px, py): Point, (cx, cy): Point, deg: f64) -> Point {
    let (s, c) = deg.to_radians().sin_cos();
    let (x, y) = (px - cx, py - cy);
    (cx + x * c - y * s, cy + x * s + y * c)
}

fn vertex_angle(panel: &Panel, sides: u32, side: f64, panels: &[Panel]) -> f64 {
    let mine = inradius(sides, side);
    let mut best: Option<(f64, f64)> = None; // (error, angle)
    for other in panels {
        let s = other.shape();
        if std::ptr::eq(other, panel) || s.sides < 3 {
            continue;
        }
        let expected = mine + inradius(s.sides, s.side);
        let d = (other.x - panel.x).hypot(other.y - panel.y);
        let err = (d - expected).abs() / expected;
        if err < 0.12 && best.is_none_or(|(e, _)| err < e) {
            let phi = (other.y - panel.y).atan2(other.x - panel.x).to_degrees();
            best = Some((err, phi - 180.0 / sides as f64));
        }
    }
    best.map(|(_, a)| a).unwrap_or_else(|| {
        // Triangles point "up" at o=0, squares axis-aligned, hexagons flat-top.
        let default = match sides {
            3 => 90.0,
            4 => 45.0,
            _ => 0.0,
        };
        default + panel.o
    })
}

/// Polygons in layout coordinates (y up), with global orientation applied.
pub fn build_shapes(layout: &Layout) -> Vec<PanelShape> {
    let panels = &layout.panels;
    if panels.is_empty() {
        return Vec::new();
    }
    let n = panels.len() as f64;
    let centroid = (panels.iter().map(|p| p.x).sum::<f64>() / n, panels.iter().map(|p| p.y).sum::<f64>() / n);
    panels
        .iter()
        .map(|p| {
            let info = p.shape();
            let mut points: Vec<Point> = if info.sides >= 3 {
                let a0 = vertex_angle(p, info.sides, info.side, panels);
                let r = circumradius(info.sides, info.side);
                (0..info.sides)
                    .map(|k| {
                        let a = (a0 + k as f64 * 360.0 / info.sides as f64).to_radians();
                        (p.x + r * a.cos(), p.y + r * a.sin())
                    })
                    .collect()
            } else if info.sides == 2 {
                let (h, a) = (info.side / 2.0, p.o.to_radians());
                vec![(p.x - h * a.cos(), p.y - h * a.sin()), (p.x + h * a.cos(), p.y + h * a.sin())]
            } else {
                let r = (info.side / 2.0).max(6.0);
                (0..8)
                    .map(|k| {
                        let a = (k as f64 * 45.0).to_radians();
                        (p.x + r * a.cos(), p.y + r * a.sin())
                    })
                    .collect()
            };
            let mut center = (p.x, p.y);
            if layout.global_orientation != 0.0 {
                for q in &mut points {
                    *q = rotate(*q, centroid, -layout.global_orientation);
                }
                center = rotate(center, centroid, -layout.global_orientation);
            }
            PanelShape { panel: p.clone(), points, center }
        })
        .collect()
}

pub fn bounds(shapes: &[PanelShape]) -> (f64, f64, f64, f64) {
    let mut it = shapes.iter().flat_map(|s| s.points.iter().copied());
    let Some((x, y)) = it.next() else { return (0.0, 0.0, 1.0, 1.0) };
    it.fold((x, y, x, y), |(x0, y0, x1, y1), (x, y)| (x0.min(x), y0.min(y), x1.max(x), y1.max(y)))
}

/// Maps layout coordinates (y up) to widget coordinates (y down), fitting a box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewTransform {
    pub scale: f64,
    ox: f64,
    oy: f64,
}

impl ViewTransform {
    pub fn fit(shapes: &[PanelShape], width: f64, height: f64, margin: f64) -> Self {
        let (x0, y0, x1, y1) = bounds(shapes);
        let (w, h) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
        let scale = ((width - 2.0 * margin) / w).min((height - 2.0 * margin) / h).max(0.01);
        ViewTransform { scale, ox: (width - w * scale) / 2.0 - x0 * scale, oy: (height - h * scale) / 2.0 + y1 * scale }
    }

    pub fn to_view(&self, (x, y): Point) -> Point {
        (self.ox + x * self.scale, self.oy - y * self.scale)
    }

    pub fn to_layout(&self, (x, y): Point) -> Point {
        ((x - self.ox) / self.scale, (self.oy - y) / self.scale)
    }
}

/// Hit test in layout coordinates; only panels with LEDs are selectable.
pub fn panel_at(shapes: &[PanelShape], point: Point) -> Option<&Panel> {
    shapes.iter().find(|s| s.panel.has_light() && s.contains(point)).map(|s| &s.panel)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel(id: u32, x: f64, y: f64, o: f64, shape_type: u32) -> Panel {
        Panel { id, x, y, o, shape_type }
    }

    /// A Shapes layout: 7 triangles plus the controller.
    fn triangles() -> Layout {
        Layout {
            panels: vec![
                panel(101, 67.0, 89.0, 0.0, 8),
                panel(102, 0.0, 127.0, 60.0, 8),
                panel(103, 0.0, 205.0, 0.0, 8),
                panel(104, 67.0, 243.0, 300.0, 8),
                panel(105, 67.0, 321.0, 0.0, 8),
                panel(106, 0.0, 359.0, 60.0, 8),
                panel(107, 134.0, 359.0, 60.0, 8),
                panel(0, 100.0, 40.0, 180.0, 12),
            ],
            side_length: 0.0,
            global_orientation: 0.0,
        }
    }

    #[test]
    fn neighbouring_triangles_share_an_edge() {
        let shapes = build_shapes(&triangles());
        let (a, b) = (&shapes[0], &shapes[1]);
        let close = |p: &Point, q: &Point| (p.0 - q.0).abs() < 3.0 && (p.1 - q.1).abs() < 3.0;
        let shared = a.points.iter().filter(|p| b.points.iter().any(|q| close(p, q))).count();
        assert_eq!(shared, 2);
        for s in shapes.iter().filter(|s| s.panel.has_light()) {
            assert!(s.contains(s.center));
        }
        assert!(panel_at(&shapes, (100.0, 40.0)).is_none(), "controller isn't paintable");
    }

    #[test]
    fn view_transform_roundtrip() {
        let layout = Layout { panels: vec![panel(1, 0.0, 0.0, 0.0, 7)], ..Default::default() };
        let xf = ViewTransform::fit(&build_shapes(&layout), 400.0, 300.0, 24.0);
        let (lx, ly) = xf.to_layout(xf.to_view((10.0, 20.0)));
        assert!((lx - 10.0).abs() < 1e-9 && (ly - 20.0).abs() < 1e-9);
    }
}
