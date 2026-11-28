//! The tiles' tooltip, beside the pointer.

use glurmo_model::tip::Tip;
use gpui::{
    Anchor, Bounds, FontWeight, IntoElement, Pixels, Point, anchored, deferred, div, point,
    prelude::*, px, relative,
};

use crate::colors::Colors;

/// How far the tooltip sits from the pointer.
const GAP: f32 = 14.;

/// A tooltip, and the corner of it that sits at a point beside the pointer.
pub struct Pointed {
    /// What it says.
    pub tip: Tip,
    at: Point<Pixels>,
    corner: Anchor,
}

impl Pointed {
    /// `tip` beside the pointer at `pointer`, opening toward the roomier side of `panel` so it
    /// stays inside.
    pub fn at(tip: Tip, pointer: Point<Pixels>, panel: Bounds<Pixels>) -> Self {
        let middle = panel.center();
        let (right, down) = (pointer.x < middle.x, pointer.y < middle.y);
        let corner = match (right, down) {
            (true, true) => Anchor::TopLeft,
            (false, true) => Anchor::TopRight,
            (true, false) => Anchor::BottomLeft,
            (false, false) => Anchor::BottomRight,
        };
        let away = |forward: bool| px(if forward { GAP } else { -GAP });
        Self {
            tip,
            at: pointer + point(away(right), away(down)),
            corner,
        }
    }

    /// The tooltip, drawn over everything else.
    pub fn render(&self, colors: &Colors) -> impl IntoElement {
        let rows = self.tip.rows.iter().map(|(label, value)| {
            div()
                .flex()
                .justify_between()
                .gap(px(16.))
                .child(div().text_color(colors.muted).child(label.clone()))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(value.clone()),
                )
        });
        deferred(
            anchored()
                .position(self.at)
                .anchor(self.corner)
                .snap_to_window_with_margin(px(8.))
                .child(
                    div()
                        .min_w(px(200.))
                        .max_w(px(320.))
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(6.))
                        .bg(colors.overlay)
                        .shadow_lg()
                        .font_family(colors.mono.clone())
                        .text_size(px(12.))
                        .line_height(relative(1.6))
                        .child(
                            div()
                                .mb(px(2.))
                                .font_family(colors.sans.clone())
                                .font_weight(FontWeight::BOLD)
                                .text_size(px(12.5))
                                .child(self.tip.head.clone()),
                        )
                        .children(rows),
                ),
        )
    }
}
