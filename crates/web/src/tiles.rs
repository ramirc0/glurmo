//! Every core and GPU, colored by who holds it, in a tile per node, with nodes in groups, where
//! `glurmo_model::tiles` places them.

use glurmo_model::layout::Grouping;
use glurmo_model::palette::Coloring;
use glurmo_model::summary::{NodeGroup, node_groups};
use glurmo_model::theme::Theme;
use glurmo_model::tiles::{Board, Chip, Gauges, Label, Rect, Style, Tile, Track, note, owner_at};
use glurmo_model::tip::Tip;
use glurmo_model::units::{gigabytes, load, step_labels};
use glurmo_model::{Cluster, Node, Occupancies, Owner, UnixTime};
use leptos::prelude::*;
use web_sys::CanvasRenderingContext2d;

use crate::paint::{Rgb, Surface, painted};
use crate::replay::{Cell, Effect, Effects};
use crate::state::{Highlight, State};
use crate::tip::Placed;

/// How much of its color a faded core keeps when someone else is highlighted.
const FADED: f64 = 0.22;
/// How opaque a node's tile stays when a highlight leaves it out.
const FADED_TILE: f64 = 0.3;

/// Lights what the pointer is on: the job that holds a core or GPU, else the node. Clears what it lit
/// once the pointer leaves the tiles. Highlights from elsewhere stay until the pointer finds a tile.
fn light_from_tiles(state: State, lit: Option<Highlight>) {
    if state.tv {
        return;
    }
    let from_tiles = state.highlight.with_untracked(|highlight| {
        matches!(highlight, Some(Highlight::Job(_) | Highlight::Node(_)))
    });
    if (lit.is_some() || from_tiles)
        && state
            .highlight
            .with_untracked(|highlight| *highlight != lit)
    {
        state.highlight.set(lit);
    }
}

/// The Tiles panel. Hovering a core shows the job that holds it, and hovering elsewhere on a tile shows
/// the node. Tiles fit the panel's visible height. When even the smallest tiles overflow it, the board
/// grows to its own height and the panel scrolls.
#[component]
pub fn Tiles(group: Grouping) -> impl IntoView {
    let state = expect_context::<State>();
    let tip = RwSignal::new(None::<Placed>);
    let panel = NodeRef::<leptos::html::Section>::new();
    let overflow = RwSignal::new(None::<f64>);
    let visible = move || {
        panel.get_untracked().map(|panel| {
            (
                f64::from(panel.client_width()),
                f64::from(panel.client_height()),
            )
        })
    };
    let point = move |event: web_sys::MouseEvent| {
        let (Some(element), Some((width, height))) = (panel.get_untracked(), visible()) else {
            return;
        };
        let frame = element.get_bounding_client_rect();
        let x = f64::from(event.client_x()) - frame.left();
        let y = f64::from(event.client_y()) - frame.top() + f64::from(element.scroll_top());
        let found = state.cluster.with_untracked(|cluster| {
            state.occupancy.with_untracked(|occupancy| {
                let groups = node_groups(cluster, group);
                let board = Board::fit(&groups, width, height);
                let (node, spot) = board.spot_at(x, y)?;
                let lit = match owner_at(occupancy, node, spot) {
                    Some(Owner::Attempt(key)) => Highlight::Job(key),
                    _ => Highlight::Node(node.name.clone()),
                };
                Some((Tip::of(cluster, occupancy, node, spot), lit))
            })
        });
        let (found, lit) = found.unzip();
        tip.set(found.map(|tip| Placed::at(tip, x, y, width, height)));
        light_from_tiles(state, lit);
    };
    let draw = move |context: &CanvasRenderingContext2d, width: f64, height: f64| {
        let Some(theme) = state.theme.get() else {
            return;
        };
        let height = visible().map_or(height, |(_, height)| height);
        let highlight = state.highlight.get();
        let Some(coloring) = state.coloring.get() else {
            return;
        };
        let playhead = state.replay.get();
        state.cluster.with(|cluster| {
            state.occupancy.with(|occupancy| {
                let groups = node_groups(cluster, group);
                let board = Board::fit(&groups, width, height);
                let needed = (board.height > height).then(|| board.height.ceil());
                overflow.maybe_update(|overflow| std::mem::replace(overflow, needed) != needed);
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "seconds since 1970 fit in an i64"
                )]
                let now = playhead.map_or_else(
                    || cluster.at.unwrap_or_default(),
                    |playhead| UnixTime(playhead.at as i64),
                );
                state.engine.with_value(|engine| {
                    let ink = Ink {
                        context,
                        theme: &theme,
                        cluster,
                        occupancy,
                        highlight: highlight.as_ref(),
                        coloring: &coloring,
                        now,
                        effects: playhead.map(|playhead| (&engine.effects, playhead.at)),
                    };
                    ink.board(&groups, &board);
                });
            });
        });
    };
    view! {
        <section
            class="panel tiles"
            node_ref=panel
            on:mousemove=move |event| {
                if !state.tv {
                    point(event);
                }
            }
            on:mouseleave=move |_| {
                tip.set(None);
                light_from_tiles(state, None);
            }
        >
            <Legend/>
            <div
                class="board"
                style:min-height=move || overflow.get().map(|height| format!("{height}px"))
            >
                <Surface draw=draw/>
            </div>
            {move || tip.get().map(Placed::view)}
        </section>
    }
}

/// Under a palette by time left, each step's color with the time left it covers. Nothing under any
/// other palette.
#[component]
fn Legend() -> impl IntoView {
    let state = expect_context::<State>();
    move || {
        let theme = state.theme.get()?;
        let coloring = state.coloring.get()?;
        let swatch = |color: Rgb, label: String| {
            view! {
                <span>
                    <span class="swatch" style:background=color.css()></span>
                    {label}
                </span>
            }
        };
        let steps: Vec<_> = step_labels(coloring.steps().map(|(end_s, _)| end_s))
            .into_iter()
            .zip(coloring.steps())
            .map(|(label, (_, color))| swatch(painted(&theme, &coloring, Some(color)), label))
            .collect();
        (!steps.is_empty()).then(|| view! { <div class="legend">"time left" {steps}</div> })
    }
}

/// What drawing needs at hand.
struct Ink<'a> {
    context: &'a CanvasRenderingContext2d,
    theme: &'a Theme,
    cluster: &'a Cluster,
    occupancy: &'a Occupancies,
    highlight: Option<&'a Highlight>,
    coloring: &'a Coloring,
    /// The moment drawn: the playhead of a replay, else the cluster's latest sample.
    now: UnixTime,
    /// While replaying, the cells that just changed hands and the playhead.
    effects: Option<(&'a Effects, f64)>,
}

impl Ink<'_> {
    fn rgb(color: &glurmo_model::theme::Color) -> Rgb {
        Rgb::of(color)
    }

    fn font(&self, weight: u32, size: f64, mono: bool) -> String {
        let family = if mono {
            &self.theme.fonts.mono
        } else {
            &self.theme.fonts.sans
        };
        let fallback = if mono { "monospace" } else { "sans-serif" };
        format!("{weight} {size}px \"{family}\", {fallback}")
    }

    fn text(&self, text: &str, x: f64, y: f64, font: &str, color: Rgb) {
        self.context.set_font(font);
        self.context.set_fill_style_str(&color.css());
        let _ = self.context.fill_text(text, x, y);
    }

    fn fill(&self, rect: Rect, radius: f64, color: Rgb) {
        self.context.set_fill_style_str(&color.css());
        self.context.begin_path();
        let _ = self
            .context
            .round_rect_with_f64(rect.x, rect.y, rect.w, rect.h, radius);
        self.context.fill();
    }

    fn board(&self, groups: &[NodeGroup], board: &Board) {
        for label in &board.labels {
            self.label(&groups[label.group], label);
        }
        for tile in &board.tiles {
            let faded = self.highlight.is_some_and(|light| light.fades(tile.node));
            self.context
                .set_global_alpha(if faded { FADED_TILE } else { 1.0 });
            match board.style {
                Style::Full => self.tile(tile),
                Style::Brief { one_line } => self.brief(tile, one_line),
            }
        }
        self.context.set_global_alpha(1.0);
    }

    fn label(&self, group: &NodeGroup, label: &Label) {
        let ui = &self.theme.ui;
        let baseline = label.y + 15.0;
        self.text(
            &group.name.to_uppercase(),
            label.x,
            baseline,
            &self.font(700, 12.0, false),
            Self::rgb(&ui.text),
        );
        let title_w = self
            .context
            .measure_text(&group.name.to_uppercase())
            .map_or(0.0, |metrics| metrics.width());
        self.text(
            &note(group, self.occupancy),
            label.x + title_w + 10.0,
            baseline,
            &self.font(500, 11.0, true),
            Self::rgb(&ui.muted),
        );
    }

    /// The color of a free cell on `node`: dimmed down or drain on a node that is out.
    fn empty(&self, node: &Node) -> Rgb {
        Rgb::of(&self.theme.free(node))
    }

    /// The color of a cell held by `owner`, or `empty` when no one holds it.
    fn cell(&self, owner: Option<Owner>, empty: Rgb) -> Rgb {
        let free = Self::rgb(&self.theme.state.free);
        let (color, login, key) = match owner {
            None => return empty,
            Some(Owner::Hidden) => (Self::rgb(&self.theme.ui.muted), None, None),
            Some(Owner::Attempt(key)) => match self.cluster.running.get(&key) {
                Some(running) => {
                    let login = &running.attempt.login;
                    let color = self.coloring.core(&running.attempt, self.now);
                    (
                        painted(self.theme, self.coloring, color),
                        Some(login),
                        Some(key),
                    )
                }
                None => (Self::rgb(&self.theme.ui.muted), None, Some(key)),
            },
        };
        let lit = match self.highlight {
            Some(Highlight::User(lit)) => login == Some(lit),
            Some(Highlight::Group(lit)) => login
                .and_then(|login| self.cluster.users.get(login))
                .is_some_and(|user| user.groups.contains(lit)),
            Some(Highlight::Job(lit)) => key == Some(*lit),
            Some(Highlight::Jobs(lit)) => key.is_some_and(|key| lit.contains(&key)),
            _ => true,
        };
        if lit { color } else { color.fade(free, FADED) }
    }

    fn tile(&self, tile: &Tile) {
        let ui = &self.theme.ui;
        let node = tile.node;
        let frame = tile.frame;
        self.fill(frame, 6.0, Self::rgb(&ui.surface));
        self.context
            .set_stroke_style_str(&Self::rgb(&ui.overlay).css());
        self.context.begin_path();
        let _ = self.context.round_rect_with_f64(
            frame.x + 0.5,
            frame.y + 0.5,
            frame.w - 1.0,
            frame.h - 1.0,
            6.0,
        );
        self.context.stroke();
        let (name_x, head) = tile.name;
        self.text(
            &node.name.0,
            name_x,
            head,
            &self.font(600, 12.0, true),
            Self::rgb(&ui.text),
        );
        if let (Some(word), Some(color)) = (node.trouble(), self.theme.state.out(node).map(Rgb::of))
        {
            self.context.set_text_align("right");
            self.text(
                &word.to_uppercase(),
                tile.head_right,
                head,
                &self.font(700, 9.5, false),
                color,
            );
            self.context.set_text_align("left");
        }
        let empty = self.empty(node);
        let (cores, gpus) = self.cells(node);
        let radius = tile
            .cores
            .first()
            .map_or(1.0, |rect| if rect.w > 6.0 { 2.0 } else { 1.0 });
        let effects = self
            .effects
            .and_then(|(effects, now)| Some((effects.get(&node.name)?, now)));
        let effect = |cell| {
            let (cells, now) = effects?;
            let effect = cells.get(&cell)?;
            Some((effect, effect.strength(now)?))
        };
        for (index, (rect, owner)) in tile.cores.iter().zip(cores).enumerate() {
            let (rect, color) = self.lit(*rect, *owner, empty, effect(Cell::Core(index)));
            self.fill(rect, radius, color);
        }
        for (index, (rect, owner)) in tile.gpus.iter().zip(gpus).enumerate() {
            let (_, color) = self.lit(*rect, *owner, empty, effect(Cell::Gpu(index)));
            self.gpu(*rect, color, node);
        }
        if let Some(gauges) = tile.gauges {
            self.gauges(node, gauges);
        }
    }

    /// A cell's rectangle and color, with a replay's effect on it at `strength`: a start flashes it
    /// toward the text color and swells it, and an end leaves the old holder's color fading on a free cell.
    fn lit(
        &self,
        rect: Rect,
        owner: Option<Owner>,
        empty: Rgb,
        effect: Option<(&Effect, f64)>,
    ) -> (Rect, Rgb) {
        let color = self.cell(owner, empty);
        match effect {
            Some((effect, strength)) if effect.started && owner.is_some() => {
                let grow = 1.5 * strength;
                let swollen = Rect {
                    x: rect.x - grow,
                    y: rect.y - grow,
                    w: rect.w + 2.0 * grow,
                    h: rect.h + 2.0 * grow,
                };
                let text = Self::rgb(&self.theme.ui.text);
                (swollen, color.fade(text, 1.0 - 0.85 * strength))
            }
            Some((effect, strength)) if !effect.started && owner.is_none() => {
                let held = painted(self.theme, self.coloring, self.coloring.user(&effect.login));
                (rect, held.fade(empty, 0.6 * strength))
            }
            _ => (rect, color),
        }
    }

    /// A GPU package on `node` outlined in `color`: its die filled with the color in the middle, and
    /// its memory stacks down each side in a darker shade.
    fn gpu(&self, rect: Rect, color: Rgb, node: &Node) {
        let ui = &self.theme.ui;
        let surface = Self::rgb(&ui.surface);
        self.fill(rect, 3.0, Self::rgb(&ui.base).fade(surface, 0.5));
        self.context.set_stroke_style_str(&color.css());
        self.context.begin_path();
        let _ = self.context.round_rect_with_f64(
            rect.x + 0.5,
            rect.y + 0.5,
            rect.w - 1.0,
            rect.h - 1.0,
            3.0,
        );
        self.context.stroke();
        let chip = Chip::in_package(rect, node);
        for stack in chip.stacks {
            self.fill(stack, 0.5, color.fade(surface, 0.65));
        }
        self.fill(chip.die, 1.0, color);
    }

    /// Load against CPUs, and memory allocated with what the OS has in use as a tick. The tracks start
    /// after the wider label, and are left out when the tile has no room for them.
    fn gauges(&self, node: &Node, gauges: Gauges) {
        let ui = &self.theme.ui;
        let font = self.font(500, 10.0, true);
        let load_label = format!("load {}", node.load.map_or_else(|| "-".to_owned(), load));
        let mem_label = format!(
            "mem {}/{}",
            gigabytes(node.mem_alloc_mb),
            gigabytes(node.mem_mb)
        );
        let labels = [&load_label, &mem_label];
        for (label, baseline) in labels.into_iter().zip(gauges.baselines) {
            self.text(label, gauges.x, baseline, &font, Self::rgb(&ui.subtle));
        }
        let label_w = labels
            .iter()
            .filter_map(|label| self.context.measure_text(label).ok())
            .map(|metrics| metrics.width())
            .fold(0.0, f64::max);
        let Some([load_track, mem_track]) = gauges.tracks(label_w) else {
            return;
        };
        let cpus = f64::from(node.cpus.max(1));
        self.track(load_track, None, node.load.map(|load| load / cpus));
        let mem = node.mem_mb.max(1);
        #[expect(clippy::cast_precision_loss, reason = "megabytes fit in an f64")]
        let fraction = |mb: u64| mb as f64 / mem as f64;
        let used = node
            .mem_free_mb
            .map(|free| fraction(node.mem_mb.saturating_sub(free)));
        self.track(mem_track, Some(fraction(node.mem_alloc_mb)), used);
    }

    /// A gauge track with an optional band from its start and an optional tick, both as fractions.
    fn track(&self, track: Track, band: Option<f64>, tick: Option<f64>) {
        let ui = &self.theme.ui;
        self.fill(track.rail, 1.5, Self::rgb(&ui.overlay));
        if let Some(band) = band {
            self.fill(track.band(band), 1.5, Self::rgb(&ui.muted));
        }
        if let Some(tick) = tick {
            self.fill(track.tick(tick), 1.0, Self::rgb(&ui.text));
        }
    }

    /// A node's name and a bar of its cores by user, then its GPUs.
    fn brief(&self, tile: &Tile, one_line: bool) {
        let ui = &self.theme.ui;
        let node = tile.node;
        let frame = tile.frame;
        self.fill(frame, 4.0, Self::rgb(&ui.surface));
        let name_color = Rgb::of(self.theme.state.out(node).unwrap_or(&ui.text));
        let size = if one_line { 10.0 } else { 10.5 };
        self.text(
            &node.name.0,
            tile.name.0,
            tile.name.1,
            &self.font(600, size, true),
            name_color,
        );
        let empty = self.empty(node);
        let (cores, gpus) = self.cells(node);
        let Some(bar) = tile.bar else {
            return;
        };
        self.fill(bar, 2.0, empty);
        let held = cores
            .iter()
            .flatten()
            .map(|owner| self.cell(Some(*owner), empty));
        for (run, color) in tile.runs(held) {
            self.fill(run, 0.0, color);
        }
        for (rect, owner) in tile.gpus.iter().zip(gpus) {
            self.fill(*rect, 1.5, self.cell(*owner, empty));
        }
    }

    fn cells(&self, node: &Node) -> (&[Option<Owner>], &[Option<Owner>]) {
        self.occupancy
            .get(&node.name)
            .map_or((&[][..], &[][..]), |cells| {
                (cells.cores.as_slice(), cells.gpus.as_slice())
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glurmo_model::{NodeName, NodeState};

    fn node(name: &str, cores: u32, gpus: u32) -> Node {
        Node {
            name: NodeName(name.into()),
            partitions: Vec::new(),
            state: NodeState::Idle,
            flags: Vec::new(),
            state_raw: "IDLE".into(),
            reason: None,
            cpus: cores * 2,
            cpus_alloc: 0,
            sockets: 2,
            cores,
            load: None,
            mem_mb: 0,
            mem_alloc_mb: 0,
            mem_free_mb: None,
            gpus,
            gpus_used: 0,
            gpu_model: None,
            features: Vec::new(),
        }
    }

    #[test]
    fn partition_and_node_highlights_fade_the_tiles_they_leave_out() {
        let mut inside = node("z1", 4, 0);
        inside.partitions = vec![glurmo_model::PartitionName("long".into())];
        let outside = node("z2", 4, 0);
        let partition = Highlight::Partition(glurmo_model::PartitionName("long".into()));
        assert!(!partition.fades(&inside));
        assert!(partition.fades(&outside));
        let one = Highlight::Node(NodeName("z2".into()));
        assert!(one.fades(&inside));
        assert!(!one.fades(&outside));
        assert!(!Highlight::User(glurmo_model::Login("otter".into())).fades(&outside));
    }
}
