//! Every node's cores and GPUs, colored by who holds them, in the groups the hardware falls into.

use std::rc::Rc;

use glurmo_model::layout::Grouping;
use glurmo_model::palette::Coloring;
use glurmo_model::summary::node_groups;
use glurmo_model::theme::Theme;
use glurmo_model::{Cluster, Occupancies, Owner};
use gpui::{
    Bounds, IntoElement, Pixels, Rgba, Window, canvas, div, fill, point, prelude::*, px, size,
};

use crate::colors::{Colors, rgba};

/// Cells across a node's tile.
const COLUMNS: usize = 16;
/// A cell's side.
const CELL: f32 = 7.;
/// The gap between cells.
const GAP: f32 = 1.;

/// The colors of every cell, worked out once per change of the cluster.
#[derive(Default)]
pub struct Board {
    groups: Vec<Group>,
}

/// A titled group of nodes.
struct Group {
    name: String,
    tiles: Vec<Tile>,
}

/// One node: its name and the color of each core and GPU.
struct Tile {
    name: String,
    name_color: Rgba,
    cells: Rc<Cells>,
}

/// A node's cells, which its canvas paints.
struct Cells {
    cores: Vec<Rgba>,
    gpus: Vec<Rgba>,
}

impl Board {
    /// The board for `cluster`, whose cores `occupancy` places and `coloring` colors under `theme`.
    pub fn of(
        cluster: &Cluster,
        occupancy: &Occupancies,
        theme: &Theme,
        coloring: &Coloring,
    ) -> Self {
        let now = cluster.at.unwrap_or_default();
        let held = |owner: Owner| match owner {
            Owner::Attempt(key) => cluster.running.get(&key).map_or_else(
                || rgba(&theme.ui.muted),
                |running| {
                    coloring
                        .core(&running.attempt, now)
                        .or(coloring.rest())
                        .map_or_else(|| rgba(&theme.rest()), rgba)
                },
            ),
            Owner::Hidden => rgba(&theme.ui.muted),
        };
        let groups = node_groups(cluster, Grouping::Hardware)
            .into_iter()
            .map(|group| Group {
                name: group.name,
                tiles: group
                    .nodes
                    .into_iter()
                    .map(|node| {
                        let free = rgba(&theme.free(node));
                        let paint = |cells: &[Option<Owner>]| {
                            cells.iter().map(|cell| cell.map_or(free, held)).collect()
                        };
                        let (cores, gpus) = occupancy
                            .get(&node.name)
                            .map_or_else(Default::default, |cells| {
                                (paint(&cells.cores), paint(&cells.gpus))
                            });
                        Tile {
                            name: node.name.0.clone(),
                            name_color: rgba(theme.state.out(node).unwrap_or(&theme.ui.subtle)),
                            cells: Rc::new(Cells { cores, gpus }),
                        }
                    })
                    .collect(),
            })
            .collect();
        Self { groups }
    }

    /// The board's groups, each a heading over its wrapped tiles.
    pub fn render(&self, colors: &Colors) -> impl IntoElement {
        div()
            .id("tiles")
            .size_full()
            .overflow_y_scroll()
            .p_3()
            .flex()
            .flex_col()
            .gap_3()
            .children(self.groups.iter().map(|group| {
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(div().text_color(colors.muted).child(group.name.clone()))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .children(group.tiles.iter().map(|tile| tile.render(colors))),
                    )
            }))
    }
}

impl Tile {
    /// The node's name over its cells.
    fn render(&self, colors: &Colors) -> impl IntoElement {
        let cells = Rc::clone(&self.cells);
        let (width, height) = cells.extent();
        div()
            .flex()
            .flex_col()
            .gap_0p5()
            .p_1p5()
            .rounded_sm()
            .bg(colors.surface)
            .child(
                div()
                    .text_xs()
                    .font_family(colors.mono.clone())
                    .text_color(self.name_color)
                    .child(self.name.clone()),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| cells.paint(bounds, window),
                )
                .w(width)
                .h(height),
            )
    }
}

impl Cells {
    /// The size of the cores' rows, with the GPUs' row under them.
    fn extent(&self) -> (Pixels, Pixels) {
        let rows = rows(self.cores.len()) + rows(self.gpus.len());
        let side = |count: usize| px(offset(count) - GAP);
        (side(COLUMNS), side(rows.max(1)))
    }

    /// Paints the cores row by row from the top left, then the GPUs on rows of their own.
    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let gpu_top = rows(self.cores.len());
        let cells = self
            .cores
            .iter()
            .enumerate()
            .map(|(i, color)| (i, 0, color));
        let gpus = self
            .gpus
            .iter()
            .enumerate()
            .map(|(i, color)| (i, gpu_top, color));
        for (index, top, color) in cells.chain(gpus) {
            let (row, column) = (top + index / COLUMNS, index % COLUMNS);
            let origin = bounds.origin + point(px(offset(column)), px(offset(row)));
            window.paint_quad(fill(Bounds::new(origin, size(px(CELL), px(CELL))), *color));
        }
    }
}

/// How far the `count`th cell starts from the first.
fn offset(count: usize) -> f32 {
    f32::from(u16::try_from(count).unwrap_or(u16::MAX)) * (CELL + GAP)
}

/// Rows that `count` cells fill.
fn rows(count: usize) -> usize {
    count.div_ceil(COLUMNS)
}
