//! The Tiles panel's tooltip, placed beside the pointer.

use glurmo_model::tip::Tip;
use leptos::prelude::*;

/// A tooltip and where it sits in its panel.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    tip: Tip,
    place: String,
}

impl Placed {
    /// `tip` beside the pointer at `(x, y)`, opening toward the roomier side of a `width` by `height`
    /// panel so it stays inside.
    pub fn at(tip: Tip, x: f64, y: f64, width: f64, height: f64) -> Self {
        let across = if x < width / 2.0 {
            format!("left: {}px", x + 14.0)
        } else {
            format!("right: {}px", width - x + 14.0)
        };
        let down = if y < height / 2.0 {
            format!("top: {}px", y + 14.0)
        } else {
            format!("bottom: {}px", height - y + 14.0)
        };
        Self {
            tip,
            place: format!("{across}; {down}"),
        }
    }

    /// The tip as HTML.
    pub fn view(self) -> impl IntoView {
        let rows = self
            .tip
            .rows
            .into_iter()
            .map(|(label, value)| {
                view! {
                    <div class="row">
                        <span>{label}</span>
                        <span>{value}</span>
                    </div>
                }
            })
            .collect_view();
        view! {
            <div class="tip" style=self.place>
                <div class="head">{self.tip.head}</div>
                {rows}
            </div>
        }
    }
}
