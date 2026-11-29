//! A layout's split tree as nested flex boxes, sized as the web view sizes them, with each panel the
//! view draws in its place, and a note in place of each it does not draw yet.

use glurmo_model::layout::{Direction, Pane, Size};
use gpui::{
    AnyElement, Context, Div, FontWeight, Length, Pixels, Window, div, font, prelude::*, px,
    relative,
};

use super::{Dashboard, GAP, TEXT};
use crate::colors::Colors;

/// The height of a line of text in a panel, and a panel's padding above and below it, as the web
/// view's `--line` and `--pad`.
const LINE: f32 = 20.;
const PAD: f32 = 6.;

/// How a slot in a split grows, shrinks and starts out.
#[derive(Debug, PartialEq)]
struct Flex {
    grow: f32,
    shrink: f32,
    basis: Length,
}

impl Flex {
    /// The rule for a slot of `size` in a split that runs `direction`, as the web view's. A length
    /// counts lines of text down a column, inside a panel's padding, or characters `ch` wide across a
    /// row. Lengths shrink in proportion when a split cannot fit them.
    fn of(size: Size, direction: Direction, ch: Pixels) -> Self {
        let span = |length: u16| -> Length {
            let length = f32::from(length);
            match direction {
                Direction::Vertical => px(length * LINE + 2. * PAD).into(),
                Direction::Horizontal => (ch * length).into(),
            }
        };
        let (grow, shrink, basis) = match size {
            Size::Length(length) => (0., 1., span(length)),
            Size::Percentage(share) => (0., 0., relative(f32::from(share) / 100.).into()),
            Size::Fill(weight) => (f32::from(weight), 1., px(0.).into()),
            Size::Min(length) => (1., 1., span(length)),
        };
        Self {
            grow,
            shrink,
            basis,
        }
    }
}

impl Dashboard {
    /// The layout shown, or a note of why there is none yet.
    pub(super) fn layout_view(
        &self,
        colors: &Colors,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(layout) = self.layout() else {
            let note = if self.layouts.is_empty() {
                "reading the layouts".to_owned()
            } else {
                let names: Vec<&str> = self.layouts.keys().map(String::as_str).collect();
                format!(
                    "no layout named {:?}. The server has {}.",
                    self.layout_name,
                    names.join(", ")
                )
            };
            return div()
                .text_color(colors.muted)
                .child(note)
                .into_any_element();
        };
        let text = window.text_system();
        let sans = text.resolve_font(&font(colors.sans.clone()));
        let ch = text.ch_width(sans, TEXT).unwrap_or(TEXT * 0.6);
        self.pane(&layout.root, ch, colors, window, cx)
    }

    /// The view of `pane` and everything inside it, characters being `ch` wide.
    fn pane(
        &self,
        pane: &Pane,
        ch: Pixels,
        colors: &Colors,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match pane {
            Pane::Split(direction, children) => {
                let split = div().flex().size_full().gap(GAP);
                let split = match direction {
                    Direction::Vertical => split.flex_col(),
                    Direction::Horizontal => split.flex_row(),
                };
                let slots: Vec<AnyElement> = children
                    .iter()
                    .map(|(size, child)| {
                        let rule = Flex::of(*size, *direction, ch);
                        div()
                            .flex()
                            .min_w_0()
                            .min_h_0()
                            .flex_grow(rule.grow)
                            .flex_shrink(rule.shrink)
                            .flex_basis(rule.basis)
                            .child(self.pane(child, ch, colors, window, cx))
                            .into_any_element()
                    })
                    .collect();
                split.children(slots).into_any_element()
            }
            Pane::Header => self.header(colors).into_any_element(),
            Pane::Tiles { group } => self.tiles(*group, cx).into_any_element(),
            Pane::Jobs => self.jobs(colors, window, cx).into_any_element(),
            Pane::History { stack, .. } => self.history(*stack, colors, cx).into_any_element(),
            other => missing(other, colors).into_any_element(),
        }
    }
}

/// A panel in place of `pane`, which the view does not draw yet.
fn missing(pane: &Pane, colors: &Colors) -> Div {
    div()
        .flex()
        .flex_col()
        .size_full()
        .px(px(12.))
        .py(px(PAD))
        .rounded(px(8.))
        .bg(colors.surface)
        .line_height(px(LINE))
        .debug_selector(|| format!("missing {}", pane.kind()))
        .child(
            div()
                .text_size(px(11.))
                .font_weight(FontWeight::BOLD)
                .text_color(colors.subtle)
                .child(pane.kind().to_uppercase()),
        )
        .child(
            div()
                .text_color(colors.muted)
                .child(format!("{} is not in the desktop view yet.", pane.label())),
        )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use glurmo_model::layout::{Grouping, Layout, Span, StackBy};
    use gpui::{Entity, TestAppContext, VisualTestContext, size};

    use super::*;
    use crate::fixtures;

    /// The busy fixture in the jobs layout, in a 1600 by 1000 window, with a server to read from.
    fn window(cx: &mut TestAppContext) -> (Entity<Dashboard>, &mut VisualTestContext) {
        cx.update(fixtures::serve_the_past);
        let (view, cx) = cx.add_window_view(|_, cx| fixtures::dashboard(cx));
        cx.simulate_resize(size(px(1600.), px(1000.)));
        cx.run_until_parked();
        (view, cx)
    }

    fn shown(view: &Entity<Dashboard>, cx: &mut VisualTestContext) -> String {
        view.read_with(cx, |this, _| this.layout_name.clone())
    }

    #[gpui::test]
    fn l_steps_through_the_layouts_and_panels_not_drawn_yet_say_so(cx: &mut TestAppContext) {
        let (view, cx) = window(cx);
        assert!(cx.debug_bounds("history").is_some());
        assert!(cx.debug_bounds("missing Users").is_none());
        let mut seen = Vec::new();
        for _ in 0..4 {
            cx.simulate_keystrokes("l");
            seen.push(shown(&view, cx));
        }
        assert_eq!(seen, ["tui", "tv", "web", "jobs"], "and around again");
        cx.simulate_keystrokes("l l l");
        assert_eq!(shown(&view, cx), "web");
        for missing in ["missing Users", "missing Queue", "missing Ticker"] {
            assert!(cx.debug_bounds(missing).is_some(), "{missing}");
        }
        assert!(
            cx.debug_bounds("history").is_some(),
            "the panels it draws stay"
        );
    }

    #[gpui::test]
    fn a_layout_sets_how_tiles_group_and_how_far_back_history_looks(cx: &mut TestAppContext) {
        let (view, cx) = window(cx);
        let week = Pane::History {
            span: Span::Days(7),
            stack: StackBy::Name,
        };
        let root = Pane::Split(
            Direction::Vertical,
            vec![
                (
                    Size::Fill(1),
                    Pane::Tiles {
                        group: Grouping::Partition,
                    },
                ),
                (Size::Length(12), week),
            ],
        );
        let jobs = Layout {
            name: "jobs".to_owned(),
            root,
        };
        view.update(cx, |this, cx| {
            this.take_layouts([("jobs".to_owned(), jobs)].into(), cx);
        });
        cx.run_until_parked();
        view.read_with(cx, |this, cx| {
            assert_eq!(this.history_span_s(), 7 * 86_400);
            assert_eq!(this.span.read(cx).text(), "7d");
            let (_, group, _) = this.scene.as_ref().expect("tiles");
            assert_eq!(*group, Grouping::Partition);
        });
        let history = cx.debug_bounds("history").expect("a history chart");
        assert!(history.size.height > px(200.), "12 lines tall");
    }

    #[gpui::test]
    fn a_name_the_server_lacks_lists_those_it_has(cx: &mut TestAppContext) {
        let (view, cx) = window(cx);
        view.update(cx, |this, cx| {
            "wall".clone_into(&mut this.layout_name);
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("history").is_none());
        assert!(view.read_with(cx, |this, _| this.layout().is_none()));
    }

    #[gpui::test]
    fn a_change_on_the_server_reads_the_layouts_again(cx: &mut TestAppContext) {
        let (view, cx) = window(cx);
        view.update(cx, |this, cx| {
            this.layouts.clear();
            this.read_library(cx);
        });
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        let names = view.read_with(cx, |this, _| this.layouts.len());
        assert_eq!(names, 4);
    }

    #[test]
    fn sizes_map_onto_the_web_views_flex_rules() {
        let ch = px(8.);
        let rule = |size, direction| Flex::of(size, direction, ch);
        assert_eq!(
            rule(Size::Length(2), Direction::Vertical),
            Flex {
                grow: 0.,
                shrink: 1.,
                basis: px(52.).into()
            },
            "two lines and the padding"
        );
        assert_eq!(
            rule(Size::Length(30), Direction::Horizontal).basis,
            px(240.).into()
        );
        assert_eq!(
            rule(Size::Percentage(70), Direction::Horizontal),
            Flex {
                grow: 0.,
                shrink: 0.,
                basis: relative(0.7).into()
            }
        );
        assert_eq!(rule(Size::Fill(2), Direction::Vertical).grow, 2.);
        assert_eq!(rule(Size::Min(3), Direction::Vertical).grow, 1.);
    }
}
