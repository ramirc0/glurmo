//! Themes: the colors and fonts the TUI and the web view draw with.

use std::fmt::{self, Write};

use serde::{Deserialize, Serialize};

use crate::{Node, NodeFlag, NodeState};

/// A color written as `#rrggbb`.
///
/// # Examples
///
/// ```
/// use glurmo_model::theme::Color;
///
/// assert!(Color::try_from("#1f1d2e".to_owned()).is_ok());
/// assert!(Color::try_from("red".to_owned()).is_err());
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Color(String);

/// Text that is not a color like `#1f1d2e`.
///
/// # Examples
///
/// ```
/// use glurmo_model::theme::Color;
///
/// let error = Color::try_from("red".to_owned()).unwrap_err();
/// assert_eq!(error.to_string(), r#""red" is not a color like #1f1d2e"#);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotAColor(pub String);

impl fmt::Display for NotAColor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} is not a color like #1f1d2e", self.0)
    }
}

impl std::error::Error for NotAColor {}

impl TryFrom<String> for Color {
    type Error = NotAColor;

    fn try_from(text: String) -> Result<Self, NotAColor> {
        let hex = text.strip_prefix('#').unwrap_or_default();
        if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(NotAColor(text));
        }
        Ok(Self(text))
    }
}

impl Color {
    /// The red, green and blue channels.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::theme::Color;
    ///
    /// let color = Color::try_from("#1f1d2e".to_owned()).unwrap();
    /// assert_eq!(color.rgb(), (0x1f, 0x1d, 0x2e));
    /// ```
    pub fn rgb(&self) -> (u8, u8, u8) {
        let channel = |at: usize| u8::from_str_radix(&self.0[at..at + 2], 16).unwrap_or_default();
        (channel(1), channel(3), channel(5))
    }
}

impl Color {
    /// This color moved toward `other` by `share`, from 0 for this color to 1 for the other.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::theme::Color;
    ///
    /// let black = Color::try_from("#000000".to_owned()).unwrap();
    /// let white = Color::try_from("#ffffff".to_owned()).unwrap();
    /// assert_eq!(String::from(black.mix(&white, 0.5)), "#808080");
    /// assert_eq!(black.mix(&white, 0.0), black);
    /// ```
    #[must_use]
    pub fn mix(&self, other: &Self, share: f64) -> Self {
        let share = share.clamp(0.0, 1.0);
        let (from, to) = (self.rgb(), other.rgb());
        let channel = |from: u8, to: u8| {
            let mixed = f64::from(from) * (1.0 - share) + f64::from(to) * share;
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a mix of two bytes stays a byte"
            )]
            let channel = mixed.round() as u8;
            channel
        };
        Self(format!(
            "#{:02x}{:02x}{:02x}",
            channel(from.0, to.0),
            channel(from.1, to.1),
            channel(from.2, to.2)
        ))
    }
}

impl From<Color> for String {
    fn from(color: Color) -> Self {
        color.0
    }
}

/// A theme.
///
/// # Examples
///
/// ```
/// use glurmo_model::theme::Theme;
///
/// # let json = r##"{
/// #     "name": "Rose Pine",
/// #     "ui": {"base": "#191724", "surface": "#1f1d2e", "overlay": "#26233a",
/// #            "muted": "#6e6a86", "subtle": "#908caa", "text": "#e0def4"},
/// #     "state": {"free": "#26233a", "down": "#eb6f92", "drain": "#f6c177"},
/// #     "users": ["#9ccfd8", "#c4a7e7"],
/// #     "fonts": {"sans": "Hanken Grotesk", "mono": "CommitMono Nerd Font"}
/// # }"##;
/// let theme: Theme = serde_json::from_str(json).unwrap();
/// assert_eq!(theme.users.len(), 2);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    /// The name shown in pickers.
    pub name: String,
    /// Backgrounds and text.
    pub ui: Ui,
    /// Cores that no job holds.
    pub state: States,
    /// The palette users take their colors from, by color slot.
    pub users: Vec<Color>,
    /// Font families.
    pub fonts: Fonts,
}

/// The file name of the theme both views draw with when none is picked, or the one picked does not exist.
///
/// # Examples
///
/// ```
/// use glurmo_model::theme::DEFAULT_THEME;
///
/// assert_eq!(DEFAULT_THEME, "miami");
/// ```
pub const DEFAULT_THEME: &str = "miami";

/// Backgrounds and text, from darkest to lightest in a dark theme.
///
/// # Examples
///
/// ```
/// use glurmo_model::theme::Ui;
///
/// # let json = r##"{"base": "#191724", "surface": "#1f1d2e", "overlay": "#26233a",
/// #                "muted": "#6e6a86", "subtle": "#908caa", "text": "#e0def4"}"##;
/// let ui: Ui = serde_json::from_str(json).unwrap();
/// assert_eq!(ui.base.rgb(), (0x19, 0x17, 0x24));
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ui {
    /// The page.
    pub base: Color,
    /// Panels.
    pub surface: Color,
    /// Raised elements.
    pub overlay: Color,
    /// Faint text.
    pub muted: Color,
    /// Secondary text.
    pub subtle: Color,
    /// Text.
    pub text: Color,
}

/// Colors for cores that no job holds.
///
/// # Examples
///
/// ```
/// use glurmo_model::theme::States;
///
/// let states: States =
///     serde_json::from_str(r##"{"free": "#26233a", "down": "#eb6f92", "drain": "#f6c177"}"##).unwrap();
/// assert_eq!(states.down.rgb(), (0xeb, 0x6f, 0x92));
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct States {
    /// Free to use.
    pub free: Color,
    /// On a node that is down.
    pub down: Color,
    /// On a node that is draining or drained.
    pub drain: Color,
}

impl States {
    /// The color of a node that is out of service: down, unknown, silent or draining. `None` for a node
    /// that takes jobs.
    ///
    /// # Examples
    ///
    /// ```
    /// # let json = r#"{
    /// #     "name": "z1001", "partitions": ["5days"], "state": "mixed", "flags": [], "state_raw": "MIXED",
    /// #     "reason": null, "cpus": 8, "cpus_alloc": 4, "sockets": 1, "cores": 4, "load": 2.5,
    /// #     "mem_mb": 64000, "mem_alloc_mb": 16000, "mem_free_mb": 40000, "gpus": 2, "gpus_used": 1,
    /// #     "gpu_model": "V100", "features": ["avx512"]
    /// # }"#;
    /// use glurmo_model::theme::States;
    /// use glurmo_model::{Node, NodeState};
    ///
    /// let states: States =
    ///     serde_json::from_str(r##"{"free": "#26233a", "down": "#eb6f92", "drain": "#f6c177"}"##).unwrap();
    /// let mut node: Node = serde_json::from_str(json).unwrap();
    /// assert_eq!(states.out(&node), None);
    /// node.state = NodeState::Drained;
    /// assert_eq!(states.out(&node), Some(&states.drain));
    /// ```
    pub fn out(&self, node: &Node) -> Option<&Color> {
        match node.state {
            _ if node.flags.contains(&NodeFlag::NotResponding) => Some(&self.down),
            NodeState::Down | NodeState::Unknown => Some(&self.down),
            NodeState::Draining | NodeState::Drained => Some(&self.drain),
            _ => None,
        }
    }
}

/// Font families.
///
/// # Examples
///
/// ```
/// use glurmo_model::theme::Fonts;
///
/// let fonts = Fonts { sans: "Hanken Grotesk".into(), mono: "CommitMono Nerd Font".into() };
/// assert_eq!(fonts.sans, "Hanken Grotesk");
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fonts {
    /// For prose and labels.
    pub sans: String,
    /// For numbers and tables.
    pub mono: String,
}

impl Theme {
    /// The color of a core no job holds on `node`: free, or the node's trouble color dimmed toward free
    /// on a node that is out of service.
    ///
    /// # Examples
    ///
    /// ```
    /// # let theme = r##"{
    /// #     "name": "Mono",
    /// #     "ui": {"base": "#000000", "surface": "#111111", "overlay": "#222222",
    /// #            "muted": "#646464", "subtle": "#909090", "text": "#ffffff"},
    /// #     "state": {"free": "#000000", "down": "#ff0000", "drain": "#ffff00"},
    /// #     "users": [], "fonts": {"sans": "Hanken Grotesk", "mono": "CommitMono Nerd Font"}
    /// # }"##;
    /// # let node = r#"{
    /// #     "name": "z1001", "partitions": ["5days"], "state": "idle", "flags": [], "state_raw": "IDLE",
    /// #     "reason": null, "cpus": 8, "cpus_alloc": 0, "sockets": 1, "cores": 4, "load": 0.0,
    /// #     "mem_mb": 64000, "mem_alloc_mb": 0, "mem_free_mb": 60000, "gpus": 0, "gpus_used": 0,
    /// #     "gpu_model": null, "features": []
    /// # }"#;
    /// use glurmo_model::theme::Theme;
    /// use glurmo_model::{Node, NodeState};
    ///
    /// let theme: Theme = serde_json::from_str(theme).unwrap();
    /// let mut node: Node = serde_json::from_str(node).unwrap();
    /// assert_eq!(String::from(theme.free(&node)), "#000000");
    /// node.state = NodeState::Down;
    /// assert_eq!(String::from(theme.free(&node)), "#660000");
    /// ```
    #[must_use]
    pub fn free(&self, node: &Node) -> Color {
        self.state.out(node).map_or_else(
            || self.state.free.clone(),
            |out| out.mix(&self.state.free, 0.6),
        )
    }

    /// The color of holders the palette gives none of their own when it names no rest color: a quiet one
    /// between the muted text and free cores.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::theme::Theme;
    ///
    /// # let json = r##"{
    /// #     "name": "Mono",
    /// #     "ui": {"base": "#000000", "surface": "#111111", "overlay": "#222222",
    /// #            "muted": "#646464", "subtle": "#909090", "text": "#ffffff"},
    /// #     "state": {"free": "#000000", "down": "#ff0000", "drain": "#ffff00"},
    /// #     "users": [], "fonts": {"sans": "Hanken Grotesk", "mono": "CommitMono Nerd Font"}
    /// # }"##;
    /// let theme: Theme = serde_json::from_str(json).unwrap();
    /// assert_eq!(String::from(theme.rest()), "#373737");
    /// ```
    #[must_use]
    pub fn rest(&self) -> Color {
        self.ui.muted.mix(&self.state.free, 0.45)
    }

    /// The theme as CSS variables on `:root`: `--base` through `--text`, `--free`, `--down`, `--drain`,
    /// `--user-0` onward, `--sans` and `--mono`.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::theme::Theme;
    ///
    /// # let json = r##"{
    /// #     "name": "Rose Pine",
    /// #     "ui": {"base": "#191724", "surface": "#1f1d2e", "overlay": "#26233a",
    /// #            "muted": "#6e6a86", "subtle": "#908caa", "text": "#e0def4"},
    /// #     "state": {"free": "#26233a", "down": "#eb6f92", "drain": "#f6c177"},
    /// #     "users": ["#9ccfd8", "#c4a7e7"],
    /// #     "fonts": {"sans": "Hanken Grotesk", "mono": "CommitMono Nerd Font"}
    /// # }"##;
    /// let theme: Theme = serde_json::from_str(json).unwrap();
    /// assert!(theme.css().contains("--user-1: #c4a7e7;"));
    /// ```
    pub fn css(&self) -> String {
        let ui = &self.ui;
        let state = &self.state;
        let mut colors = vec![
            ("base", &ui.base),
            ("surface", &ui.surface),
            ("overlay", &ui.overlay),
            ("muted", &ui.muted),
            ("subtle", &ui.subtle),
            ("text", &ui.text),
            ("free", &state.free),
            ("down", &state.down),
            ("drain", &state.drain),
        ];
        let users: Vec<String> = (0..self.users.len()).map(|i| format!("user-{i}")).collect();
        colors.extend(users.iter().map(String::as_str).zip(&self.users));
        let mut css = String::from(":root {\n");
        for (name, color) in colors {
            let _ = writeln!(css, "  --{name}: {};", color.0);
        }
        let _ = writeln!(
            css,
            "  --sans: \"{}\", system-ui, sans-serif;",
            font(&self.fonts.sans)
        );
        let _ = writeln!(
            css,
            "  --mono: \"{}\", ui-monospace, monospace;",
            font(&self.fonts.mono)
        );
        css.push_str("}\n");
        css
    }
}

/// A font family name with the characters that could end a CSS string removed.
fn font(name: &str) -> String {
    name.chars()
        .filter(|c| !matches!(c, '"' | '\\' | '\n' | '<'))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from_ron(text: &str) -> ron::error::SpannedResult<Theme> {
        ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
            .from_str(text)
    }

    #[test]
    fn colors_must_be_six_hex_digits() {
        assert!(Color::try_from("#1f1d2e".to_owned()).is_ok());
        for bad in ["1f1d2e", "#1f1d2", "#1f1d2g", "red"] {
            assert!(Color::try_from(bad.to_owned()).is_err(), "{bad}");
        }
    }

    #[test]
    fn colors_split_into_channels() {
        let color = Color::try_from("#1f1D2e".to_owned()).unwrap();
        assert_eq!(color.rgb(), (0x1f, 0x1d, 0x2e));
    }

    #[test]
    fn css_names_every_color_and_font() {
        let theme: Theme = from_ron(include_str!("../../../themes/rose-pine.ron")).unwrap();
        let css = theme.css();
        assert!(css.starts_with(":root {\n  --base: #191724;\n"));
        assert!(css.contains("  --drain: #f6c177;\n"));
        assert!(css.contains("  --user-5: #eb6f92;\n"));
        assert!(css.contains("  --mono: \"CommitMono Nerd Font\", ui-monospace, monospace;\n"));
    }

    #[test]
    fn font_names_cannot_break_out_of_their_string() {
        assert_eq!(font("Evil\"; } body { x: \"y"), "Evil; } body { x: y");
    }
}
