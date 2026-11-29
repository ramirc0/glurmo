//! The job list: running groups, then pending ones. A group of more than one job opens on a click to
//! list its jobs.

use std::collections::BTreeSet;

use glurmo_model::highlight::{Highlight, Members};
use glurmo_model::jobs::{GroupKey, JobGroup, Order, Phase, Search, job_groups};
use glurmo_model::palette::{Coloring, JobColor};
use glurmo_model::theme::Theme;
use glurmo_model::units::{count, gigabytes, since, span, thousands};
use glurmo_model::{Cluster, Login};
use gpui::{
    AnyElement, Canvas, Div, IntoElement, PathBuilder, Pixels, Rgba, SharedString, canvas, div,
    point, prelude::*, px,
};

use crate::clock::clock;
use crate::colors::{Colors, painted};

/// The most jobs an open group lists.
const OPEN_ROWS: usize = 100;

/// The height of a row.
pub const ROW: Pixels = px(20.);

/// The room before a user's name: the arrow of a group, then the job's state.
const MARKS: Pixels = px(31.);

/// How far an open group's jobs sit in from it.
const INDENT: Pixels = px(12.);

/// The space before each column but the first.
const SPACE: Pixels = px(10.);

/// A column of the list.
pub struct Column {
    /// The heading.
    pub title: &'static str,
    /// The order a click on the heading picks, if any.
    pub order: Option<Order>,
    numeric: bool,
    /// Shown only while the list is wide.
    wide_only: bool,
    /// The most characters it shows, in a narrow list and in a wide one.
    most: Option<[usize; 2]>,
}

const fn column(title: &'static str, order: Option<Order>, numeric: bool) -> Column {
    Column {
        title,
        order,
        numeric,
        wide_only: false,
        most: None,
    }
}

/// The columns, left to right. The last takes whatever room is left.
pub const COLUMNS: [Column; 11] = [
    column("user", Some(Order::User), false),
    column("job", None, false),
    Column {
        most: Some([22, 44]),
        ..column("name", None, false)
    },
    column("partition", None, false),
    column("cpus", Some(Order::Cpus), true),
    column("gpus", Some(Order::Gpus), true),
    column("mem", Some(Order::Memory), true),
    column("time", Some(Order::Time), true),
    Column {
        wide_only: true,
        ..column("left", None, true)
    },
    Column {
        wide_only: true,
        ..column("submitted", None, true)
    },
    column("where / why", None, false),
];

const USER: usize = 0;
const JOB: usize = 1;
const GPUS: usize = 5;
const WHERE: usize = 10;

/// What the list shows: the jobs it lets through, their order, and which groups are open.
#[derive(Debug, Default)]
pub struct Picks {
    /// Words that must each appear in a job, as [`Search::text`] reads them.
    pub text: String,
    /// Only this phase, or both.
    pub phase: Option<Phase>,
    /// Only the jobs of [`Picks::me`].
    pub mine: bool,
    /// Who the user is, if the command line named them.
    pub me: Option<Login>,
    /// Only jobs that hold or ask for GPUs.
    pub gpus: bool,
    /// The order within each phase.
    pub order: Order,
    /// The groups that list their jobs.
    pub open: BTreeSet<GroupKey>,
}

/// A line of the list.
#[derive(Clone, Debug)]
pub enum Line {
    /// A group, a lone job, or one job of an open group.
    Row(Box<Row>),
    /// How many jobs of an open group go unlisted.
    More(usize),
}

/// A row's place in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A group of one job.
    Lone,
    /// A group of more than one, which opens and closes on a click.
    Group {
        /// Whether it lists its jobs.
        open: bool,
    },
    /// One job of an open group.
    Child,
}

/// A row of jobs, its cells already written out.
#[derive(Clone, Debug)]
pub struct Row {
    /// Its place in the list.
    pub kind: Kind,
    /// The group it belongs to.
    pub key: GroupKey,
    members: Members,
    tasks: u64,
    color: Rgba,
    full_name: SharedString,
    cells: [SharedString; 11],
}

/// The list's lines, with what sizes its columns and its title.
#[derive(Debug, Default)]
pub struct Listing {
    /// The lines, top to bottom.
    pub lines: Vec<Line>,
    /// The widest cell of each column, in characters.
    chars: [usize; 11],
    /// The longest full name, in characters.
    full_chars: usize,
    /// The tasks of the groups listed, running then pending.
    tasks: [u64; 2],
}

impl Listing {
    /// The lines of `cluster`'s jobs as `picks` asks, with colors from `coloring` and `theme`.
    pub fn of(cluster: &Cluster, picks: &Picks, theme: &Theme, coloring: &Coloring) -> Self {
        let row = |group: &JobGroup, kind| {
            Line::Row(Box::new(Row::of(cluster, group, kind, theme, coloring)))
        };
        let mut lines = Vec::new();
        let search = Search {
            text: &picks.text,
            phase: picks.phase,
            login: picks.me.as_ref().filter(|_| picks.mine),
            gpus: picks.gpus,
        };
        for group in job_groups(cluster, &search, picks.order) {
            if group.attempts.len() == 1 {
                lines.push(row(&group, Kind::Lone));
                continue;
            }
            let open = picks.open.contains(&group.key);
            lines.push(row(&group, Kind::Group { open }));
            if !open {
                continue;
            }
            for attempt in group.attempts.iter().take(OPEN_ROWS) {
                let one = JobGroup {
                    key: group.key.clone(),
                    attempts: vec![*attempt],
                };
                lines.push(row(&one, Kind::Child));
            }
            if group.attempts.len() > OPEN_ROWS {
                lines.push(Line::More(group.attempts.len() - OPEN_ROWS));
            }
        }
        let mut chars = COLUMNS.map(|column| {
            let arrow = if column.order.is_some() { 2 } else { 0 };
            column.title.chars().count() + arrow
        });
        let (mut full_chars, mut tasks) = (0, [0, 0]);
        for row in rows(&lines) {
            for (index, cell) in row.cells.iter().enumerate() {
                let badge = if index == JOB && matches!(row.kind, Kind::Group { .. }) {
                    thousands(row.tasks).len() + 3
                } else {
                    0
                };
                chars[index] = chars[index].max(cell.chars().count() + badge);
            }
            full_chars = full_chars.max(row.full_name.chars().count());
            if row.kind != Kind::Child {
                tasks[usize::from(row.key.phase == Phase::Pending)] += row.tasks;
            }
        }
        Self {
            lines,
            chars,
            full_chars,
            tasks,
        }
    }

    /// The index of the first row that lights up under `highlight`.
    pub fn first_lit(&self, highlight: Option<&Highlight>) -> Option<usize> {
        self.lines
            .iter()
            .position(|line| matches!(line, Line::Row(row) if row.lit_by(highlight)))
    }

    /// The running and pending tasks of the groups listed, as the title shows them.
    pub fn counts(&self) -> String {
        let [running, pending] = self.tasks;
        format!(
            "{} running · {} pending",
            thousands(running),
            thousands(pending)
        )
    }

    /// The columns' widths for a list `wide` or not, with characters `ch` wide.
    pub fn table(&self, wide: bool, ch: Pixels) -> Table {
        let widths = std::array::from_fn(|index| {
            let column = &COLUMNS[index];
            if index == WHERE || (column.wide_only && !wide) {
                return None;
            }
            let chars = if index == USER && wide {
                self.full_chars.max(self.chars[index])
            } else {
                self.chars[index]
            };
            let most = column
                .most
                .map_or(usize::MAX, |most| most[usize::from(wide)]);
            #[expect(clippy::cast_precision_loss, reason = "a few dozen characters")]
            let text = ch * chars.min(most) as f32;
            let marks = if index == USER {
                MARKS + INDENT
            } else {
                px(0.)
            };
            Some(text + marks)
        });
        let room = |index: usize| if index > 0 { SPACE } else { px(0.) };
        let fixed = widths
            .iter()
            .enumerate()
            .filter_map(|(index, width)| Some((*width)? + room(index)))
            .fold(px(0.), |total, width| total + width);
        #[expect(clippy::cast_precision_loss, reason = "a few characters")]
        let place = ch * COLUMNS[WHERE].title.chars().count() as f32;
        Table {
            widths,
            wide,
            width: fixed + SPACE + place,
        }
    }
}

/// The rows among `lines`.
fn rows(lines: &[Line]) -> impl Iterator<Item = &Row> {
    lines.iter().filter_map(|line| match line {
        Line::Row(row) => Some(&**row),
        Line::More(_) => None,
    })
}

/// The columns' widths in one frame.
pub struct Table {
    widths: [Option<Pixels>; 11],
    wide: bool,
    /// The narrowest the rows go before the list scrolls sideways: every column but the last, and
    /// the last as wide as its heading.
    pub width: Pixels,
}

impl Table {
    /// `content` laid into the column at `index`, or `None` when the list is too narrow to show it.
    pub fn cell(&self, index: usize, content: impl IntoElement) -> Option<Div> {
        let column = &COLUMNS[index];
        if column.wide_only && !self.wide {
            return None;
        }
        let cell = div()
            .flex()
            .items_center()
            .whitespace_nowrap()
            .overflow_hidden()
            .when(index > 0, |cell| cell.pl(SPACE))
            .when(column.numeric, Styled::justify_end);
        let cell = match self.widths[index] {
            Some(width) => cell
                .flex_none()
                .w(width + if index > 0 { SPACE } else { px(0.) }),
            None => cell.flex_1().min_w_0(),
        };
        Some(cell.child(content))
    }

    /// The headings with their column indices, the picked order's marked, the user heading set in past the arrows.
    pub fn headings(&self, order: Order, colors: &Colors) -> Vec<(usize, Div)> {
        COLUMNS
            .iter()
            .enumerate()
            .filter_map(|(index, column)| {
                let picked = column.order == Some(order);
                let heading = div()
                    .flex()
                    .when(index == USER, |heading| heading.pl(px(15.)))
                    .child(column.title)
                    .when(picked, |heading| {
                        heading.child(arrow(Pointing::Down, colors.subtle).w(px(10.)).ml(px(5.)))
                    });
                Some((index, self.cell(index, heading)?))
            })
            .collect()
    }
}

impl Row {
    fn of(
        cluster: &Cluster,
        group: &JobGroup,
        kind: Kind,
        theme: &Theme,
        coloring: &Coloring,
    ) -> Self {
        let first = group.first();
        let at = cluster.at.unwrap_or_default();
        let dash = || SharedString::from("–");
        let color = match coloring.job(first, at) {
            JobColor::Cores(color) => painted(theme, coloring, color),
            JobColor::Plain => crate::colors::rgba(&theme.ui.subtle),
        };
        Self {
            kind,
            key: group.key.clone(),
            members: Members::of(group),
            tasks: group.tasks(),
            color,
            full_name: cluster.display_name(&group.key.login).to_owned().into(),
            cells: [
                group.key.login.0.clone().into(),
                group.label().into(),
                if first.name.is_empty() {
                    dash()
                } else {
                    first.name.clone().into()
                },
                group.key.partitions.clone().into(),
                thousands(group.cpus()).into(),
                count(group.gpus()).into(),
                group.mem_mb().map_or_else(dash, |mb| gigabytes(mb).into()),
                group
                    .since()
                    .map_or_else(dash, |then| since(then, at).into()),
                group.left_s(at).map_or_else(dash, |left| span(left).into()),
                group
                    .submitted()
                    .map_or_else(SharedString::default, |submit| clock(submit).into()),
                group.place().into(),
            ],
        }
    }

    /// The jobs the row stands for, and their nodes.
    pub fn members(&self) -> &Members {
        &self.members
    }

    /// Whether the row lights up under `highlight`.
    pub fn lit_by(&self, highlight: Option<&Highlight>) -> bool {
        self.members.lit_by(highlight)
    }

    /// The user's cell: the group's arrow, the job's state in its color, filled while it runs, and
    /// the login, or the full name in a `wide` list.
    fn user(&self, wide: bool, colors: &Colors) -> Div {
        let running = self.key.phase == Phase::Running;
        let pointing = match self.kind {
            Kind::Group { open: true } => Some(Pointing::Down),
            Kind::Group { open: false } => Some(Pointing::Right),
            Kind::Lone | Kind::Child => None,
        };
        let state = div()
            .flex_none()
            .size(px(10.))
            .mr(px(6.))
            .rounded(px(2.))
            .map(|state| {
                if running {
                    state.bg(self.color)
                } else {
                    state.border(px(1.5)).border_color(self.color)
                }
            });
        let name = if wide {
            &self.full_name
        } else {
            &self.cells[USER]
        };
        div()
            .flex()
            .items_center()
            .min_w_0()
            .when(self.kind == Kind::Child, |user| user.pl(INDENT))
            .child(
                div()
                    .flex_none()
                    .w(px(15.))
                    .h_full()
                    .children(pointing.map(|pointing| arrow(pointing, colors.muted).size_full())),
            )
            .child(state)
            .child(text(name.clone()))
    }

    /// The row's cells in `table`.
    pub fn cells(&self, table: &Table, colors: &Colors) -> Vec<AnyElement> {
        (0..COLUMNS.len())
            .filter_map(|index| {
                let content = match index {
                    USER => self.user(table.wide, colors).into_any_element(),
                    JOB => div()
                        .flex()
                        .min_w_0()
                        .text_color(colors.subtle)
                        .child(text(self.cells[JOB].clone()))
                        .when(matches!(self.kind, Kind::Group { .. }), |job| {
                            job.child(
                                div()
                                    .flex_none()
                                    .ml(px(6.))
                                    .px(px(5.))
                                    .rounded(px(4.))
                                    .bg(colors.overlay)
                                    .text_color(colors.text)
                                    .child(thousands(self.tasks)),
                            )
                        })
                        .into_any_element(),
                    GPUS if self.cells[GPUS] == "–" => div()
                        .text_color(colors.muted)
                        .child(self.cells[GPUS].clone())
                        .into_any_element(),
                    WHERE => div()
                        .min_w_0()
                        .text_color(colors.subtle)
                        .child(text(self.cells[WHERE].clone()))
                        .into_any_element(),
                    _ => text(self.cells[index].clone()).into_any_element(),
                };
                Some(table.cell(index, content)?.into_any_element())
            })
            .collect()
    }
}

/// Where an arrow points.
#[derive(Clone, Copy)]
enum Pointing {
    Right,
    Down,
}

/// A small triangle in `color`, in the middle of the left of its bounds, as a closed group's arrow or an
/// open one's. Commit Mono has no small triangles.
fn arrow(pointing: Pointing, color: Rgba) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let (long, short) = (px(6.), px(5.));
            let (w, h) = match pointing {
                Pointing::Right => (short, long),
                Pointing::Down => (long, short),
            };
            let corner = point(bounds.left() + px(2.), bounds.center().y - h / 2.);
            let mut path = PathBuilder::fill();
            path.move_to(corner);
            match pointing {
                Pointing::Right => {
                    path.line_to(corner + point(w, h / 2.));
                    path.line_to(corner + point(px(0.), h));
                }
                Pointing::Down => {
                    path.line_to(corner + point(w, px(0.)));
                    path.line_to(corner + point(w / 2., h));
                }
            }
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
}

/// `content`, cut short with an ellipsis where its column is too narrow.
fn text(content: SharedString) -> Div {
    div()
        .min_w_0()
        .overflow_hidden()
        .text_ellipsis()
        .child(content)
}

#[cfg(test)]
mod tests {
    use glurmo_model::palette::Palette;

    use super::*;
    use crate::fixtures;

    fn listing(picks: &Picks) -> Listing {
        let (cluster, theme) = (
            fixtures::busy().cluster,
            fixtures::themes()["miami"].clone(),
        );
        let coloring = Palette::of_theme(&theme).coloring(&cluster, &cluster.occupancy());
        Listing::of(&cluster, picks, &theme, &coloring)
    }

    fn rows(listing: &Listing) -> Vec<&Row> {
        super::rows(&listing.lines).collect()
    }

    #[test]
    fn running_groups_come_first_in_the_order_picked() {
        let by_cpus = listing(&Picks::default());
        let rows = rows(&by_cpus);
        let running = rows
            .iter()
            .take_while(|row| row.key.phase == Phase::Running)
            .count();
        assert!(running > 0 && running < rows.len());
        assert!(
            rows[running..]
                .iter()
                .all(|row| row.key.phase == Phase::Pending)
        );
        let cpus = |row: &Row| row.cells[4].replace(',', "").parse::<u64>().unwrap();
        assert!(
            rows[..running]
                .windows(2)
                .all(|pair| cpus(pair[0]) >= cpus(pair[1]))
        );
        let by_user = listing(&Picks {
            order: Order::User,
            ..Picks::default()
        });
        let rows = self::rows(&by_user);
        assert!(
            rows[..running]
                .windows(2)
                .all(|pair| pair[0].cells[USER] <= pair[1].cells[USER])
        );
    }

    #[test]
    fn an_open_group_lists_its_jobs_under_it() {
        let closed = listing(&Picks::default());
        let (index, group) = closed
            .lines
            .iter()
            .enumerate()
            .find_map(|(index, line)| match line {
                Line::Row(row) if row.kind == (Kind::Group { open: false }) => Some((index, row)),
                _ => None,
            })
            .expect("a group");
        let open = listing(&Picks {
            open: BTreeSet::from([group.key.clone()]),
            ..Picks::default()
        });
        let jobs = open.lines[index + 1..]
            .iter()
            .take_while(|line| matches!(line, Line::Row(row) if row.kind == Kind::Child))
            .count();
        let held = group.members().keys.len();
        assert_eq!(jobs, held.min(OPEN_ROWS));
        let more = usize::from(held > OPEN_ROWS);
        assert!(
            more == 0
                || matches!(open.lines[index + 1 + jobs], Line::More(n) if n == held - OPEN_ROWS)
        );
        assert_eq!(open.lines.len(), closed.lines.len() + jobs + more);
        assert_eq!(
            open.counts(),
            closed.counts(),
            "an open group adds no tasks"
        );
    }

    #[test]
    fn the_picks_narrow_the_list_and_its_counts() {
        let all = listing(&Picks::default());
        let pending = listing(&Picks {
            phase: Some(Phase::Pending),
            ..Picks::default()
        });
        assert!(
            rows(&pending)
                .iter()
                .all(|row| row.key.phase == Phase::Pending)
        );
        assert_eq!(pending.tasks, [0, all.tasks[1]]);
        let gpus = listing(&Picks {
            gpus: true,
            ..Picks::default()
        });
        assert!(!rows(&gpus).is_empty() && rows(&gpus).len() < rows(&all).len());
        let wren = listing(&Picks {
            text: "WREN long".to_owned(),
            ..Picks::default()
        });
        let wren = rows(&wren);
        assert_eq!(wren.len(), 1, "one of wren's two jobs is in long");
        assert_eq!(wren[0].cells[USER], "wren");
        let me = Some(Login("wren".to_owned()));
        let mine = listing(&Picks {
            mine: true,
            me: me.clone(),
            ..Picks::default()
        });
        assert_eq!(rows(&mine).len(), 2, "wren has two jobs");
        assert!(rows(&mine).iter().all(|row| row.cells[USER] == "wren"));
        let not_mine = listing(&Picks {
            me,
            ..Picks::default()
        });
        assert_eq!(rows(&not_mine).len(), rows(&all).len());
    }
}
