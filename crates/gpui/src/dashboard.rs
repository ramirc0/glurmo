//! The root view: the cluster as the server's stream last described it.

use std::ops::Range;
use std::rc::Rc;

use glurmo_model::jobs::Order;
use glurmo_model::layout::Grouping;
use glurmo_model::palette::{Coloring, Palette};
use glurmo_model::summary::{self, Tally, node_groups};
use glurmo_model::theme::Theme;
use glurmo_model::tiles::Board;
use glurmo_model::units::{percent, thousands};
use glurmo_model::{Cluster, Delta, Occupancies, Snapshot};
use gpui::{
    Context, FontWeight, IntoElement, Pixels, ScrollHandle, Size, Window, canvas, div, prelude::*,
    px, rgb, uniform_list,
};

use crate::colors::Colors;
use crate::jobs::{self, COLUMNS, Row};
use crate::tiles::{Ink, Scene};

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

/// The whole window.
pub struct Dashboard {
    name: String,
    cluster: Cluster,
    occupancy: Occupancies,
    link: Link,
    theme: Option<Theme>,
    colors: Option<Colors>,
    coloring: Option<Coloring>,
    /// The tiles as last painted, and the panel size they fit.
    scene: Option<(Size<Pixels>, Rc<Scene>)>,
    /// The board's height while it overflows its panel.
    overflow: Option<Pixels>,
    tiles: ScrollHandle,
    order: Order,
    rows: Vec<Row>,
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
            coloring: None,
            scene: None,
            overflow: None,
            tiles: ScrollHandle::new(),
            order: Order::default(),
            rows: Vec::new(),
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
        self.link = Link::Live;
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
                }
                News::Delta(delta) => {
                    self.cluster.apply(&delta);
                }
            }
        }
        self.occupancy = self.cluster.occupancy();
        self.refresh();
    }

    /// Works out what the tiles and rows show, once per change rather than once per frame.
    fn refresh(&mut self) {
        self.coloring = self
            .theme
            .as_ref()
            .map(|theme| Palette::of_theme(theme).coloring(&self.cluster, &self.occupancy));
        self.scene = None;
        self.rows = jobs::rows(&self.cluster, self.order);
    }

    /// The tiles fit to a panel of `panel` size, laid out again only when the cluster or the size
    /// changed. Asks for another render when the board starts or stops overflowing the panel.
    fn scene(&mut self, panel: Size<Pixels>, window: &Window, cx: &mut Context<Self>) -> Rc<Scene> {
        if let Some((size, scene)) = &self.scene
            && *size == panel
        {
            return Rc::clone(scene);
        }
        let (Some(theme), Some(coloring)) = (&self.theme, &self.coloring) else {
            return Rc::default();
        };
        let groups = node_groups(&self.cluster, Grouping::Hardware);
        let board = Board::fit(
            &groups,
            f64::from(f32::from(panel.width)),
            f64::from(f32::from(panel.height)),
        );
        let ink = Ink {
            theme,
            cluster: &self.cluster,
            occupancy: &self.occupancy,
            coloring,
            text: window.text_system(),
        };
        let scene = Rc::new(ink.scene(&groups, &board));
        let overflow = (scene.height > panel.height).then_some(scene.height);
        if overflow != self.overflow {
            self.overflow = overflow;
            // A notify while the window prepaints is dropped, so ask on the next frame.
            let view = cx.entity();
            window.on_next_frame(move |_, cx| view.update(cx, |_, cx| cx.notify()));
        }
        self.scene = Some((panel, Rc::clone(&scene)));
        scene
    }

    /// The tiles, on a canvas that fills the panel, or grows past it and scrolls when even the
    /// smallest tiles overflow it.
    fn tiles(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let panel = self.tiles.clone();
        let board = canvas(
            move |bounds, window, cx| {
                let visible = Size {
                    width: bounds.size.width,
                    height: panel.bounds().size.height,
                };
                view.update(cx, |this, cx| this.scene(visible, window, cx))
            },
            |bounds, scene: Rc<Scene>, window, cx| scene.paint(bounds.origin, window, cx),
        )
        .w_full()
        .h_full()
        .when_some(self.overflow, Styled::min_h);
        div()
            .id("tiles")
            .flex_1()
            .min_w_0()
            .overflow_y_scroll()
            .track_scroll(&self.tiles)
            .child(board)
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
                    .child(self.tiles(cx))
                    .child(self.jobs(&colors, cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui::{TestAppContext, size};

    use super::*;
    use crate::fixtures;

    #[gpui::test]
    fn a_board_too_tall_for_its_panel_scrolls_and_one_that_fits_does_not(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, _| fixtures::dashboard());
        let scrolls = |cx: &mut gpui::VisualTestContext, width: f32, height: f32| {
            cx.simulate_resize(size(px(width), px(height)));
            cx.run_until_parked();
            cx.update(Window::simulate_next_frame);
            cx.run_until_parked();
            view.read_with(cx, |this, _| this.tiles.max_offset().y > px(0.))
        };
        assert!(scrolls(cx, 500., 150.));
        assert!(!scrolls(cx, 1600., 1000.));
    }
}
