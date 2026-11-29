//! A layout's split tree as nested flex boxes, sized as the web view sizes them, with each panel in
//! its place.

use glurmo_model::layout::{Direction, Pane, Path, Size};
use gpui::{
    AnyElement, Context, Div, Length, MouseMoveEvent, Pixels, Window, div, font, prelude::*, px,
    relative,
};

use super::{Dashboard, GAP, LINE, PAD, TEXT, kbd};
use crate::colors::Colors;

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
        let filled = self
            .filled
            .as_ref()
            .and_then(|path| Some((layout.root.at(path)?, path.clone())));
        let (pane, path) = filled.unwrap_or_else(|| (&layout.root, Path::root()));
        self.pane(pane, &path, ch, colors, window, cx)
    }

    /// The view of `pane`, which sits at `path`, and everything inside it, characters being `ch` wide.
    /// A panel notes when the pointer moves over it, so that `f` can fill the window with it.
    fn pane(
        &self,
        pane: &Pane,
        path: &Path,
        ch: Pixels,
        colors: &Colors,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let panel = match pane {
            Pane::Split(direction, children) => {
                let editing = self.editor.is_some();
                let resize = self
                    .editor
                    .as_ref()
                    .and_then(|editor| editor.resize.as_ref())
                    .filter(|resize| resize.split == *path);
                // While building, grips sit in the gaps in place of the gap itself.
                let split = div()
                    .flex()
                    .size_full()
                    .when(!editing, |split| split.gap(GAP));
                let split = match direction {
                    Direction::Vertical => split.flex_col(),
                    Direction::Horizontal => split.flex_row(),
                };
                let mut slots: Vec<AnyElement> = Vec::new();
                for (index, (size, child)) in children.iter().enumerate() {
                    if editing && index > 0 {
                        let grip = Self::grip(path, index - 1, *direction, colors, cx);
                        slots.push(grip.into_any_element());
                    }
                    let rule = Flex::of(*size, *direction, ch);
                    let here = path.child(index);
                    let dragged = resize.and_then(|resize| resize.length(index));
                    let slot = div()
                        .flex()
                        .relative()
                        .min_w_0()
                        .min_h_0()
                        .flex_grow(rule.grow)
                        .flex_shrink(rule.shrink)
                        .flex_basis(rule.basis)
                        .when_some(dragged, |slot, length| slot.flex_none().flex_basis(length))
                        .children(self.note_bounds(&here))
                        .child(self.pane(child, &here, ch, colors, window, cx));
                    slots.push(slot.into_any_element());
                }
                return split.children(slots).into_any_element();
            }
            Pane::Header => self.header(colors).into_any_element(),
            Pane::Tiles { group } => self.tiles(*group, cx).into_any_element(),
            Pane::Jobs => self.jobs(colors, window, cx).into_any_element(),
            Pane::History { stack, .. } => self.history(*stack, colors, cx).into_any_element(),
            Pane::Users => self.users(colors, window, cx).into_any_element(),
            Pane::Groups => self.groups(colors, window, cx).into_any_element(),
            Pane::Queue { by } => self.queue(*by, colors, window, cx).into_any_element(),
            Pane::Partitions => self.partitions(colors, window, cx).into_any_element(),
            Pane::Nodes => self.nodes(colors, window, cx).into_any_element(),
            Pane::Ticker => self.ticker(colors, window, cx).into_any_element(),
            Pane::Mine => self.mine(colors, window, cx).into_any_element(),
            Pane::Keys => keys(colors).into_any_element(),
        };
        let cover = self.cover(path, pane, colors, cx);
        let path = path.clone();
        div()
            .flex()
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _, _| {
                if this.pointed.as_ref() != Some(&path) {
                    this.pointed = Some(path.clone());
                }
            }))
            .child(panel)
            .children(cover)
            .into_any_element()
    }
}

/// The keys the view answers to.
fn keys(colors: &Colors) -> Div {
    let key = |key: &'static str, does: &'static str| {
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(kbd(key, colors))
            .child(does)
    };
    div()
        .flex()
        .size_full()
        .items_center()
        .gap(px(24.))
        .px(px(12.))
        .rounded(px(8.))
        .bg(colors.surface)
        .text_color(colors.muted)
        .whitespace_nowrap()
        .overflow_hidden()
        .debug_selector(|| "Keys".to_owned())
        .child(key("t", "theme"))
        .child(key("p", "palette"))
        .child(key("l", "layout"))
        .child(key("f", "fill the window"))
        .child(key("e", "edit"))
        .child(key("1–5", "replay speed"))
        .child(key("0", "pause"))
        .child(key("esc", "live"))
        .child("hover a row to light up its cores, or a core for its job")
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
    fn l_steps_through_the_layouts_and_each_draws_its_panels(cx: &mut TestAppContext) {
        let (view, cx) = window(cx);
        let mut seen = Vec::new();
        for _ in 0..4 {
            let panels: Vec<&str> = [
                "Users",
                "Queue",
                "Nodes",
                "Partitions",
                "Ticker",
                "Keys",
                "history",
            ]
            .into_iter()
            .filter(|panel| cx.debug_bounds(panel).is_some())
            .collect();
            seen.push((shown(&view, cx), panels));
            cx.simulate_keystrokes("l");
        }
        let expected = [
            ("jobs", vec!["history"]),
            ("tui", vec!["Users", "Queue", "Nodes", "Keys", "history"]),
            ("tv", vec!["Users", "Partitions", "history"]),
            ("web", vec!["Users", "Queue", "Ticker", "history"]),
        ];
        let expected = expected.map(|(name, panels)| (name.to_owned(), panels));
        assert_eq!(seen, expected);
        assert_eq!(shown(&view, cx), "jobs", "and around again");
    }

    #[gpui::test]
    fn jobs_are_listed_only_while_a_layout_shows_them(cx: &mut TestAppContext) {
        let (view, cx) = window(cx);
        let listed = |view: &Entity<Dashboard>, cx: &mut VisualTestContext| {
            view.read_with(cx, |this, _| this.listing.lines.len())
        };
        assert!(listed(&view, cx) > 0, "the jobs layout lists them");
        cx.simulate_keystrokes("l");
        assert_eq!(shown(&view, cx), "tui");
        assert_eq!(listed(&view, cx), 0, "tui has no job list");
        cx.simulate_keystrokes("l l l");
        assert!(listed(&view, cx) > 0, "back to jobs");
    }

    #[gpui::test]
    fn f_fills_the_window_with_the_panel_under_the_pointer(cx: &mut TestAppContext) {
        let (_, cx) = window(cx);
        let history = cx.debug_bounds("history").expect("a history chart");
        cx.simulate_mouse_move(history.center(), None, gpui::Modifiers::none());
        for leave in ["f", "escape"] {
            cx.simulate_keystrokes("f");
            let filled = cx.debug_bounds("history").expect("a history chart");
            assert!(filled.size.height > px(800.), "{filled:?}");
            assert!(cx.debug_bounds("search").is_none(), "the job list is gone");
            cx.simulate_keystrokes(leave);
            assert_eq!(
                cx.debug_bounds("history"),
                Some(history),
                "{leave} brings the layout back"
            );
        }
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
