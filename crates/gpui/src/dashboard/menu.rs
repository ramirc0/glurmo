//! The gear at the window's top right and the menu it opens. The menu picks the theme, the palette and
//! the layout by name, beside the key that steps through each, and makes the view read-only. A press
//! outside the gear and the menu, or Escape, closes it.

use glurmo_model::library::pick;
use glurmo_model::theme::DEFAULT_THEME;
use gpui::{
    Canvas, Context, Div, ElementId, PathBuilder, Pixels, Point, Rgba, SharedString, canvas, div,
    point, prelude::*, px,
};

use super::{Dashboard, GAP, LINE, PAD, chip, kbd};
use crate::colors::Colors;

/// The menu's width, as the web view's.
const WIDTH: f32 = 260.;

/// The most a list of names grows before it scrolls.
const LIST: f32 = 240.;

/// What a line of the menu picks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picker {
    /// The theme.
    Theme,
    /// The palette.
    Palette,
    /// The layout.
    Layout,
}

impl Picker {
    const ALL: [Self; 3] = [Self::Theme, Self::Palette, Self::Layout];

    fn label(self) -> &'static str {
        match self {
            Self::Theme => "theme",
            Self::Palette => "palette",
            Self::Layout => "layout",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Theme => "t",
            Self::Palette => "p",
            Self::Layout => "l",
        }
    }
}

/// The open menu, and the picker whose names it lists, if any.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Menu {
    /// The picker whose names show.
    pub listing: Option<Picker>,
}

impl Dashboard {
    /// The gear, with the menu under it while it is open.
    pub(super) fn settings(&self, colors: &Colors, cx: &mut Context<Self>) -> Div {
        let open = self.menu.is_some();
        let gear = div()
            .id("gear")
            .debug_selector(|| "gear".to_owned())
            .size(px(LINE))
            .p(px(2.))
            .rounded(px(4.))
            .cursor_pointer()
            .when(open, |gear| gear.bg(colors.overlay))
            .hover(|gear| gear.bg(colors.overlay))
            .child(gear(if open { colors.text } else { colors.muted }))
            .on_click(cx.listener(|this, _, _, cx| {
                this.menu = if this.menu.is_some() {
                    None
                } else {
                    Some(Menu::default())
                };
                cx.notify();
            }));
        div()
            .absolute()
            .top(GAP + px(PAD))
            .right(GAP + px(PAD))
            .flex()
            .flex_col()
            .items_end()
            .child(gear)
            .when(open, |settings| {
                settings
                    .child(self.menu(colors, cx))
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        this.menu = None;
                        cx.notify();
                    }))
            })
    }

    /// The menu: a line per picker.
    fn menu(&self, colors: &Colors, cx: &mut Context<Self>) -> Div {
        div()
            .debug_selector(|| "menu".to_owned())
            .occlude()
            .mt(px(4.))
            .w(px(WIDTH))
            .flex()
            .flex_col()
            .gap(px(8.))
            .px(px(12.))
            .py(px(10.))
            .border_1()
            .border_color(colors.muted)
            .rounded(px(6.))
            .bg(colors.surface)
            .shadow_lg()
            .line_height(px(LINE))
            .children(Picker::ALL.map(|picker| self.picker(picker, colors, cx)))
            .when(self.read_only.is_none(), |menu| {
                menu.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            chip("edit layout", false, colors)
                                .font_family(colors.mono.clone())
                                .on_click(cx.listener(|this, _, _, cx| this.open_editor(cx))),
                        )
                        .child(kbd("e", colors)),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_color(colors.subtle)
                    .child(div().w(px(48.)).child("view"))
                    .child(
                        chip("read-only", self.read_only.is_some(), colors)
                            .font_family(colors.mono.clone())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_read_only(this.read_only.is_none(), cx);
                            })),
                    ),
            )
    }

    /// `picker`'s line: its label, the name in effect, which opens the list of names, and its key.
    fn picker(&self, picker: Picker, colors: &Colors, cx: &mut Context<Self>) -> Div {
        let label = picker.label();
        let shown = self.in_effect(picker);
        let listing = self.menu.is_some_and(|menu| menu.listing == Some(picker));
        let value = div()
            .id(label)
            .debug_selector(move || format!("{label} picker"))
            .flex_1()
            .min_w_0()
            .px(px(6.))
            .border_1()
            .border_color(colors.muted)
            .rounded(px(4.))
            .bg(colors.overlay)
            .text_color(colors.text)
            .font_family(colors.mono.clone())
            .text_size(px(12.5))
            .truncate()
            .cursor_pointer()
            .child(named(picker, &shown))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(menu) = &mut this.menu {
                    menu.listing = if listing { None } else { Some(picker) };
                }
                cx.notify();
            }));
        let line = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_color(colors.subtle)
            .child(div().w(px(48.)).child(label))
            .child(value)
            .child(kbd(picker.key(), colors));
        let names = listing.then(|| {
            let id = ElementId::from(SharedString::from(format!("{label} names")));
            div()
                .id(id)
                .max_h(px(LIST))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .ml(px(56.))
                .font_family(colors.mono.clone())
                .text_size(px(12.5))
                .children(
                    self.names(picker)
                        .into_iter()
                        .enumerate()
                        .map(|(index, name)| {
                            let selector = format!("{label} {}", named(picker, &name));
                            div()
                                .id((label, index))
                                .debug_selector(move || selector)
                                .px(px(6.))
                                .rounded(px(3.))
                                .cursor_pointer()
                                .map(|row| {
                                    if name == shown {
                                        row.bg(colors.overlay).text_color(colors.text)
                                    } else {
                                        row.hover(|row| row.bg(colors.overlay))
                                    }
                                })
                                .child(named(picker, &name))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.choose(picker, name.clone(), cx);
                                }))
                        }),
                )
        });
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(line)
            .children(names)
    }

    /// The name `picker` has in effect: the theme painted with, the palette, or empty for the theme's
    /// own colors, and the layout asked for.
    fn in_effect(&self, picker: Picker) -> String {
        match picker {
            Picker::Theme => pick(&self.themes, &self.theme_name, DEFAULT_THEME)
                .map_or_else(String::new, |(name, _)| name.clone()),
            Picker::Palette if self.palettes.contains_key(&self.palette_name) => {
                self.palette_name.clone()
            }
            Picker::Palette => String::new(),
            Picker::Layout => self.layout_name.clone(),
        }
    }

    /// The names `picker` lists, with the palette's empty name, for the theme's own colors, first.
    fn names(&self, picker: Picker) -> Vec<String> {
        match picker {
            Picker::Theme => self.themes.keys().cloned().collect(),
            Picker::Palette => std::iter::once(String::new())
                .chain(self.palettes.keys().cloned())
                .collect(),
            Picker::Layout => self.layouts.keys().cloned().collect(),
        }
    }

    /// Picks `name` with `picker`, and closes its list.
    fn choose(&mut self, picker: Picker, name: String, cx: &mut Context<Self>) {
        match picker {
            Picker::Theme => self.pick_theme(name),
            Picker::Palette => self.pick_palette(name),
            Picker::Layout => self.show_layout(name, cx),
        }
        if let Some(menu) = &mut self.menu {
            menu.listing = None;
        }
        cx.notify();
    }
}

/// `name` as `picker` shows it: the palette's empty name reads as the theme's colors.
fn named(picker: Picker, name: &str) -> String {
    if picker == Picker::Palette && name.is_empty() {
        "theme".to_owned()
    } else {
        name.to_owned()
    }
}

/// A gear in `color`, as the web view's: eight teeth around a ring with a hole, in a 16 by 16 box
/// scaled to its bounds.
fn gear(color: Rgba) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let unit = bounds.size.width / 16.;
            let center = bounds.center();
            let at = |radius: f32, degrees: f32| -> Point<Pixels> {
                let turn = degrees.to_radians();
                center + point(unit * radius * turn.sin(), -(unit * radius * turn.cos()))
            };
            let round = |radius: f32| point(unit * radius, unit * radius);
            let (ring, tip, hole) = (5.6, 7.5, 2.5);
            let mut path = PathBuilder::fill();
            path.move_to(at(ring, -12.5));
            for tooth in 0..8 {
                #[expect(clippy::cast_precision_loss, reason = "eight teeth")]
                let middle = tooth as f32 * 45.;
                path.line_to(at(tip, middle - 7.5));
                path.arc_to(round(tip), px(0.), false, true, at(tip, middle + 7.5));
                path.line_to(at(ring, middle + 12.5));
                path.arc_to(round(ring), px(0.), false, true, at(ring, middle + 32.5));
            }
            path.close();
            path.move_to(at(hole, 90.));
            path.arc_to(round(hole), px(0.), true, false, at(hole, 270.));
            path.arc_to(round(hole), px(0.), true, false, at(hole, 90.));
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
    .size_full()
}

#[cfg(test)]
mod tests {
    use glurmo_model::highlight::Highlight;
    use glurmo_model::theme::Theme;
    use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, size};

    use super::*;
    use crate::fixtures;

    /// The busy fixture in a 1600 by 1000 window, with a server to read from.
    fn window(cx: &mut TestAppContext) -> (Entity<Dashboard>, &mut VisualTestContext) {
        cx.update(fixtures::serve_the_past);
        let (view, cx) = cx.add_window_view(|_, cx| fixtures::dashboard(cx));
        cx.simulate_resize(size(px(1600.), px(1000.)));
        cx.run_until_parked();
        (view, cx)
    }

    fn click(selector: &'static str, cx: &mut VisualTestContext) {
        let bounds = cx.debug_bounds(selector).expect(selector);
        cx.simulate_click(bounds.center(), Modifiers::none());
    }

    #[gpui::test]
    fn the_gear_opens_the_menu_and_a_press_elsewhere_or_escape_closes_it(cx: &mut TestAppContext) {
        let (_, cx) = window(cx);
        assert!(cx.debug_bounds("menu").is_none());
        click("gear", cx);
        assert!(cx.debug_bounds("menu").is_some());
        click("gear", cx);
        assert!(cx.debug_bounds("menu").is_none(), "the gear closes it too");
        click("gear", cx);
        click("history", cx);
        assert!(cx.debug_bounds("menu").is_none());
        click("gear", cx);
        cx.simulate_keystrokes("escape");
        assert!(cx.debug_bounds("menu").is_none());
    }

    #[gpui::test]
    fn read_only_ignores_hover_and_steps_the_highlight_through_users(cx: &mut TestAppContext) {
        let (view, cx) = window(cx);
        click("gear", cx);
        click("read-only", cx);
        let lit = |view: &Entity<Dashboard>, cx: &mut VisualTestContext| {
            view.read_with(cx, |this, _| this.highlight.clone())
        };
        let (core, _) = view.read_with(cx, |this, _| this.a_held_core());
        cx.simulate_mouse_move(core, None, Modifiers::none());
        assert_eq!(lit(&view, cx), None, "hover lights nothing");
        assert!(view.read_with(cx, |this, _| this.tip.is_none()));
        let mut seen = Vec::new();
        for _ in 0..2 {
            cx.executor()
                .advance_clock(std::time::Duration::from_secs(8));
            cx.run_until_parked();
            seen.push(lit(&view, cx));
        }
        let holders = view.read_with(cx, |this, _| {
            let first = Highlight::next_holder(&this.cluster, &this.occupancy, None);
            let second = Highlight::next_holder(&this.cluster, &this.occupancy, first.as_ref());
            vec![first, second]
        });
        assert_eq!(seen, holders);
        assert!(seen[0].is_some() && seen[0] != seen[1]);
        click("read-only", cx);
        assert_eq!(
            lit(&view, cx),
            None,
            "turning it off clears the cycle's highlight"
        );
        cx.simulate_mouse_move(core, None, Modifiers::none());
        assert!(lit(&view, cx).is_some(), "hover lights again");
    }

    #[gpui::test]
    fn the_menu_picks_a_theme_a_palette_and_a_layout(cx: &mut TestAppContext) {
        let (view, cx) = window(cx);
        click("gear", cx);
        click("theme picker", cx);
        click("theme rose-pine", cx);
        let rose_pine: Theme = fixtures::themes()["rose-pine"].clone();
        view.read_with(cx, |this, _| {
            assert_eq!(this.theme.as_ref(), Some(&rose_pine));
            assert_eq!(
                this.menu,
                Some(Menu::default()),
                "the list closes, the menu stays"
            );
        });
        click("palette picker", cx);
        click("palette mono", cx);
        click("palette picker", cx);
        click("palette theme", cx);
        view.read_with(cx, |this, _| assert_eq!(this.palette_name, ""));
        click("layout picker", cx);
        click("layout tui", cx);
        view.read_with(cx, |this, _| assert_eq!(this.layout_name, "tui"));
        assert!(cx.debug_bounds("Nodes").is_some());
        cx.simulate_keystrokes("l");
        assert!(
            cx.debug_bounds("layout picker").is_some(),
            "keys still work with the menu open"
        );
        view.read_with(cx, |this, _| {
            assert_eq!(this.in_effect(Picker::Layout), "tv");
        });
    }
}
