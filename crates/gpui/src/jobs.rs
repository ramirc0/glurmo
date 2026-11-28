//! The job list: running groups, then pending ones, a row each.

use glurmo_model::Cluster;
use glurmo_model::highlight::{Highlight, Members};
use glurmo_model::jobs::{Order, Phase, Search, job_groups};
use glurmo_model::units::{gigabytes, since, thousands};
use gpui::{Div, IntoElement, SharedString, Stateful, div, prelude::*, px};

use crate::colors::Colors;

/// A column: its heading, its width (`None` takes the rest), and the order a click on it picks.
pub struct Column {
    /// The heading.
    pub title: &'static str,
    /// The width in pixels, or `None` to take what is left.
    pub width: Option<f32>,
    /// The order a click on the heading picks, if any.
    pub order: Option<Order>,
    /// Whether numbers align right.
    pub numeric: bool,
}

/// The columns, left to right.
pub const COLUMNS: [Column; 8] = [
    column("user", Some(150.), Some(Order::User), false),
    column("job", Some(130.), None, false),
    column("name", Some(190.), None, false),
    column("cpus", Some(60.), Some(Order::Cpus), true),
    column("gpus", Some(50.), Some(Order::Gpus), true),
    column("mem", Some(70.), Some(Order::Memory), true),
    column("for", Some(70.), Some(Order::Time), true),
    column("where / why", None, None, false),
];

const fn column(
    title: &'static str,
    width: Option<f32>,
    order: Option<Order>,
    numeric: bool,
) -> Column {
    Column {
        title,
        width,
        order,
        numeric,
    }
}

/// One group of jobs, its cells already written out.
#[derive(Clone, Debug)]
pub struct Row {
    cells: [SharedString; 8],
    running: bool,
    members: Members,
}

/// The rows of `cluster`'s jobs, in `order` within each phase.
pub fn rows(cluster: &Cluster, order: Order) -> Vec<Row> {
    let at = cluster.at.unwrap_or_default();
    let dash = || SharedString::from("–");
    job_groups(cluster, &Search::default(), order)
        .iter()
        .map(|group| {
            let first = group.first();
            Row {
                cells: [
                    cluster.display_name(&group.key.login).to_owned().into(),
                    group.label().into(),
                    if first.name.is_empty() {
                        dash()
                    } else {
                        first.name.clone().into()
                    },
                    thousands(group.cpus()).into(),
                    thousands(group.gpus()).into(),
                    group.mem_mb().map_or_else(dash, |mb| gigabytes(mb).into()),
                    group
                        .since()
                        .map_or_else(dash, |then| since(then, at).into()),
                    group.place().into(),
                ],
                running: group.key.phase == Phase::Running,
                members: Members::of(group),
            }
        })
        .collect()
}

/// `content` laid into `column`'s width.
pub fn cell(column: &Column, content: impl IntoElement) -> impl IntoElement {
    let cell = div()
        .px_1p5()
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis();
    let cell = match column.width {
        Some(width) => cell.flex_none().w(px(width)),
        None => cell.flex_1().min_w_0(),
    };
    if column.numeric {
        cell.flex().justify_end().child(content)
    } else {
        cell.child(content)
    }
}

impl Row {
    /// The jobs the row stands for, and their nodes.
    pub fn members(&self) -> &Members {
        &self.members
    }

    /// Whether the row lights up under `highlight`.
    pub fn lit_by(&self, highlight: Option<&Highlight>) -> bool {
        self.members.lit_by(highlight)
    }

    /// The row as one line, striped by `index`, on the hover color while `lit`.
    pub fn render(&self, index: usize, colors: &Colors, lit: bool) -> Stateful<Div> {
        let text = if self.running {
            colors.text
        } else {
            colors.muted
        };
        div()
            .id(index)
            .flex()
            .w_full()
            .h(px(24.))
            .items_center()
            .text_color(text)
            .when(index % 2 == 1, |row| row.bg(colors.surface))
            .when(lit, |row| row.bg(colors.overlay))
            .children(
                COLUMNS
                    .iter()
                    .zip(&self.cells)
                    .map(|(column, text)| cell(column, text.clone())),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;

    #[test]
    fn running_groups_come_first_in_the_order_picked() {
        let cluster = fixtures::busy().cluster;
        let rows = rows(&cluster, Order::Cpus);
        let running = rows.iter().take_while(|row| row.running).count();
        assert!(running > 0 && running < rows.len());
        assert!(rows[running..].iter().all(|row| !row.running));
        let cpus = |row: &Row| row.cells[3].replace(',', "").parse::<u64>().unwrap();
        assert!(
            rows[..running]
                .windows(2)
                .all(|pair| cpus(&pair[0]) >= cpus(&pair[1]))
        );
        let by_user = super::rows(&cluster, Order::User);
        assert!(
            by_user[..running]
                .windows(2)
                .all(|pair| pair[0].cells[0] <= pair[1].cells[0])
        );
    }
}
