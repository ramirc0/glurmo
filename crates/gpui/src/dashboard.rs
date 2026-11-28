//! The root view: the cluster as the server's stream last described it.

use std::ops::Range;
use std::rc::Rc;

#[cfg(test)]
use glurmo_model::AttemptKey;
use glurmo_model::highlight::Highlight;
use glurmo_model::jobs::Order;
use glurmo_model::layout::Grouping;
use glurmo_model::palette::{Coloring, Palette};
use glurmo_model::summary::{self, Tally, node_groups};
use glurmo_model::theme::Theme;
#[cfg(test)]
use glurmo_model::tiles::Spot;
use glurmo_model::tiles::{Board, owner_at};
use glurmo_model::tip::Tip;
use glurmo_model::units::{percent, thousands};
use glurmo_model::{Cluster, Delta, Occupancies, Owner, Snapshot};
use gpui::{
    Context, DispatchPhase, FontWeight, IntoElement, MouseMoveEvent, Pixels, Point, ScrollHandle,
    ScrollStrategy, Size, UniformListScrollHandle, Window, canvas, div, prelude::*, px, rgb,
    uniform_list,
};

use crate::colors::Colors;
use crate::jobs::{self, COLUMNS, Row};
use crate::tiles::{Ink, Scene};
use crate::tip::Pointed;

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
    /// What stays lit while the rest fades.
    highlight: Option<Highlight>,
    /// The tooltip of what the pointer is on in the tiles.
    tip: Option<Pointed>,
    order: Order,
    rows: Vec<Row>,
    list: UniformListScrollHandle,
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
            highlight: None,
            tip: None,
            order: Order::default(),
            rows: Vec::new(),
            list: UniformListScrollHandle::new(),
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
            highlight: self.highlight.as_ref(),
            opacity: 1.,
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

    /// Lights what the pointer at `pointer` is on in the tiles, `board` being where the board's top
    /// left sits: the job that holds a core or GPU, else the node. Shows its tooltip.
    fn point(&mut self, pointer: Point<Pixels>, board: Point<Pixels>, cx: &mut Context<Self>) {
        let panel = self.tiles.bounds();
        let found = self
            .scene
            .as_ref()
            .filter(|_| panel.contains(&pointer))
            .and_then(|(size, _)| {
                let groups = node_groups(&self.cluster, Grouping::Hardware);
                let board_size = |length: Pixels| f64::from(f32::from(length));
                let fitted = Board::fit(&groups, board_size(size.width), board_size(size.height));
                let at = pointer - board;
                let (node, spot) = fitted.spot_at(board_size(at.x), board_size(at.y))?;
                let lit = match owner_at(&self.occupancy, node, spot) {
                    Some(Owner::Attempt(key)) => Highlight::Job(key),
                    _ => Highlight::Node(node.name.clone()),
                };
                Some((lit, Tip::of(&self.cluster, &self.occupancy, node, spot)))
            });
        let (lit, tip) = found.unzip();
        let moved = tip.is_some() || self.tip.is_some();
        self.tip = tip.map(|tip| Pointed::at(tip, pointer, panel));
        let from_tiles = matches!(self.highlight, Some(Highlight::Job(_) | Highlight::Node(_)));
        if lit.is_some() || from_tiles {
            self.light(lit, cx);
        }
        if moved {
            cx.notify();
        }
    }

    /// Lights `lit` in the tiles and the job list, and scrolls the list to the first row it lights
    /// when the pointer found it in the tiles.
    fn light(&mut self, lit: Option<Highlight>, cx: &mut Context<Self>) {
        if self.highlight == lit {
            return;
        }
        self.highlight = lit;
        self.scene = None;
        if matches!(self.highlight, Some(Highlight::Job(_) | Highlight::Node(_)))
            && let Some(index) = self
                .rows
                .iter()
                .position(|row| row.lit_by(self.highlight.as_ref()))
        {
            self.list.scroll_to_item(index, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    /// Where the middle of the first core a job holds sits in the window, and that job.
    #[cfg(test)]
    pub fn a_held_core(&self) -> (Point<Pixels>, AttemptKey) {
        let (panel, _) = self.scene.as_ref().expect("the tiles were painted");
        let groups = node_groups(&self.cluster, Grouping::Hardware);
        let length = |length: Pixels| f64::from(f32::from(length));
        let board = Board::fit(&groups, length(panel.width), length(panel.height));
        let origin = self.tiles.bounds().origin;
        board
            .tiles
            .iter()
            .flat_map(|tile| (0..tile.cores.len()).map(move |core| (tile, core)))
            .find_map(|(tile, core)| {
                let Some(Owner::Attempt(key)) =
                    owner_at(&self.occupancy, tile.node, Spot::Core(core))
                else {
                    return None;
                };
                let rect = tile.cores[core];
                #[expect(clippy::cast_possible_truncation, reason = "a few thousand pixels")]
                let middle = gpui::point(
                    px((rect.x + rect.w / 2.0) as f32),
                    px((rect.y + rect.h / 2.0) as f32),
                );
                Some((origin + middle, key))
            })
            .expect("a job holds a core")
    }

    /// The tiles, on a canvas that fills the panel, or grows past it and scrolls when even the
    /// smallest tiles overflow it. Moving the pointer over them lights what it is on.
    fn tiles(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let panel = self.tiles.clone();
        let board = canvas(
            {
                let view = view.clone();
                move |bounds, window, cx| {
                    let visible = Size {
                        width: bounds.size.width,
                        height: panel.bounds().size.height,
                    };
                    view.update(cx, |this, cx| this.scene(visible, window, cx))
                }
            },
            move |bounds, scene: Rc<Scene>, window, cx| {
                scene.paint(bounds.origin, window, cx);
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble {
                        view.update(cx, |this, cx| {
                            this.point(event.position, bounds.origin, cx);
                        });
                    }
                });
            },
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
            cx.processor(|this, range: Range<usize>, _, cx| {
                let Some(colors) = &this.colors else {
                    return Vec::new();
                };
                let highlight = this.highlight.as_ref();
                range
                    .filter_map(|index| {
                        let row = this.rows.get(index)?;
                        let keys = row.members().keys.clone();
                        let hover = cx.listener(move |this, hovered: &bool, _, cx| {
                            let lit = hovered.then(|| Highlight::Jobs(keys.clone()));
                            this.light(lit, cx);
                        });
                        let lit = row.lit_by(highlight);
                        Some(
                            row.render(index, colors, lit)
                                .on_hover(hover)
                                .into_any_element(),
                        )
                    })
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
            .children(self.tip.as_ref().map(|tip| tip.render(&colors)))
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, TestAppContext, VisualTestContext, point, size};

    use super::*;
    use crate::fixtures;

    /// The busy fixture in a 1600 by 1000 window.
    fn busy_window(cx: &mut TestAppContext) -> (gpui::Entity<Dashboard>, &mut VisualTestContext) {
        let (view, cx) = cx.add_window_view(|_, _| fixtures::dashboard());
        cx.simulate_resize(size(px(1600.), px(1000.)));
        cx.run_until_parked();
        (view, cx)
    }

    #[gpui::test]
    fn hovering_a_core_lights_its_job_and_rows_and_tells_of_it(cx: &mut TestAppContext) {
        let (view, cx) = busy_window(cx);
        let (at, key) = view.read_with(cx, |this, _| this.a_held_core());
        cx.simulate_mouse_move(at, None, Modifiers::none());
        cx.run_until_parked();
        view.read_with(cx, |this, _| {
            assert_eq!(this.highlight, Some(Highlight::Job(key)));
            let tip = &this.tip.as_ref().expect("a tooltip").tip;
            assert!(tip.head.contains(" · core "), "{}", tip.head);
            assert_eq!(tip.rows[0].1, key.job.0.to_string());
            assert!(
                this.rows
                    .iter()
                    .any(|row| row.lit_by(this.highlight.as_ref()))
            );
        });
        cx.simulate_mouse_move(point(px(10.), px(10.)), None, Modifiers::none());
        cx.run_until_parked();
        view.read_with(cx, |this, _| {
            assert_eq!(
                this.highlight, None,
                "leaving the tiles clears what they lit"
            );
            assert!(this.tip.is_none());
        });
    }

    #[gpui::test]
    fn hovering_a_job_row_lights_its_jobs(cx: &mut TestAppContext) {
        let (view, cx) = busy_window(cx);
        let first_row = view.read_with(cx, |this, _| {
            this.tiles.bounds().top_right() + point(px(40.), px(28. + 12.))
        });
        cx.simulate_mouse_move(first_row, None, Modifiers::none());
        cx.run_until_parked();
        view.read_with(cx, |this, _| {
            let keys = this.rows[0].members().keys.clone();
            assert_eq!(this.highlight, Some(Highlight::Jobs(keys)));
            assert!(this.tip.is_none());
        });
    }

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
