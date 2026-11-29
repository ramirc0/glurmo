//! A theme's colors as gpui draws them, parsed once rather than on every frame.

use glurmo_model::palette::Coloring;
use glurmo_model::theme::{Color, Theme};
use gpui::Rgba;

/// The colors and fonts a theme gives the view.
#[derive(Clone, Debug)]
pub struct Colors {
    /// The page.
    pub base: Rgba,
    /// Panels.
    pub surface: Rgba,
    /// Raised elements, such as a row under the pointer.
    pub overlay: Rgba,
    /// Faint text.
    pub muted: Rgba,
    /// Secondary text.
    pub subtle: Rgba,
    /// Text.
    pub text: Rgba,
    /// Trouble, and cores on nodes that are down.
    pub down: Rgba,
    /// Draining nodes, the queue in the history chart, and the replay badge.
    pub drain: Rgba,
    /// The users' palette, whose first two colors fill the header's bars.
    pub users: Vec<Rgba>,
    /// The font for labels.
    pub sans: String,
    /// The font for numbers and tables.
    pub mono: String,
}

impl Colors {
    /// Parses `theme`.
    pub fn of(theme: &Theme) -> Self {
        Self {
            base: rgba(&theme.ui.base),
            surface: rgba(&theme.ui.surface),
            overlay: rgba(&theme.ui.overlay),
            muted: rgba(&theme.ui.muted),
            subtle: rgba(&theme.ui.subtle),
            text: rgba(&theme.ui.text),
            down: rgba(&theme.state.down),
            drain: rgba(&theme.state.drain),
            users: theme.users.iter().map(rgba).collect(),
            sans: theme.fonts.sans.clone(),
            mono: theme.fonts.mono.clone(),
        }
    }
}

/// `color` moved toward `toward`, keeping `keep` of itself.
pub fn fade(color: Rgba, toward: Rgba, keep: f32) -> Rgba {
    let mix = |from: f32, to: f32| from * keep + to * (1. - keep);
    Rgba {
        r: mix(color.r, toward.r),
        g: mix(color.g, toward.g),
        b: mix(color.b, toward.b),
        a: color.a,
    }
}

/// `color` as `coloring` paints it: itself, or else the palette's rest color, or else the theme's.
pub fn painted(theme: &Theme, coloring: &Coloring, color: Option<&Color>) -> Rgba {
    color
        .or(coloring.rest())
        .map_or_else(|| rgba(&theme.rest()), rgba)
}

/// `color` for gpui.
pub fn rgba(color: &Color) -> Rgba {
    let (r, g, b) = color.rgb();
    Rgba {
        r: f32::from(r) / 255.,
        g: f32::from(g) / 255.,
        b: f32::from(b) / 255.,
        a: 1.,
    }
}
