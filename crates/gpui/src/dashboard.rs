//! The root view: the cluster as the server's stream last described it.

use std::ops::Range;

use glurmo_model::jobs::Order;
use glurmo_model::palette::{Coloring, Palette};
use glurmo_model::summary::{self, Tally};
use glurmo_model::theme::Theme;
use glurmo_model::units::{percent, thousands};
use glurmo_model::{Cluster, Delta, Occupancies, Snapshot};
use gpui::{Context, FontWeight, IntoElement, Window, div, prelude::*, px, rgb, uniform_list};

use crate::colors::Colors;
use crate::jobs::{self, COLUMNS, Row};
use crate::tiles::Board;

/// The state of the connection to the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    /// Not connected yet.
    Connecting,
    /// Following the stream.
    Live,
    /// The stream broke, for this reason, and reconnecting has not worked yet.
    Lost(String),
}

/// An event off the stream that changes the cluster.
#[derive(Debug)]
pub enum News {
    /// The whole cluster.
    Snapshot(Box<Snapshot>),
    /// One tick's changes.
    Delta(Delta),
}

/// How many snapshots, deltas and reconnects the view has seen, which the headless check reads.
#[derive(Clone, Copy, Debug, Default)]
struct Counts {
    snapshots: u64,
    deltas: u64,
    reconnects: u64,
}

/// The whole window.
pub struct Dashboard {
    name: String,
    cluster: Cluster,
    occupancy: Occupancies,
    link: Link,
    theme: Option<Theme>,
    colors: Option<Colors>,
    board: Board,
    order: Order,
    rows: Vec<Row>,
    counts: Counts,
    ever_live: bool,
}

impl Dashboard {
    /// A view with no cluster yet.
    pub fn new() -> Self {
        Self {
            name: String::new(),
            cluster: Cluster::default(),
            occupancy: Occupancies::new(),
            link: Link::Connecting,
            theme: None,
            colors: None,
            board: Board::default(),
            order: Order::default(),
            rows: Vec::new(),
            counts: Counts::default(),
            ever_live: false,
        }
    }

    /// Paints with `theme` from now on.
    pub fn take_theme(&mut self, theme: Theme) {
        self.colors = Some(Colors::of(&theme));
        self.theme = Some(theme);
        self.refresh();
    }

    /// Marks the stream as followed.
    pub fn connected(&mut self) {
        if self.ever_live {
            self.counts.reconnects += 1;
        }
        self.ever_live = true;
        self.link = Link::Live;
        publish(self.counts);
    }

    /// Marks the stream as broken, for `why`.
    pub fn lost(&mut self, why: String) {
        self.link = Link::Lost(why);
    }

    /// Applies what one read off the stream brought, then works out who holds which cores once.
    pub fn take_news(&mut self, news: Vec<News>) {
        for item in news {
            match item {
                News::Snapshot(snapshot) => {
                    self.name = snapshot.name;
                    self.cluster = snapshot.cluster;
                    self.counts.snapshots += 1;
                }
                News::Delta(delta) => {
                    self.cluster.apply(&delta);
                    self.counts.deltas += 1;
                }
            }
        }
        self.occupancy = self.cluster.occupancy();
        self.refresh();
        publish(self.counts);
    }

    /// Works out what the tiles and rows show, once per change rather than once per frame.
    fn refresh(&mut self) {
        if let Some(theme) = &self.theme {
            let coloring: Coloring =
                Palette::of_theme(theme).coloring(&self.cluster, &self.occupancy);
            self.board = Board::of(&self.cluster, &self.occupancy, theme, &coloring);
        }
        self.rows = jobs::rows(&self.cluster, self.order);
    }

    /// The job list: headings that sort it, over rows that only draw while in view.
    fn jobs(&self, colors: &Colors, cx: &mut Context<Self>) -> impl IntoElement {
        let headings = COLUMNS.iter().map(|column| {
            let picked = column.order == Some(self.order);
            let heading = div()
                .id(column.title)
                .text_color(if picked { colors.text } else { colors.muted })
                .when(picked, |heading| heading.font_weight(FontWeight::BOLD))
                .child(column.title);
            let heading = match column.order {
                Some(order) => {
                    heading
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.order = order;
                            this.rows = jobs::rows(&this.cluster, order);
                            cx.notify();
                        }))
                }
                None => heading,
            };
            jobs::cell(column, heading)
        });
        let list = uniform_list(
            "jobs",
            self.rows.len(),
            cx.processor(|this, range: Range<usize>, _, _| {
                let Some(colors) = &this.colors else {
                    return Vec::new();
                };
                range
                    .filter_map(|index| Some(this.rows.get(index)?.render(index, colors)))
                    .collect()
            }),
        )
        .flex_1();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .bg(colors.base)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .h(px(28.))
                    .items_center()
                    .border_b_1()
                    .border_color(colors.surface)
                    .children(headings),
            )
            .child(list)
    }

    /// What keeps the view from being current, if anything.
    fn trouble(&self) -> Option<String> {
        match (&self.link, &self.cluster.outage) {
            (Link::Connecting, _) => Some("connecting".to_owned()),
            (Link::Lost(why), _) => Some(format!("server unreachable: {why}")),
            (Link::Live, Some(outage)) => Some(format!("no answer from Slurm: {}", outage.error)),
            (Link::Live, None) => None,
        }
    }

    /// The top line: the cluster, what jobs hold, the job counts and any trouble.
    fn header(&self, colors: &Colors) -> impl IntoElement {
        let cores = summary::cores(&self.cluster, &self.occupancy);
        let gpus = summary::gpus(&self.cluster, &self.occupancy);
        let stat = |label: &'static str, value: String| {
            div()
                .flex()
                .gap_1p5()
                .child(div().text_color(colors.muted).child(label))
                .child(div().font_family(colors.mono.clone()).child(value))
        };
        let held = |tally: Tally| {
            format!(
                "{}/{} {}%",
                thousands(tally.held),
                thousands(tally.total),
                percent(tally.held, tally.total)
            )
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_5()
            .h(px(36.))
            .px_3()
            .bg(colors.surface)
            .child(div().font_weight(FontWeight::BOLD).child(self.name.clone()))
            .child(stat("cores", held(cores)))
            .when(gpus.total > 0, |header| {
                header.child(stat("gpus", held(gpus)))
            })
            .child(stat(
                "running",
                thousands(self.cluster.running.len() as u64),
            ))
            .child(stat(
                "pending",
                thousands(summary::pending_tasks(&self.cluster)),
            ))
            .child(div().flex_1().min_w_4())
            .children(self.trouble().map(|trouble| {
                div()
                    .min_w_0()
                    .px_2()
                    .rounded_sm()
                    .bg(colors.down)
                    .text_color(colors.base)
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(trouble.lines().next().unwrap_or_default().to_owned())
            }))
    }
}

/// Writes `counts` to `window.glurmo`, where `crates/web/check.mjs` reads them.
#[cfg(target_family = "wasm")]
fn publish(counts: Counts) {
    use wasm_bindgen::JsValue;
    let Some(window) = web_sys::window() else {
        return;
    };
    let object = js_sys::Object::new();
    for (name, value) in [
        ("snapshots", counts.snapshots),
        ("deltas", counts.deltas),
        ("reconnects", counts.reconnects),
    ] {
        #[allow(clippy::cast_precision_loss)]
        let value = JsValue::from_f64(value as f64);
        let _ = js_sys::Reflect::set(&object, &JsValue::from_str(name), &value);
    }
    let _ = js_sys::Reflect::set(&window, &JsValue::from_str("glurmo"), &object);
}

#[cfg(not(target_family = "wasm"))]
fn publish(_counts: Counts) {}

impl Render for Dashboard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = div().size_full().flex().flex_col().bg(rgb(0x1a_1b_26));
        let Some(colors) = self.colors.clone() else {
            return page;
        };
        page.bg(colors.base)
            .text_color(colors.text)
            .font_family(colors.sans.clone())
            .text_sm()
            .child(self.header(&colors))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(div().flex_1().min_w_0().child(self.board.render(&colors)))
                    .child(self.jobs(&colors, cx)),
            )
    }
}
