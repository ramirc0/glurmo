//! Every node's cores and GPUs, colored by who holds them, where `glurmo_model::tiles` places them.

use glurmo_model::highlight::Highlight;
use glurmo_model::palette::Coloring;
use glurmo_model::replay::{Cell, Effect, Effects};
use glurmo_model::summary::NodeGroup;
use glurmo_model::theme::Theme;
use glurmo_model::tiles::{Board, Chip, Gauges, Label, Rect, Style, Tile, Track, note};
use glurmo_model::units::{gigabytes, load};
use glurmo_model::{Cluster, Node, Occupancies, Owner, UnixTime};
use gpui::{FontWeight, Rgba, ShapedLine, SharedString, TextRun, WindowTextSystem, font, px};

use crate::colors::{fade, painted, rgba};
use crate::scene::{Scene, length};

/// What painting the board needs at hand.
#[derive(Clone, Copy)]
pub struct Ink<'a> {
    /// The theme.
    pub theme: &'a Theme,
    /// The cluster.
    pub cluster: &'a Cluster,
    /// Who holds each core and GPU.
    pub occupancy: &'a Occupancies,
    /// How cores are colored.
    pub coloring: &'a Coloring,
    /// Shapes text.
    pub text: &'a WindowTextSystem,
    /// What stays lit while the rest fades.
    pub highlight: Option<&'a Highlight>,
    /// How opaque everything painted is.
    pub opacity: f32,
    /// While replaying, the cells that just changed hands, and the playhead.
    pub effects: Option<(&'a Effects, f64)>,
}

/// A weight and size of the theme's sans or mono face.
struct Face {
    weight: f32,
    size: f32,
    mono: bool,
}

const fn face(weight: f32, size: f32, mono: bool) -> Face {
    Face { weight, size, mono }
}

impl Ink<'_> {
    /// The scene of `board`, whose labels index `groups`.
    pub fn scene(&self, groups: &[NodeGroup], board: &Board) -> Scene {
        let mut scene = Scene::default();
        scene.height = length(board.height);
        for label in &board.labels {
            self.label(&mut scene, &groups[label.group], label);
        }
        for tile in &board.tiles {
            let faded = self
                .highlight
                .is_some_and(|highlight| highlight.fades(tile.node));
            let ink = Ink {
                #[expect(clippy::cast_possible_truncation, reason = "a fraction")]
                opacity: if faded {
                    Highlight::FADED_TILE as f32
                } else {
                    1.
                },
                ..*self
            };
            match board.style {
                Style::Full => ink.tile(&mut scene, tile),
                Style::Brief { one_line } => ink.brief(&mut scene, tile, one_line),
            }
        }
        scene
    }

    fn line(&self, text: &str, face: &Face, color: Rgba) -> ShapedLine {
        let fonts = &self.theme.fonts;
        let family = if face.mono { &fonts.mono } else { &fonts.sans };
        let text = SharedString::from(text.to_owned());
        let run = TextRun {
            len: text.len(),
            font: gpui::Font {
                weight: FontWeight(face.weight),
                ..font(family.clone())
            },
            color: self.seen(color).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        self.text.shape_line(text, px(face.size), &[run], None)
    }

    /// `color` at the ink's opacity.
    fn seen(&self, color: Rgba) -> Rgba {
        Rgba {
            a: color.a * self.opacity,
            ..color
        }
    }

    fn fill(&self, scene: &mut Scene, rect: Rect, radius: f32, color: Rgba) {
        scene.fill(rect, radius, self.seen(color));
    }

    fn framed(&self, scene: &mut Scene, rect: Rect, radius: f32, color: Rgba, border: Rgba) {
        scene.framed(rect, radius, self.seen(color), self.seen(border));
    }

    fn label(&self, scene: &mut Scene, group: &NodeGroup, label: &Label) {
        let ui = &self.theme.ui;
        let baseline = label.y + 15.0;
        let title = self.line(
            &group.name.to_uppercase(),
            &face(700., 12., false),
            rgba(&ui.text),
        );
        let note_x = label.x + f64::from(f32::from(title.width)) + 10.0;
        scene.put(title, label.x, baseline);
        let note = self.line(
            &note(group, self.occupancy),
            &face(500., 11., true),
            rgba(&ui.muted),
        );
        scene.put(note, note_x, baseline);
    }

    /// The color of a free cell on `node`: dimmed down or drain on a node that is out.
    fn empty(&self, node: &Node) -> Rgba {
        rgba(&self.theme.free(node))
    }

    /// The color of a cell held by `owner`, or `empty` when no one holds it. Cells the highlight
    /// leaves out fade toward free.
    fn cell(&self, owner: Option<Owner>, empty: Rgba) -> Rgba {
        let Some(owner) = owner else {
            return empty;
        };
        let color = match owner {
            Owner::Attempt(key) => self.cluster.running.get(&key).map_or_else(
                || rgba(&self.theme.ui.muted),
                |running| {
                    let color = self.coloring.core(&running.attempt, self.now());
                    painted(self.theme, self.coloring, color)
                },
            ),
            Owner::Hidden => rgba(&self.theme.ui.muted),
        };
        if self
            .highlight
            .is_none_or(|highlight| highlight.lights(self.cluster, owner))
        {
            color
        } else {
            #[expect(clippy::cast_possible_truncation, reason = "a fraction")]
            let keep = Highlight::FADED as f32;
            fade(color, rgba(&self.theme.state.free), keep)
        }
    }

    fn now(&self) -> UnixTime {
        self.cluster.at.unwrap_or_default()
    }

    fn cells(&self, node: &Node) -> (&[Option<Owner>], &[Option<Owner>]) {
        self.occupancy
            .get(&node.name)
            .map_or((&[][..], &[][..]), |cells| {
                (cells.cores.as_slice(), cells.gpus.as_slice())
            })
    }

    fn tile(&self, scene: &mut Scene, tile: &Tile) {
        let ui = &self.theme.ui;
        let node = tile.node;
        self.framed(scene, tile.frame, 6., rgba(&ui.surface), rgba(&ui.overlay));
        let (name_x, head) = tile.name;
        let name = self.line(&node.name.0, &face(600., 12., true), rgba(&ui.text));
        scene.put(name, name_x, head);
        if let (Some(word), Some(color)) = (node.trouble(), self.theme.state.out(node)) {
            let word = self.line(&word.to_uppercase(), &face(700., 9.5, false), rgba(color));
            let x = tile.head_right - f64::from(f32::from(word.width));
            scene.put(word, x, head);
        }
        let empty = self.empty(node);
        let (cores, gpus) = self.cells(node);
        let radius = tile
            .cores
            .first()
            .map_or(1., |rect| if rect.w > 6.0 { 2. } else { 1. });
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
            self.fill(scene, rect, radius, color);
        }
        for (index, (rect, owner)) in tile.gpus.iter().zip(gpus).enumerate() {
            let (_, color) = self.lit(*rect, *owner, empty, effect(Cell::Gpu(index)));
            self.gpu(scene, *rect, color, node);
        }
        if let Some(gauges) = tile.gauges {
            self.gauges(scene, node, gauges);
        }
    }

    /// A cell's rectangle and color, with a replay's effect on it at `strength`: a start flashes it
    /// toward the text color and swells it, and an end leaves the old holder's color fading on a free
    /// cell.
    fn lit(
        &self,
        rect: Rect,
        owner: Option<Owner>,
        empty: Rgba,
        effect: Option<(&Effect, f64)>,
    ) -> (Rect, Rgba) {
        let color = self.cell(owner, empty);
        #[expect(clippy::cast_possible_truncation, reason = "a fraction")]
        match effect {
            Some((effect, strength)) if effect.started && owner.is_some() => {
                let grow = 1.5 * strength;
                let swollen = Rect {
                    x: rect.x - grow,
                    y: rect.y - grow,
                    w: rect.w + 2.0 * grow,
                    h: rect.h + 2.0 * grow,
                };
                let text = rgba(&self.theme.ui.text);
                (swollen, fade(color, text, (1.0 - 0.85 * strength) as f32))
            }
            Some((effect, strength)) if !effect.started && owner.is_none() => {
                let held = painted(self.theme, self.coloring, self.coloring.user(&effect.login));
                (rect, fade(held, empty, (0.6 * strength) as f32))
            }
            _ => (rect, color),
        }
    }

    /// A GPU package on `node` outlined in `color`: its die filled with the color in the middle, and
    /// its memory stacks down each side in a darker shade.
    fn gpu(&self, scene: &mut Scene, rect: Rect, color: Rgba, node: &Node) {
        let surface = rgba(&self.theme.ui.surface);
        let package = fade(rgba(&self.theme.ui.base), surface, 0.5);
        self.framed(scene, rect, 3., package, color);
        let chip = Chip::in_package(rect, node);
        for stack in chip.stacks {
            self.fill(scene, stack, 0.5, fade(color, surface, 0.65));
        }
        self.fill(scene, chip.die, 1., color);
    }

    /// Load against CPUs, and memory allocated with what the OS has in use as a tick. The tracks start
    /// after the wider label, and are left out when the tile has no room for them.
    fn gauges(&self, scene: &mut Scene, node: &Node, gauges: Gauges) {
        let subtle = rgba(&self.theme.ui.subtle);
        let labels = [
            format!("load {}", node.load.map_or_else(|| "-".to_owned(), load)),
            format!(
                "mem {}/{}",
                gigabytes(node.mem_alloc_mb),
                gigabytes(node.mem_mb)
            ),
        ]
        .map(|label| self.line(&label, &face(500., 10., true), subtle));
        let label_w = labels
            .iter()
            .map(|line| f64::from(f32::from(line.width)))
            .fold(0.0, f64::max);
        for (line, baseline) in labels.into_iter().zip(gauges.baselines) {
            scene.put(line, gauges.x, baseline);
        }
        let Some([load_track, mem_track]) = gauges.tracks(label_w) else {
            return;
        };
        let cpus = f64::from(node.cpus.max(1));
        self.track(scene, load_track, None, node.load.map(|load| load / cpus));
        let mem = node.mem_mb.max(1);
        #[expect(clippy::cast_precision_loss, reason = "megabytes fit in an f64")]
        let fraction = |mb: u64| mb as f64 / mem as f64;
        let used = node
            .mem_free_mb
            .map(|free| fraction(node.mem_mb.saturating_sub(free)));
        self.track(scene, mem_track, Some(fraction(node.mem_alloc_mb)), used);
    }

    /// A gauge track with an optional band from its start and an optional tick, both as fractions.
    fn track(&self, scene: &mut Scene, track: Track, band: Option<f64>, tick: Option<f64>) {
        let ui = &self.theme.ui;
        self.fill(scene, track.rail, 1.5, rgba(&ui.overlay));
        if let Some(band) = band {
            self.fill(scene, track.band(band), 1.5, rgba(&ui.muted));
        }
        if let Some(tick) = tick {
            self.fill(scene, track.tick(tick), 1., rgba(&ui.text));
        }
    }

    /// A node's name and a bar of its cores by user, then its GPUs.
    fn brief(&self, scene: &mut Scene, tile: &Tile, one_line: bool) {
        let ui = &self.theme.ui;
        let node = tile.node;
        self.fill(scene, tile.frame, 4., rgba(&ui.surface));
        let name_color = rgba(self.theme.state.out(node).unwrap_or(&ui.text));
        let size = if one_line { 10. } else { 10.5 };
        let name = self.line(&node.name.0, &face(600., size, true), name_color);
        scene.put(name, tile.name.0, tile.name.1);
        let empty = self.empty(node);
        let (cores, gpus) = self.cells(node);
        let Some(bar) = tile.bar else {
            return;
        };
        self.fill(scene, bar, 2., empty);
        let held = cores
            .iter()
            .flatten()
            .map(|owner| self.cell(Some(*owner), empty));
        for (run, color) in tile.runs(held) {
            self.fill(scene, run, 0., color);
        }
        for (rect, owner) in tile.gpus.iter().zip(gpus) {
            self.fill(scene, *rect, 1.5, self.cell(*owner, empty));
        }
    }
}
