//! What a canvas paints, worked out once per change and size rather than once per frame.

use glurmo_model::tiles::Rect;
use gpui::{
    App, BorderStyle, Bounds, PaintQuad, Pixels, Point, Rgba, ShapedLine, TextAlign, Window, point,
    px, quad, size,
};

/// Quads, then text over them, placed from the canvas's top left.
#[derive(Default)]
pub struct Scene {
    quads: Vec<PaintQuad>,
    texts: Vec<(Point<Pixels>, ShapedLine)>,
    /// The height the canvas needs.
    pub height: Pixels,
}

impl Scene {
    /// Fills `rect` in `color`, its corners rounded by `radius`.
    pub fn fill(&mut self, rect: Rect, radius: f32, color: Rgba) {
        self.quads.push(quad(
            bounds(rect),
            px(radius),
            color,
            px(0.),
            color,
            BorderStyle::Solid,
        ));
    }

    /// Fills `rect` in `color` inside a one-pixel `border`, its corners rounded by `radius`.
    pub fn framed(&mut self, rect: Rect, radius: f32, color: Rgba, border: Rgba) {
        self.quads.push(quad(
            bounds(rect),
            px(radius),
            color,
            px(1.),
            border,
            BorderStyle::Solid,
        ));
    }

    /// Sets `line` with its baseline starting at `(x, y)`.
    pub fn put(&mut self, line: ShapedLine, x: f64, y: f64) {
        let at = point(length(x), length(y) - line.ascent);
        self.texts.push((at, line));
    }

    /// Paints the scene with its top left at `origin`.
    pub fn paint(&self, origin: Point<Pixels>, window: &mut Window, cx: &mut App) {
        for quad in &self.quads {
            window.paint_quad(PaintQuad {
                bounds: Bounds::new(quad.bounds.origin + origin, quad.bounds.size),
                ..quad.clone()
            });
        }
        for (at, line) in &self.texts {
            let height = line.ascent + line.descent;
            let _ = line.paint(*at + origin, height, TextAlign::Left, None, window, cx);
        }
    }
}

/// A length in pixels.
#[expect(
    clippy::cast_possible_truncation,
    reason = "canvas lengths are a few thousand pixels"
)]
pub fn length(value: f64) -> Pixels {
    px(value as f32)
}

fn bounds(rect: Rect) -> Bounds<Pixels> {
    Bounds::new(
        point(length(rect.x), length(rect.y)),
        size(length(rect.w), length(rect.h)),
    )
}
