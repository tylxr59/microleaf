//! Drawing area that renders the panel layout and lets you paint panels.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{cairo, gdk};

use crate::api::Layout;
use crate::colors::Rgb;
use crate::geometry::{PanelShape, ViewTransform, build_shapes, panel_at};

/// Shrink polygons toward their centre so panels read as separate tiles.
const INSET: f64 = 0.9;

#[derive(Default)]
struct State {
    shapes: Vec<PanelShape>,
    colors: BTreeMap<u32, Rgb>,
    hover: Option<u32>,
    show_ids: bool,
    xf: Option<ViewTransform>,
    last_painted: Option<u32>,
}

impl State {
    fn panel_at_view(&self, x: f64, y: f64) -> Option<u32> {
        let xf = self.xf?;
        panel_at(&self.shapes, xf.to_layout((x, y))).map(|p| p.id)
    }
}

/// (panel id, mouse button: 1 paints, 3 picks)
type PanelCallback = Rc<RefCell<Option<Box<dyn Fn(u32, u32)>>>>;

#[derive(Clone)]
pub struct LayoutCanvas {
    pub area: gtk::DrawingArea,
    state: Rc<RefCell<State>>,
    on_panel: PanelCallback,
}

impl LayoutCanvas {
    /// A read-only view of the layout (no painting, no hover).
    pub fn preview() -> LayoutCanvas {
        let area =
            gtk::DrawingArea::builder().hexpand(true).vexpand(true).content_width(320).content_height(320).build();
        let canvas = LayoutCanvas { area, state: Rc::default(), on_panel: Rc::default() };
        let state = canvas.state.clone();
        canvas.area.set_draw_func(move |area, cr, w, h| draw(&mut state.borrow_mut(), area, cr, w as f64, h as f64));
        canvas
    }

    /// A paintable view: left-click/drag paints, right-click picks.
    pub fn new() -> LayoutCanvas {
        let canvas = LayoutCanvas::preview();
        canvas.area.set_cursor_from_name(Some("crosshair"));

        let drag = gtk::GestureDrag::builder().button(gdk::BUTTON_PRIMARY).build();
        let c = canvas.clone();
        drag.connect_drag_begin(move |_, x, y| {
            c.state.borrow_mut().last_painted = None;
            c.paint_at(x, y);
        });
        let c = canvas.clone();
        drag.connect_drag_update(move |g, dx, dy| {
            if let Some((x, y)) = g.start_point() {
                c.paint_at(x + dx, y + dy);
            }
        });
        canvas.area.add_controller(drag);

        let pick = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
        let c = canvas.clone();
        pick.connect_pressed(move |_, _, x, y| {
            let pid = c.state.borrow().panel_at_view(x, y);
            if let Some(pid) = pid {
                c.emit(pid, 3);
            }
        });
        canvas.area.add_controller(pick);

        let motion = gtk::EventControllerMotion::new();
        let c = canvas.clone();
        motion.connect_motion(move |_, x, y| {
            let mut st = c.state.borrow_mut();
            let pid = st.panel_at_view(x, y);
            if pid != st.hover {
                st.hover = pid;
                c.area.queue_draw();
            }
        });
        let c = canvas.clone();
        motion.connect_leave(move |_| {
            if c.state.borrow_mut().hover.take().is_some() {
                c.area.queue_draw();
            }
        });
        canvas.area.add_controller(motion);
        canvas
    }

    pub fn connect_panel(&self, f: impl Fn(u32, u32) + 'static) {
        *self.on_panel.borrow_mut() = Some(Box::new(f));
    }

    fn emit(&self, pid: u32, button: u32) {
        if let Some(f) = self.on_panel.borrow().as_ref() {
            f(pid, button);
        }
    }

    fn paint_at(&self, x: f64, y: f64) {
        let pid = {
            let mut st = self.state.borrow_mut();
            match st.panel_at_view(x, y) {
                Some(pid) if st.last_painted != Some(pid) => {
                    st.last_painted = Some(pid);
                    pid
                }
                _ => return,
            }
        };
        self.emit(pid, 1);
    }

    pub fn set_layout(&self, layout: &Layout) {
        self.state.borrow_mut().shapes = build_shapes(layout);
        self.area.queue_draw();
    }

    pub fn has_layout(&self) -> bool {
        !self.state.borrow().shapes.is_empty()
    }

    pub fn shapes(&self) -> Vec<PanelShape> {
        self.state.borrow().shapes.clone()
    }

    pub fn colors(&self) -> BTreeMap<u32, Rgb> {
        self.state.borrow().colors.clone()
    }

    pub fn set_colors(&self, colors: BTreeMap<u32, Rgb>) {
        self.state.borrow_mut().colors = colors;
        self.area.queue_draw();
    }

    pub fn set_show_ids(&self, show: bool) {
        self.state.borrow_mut().show_ids = show;
        self.area.queue_draw();
    }
}

fn draw(st: &mut State, area: &gtk::DrawingArea, cr: &cairo::Context, w: f64, h: f64) {
    if st.shapes.is_empty() {
        st.xf = None;
        return;
    }
    let xf = ViewTransform::fit(&st.shapes, w, h, 28.0);
    st.xf = Some(xf);
    let fg = area.color();
    let (fr, fgc, fb) = (fg.red() as f64, fg.green() as f64, fg.blue() as f64);
    cr.set_line_join(cairo::LineJoin::Round);
    for s in &st.shapes {
        let (cx, cy) = xf.to_view(s.center);
        let rgb = st.colors.get(&s.panel.id).copied();
        let set_fill = |cr: &cairo::Context| match rgb {
            Some((r, g, b)) => cr.set_source_rgb(r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0),
            None => cr.set_source_rgba(fr, fgc, fb, 0.08),
        };
        if !s.panel.has_light() {
            cr.arc(cx, cy, (5.0 * xf.scale).max(4.0), 0.0, 2.0 * PI);
            cr.set_source_rgba(fr, fgc, fb, 0.35);
            let _ = cr.fill();
            continue;
        }
        let pts: Vec<(f64, f64)> = s.points.iter().map(|p| xf.to_view(*p)).collect();
        if s.is_segment() {
            cr.set_line_width((14.0 * xf.scale).max(6.0));
            cr.set_line_cap(cairo::LineCap::Round);
            cr.move_to(pts[0].0, pts[0].1);
            cr.line_to(pts[1].0, pts[1].1);
            set_fill(cr);
            let _ = cr.stroke();
            continue;
        }
        for (i, (x, y)) in pts.iter().enumerate() {
            let (x, y) = (cx + (x - cx) * INSET, cy + (y - cy) * INSET);
            if i == 0 { cr.move_to(x, y) } else { cr.line_to(x, y) }
        }
        cr.close_path();
        set_fill(cr);
        let _ = cr.fill_preserve();
        let hovered = st.hover == Some(s.panel.id);
        cr.set_line_width(if hovered { 3.0 } else { 1.5 });
        cr.set_source_rgba(fr, fgc, fb, if hovered { 0.9 } else { 0.25 });
        let _ = cr.stroke();
        if st.show_ids {
            let label = s.panel.id.to_string();
            cr.set_font_size((11.0 * (xf.scale * 1.5).min(1.0)).max(9.0));
            if let Ok(ext) = cr.text_extents(&label) {
                let lum = rgb.map_or(0.2, |(r, g, b)| (0.3 * r as f64 + 0.59 * g as f64 + 0.11 * b as f64) / 255.0);
                if lum > 0.55 {
                    cr.set_source_rgba(0.0, 0.0, 0.0, 0.8)
                } else {
                    cr.set_source_rgba(1.0, 1.0, 1.0, 0.85)
                }
                cr.move_to(cx - ext.width() / 2.0 - ext.x_bearing(), cy - ext.height() / 2.0 - ext.y_bearing());
                let _ = cr.show_text(&label);
            }
        }
    }
}
