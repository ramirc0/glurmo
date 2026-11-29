//! The job list's panel: a title with the task counts, a search field and filter chips, headings that
//! sort, and rows that only draw while in view.

use std::ops::Range;

use glurmo_model::highlight::Highlight;
use glurmo_model::jobs::Phase;
use gpui::{
    AnyElement, Context, Div, FontWeight, IntoElement, KeyDownEvent, Stateful, Window, div, font,
    prelude::*, px, uniform_list,
};

use super::{Dashboard, GAP};
use crate::colors::Colors;
use crate::jobs::{COLUMNS, Kind, Line, Listing, ROW, Table};

/// A list at least this wide shows full names and the wide-only columns.
const WIDE: f32 = 1200.;

/// The size of the list's text.
const TEXT: f32 = 12.5;

/// The width of the search field, about 24 characters of the controls' text.
const SEARCH: f32 = 160.;

impl Dashboard {
    /// Lists the jobs again, as the picks ask.
    pub(super) fn relist(&mut self) {
        self.listing = match (&self.theme, &self.coloring) {
            (Some(theme), Some(coloring)) => {
                Listing::of(&self.cluster, &self.picks, theme, coloring)
            }
            _ => Listing::default(),
        };
    }

    /// The columns' widths in `window`. The list takes half of what the panels leave.
    fn table(&self, colors: &Colors, window: &Window) -> Table {
        let text = window.text_system();
        let mono = text.resolve_font(&font(colors.mono.clone()));
        let ch = text.ch_width(mono, px(TEXT)).unwrap_or(px(TEXT * 0.6));
        let wide = (window.viewport_size().width - GAP * 3.) / 2. >= px(WIDE);
        self.listing.table(wide, ch)
    }

    /// The job list panel.
    pub(super) fn jobs(
        &self,
        colors: &Colors,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let table = self.table(colors, window);
        let title = self.title(colors, window, cx);
        let headings =
            table
                .headings(self.picks.order, colors)
                .into_iter()
                .map(|(index, heading)| {
                    let heading = heading.id(COLUMNS[index].title);
                    match COLUMNS[index].order {
                        Some(order) => heading
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.picks.order = order;
                                this.relist();
                                cx.notify();
                            }))
                            .into_any_element(),
                        None => heading.into_any_element(),
                    }
                });
        let list = uniform_list(
            "jobs",
            self.listing.lines.len(),
            cx.processor(|this, range: Range<usize>, window, cx| {
                let Some(colors) = this.colors.clone() else {
                    return Vec::new();
                };
                let table = this.table(&colors, window);
                range
                    .filter_map(|index| this.line(index, &table, &colors, cx))
                    .collect()
            }),
        )
        .track_scroll(&self.list)
        .flex_1();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .px(px(12.))
            .py(px(6.))
            .rounded(px(8.))
            .bg(colors.surface)
            .line_height(ROW)
            .child(title)
            .child(
                div()
                    .id("table")
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_x_scroll()
                    .track_scroll(&self.table)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(table.width)
                            .font_family(colors.mono.clone())
                            .child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .italic()
                                    .text_color(colors.muted)
                                    .children(headings),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_h_0()
                                    .text_size(px(TEXT))
                                    .child(list),
                            ),
                    ),
            )
    }

    /// The panel's title with the task counts, then its controls, which wrap onto a second line in a
    /// narrow panel.
    fn title(&self, colors: &Colors, window: &Window, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .flex_none()
            .items_center()
            .gap_y(px(4.))
            .mb(px(4.))
            .text_size(px(11.))
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .text_color(colors.subtle)
                    .child("JOBS"),
            )
            .child(
                div()
                    .ml(px(10.))
                    .font_family(colors.mono.clone())
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.muted)
                    .child(self.listing.counts()),
            )
            .children(self.controls(colors, window, cx))
    }

    /// The search field, then chips that pick a phase, then ones that keep the user's jobs and jobs
    /// with GPUs. The user's chip shows only once a login is named.
    fn controls(&self, colors: &Colors, window: &Window, cx: &mut Context<Self>) -> [Div; 3] {
        let group = || {
            div()
                .flex()
                .gap(px(4.))
                .ml(px(14.))
                .font_family(colors.mono.clone())
                .font_weight(FontWeight::MEDIUM)
        };
        let control = |id: &'static str, on: bool| {
            div()
                .id(id)
                .flex()
                .items_center()
                .h(px(16.))
                .px(px(6.))
                .rounded(px(4.))
                .map(|control| {
                    if on {
                        control.bg(colors.text).text_color(colors.base)
                    } else {
                        control.bg(colors.overlay).text_color(colors.text)
                    }
                })
        };
        let chip = |label: &'static str, on: bool| {
            control(label, on)
                .cursor_pointer()
                .debug_selector(|| label.to_owned())
                .child(label)
        };
        let phase = |label: &'static str, which: Option<Phase>, cx: &mut Context<Self>| {
            chip(label, self.picks.phase == which).on_click(cx.listener(move |this, _, _, cx| {
                this.picks.phase = which;
                this.relist();
                cx.notify();
            }))
        };
        let focused = self.search.is_focused(window);
        let text = &self.picks.text;
        let field: Stateful<Div> = control("search", false)
            .w(px(SEARCH))
            .px(px(8.))
            .overflow_hidden()
            .cursor_text()
            .track_focus(&self.search)
            .debug_selector(|| "search".to_owned())
            .on_click(cx.listener(|this, _, window, cx| window.focus(&this.search, cx)))
            .on_key_down(cx.listener(Self::type_in_search))
            .map(|field| {
                if text.is_empty() && !focused {
                    field
                        .text_color(colors.muted)
                        .child("user, job, name, node…")
                } else {
                    field.child(text.clone())
                }
            })
            .when(focused, |field| {
                field.child(div().flex_none().w(px(1.)).h(px(12.)).bg(colors.text))
            });
        [
            group().child(field),
            group()
                .child(phase("all", None, cx))
                .child(phase("running", Some(Phase::Running), cx))
                .child(phase("pending", Some(Phase::Pending), cx)),
            group()
                .when(self.picks.me.is_some(), |group| {
                    group.child(chip("mine", self.picks.mine).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.picks.mine = !this.picks.mine;
                            this.relist();
                            cx.notify();
                        },
                    )))
                })
                .child(
                    chip("gpu", self.picks.gpus).on_click(cx.listener(|this, _, _, cx| {
                        this.picks.gpus = !this.picks.gpus;
                        this.relist();
                        cx.notify();
                    })),
                ),
        ]
    }

    /// Types `event`'s key into the search, which filters the list at once. Backspace takes off the
    /// last character, and Escape clears the search and leaves it.
    fn type_in_search(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        match keystroke.key.as_str() {
            "escape" => {
                self.picks.text.clear();
                window.blur(cx);
            }
            "backspace" => {
                self.picks.text.pop();
            }
            _ => match &keystroke.key_char {
                Some(typed) if !(modifiers.control || modifiers.alt || modifiers.platform) => {
                    self.picks.text.push_str(typed);
                }
                _ => return,
            },
        }
        self.relist();
        cx.stop_propagation();
        cx.notify();
    }

    /// The line at `index`. A row lights its jobs' cores while hovered, and a group's opens or
    /// closes on a click.
    fn line(
        &self,
        index: usize,
        table: &Table,
        colors: &Colors,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let line = div().id(index).flex().w_full().h(ROW).items_center();
        let row = match self.listing.lines.get(index)? {
            Line::More(unlisted) => {
                return Some(
                    line.pl(px(27.))
                        .italic()
                        .text_color(colors.muted)
                        .child(format!("{unlisted} more · narrow the search to see them"))
                        .into_any_element(),
                );
            }
            Line::Row(row) => row,
        };
        let keys = row.members().keys.clone();
        let hover = cx.listener(move |this, hovered: &bool, _, cx| {
            let lit = Highlight::Jobs(keys.clone());
            if *hovered {
                this.light(Some(lit), cx);
            } else if this.highlight.as_ref() == Some(&lit) {
                // gpui can tell the next row of the pointer before this one of its leaving.
                this.light(None, cx);
            }
        });
        let line = line
            .when(row.kind == Kind::Child, |line| {
                line.text_color(colors.subtle)
            })
            .when(row.lit_by(self.highlight.as_ref()), |line| {
                line.bg(colors.overlay)
            })
            .children(row.cells(table, colors))
            .on_hover(hover);
        let Kind::Group { .. } = row.kind else {
            return Some(line.into_any_element());
        };
        let key = row.key.clone();
        Some(
            line.cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.picks.open.remove(&key) {
                        this.picks.open.insert(key.clone());
                    }
                    this.relist();
                    cx.notify();
                }))
                .into_any_element(),
        )
    }
}
