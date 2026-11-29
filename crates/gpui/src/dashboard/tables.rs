//! The panels drawn as tables: users, groups, the queue, partitions, nodes, the ticker and your jobs.
//! Hovering a row lights its cores in the tiles.

use glurmo_model::highlight::Highlight;
use glurmo_model::layout::QueueBy;
use glurmo_model::palette::Coloring;
use glurmo_model::summary::{self, Holding};
use glurmo_model::theme::Color;
use glurmo_model::units::{percent, since, span, thousands};
use glurmo_model::{Attempt, JobState, Login, NodeState, PartitionName};
use gpui::{
    AnyElement, Context, Div, FontWeight, Pixels, Rgba, Window, div, font, prelude::*, px, relative,
};

use super::{Dashboard, LINE, heading, panel};
use crate::clock::local;
use crate::colors::{Colors, painted};

/// The size of a table's text.
const TEXT: f32 = 12.5;

/// The space before each column but the first.
const SPACE: Pixels = px(10.);

/// How a column is sized and aligned.
#[derive(Clone, Copy)]
enum Width {
    /// As wide as its widest cell, aligned right.
    Number,
    /// As wide as its widest cell, up to this many characters, aligned left.
    Text(usize),
    /// What the other columns leave, aligned left.
    Rest,
    /// This wide.
    Fixed(Pixels),
}

/// A column: its heading and how it is sized.
#[derive(Clone, Copy)]
struct Column {
    title: &'static str,
    width: Width,
}

const fn number(title: &'static str) -> Column {
    Column {
        title,
        width: Width::Number,
    }
}

const fn text(title: &'static str) -> Column {
    Column {
        title,
        width: Width::Text(usize::MAX),
    }
}

const fn rest(title: &'static str) -> Column {
    Column {
        title,
        width: Width::Rest,
    }
}

/// A reason, cut short as the web view cuts it.
const WHY: Column = Column {
    title: "why",
    width: Width::Text(18),
};

const SWATCH: Column = Column {
    title: "",
    width: Width::Fixed(px(10.)),
};

const SHARE: Column = Column {
    title: "share",
    width: Width::Fixed(px(90.)),
};

/// What a cell holds.
enum Cell {
    /// Text in the row's color, or in its own.
    Text(String, Option<Rgba>),
    /// The user's own name, marked as theirs.
    Yours(String),
    /// A square of color, or nothing under a palette that names no owners.
    Swatch(Option<Rgba>),
    /// A bar filled to a share between 0 and 1.
    Bar(f32, Rgba),
}

impl Cell {
    fn plain(text: impl Into<String>) -> Self {
        Self::Text(text.into(), None)
    }

    /// How many characters wide its text is.
    fn chars(&self) -> usize {
        match self {
            Self::Text(text, _) | Self::Yours(text) => text.chars().count(),
            Self::Swatch(_) | Self::Bar(..) => 0,
        }
    }

    fn view(self, colors: &Colors) -> Div {
        match self {
            Self::Text(text, color) => div().when_some(color, Styled::text_color).child(text),
            Self::Yours(name) => div().flex().items_center().gap(px(6.)).child(name).child(
                div()
                    .px(px(4.))
                    .h(px(14.))
                    .rounded(px(3.))
                    .bg(colors.drain)
                    .text_color(colors.base)
                    .font_family(colors.sans.clone())
                    .text_size(px(10.))
                    .line_height(px(14.))
                    .font_weight(FontWeight::BOLD)
                    .child("YOU"),
            ),
            Self::Swatch(color) => div()
                .size(px(10.))
                .rounded(px(2.))
                .when_some(color, Styled::bg),
            Self::Bar(share, fill) => div()
                .w_full()
                .h(px(4.))
                .rounded(px(2.))
                .bg(colors.overlay)
                .overflow_hidden()
                .child(div().h_full().w(relative(share)).bg(fill)),
        }
    }
}

/// Each column's width, with characters `ch` wide, or `None` for the one that takes the rest.
fn fit(columns: &[Column], rows: &[Row], ch: Pixels) -> Vec<Option<Pixels>> {
    let widest = |index: usize| {
        let cells = rows.iter().filter_map(|row| row.cells.get(index));
        let chars = cells.map(Cell::chars).max().unwrap_or(0);
        chars.max(columns[index].title.chars().count())
    };
    #[expect(clippy::cast_precision_loss, reason = "a few characters")]
    let span = |chars: usize| ch * chars as f32;
    columns
        .iter()
        .enumerate()
        .map(|(index, column)| match column.width {
            Width::Number => Some(span(widest(index))),
            Width::Text(most) => Some(span(widest(index).min(most))),
            Width::Rest => None,
            Width::Fixed(width) => Some(width),
        })
        .collect()
}

/// A row: its cells, what hovering it lights, and whether it reads faint.
struct Row {
    cells: Vec<Cell>,
    lights: Option<Highlight>,
    faint: bool,
}

impl Row {
    fn lighting(lit: Highlight, cells: Vec<Cell>) -> Self {
        Self {
            cells,
            lights: Some(lit),
            faint: false,
        }
    }

    fn plain(cells: Vec<Cell>) -> Self {
        Self {
            cells,
            lights: None,
            faint: false,
        }
    }
}

impl Dashboard {
    /// One row per user, most cores first, and a row for cores the scheduler hides.
    pub(super) fn users(&self, colors: &Colors, window: &Window, cx: &mut Context<Self>) -> Div {
        let holdings = summary::holdings(&self.cluster, &self.occupancy);
        let capacity = summary::cores(&self.cluster, &self.occupancy).total;
        let count = holdings.users.len();
        let mut rows: Vec<Row> = holdings
            .users
            .into_iter()
            .map(|(login, held)| {
                let color = self.owner_color(|coloring| coloring.user(login));
                let name = self.cluster.display_name(login).to_owned();
                let name = if self.picks.me.as_ref() == Some(login) {
                    Cell::Yours(name)
                } else {
                    Cell::plain(name)
                };
                let mut cells = vec![Cell::Swatch(color), name];
                cells.extend(holding(held));
                cells.push(Cell::Bar(
                    share(held, capacity),
                    color.unwrap_or(colors.subtle),
                ));
                Row::lighting(Highlight::User(login.clone()), cells)
            })
            .collect();
        let hidden = holdings.hidden;
        if hidden.cores + hidden.gpus > 0 {
            let cells = vec![
                Cell::Swatch(Some(colors.muted)),
                Cell::plain("hidden"),
                Cell::plain(thousands(hidden.cores)),
                Cell::plain(hidden.gpus.to_string()),
            ];
            rows.push(Row {
                faint: true,
                ..Row::plain(cells)
            });
        }
        let columns = [
            SWATCH,
            rest("user"),
            number("cores"),
            number("gpus"),
            number("jobs"),
            number("pend"),
            SHARE,
        ];
        panel(colors)
            .debug_selector(|| "Users".to_owned())
            .child(heading("users", Some(format!("{count} users")), colors))
            .child(self.tabulate("users", &columns, rows, colors, window, cx))
    }

    /// One row per user group, most cores first. A user in two groups counts in both.
    pub(super) fn groups(&self, colors: &Colors, window: &Window, cx: &mut Context<Self>) -> Div {
        let capacity = summary::cores(&self.cluster, &self.occupancy).total;
        let groups = summary::group_holdings(&self.cluster, &self.occupancy);
        let count = groups.len();
        let rows = groups
            .into_iter()
            .map(|group| {
                let color = self.owner_color(|coloring| coloring.group(group.name));
                let mut cells = vec![
                    Cell::Swatch(color),
                    Cell::plain(group.name.0.clone()),
                    Cell::plain(thousands(group.users)),
                ];
                cells.extend(holding(group.held));
                cells.push(Cell::Bar(
                    share(group.held, capacity),
                    color.unwrap_or(colors.subtle),
                ));
                Row::lighting(Highlight::Group(group.name.clone()), cells)
            })
            .collect();
        let columns = [
            SWATCH,
            rest("group"),
            number("users"),
            number("cores"),
            number("gpus"),
            number("jobs"),
            number("pend"),
            SHARE,
        ];
        panel(colors)
            .debug_selector(|| "Groups".to_owned())
            .child(heading("groups", Some(format!("{count} groups")), colors))
            .child(self.tabulate("groups", &columns, rows, colors, window, cx))
    }

    /// One row per partition or user, most tasks first, with the longest wait and the commonest
    /// reason.
    pub(super) fn queue(
        &self,
        by: QueueBy,
        colors: &Colors,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let at = self.cluster.at.unwrap_or_default();
        let waiting = summary::waiting(self.cluster.queue.values(), by);
        let tasks: u64 = waiting.iter().map(|row| row.tasks).sum();
        let rows = waiting
            .into_iter()
            .map(|row| {
                let key = row.key.to_owned();
                let (name, lit) = match by {
                    QueueBy::Partition => (
                        Cell::plain(key.clone()),
                        Highlight::Partition(PartitionName(key)),
                    ),
                    QueueBy::Login => {
                        let login = Login(key.clone());
                        let color = self.owner_color(|coloring| coloring.user(&login));
                        let name = Cell::Text(key, Some(color.unwrap_or(colors.subtle)));
                        (name, Highlight::User(login))
                    }
                };
                let wait = row
                    .oldest
                    .map_or_else(String::new, |oldest| since(oldest, at));
                let cells = vec![
                    name,
                    Cell::plain(thousands(row.jobs)),
                    Cell::plain(thousands(row.tasks)),
                    Cell::plain(thousands(row.cpus)),
                    Cell::plain(thousands(row.gpus)),
                    Cell::plain(wait),
                    Cell::Text(row.reason.to_owned(), Some(colors.subtle)),
                ];
                Row::lighting(lit, cells)
            })
            .collect();
        let first = match by {
            QueueBy::Partition => "partition",
            QueueBy::Login => "user",
        };
        let columns = [
            rest(first),
            number("jobs"),
            number("tasks"),
            number("cpus"),
            number("gpus"),
            number("wait"),
            WHY,
        ];
        panel(colors)
            .debug_selector(|| "Queue".to_owned())
            .child(heading(
                "queue",
                Some(format!("{} tasks", thousands(tasks))),
                colors,
            ))
            .child(self.tabulate("queue", &columns, rows, colors, window, cx))
    }

    /// One row per partition, in the scheduler's order. The default partition is starred.
    pub(super) fn partitions(
        &self,
        colors: &Colors,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let rows = summary::partition_loads(&self.cluster, &self.occupancy)
            .into_iter()
            .map(|load| {
                let partition = load.partition;
                let star = if partition.default { "*" } else { "" };
                let limit = partition
                    .max_time_s
                    .map_or_else(|| "none".to_owned(), |limit| span(limit.cast_signed()));
                let free_gpus = if load.free_gpus > 0 {
                    load.free_gpus.to_string()
                } else {
                    String::new()
                };
                let cells = vec![
                    Cell::plain(format!("{}{star}", partition.name.0)),
                    Cell::plain(limit),
                    Cell::plain(thousands(load.running)),
                    Cell::plain(thousands(load.pending)),
                    Cell::plain(thousands(load.free_cores)),
                    Cell::plain(free_gpus),
                ];
                Row::lighting(Highlight::Partition(partition.name.clone()), cells)
            })
            .collect();
        let columns = [
            rest("partition"),
            number("limit"),
            number("run"),
            number("pend"),
            number("free cores"),
            number("free gpus"),
        ];
        panel(colors)
            .debug_selector(|| "Partitions".to_owned())
            .child(heading("partitions", None, colors))
            .child(self.tabulate("partitions", &columns, rows, colors, window, cx))
    }

    /// How many nodes are in each state, then each node that cannot take jobs and why.
    pub(super) fn nodes(&self, colors: &Colors, window: &Window, cx: &mut Context<Self>) -> Div {
        let nodes = &self.cluster.nodes;
        let count = |wanted: NodeState| {
            let fine = nodes.iter().filter(|node| node.trouble().is_none());
            fine.filter(|node| node.state == wanted).count()
        };
        let rows: Vec<Row> = nodes
            .iter()
            .filter_map(|node| Some((node, node.trouble()?)))
            .map(|(node, word)| {
                let drain = matches!(word, "draining" | "drained");
                let cells = vec![
                    Cell::plain(node.name.0.clone()),
                    Cell::Text(
                        word.to_owned(),
                        Some(if drain { colors.drain } else { colors.down }),
                    ),
                    Cell::Text(node.reason.clone().unwrap_or_default(), Some(colors.subtle)),
                ];
                Row::lighting(Highlight::Node(node.name.clone()), cells)
            })
            .collect();
        let tally = |value: usize, color: Rgba, label: &'static str| {
            div()
                .flex()
                .child(div().text_color(color).child(value.to_string()))
                .child(label)
        };
        let counts = div()
            .flex()
            .flex_none()
            .gap(px(6.))
            .mb(px(4.))
            .font_family(colors.mono.clone())
            .text_size(px(TEXT))
            .text_color(colors.muted)
            .child(tally(count(NodeState::Idle), colors.text, " idle"))
            .child(tally(count(NodeState::Mixed), colors.text, " mixed"))
            .child(tally(count(NodeState::Allocated), colors.text, " full"))
            .child(tally(rows.len(), colors.down, " out"));
        let columns = [text(""), text(""), rest("")];
        panel(colors)
            .debug_selector(|| "Nodes".to_owned())
            .child(heading("nodes", None, colors))
            .child(counts)
            .child(self.tabulate("nodes", &columns, rows, colors, window, cx))
    }

    /// Starts and ends as they happen, newest first. It shows no outcomes.
    pub(super) fn ticker(&self, colors: &Colors, window: &Window, cx: &mut Context<Self>) -> Div {
        let rows = self
            .ticker
            .iter()
            .take(60)
            .map(|tick| {
                let color = self.owner_color(|coloring| coloring.user(&tick.login));
                let gpus = if tick.gpus > 0 {
                    format!(" {} gpu", tick.gpus)
                } else {
                    String::new()
                };
                let partition = tick
                    .partition
                    .as_ref()
                    .map_or_else(String::new, |partition| partition.0.clone());
                let cells = vec![
                    Cell::plain(local(tick.at, "%H:%M:%S")),
                    Cell::plain(if tick.started { "▶ start" } else { "■ end" }),
                    Cell::Text(
                        self.cluster.display_name(&tick.login).to_owned(),
                        Some(color.unwrap_or(colors.subtle)),
                    ),
                    Cell::plain(format!("{} cpu{gpus}", tick.cpus)),
                    Cell::Text(partition, Some(colors.subtle)),
                ];
                Row {
                    faint: !tick.started,
                    ..Row::plain(cells)
                }
            })
            .collect();
        let columns = [number(""), text(""), text(""), number(""), rest("")];
        panel(colors)
            .debug_selector(|| "Ticker".to_owned())
            .child(heading("ticker", None, colors))
            .child(self.tabulate("ticker", &columns, rows, colors, window, cx))
    }

    /// The jobs of whoever `--me` names: running ones newest first, then pending ones.
    pub(super) fn mine(&self, colors: &Colors, window: &Window, cx: &mut Context<Self>) -> Div {
        let mine = panel(colors)
            .debug_selector(|| "Mine".to_owned())
            .child(heading("your jobs", None, colors));
        let Some(me) = &self.picks.me else {
            return mine.child(
                div()
                    .text_color(colors.muted)
                    .child("Start with --me LOGIN to list your jobs."),
            );
        };
        let at = self.cluster.at.unwrap_or_default();
        let mut running: Vec<&Attempt> = self
            .cluster
            .running
            .values()
            .map(|running| &running.attempt)
            .filter(|attempt| attempt.login == *me)
            .collect();
        running.sort_by_key(|attempt| std::cmp::Reverse(attempt.start));
        let running = running.into_iter().map(|attempt| {
            let time = attempt
                .start
                .map_or_else(String::new, |start| since(start, at));
            let nodes: Vec<&str> = attempt.nodes.iter().map(|node| node.0.as_str()).collect();
            let word = if attempt.state == JobState::Suspended {
                "susp"
            } else {
                "run"
            };
            job(attempt, word, time, nodes.join(","), colors)
        });
        let pending = self
            .cluster
            .queue
            .values()
            .filter(|attempt| attempt.login == *me)
            .map(|attempt| {
                let reason = attempt.reason.clone().unwrap_or_default();
                job(
                    attempt,
                    "pend",
                    since(attempt.key.submit, at),
                    reason,
                    colors,
                )
            });
        let rows = running.chain(pending).collect();
        let columns = [
            text(""),
            rest(""),
            text(""),
            number(""),
            number(""),
            text(""),
            number(""),
            WHY,
        ];
        mine.child(self.tabulate("mine", &columns, rows, colors, window, cx))
    }

    /// The color that `pick` takes from the palette, or `None` under a palette that names no owners.
    fn owner_color(&self, pick: impl Fn(&Coloring) -> Option<&Color>) -> Option<Rgba> {
        let (theme, coloring) = (self.theme.as_ref()?, self.coloring.as_ref()?);
        coloring
            .names_owners()
            .then(|| painted(theme, coloring, pick(coloring)))
    }

    /// `rows` under `columns`, which scroll down when they overflow. Headings show unless every
    /// title is empty.
    fn tabulate(
        &self,
        id: &'static str,
        columns: &[Column],
        rows: Vec<Row>,
        colors: &Colors,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let text = window.text_system();
        let mono = text.resolve_font(&font(colors.mono.clone()));
        let ch = text.ch_width(mono, px(TEXT)).unwrap_or(px(TEXT * 0.6));
        let widths = fit(columns, &rows, ch);
        let slot = |index: usize| {
            let column = columns[index];
            div()
                .when(index > 0, |slot| slot.pl(SPACE))
                .truncate()
                .when(matches!(column.width, Width::Number), Styled::text_right)
                .map(|slot| match widths[index] {
                    Some(width) => slot
                        .flex_none()
                        .w(width + if index > 0 { SPACE } else { px(0.) }),
                    None => slot.flex_1().min_w_0(),
                })
        };
        let headings = columns
            .iter()
            .any(|column| !column.title.is_empty())
            .then(|| {
                div()
                    .flex()
                    .flex_none()
                    .h(px(LINE))
                    .items_center()
                    .text_size(px(11.))
                    .font_weight(FontWeight::MEDIUM)
                    .italic()
                    .text_color(colors.muted)
                    .children(
                        (0..columns.len()).map(|index| slot(index).child(columns[index].title)),
                    )
            });
        let lines: Vec<AnyElement> = rows
            .into_iter()
            .enumerate()
            .map(|(index, row)| {
                let lit = row.lights.is_some() && row.lights == self.highlight;
                let cells = row
                    .cells
                    .into_iter()
                    .enumerate()
                    .map(|(column, cell)| slot(column).child(cell.view(colors)));
                let line = div()
                    .id((id, index))
                    .debug_selector(|| format!("{id} row {index}"))
                    .flex()
                    .flex_none()
                    .h(px(LINE))
                    .items_center()
                    .when(row.faint, |line| line.text_color(colors.muted))
                    .when(lit, |line| line.bg(colors.overlay))
                    .children(cells);
                match row.lights {
                    Some(lights) => line.on_hover(Self::lights_while_hovered(lights, cx)),
                    None => line,
                }
                .into_any_element()
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .font_family(colors.mono.clone())
            .text_size(px(TEXT))
            .children(headings)
            .child(
                div()
                    .id(id)
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(lines),
            )
    }
}

/// The cores, GPUs, jobs and tasks waiting of `held`.
fn holding(held: Holding) -> [Cell; 4] {
    [
        Cell::plain(thousands(held.cores)),
        Cell::plain(held.gpus.to_string()),
        Cell::plain(thousands(held.jobs)),
        Cell::plain(thousands(held.pending)),
    ]
}

/// The share of `capacity` that `held` holds, between 0 and 1. Any cores held show as at least 1%.
fn share(held: Holding, capacity: u64) -> f32 {
    if held.cores == 0 {
        return 0.;
    }
    #[expect(clippy::cast_precision_loss, reason = "a percentage")]
    let share = percent(held.cores, capacity).clamp(1, 100) as f32;
    share / 100.
}

/// A row of your jobs: its ID, name, partition, CPUs, GPUs, state, time and where it runs or why it
/// waits.
fn job(
    attempt: &Attempt,
    state: &'static str,
    time: String,
    place: String,
    colors: &Colors,
) -> Row {
    let limit = attempt.time_limit_s.map_or_else(String::new, |limit| {
        format!("/{}", span(limit.cast_signed()))
    });
    let partition = attempt
        .partitions
        .first()
        .map_or_else(String::new, |partition| partition.0.clone());
    Row::plain(vec![
        Cell::plain(attempt.printed_id()),
        Cell::plain(attempt.name.clone()),
        Cell::plain(partition),
        Cell::plain(attempt.cpus.to_string()),
        Cell::plain(attempt.gpus.to_string()),
        Cell::plain(state),
        Cell::plain(time + &limit),
        Cell::Text(place, Some(colors.subtle)),
    ])
}

#[cfg(test)]
mod tests {
    use glurmo_model::layout::{Layout, Pane};
    use glurmo_model::{Delta, Event, GroupName, UnixTime};
    use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, size};

    use super::*;
    use crate::dashboard::News;
    use crate::fixtures;

    /// The busy fixture showing `root` alone in a 1600 by 1000 window.
    fn showing(root: Pane, cx: &mut TestAppContext) -> (Entity<Dashboard>, &mut VisualTestContext) {
        let (view, cx) = cx.add_window_view(|_, cx| fixtures::dashboard(cx));
        cx.simulate_resize(size(px(1600.), px(1000.)));
        let layout = Layout {
            name: "jobs".to_owned(),
            root,
        };
        view.update(cx, |this, cx| {
            this.take_layouts([("jobs".to_owned(), layout)].into(), cx);
        });
        cx.run_until_parked();
        (view, cx)
    }

    fn rows(table: &str, cx: &mut VisualTestContext) -> usize {
        (0..usize::MAX)
            .take_while(|index| {
                let selector = format!("{table} row {index}").leak();
                cx.debug_bounds(selector).is_some()
            })
            .count()
    }

    #[gpui::test]
    fn hovering_a_user_lights_their_cores_and_the_row(cx: &mut TestAppContext) {
        let (view, cx) = showing(Pane::Users, cx);
        let row = cx.debug_bounds("users row 0").expect("a user");
        cx.simulate_mouse_move(row.center(), None, Modifiers::none());
        cx.run_until_parked();
        let top = view.read_with(cx, |this, _| {
            let holdings = summary::holdings(&this.cluster, &this.occupancy);
            holdings.users[0].0.clone()
        });
        view.read_with(cx, |this, _| {
            assert_eq!(this.highlight, Some(Highlight::User(top)));
        });
        cx.simulate_mouse_move(
            row.origin - gpui::point(px(5.), px(5.)),
            None,
            Modifiers::none(),
        );
        cx.run_until_parked();
        view.read_with(cx, |this, _| assert_eq!(this.highlight, None));
    }

    #[gpui::test]
    fn the_queue_lights_a_partition_or_a_user(cx: &mut TestAppContext) {
        for (by, lights_user) in [(QueueBy::Partition, false), (QueueBy::Login, true)] {
            let (view, cx) = showing(Pane::Queue { by }, cx);
            assert!(rows("queue", cx) > 0, "{by:?}");
            let row = cx.debug_bounds("queue row 0").expect("a row");
            cx.simulate_mouse_move(row.center(), None, Modifiers::none());
            cx.run_until_parked();
            view.read_with(cx, |this, _| {
                let lit = this.highlight.as_ref().expect("a highlight");
                assert_eq!(matches!(lit, Highlight::User(_)), lights_user, "{by:?}");
            });
        }
    }

    #[gpui::test]
    fn the_ticker_lists_an_end_as_it_comes(cx: &mut TestAppContext) {
        let (view, cx) = showing(Pane::Ticker, cx);
        assert_eq!(rows("ticker", cx), 0);
        let at = UnixTime(1_794_700_000);
        let events = vec![Event::Ended {
            key: fixtures::ending(),
            at,
            state: None,
        }];
        view.update(cx, |this, cx| {
            this.take_news(vec![News::Delta(Delta { seq: 2, at, events })]);
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(rows("ticker", cx), 1);
    }

    #[gpui::test]
    fn your_jobs_need_your_login(cx: &mut TestAppContext) {
        let (view, cx) = showing(Pane::Mine, cx);
        assert!(cx.debug_bounds("Mine").is_some());
        assert_eq!(rows("mine", cx), 0);
        view.update(cx, |this, cx| {
            this.name_me(Login("wren".to_owned()));
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(rows("mine", cx), 2, "wren has two jobs");
    }

    #[gpui::test]
    fn a_group_counts_its_members(cx: &mut TestAppContext) {
        let (view, cx) = showing(Pane::Groups, cx);
        assert_eq!(rows("groups", cx), 0, "the fixture names no groups");
        let lab = GroupName("lab".to_owned());
        view.update(cx, |this, cx| {
            for user in this.cluster.users.values_mut() {
                user.groups = vec![lab.clone()];
            }
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(rows("groups", cx), 1);
        let row = cx.debug_bounds("groups row 0").expect("a group");
        cx.simulate_mouse_move(row.center(), None, Modifiers::none());
        cx.run_until_parked();
        view.read_with(cx, |this, _| {
            assert_eq!(this.highlight, Some(Highlight::Group(lab)));
        });
    }

    #[gpui::test]
    fn every_other_panel_draws_rows(cx: &mut TestAppContext) {
        let (_, cx) = showing(Pane::Partitions, cx);
        assert!(rows("partitions", cx) > 0);
        let (_, cx) = showing(Pane::Nodes, cx);
        assert!(cx.debug_bounds("Nodes").is_some());
        let (_, cx) = showing(Pane::Keys, cx);
        assert!(cx.debug_bounds("Keys").is_some());
    }

    #[test]
    fn columns_fit_their_widest_cell_up_to_a_limit() {
        let ch = px(8.);
        let rows = [Row::plain(vec![
            Cell::plain("12,345"),
            Cell::plain("a reason longer than eighteen"),
            Cell::plain("name"),
            Cell::Swatch(None),
        ])];
        let columns = [number("cores"), WHY, rest("user"), SWATCH];
        assert_eq!(
            fit(&columns, &rows, ch),
            [Some(px(48.)), Some(px(144.)), None, Some(px(10.))]
        );
    }
}
