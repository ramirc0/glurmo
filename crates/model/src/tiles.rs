//! Where every node's tile, cores and GPUs go on a board, for any view that draws them.
//!
//! Tiles grow to the largest core size at which every group fits the panel, dropping each node's load
//! and memory gauges before shrinking the cores. When even the smallest size does not fit, each node
//! shrinks to a brief tile: its name over one bar of its cores by user, then both on one line. Lengths
//! are in CSS pixels, and text widths are estimated per character.

use std::fmt::Write;

use crate::summary::{NodeGroup, Tally};
use crate::units::thousands;
use crate::{Node, Occupancies, Owner};

/// The largest and smallest core pitch tried, and the smallest that keeps gauges.
const PITCHES: std::ops::RangeInclusive<u32> = 5..=18;
const GAUGED_PITCHES: std::ops::RangeInclusive<u32> = 8..=18;
/// Space around the board and between tiles.
const MARGIN: f64 = 10.0;
const GAP: f64 = 8.0;
/// Height of a group's title line, and space between rows of groups and groups side by side.
const LABEL: f64 = 24.0;
const SHELF_GAP: f64 = 14.0;
const GROUP_GAP: f64 = 26.0;
/// A full tile's padding, name line, and gauge lines or bare bottom edge.
const PAD: f64 = 8.0;
const HEAD: f64 = 20.0;
const BARE_FOOT: f64 = PAD;
/// Gauge lines: how far their text rises above its baseline, how far a tick hangs below it, and the
/// distance between the two baselines. The lines keep `PAD` from the cores above and the edge below.
const GAUGE_RISE: f64 = 7.5;
const GAUGE_DROP: f64 = 2.5;
const GAUGE_ROW: f64 = 13.0;
const FOOT: f64 = PAD + GAUGE_RISE + GAUGE_ROW + GAUGE_DROP + PAD;
const MIN_TILE_W: f64 = 116.0;
/// The shortest gauge track worth drawing.
const MIN_TRACK: f64 = 16.0;
/// Brief tiles, tried in order: the name over the bar, then the name beside it.
const BRIEFS: [Brief; 2] = [
    Brief {
        w: 132.0,
        h: 34.0,
        one_line: false,
    },
    Brief {
        w: 96.0,
        h: 18.0,
        one_line: true,
    },
];
/// The advance of a brief tile's name characters.
const BRIEF_CHAR: f64 = 6.0;
/// Approximate advances of a title's characters and its note's, to keep titles from running into each
/// other. The note is monospace.
const TITLE_CHAR: f64 = 8.5;
const NOTE_CHAR: f64 = 6.7;

/// A rectangle.
///
/// # Examples
///
/// ```
/// use glurmo_model::tiles::Rect;
///
/// let rect = Rect { x: 1.0, y: 2.0, w: 3.0, h: 4.0 };
/// assert_eq!(rect.x + rect.w, 4.0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    /// Left edge.
    pub x: f64,
    /// Top edge.
    pub y: f64,
    /// Width.
    pub w: f64,
    /// Height.
    pub h: f64,
}

impl Rect {
    /// Whether `(x, y)` lies inside, or within `slop` of an edge.
    fn holds(&self, x: f64, y: f64, slop: f64) -> bool {
        x >= self.x - slop
            && x <= self.x + self.w + slop
            && y >= self.y - slop
            && y <= self.y + self.h + slop
    }
}

/// The part of a tile under the pointer.
///
/// # Examples
///
/// ```
/// use glurmo_model::tiles::Spot;
///
/// assert_ne!(Spot::Core(0), Spot::Gpu(0));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// A core, by index.
    Core(usize),
    /// A GPU, by index.
    Gpu(usize),
    /// Anywhere else on the tile.
    Tile,
}

/// Who holds the core or GPU at `spot` on `node`.
///
/// # Examples
///
/// ```
/// use glurmo_model::tiles::{Spot, owner_at};
/// use glurmo_model::Cluster;
/// # let node: glurmo_model::Node = serde_json::from_str(r#"{
/// #     "name": "z1", "partitions": [], "state": "idle", "flags": [], "state_raw": "IDLE",
/// #     "reason": null, "cpus": 8, "cpus_alloc": 0, "sockets": 1, "cores": 4, "load": null,
/// #     "mem_mb": 0, "mem_alloc_mb": 0, "mem_free_mb": null, "gpus": 0, "gpus_used": 0,
/// #     "gpu_model": null, "features": []
/// # }"#).unwrap();
///
/// let cluster = Cluster { nodes: vec![node.clone()], ..Cluster::default() };
/// assert_eq!(owner_at(&cluster.occupancy(), &node, Spot::Core(0)), None);
/// ```
pub fn owner_at(occupancy: &Occupancies, node: &Node, spot: Spot) -> Option<Owner> {
    let cells = occupancy.get(&node.name)?;
    match spot {
        Spot::Core(i) => cells.cores.get(i).copied().flatten(),
        Spot::Gpu(i) => cells.gpus.get(i).copied().flatten(),
        Spot::Tile => None,
    }
}

/// Where one node's tile, cores and GPUs go.
///
/// # Examples
///
/// ```
/// use glurmo_model::summary::NodeGroup;
/// use glurmo_model::tiles::Board;
/// # let node: glurmo_model::Node = serde_json::from_str(r#"{
/// #     "name": "z1", "partitions": [], "state": "idle", "flags": [], "state_raw": "IDLE",
/// #     "reason": null, "cpus": 8, "cpus_alloc": 0, "sockets": 1, "cores": 4, "load": null,
/// #     "mem_mb": 0, "mem_alloc_mb": 0, "mem_free_mb": null, "gpus": 0, "gpus_used": 0,
/// #     "gpu_model": null, "features": []
/// # }"#).unwrap();
///
/// let groups = [NodeGroup { name: "cpu".into(), nodes: vec![&node] }];
/// let tile = &Board::fit(&groups, 800.0, 600.0).tiles[0];
/// assert_eq!(tile.cores.len(), 4);
/// assert!(tile.bar.is_none());
/// ```
#[derive(Debug, PartialEq)]
pub struct Tile<'a> {
    /// The node.
    pub node: &'a Node,
    /// The whole tile.
    pub frame: Rect,
    /// Where the name's baseline starts.
    pub name: (f64, f64),
    /// Where text set flush right on the name's line ends.
    pub head_right: f64,
    /// Each core, by index. Empty for a brief tile.
    pub cores: Vec<Rect>,
    /// A brief tile's bar of cores by user.
    pub bar: Option<Rect>,
    /// Each GPU, by index.
    pub gpus: Vec<Rect>,
    /// The load and memory gauges, when the tile has room for them.
    pub gauges: Option<Gauges>,
}

impl Tile<'_> {
    /// Splits a brief tile's bar into runs of cores held in the same color, longest first. `held`
    /// gives the color of each held core, and the bar's free part stays at the end.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::summary::NodeGroup;
    /// use glurmo_model::tiles::Board;
    /// # let node: glurmo_model::Node = serde_json::from_str(r#"{
    /// #     "name": "z1", "partitions": [], "state": "idle", "flags": [], "state_raw": "IDLE",
    /// #     "reason": null, "cpus": 8, "cpus_alloc": 0, "sockets": 1, "cores": 4, "load": null,
    /// #     "mem_mb": 0, "mem_alloc_mb": 0, "mem_free_mb": null, "gpus": 0, "gpus_used": 0,
    /// #     "gpu_model": null, "features": []
    /// # }"#).unwrap();
    ///
    /// let groups = [NodeGroup { name: "cpu".into(), nodes: vec![&node] }];
    /// let board = Board::fit(&groups, 800.0, 10.0);
    /// let runs = board.tiles[0].runs(["red", "blue", "blue"]);
    /// assert_eq!(runs[0].1, "blue");
    /// assert_eq!(runs[0].0.w, 2.0 * runs[1].0.w);
    /// ```
    pub fn runs<C: PartialEq>(&self, held: impl IntoIterator<Item = C>) -> Vec<(Rect, C)> {
        let Some(bar) = self.bar else {
            return Vec::new();
        };
        let mut counts: Vec<(C, u32)> = Vec::new();
        for color in held {
            match counts.iter_mut().find(|(run, _)| *run == color) {
                Some((_, count)) => *count += 1,
                None => counts.push((color, 1)),
            }
        }
        counts.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        let per_core = bar.w / f64::from(self.node.cores.max(1));
        let mut x = bar.x;
        counts
            .into_iter()
            .map(|(color, count)| {
                let w = per_core * f64::from(count);
                x += w;
                (Rect { x: x - w, w, ..bar }, color)
            })
            .collect()
    }
}

/// Where a full tile's load and memory lines go: each label, then a track after the wider one.
///
/// # Examples
///
/// ```
/// use glurmo_model::summary::NodeGroup;
/// use glurmo_model::tiles::Board;
/// # let node: glurmo_model::Node = serde_json::from_str(r#"{
/// #     "name": "z1", "partitions": [], "state": "idle", "flags": [], "state_raw": "IDLE",
/// #     "reason": null, "cpus": 8, "cpus_alloc": 0, "sockets": 1, "cores": 4, "load": null,
/// #     "mem_mb": 0, "mem_alloc_mb": 0, "mem_free_mb": null, "gpus": 0, "gpus_used": 0,
/// #     "gpu_model": null, "features": []
/// # }"#).unwrap();
///
/// let groups = [NodeGroup { name: "cpu".into(), nodes: vec![&node] }];
/// let gauges = Board::fit(&groups, 800.0, 600.0).tiles[0].gauges.unwrap();
/// assert!(gauges.baselines[1] > gauges.baselines[0]);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gauges {
    /// Where the labels start.
    pub x: f64,
    /// The load line's baseline, then the memory line's.
    pub baselines: [f64; 2],
    right: f64,
}

impl Gauges {
    /// The load track, then the memory track, after labels `label_w` wide. None when the tile leaves
    /// too little room for them.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::summary::NodeGroup;
    /// use glurmo_model::tiles::Board;
    /// # let node: glurmo_model::Node = serde_json::from_str(r#"{
    /// #     "name": "z1", "partitions": [], "state": "idle", "flags": [], "state_raw": "IDLE",
    /// #     "reason": null, "cpus": 8, "cpus_alloc": 0, "sockets": 1, "cores": 4, "load": null,
    /// #     "mem_mb": 0, "mem_alloc_mb": 0, "mem_free_mb": null, "gpus": 0, "gpus_used": 0,
    /// #     "gpu_model": null, "features": []
    /// # }"#).unwrap();
    ///
    /// let groups = [NodeGroup { name: "cpu".into(), nodes: vec![&node] }];
    /// let gauges = Board::fit(&groups, 800.0, 600.0).tiles[0].gauges.unwrap();
    /// assert!(gauges.tracks(40.0).is_some());
    /// assert!(gauges.tracks(400.0).is_none());
    /// ```
    pub fn tracks(&self, label_w: f64) -> Option<[Track; 2]> {
        let x = self.x + label_w + 8.0;
        let w = self.right - x;
        (w >= MIN_TRACK).then(|| {
            self.baselines.map(|baseline| Track {
                rail: Rect {
                    x,
                    y: baseline - 3.5,
                    w,
                    h: 3.0,
                },
            })
        })
    }
}

/// A thin gauge track, with a band from its start and a tick, both at fractions of its length.
///
/// # Examples
///
/// ```
/// use glurmo_model::tiles::{Rect, Track};
///
/// let track = Track { rail: Rect { x: 0.0, y: 0.0, w: 100.0, h: 3.0 } };
/// assert_eq!(track.band(0.25).w, 25.0);
/// assert_eq!(track.tick(0.5).x, 49.0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Track {
    /// The whole track.
    pub rail: Rect,
}

impl Track {
    /// The band covering `fraction` of the track from its start.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::tiles::{Rect, Track};
    ///
    /// let track = Track { rail: Rect { x: 0.0, y: 0.0, w: 100.0, h: 3.0 } };
    /// assert_eq!(track.band(2.0).w, 100.0);
    /// ```
    pub fn band(&self, fraction: f64) -> Rect {
        Rect {
            w: self.rail.w * fraction.clamp(0.0, 1.0),
            ..self.rail
        }
    }

    /// A tick across the track at `fraction` of its length.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::tiles::{Rect, Track};
    ///
    /// let track = Track { rail: Rect { x: 0.0, y: 0.0, w: 100.0, h: 3.0 } };
    /// assert!(track.tick(1.0).h > track.rail.h);
    /// ```
    pub fn tick(&self, fraction: f64) -> Rect {
        Rect {
            x: self.rail.x + self.rail.w * fraction.clamp(0.0, 1.0) - 1.0,
            y: self.rail.y - 3.0,
            w: 2.0,
            h: 9.0,
        }
    }
}

/// A GPU package's die in the middle, and its memory stacks down each side. The stacks are left out
/// when too small to see.
///
/// # Examples
///
/// ```
/// use glurmo_model::tiles::{Chip, Rect};
/// # let node: glurmo_model::Node = serde_json::from_str(r#"{
/// #     "name": "g1", "partitions": [], "state": "idle", "flags": [], "state_raw": "IDLE",
/// #     "reason": null, "cpus": 8, "cpus_alloc": 0, "sockets": 1, "cores": 4, "load": null,
/// #     "mem_mb": 0, "mem_alloc_mb": 0, "mem_free_mb": null, "gpus": 1, "gpus_used": 0,
/// #     "gpu_model": "V100", "features": []
/// # }"#).unwrap();
///
/// let chip = Chip::in_package(Rect { x: 0.0, y: 0.0, w: 36.0, h: 36.0 }, &node);
/// assert_eq!(chip.stacks.len(), 4, "a V100 has two a side");
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Chip {
    /// The die.
    pub die: Rect,
    /// The memory stacks.
    pub stacks: Vec<Rect>,
}

impl Chip {
    /// The die and stacks in the GPU package `rect` on `node`.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::tiles::{Chip, Rect};
    /// # let node: glurmo_model::Node = serde_json::from_str(r#"{
    /// #     "name": "g1", "partitions": [], "state": "idle", "flags": [], "state_raw": "IDLE",
    /// #     "reason": null, "cpus": 8, "cpus_alloc": 0, "sockets": 1, "cores": 4, "load": null,
    /// #     "mem_mb": 0, "mem_alloc_mb": 0, "mem_free_mb": null, "gpus": 1, "gpus_used": 0,
    /// #     "gpu_model": "H200", "features": []
    /// # }"#).unwrap();
    ///
    /// assert!(Chip::in_package(Rect { x: 0.0, y: 0.0, w: 10.0, h: 10.0 }, &node).stacks.is_empty());
    /// ```
    pub fn in_package(rect: Rect, node: &Node) -> Self {
        let (die_w, die_h) = ((rect.w * 0.44).round(), (rect.h * 0.5).round());
        let die = Rect {
            x: rect.x + (rect.w - die_w) / 2.0,
            y: rect.y + (rect.h - die_h) / 2.0,
            w: die_w,
            h: die_h,
        };
        let stacks = memory_stacks(node);
        let count = f64::from(stacks);
        let stack_h = (die.h - (count - 1.0) * 2.0) / count;
        let stack_w = (rect.w - die.w) / 2.0 - 5.0;
        let stacks = if stack_h >= 2.0 && stack_w >= 2.0 {
            (0..stacks)
                .flat_map(|i| {
                    [die.x - stack_w - 2.0, die.x + die.w + 2.0].map(|x| Rect {
                        x,
                        y: die.y + f64::from(i) * (stack_h + 2.0),
                        w: stack_w,
                        h: stack_h,
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        Self { die, stacks }
    }
}

/// HBM stacks on each side of a GPU's die: a V100 has four in all, and newer parts such as the H200 six.
fn memory_stacks(node: &Node) -> u32 {
    match node.gpu_model.as_deref() {
        Some("V100") => 2,
        _ => 3,
    }
}

/// Where one group's title goes.
///
/// # Examples
///
/// ```
/// use glurmo_model::summary::NodeGroup;
/// use glurmo_model::tiles::Board;
///
/// let groups = [NodeGroup { name: "cpu".into(), nodes: Vec::new() }];
/// assert_eq!(Board::fit(&groups, 800.0, 600.0).labels[0].group, 0);
/// ```
#[derive(Debug, PartialEq)]
pub struct Label {
    /// Which group, by index into the groups.
    pub group: usize,
    /// The title's left edge.
    pub x: f64,
    /// The title's top.
    pub y: f64,
    /// The width of the group's tiles below it.
    pub w: f64,
}

/// How a board's tiles look.
///
/// # Examples
///
/// ```
/// use glurmo_model::tiles::{Board, Style};
///
/// assert_eq!(Board::fit(&[], 800.0, 600.0).style, Style::Full);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// A grid of cores, with or without gauges.
    Full,
    /// A name and a bar of cores by user, over each other or on one line.
    Brief {
        /// Whether the name and bar share one line.
        one_line: bool,
    },
}

/// Every tile and title, and the height they take.
///
/// # Examples
///
/// ```
/// use glurmo_model::tiles::Board;
///
/// let board = Board::fit(&[], 800.0, 600.0);
/// assert!(board.tiles.is_empty());
/// ```
#[derive(Debug, PartialEq)]
pub struct Board<'a> {
    /// The tiles.
    pub tiles: Vec<Tile<'a>>,
    /// The titles.
    pub labels: Vec<Label>,
    /// The height the board needs.
    pub height: f64,
    /// How the tiles look.
    pub style: Style,
}

impl<'a> Board<'a> {
    /// Lays out `groups` in a panel `width` wide, at the largest core pitch whose board fits `height`.
    /// Tiles keep their gauges while cores stay at least the smallest gauged pitch, and drop them
    /// after. Tiles go brief when nothing fits, and take the smallest brief style when even that
    /// overflows.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::summary::NodeGroup;
    /// use glurmo_model::tiles::{Board, Style};
    /// # let node: glurmo_model::Node = serde_json::from_str(r#"{
    /// #     "name": "z1", "partitions": [], "state": "idle", "flags": [], "state_raw": "IDLE",
    /// #     "reason": null, "cpus": 104, "cpus_alloc": 0, "sockets": 2, "cores": 52, "load": null,
    /// #     "mem_mb": 0, "mem_alloc_mb": 0, "mem_free_mb": null, "gpus": 0, "gpus_used": 0,
    /// #     "gpu_model": null, "features": []
    /// # }"#).unwrap();
    ///
    /// let groups = [NodeGroup { name: "cpu".into(), nodes: vec![&node] }];
    /// assert_eq!(Board::fit(&groups, 800.0, 600.0).style, Style::Full);
    /// assert_eq!(Board::fit(&groups, 800.0, 20.0).style, Style::Brief { one_line: true });
    /// ```
    pub fn fit(groups: &[NodeGroup<'a>], width: f64, height: f64) -> Self {
        let with_gauges = GAUGED_PITCHES
            .rev()
            .map(|pitch| Fit::Full(Pitch::new(pitch, true)));
        let bare = PITCHES
            .rev()
            .map(|pitch| Fit::Full(Pitch::new(pitch, false)));
        let brief = BRIEFS.map(Fit::Brief);
        let mut board = None;
        for fit in with_gauges.chain(bare).chain(brief) {
            let packed = pack(groups, width, fit);
            if packed.height <= height {
                return packed;
            }
            board = Some(packed);
        }
        board.unwrap_or_else(|| pack(groups, width, Fit::Brief(BRIEFS[1])))
    }

    /// The node whose tile holds `(x, y)`, and what part of it the point is on. A point in the gap
    /// between two cores counts as the nearer one.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::summary::NodeGroup;
    /// use glurmo_model::tiles::{Board, Spot};
    /// # let node: glurmo_model::Node = serde_json::from_str(r#"{
    /// #     "name": "z1", "partitions": [], "state": "idle", "flags": [], "state_raw": "IDLE",
    /// #     "reason": null, "cpus": 8, "cpus_alloc": 0, "sockets": 1, "cores": 4, "load": null,
    /// #     "mem_mb": 0, "mem_alloc_mb": 0, "mem_free_mb": null, "gpus": 0, "gpus_used": 0,
    /// #     "gpu_model": null, "features": []
    /// # }"#).unwrap();
    ///
    /// let groups = [NodeGroup { name: "cpu".into(), nodes: vec![&node] }];
    /// let board = Board::fit(&groups, 800.0, 600.0);
    /// let core = board.tiles[0].cores[2];
    /// assert_eq!(board.spot_at(core.x + 1.0, core.y + 1.0), Some((&node, Spot::Core(2))));
    /// assert_eq!(board.spot_at(0.0, 0.0), None);
    /// ```
    pub fn spot_at(&self, x: f64, y: f64) -> Option<(&'a Node, Spot)> {
        let tile = self.tiles.iter().find(|tile| tile.frame.holds(x, y, 0.0))?;
        let near = |rects: &[Rect]| rects.iter().position(|rect| rect.holds(x, y, 1.0));
        let spot = near(&tile.cores)
            .map(Spot::Core)
            .or_else(|| near(&tile.gpus).map(Spot::Gpu))
            .unwrap_or(Spot::Tile);
        Some((tile.node, spot))
    }
}

/// A group's note: its node count, and cores and GPUs as held and total.
///
/// # Examples
///
/// ```
/// use glurmo_model::summary::NodeGroup;
/// use glurmo_model::tiles::note;
/// use glurmo_model::Cluster;
///
/// let group = NodeGroup { name: "cpu".into(), nodes: Vec::new() };
/// assert_eq!(note(&group, &Cluster::default().occupancy()), "0 nodes · 0/0 cores");
/// ```
pub fn note(group: &NodeGroup, occupancy: &Occupancies) -> String {
    note_of(
        group.nodes.len(),
        group.cores(occupancy),
        group.gpus(occupancy),
    )
}

fn note_of(count: usize, cores: Tally, gpus: Tally) -> String {
    let mut note = format!(
        "{count} node{} · {}/{} cores",
        if count == 1 { "" } else { "s" },
        thousands(cores.held),
        thousands(cores.total)
    );
    if gpus.total > 0 {
        let _ = write!(note, " · {}/{} gpus", gpus.held, gpus.total);
    }
    note
}

/// The widest a group's title and note can be, with its held counts as wide as its totals.
fn title_width(group: &NodeGroup) -> f64 {
    let full = |total: u32| Tally {
        total: u64::from(total),
        held: u64::from(total),
    };
    let cores = group.nodes.iter().map(|node| node.cores).sum();
    let gpus = group.nodes.iter().map(|node| node.gpus).sum();
    let note = note_of(group.nodes.len(), full(cores), full(gpus));
    #[expect(clippy::cast_precision_loss, reason = "a short text")]
    let width = group.name.chars().count() as f64 * TITLE_CHAR
        + 10.0
        + note.chars().count() as f64 * NOTE_CHAR;
    width
}

/// How tiles are sized while fitting a board.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fit {
    Full(Pitch),
    Brief(Brief),
}

/// A tile with no core grid: the node's name and one bar of its cores by user.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Brief {
    w: f64,
    h: f64,
    one_line: bool,
}

/// How a node's cores and GPUs arrange: sockets stacked, each a grid of rows.
struct Shape {
    sockets: u32,
    per_socket: u32,
    cols: u32,
    rows: u32,
    gpus: u32,
    gpus_per_row: u32,
}

impl Shape {
    /// A grid about six times wider than tall for each socket, and GPUs four to a row.
    fn of(node: &Node) -> Self {
        let sockets = node.sockets.max(1);
        let per_socket = node.cores.div_ceil(sockets).max(1);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a small positive count"
        )]
        let cols = (f64::from(per_socket) * 6.0).sqrt().ceil() as u32;
        let cols = cols.clamp(1, per_socket);
        Self {
            sockets,
            per_socket,
            cols,
            rows: per_socket.div_ceil(cols),
            gpus: node.gpus,
            gpus_per_row: node.gpus.clamp(1, 4),
        }
    }
}

/// Lengths that follow from the core pitch, and whether tiles have gauges.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pitch {
    gauges: bool,
    step: f64,
    gap: f64,
    socket_gap: f64,
    chip: f64,
    chip_gap: f64,
}

impl Pitch {
    fn new(pitch: u32, gauges: bool) -> Self {
        let pitch = f64::from(pitch);
        Self {
            gauges,
            step: pitch,
            gap: if pitch >= 10.0 { 2.0 } else { 1.0 },
            socket_gap: (pitch / 2.0).max(3.0),
            chip: pitch * 2.0,
            chip_gap: (pitch / 2.0).max(2.0),
        }
    }

    fn grid(&self, shape: &Shape) -> (f64, f64) {
        let socket_h = f64::from(shape.rows) * self.step - self.gap;
        let w = f64::from(shape.cols) * self.step - self.gap;
        let sockets = f64::from(shape.sockets);
        (w, sockets * socket_h + (sockets - 1.0) * self.socket_gap)
    }

    fn chips(&self, shape: &Shape) -> (f64, f64) {
        if shape.gpus == 0 {
            return (0.0, 0.0);
        }
        let per_row = f64::from(shape.gpus_per_row);
        let rows = f64::from(shape.gpus.div_ceil(shape.gpus_per_row));
        (
            per_row * self.chip + (per_row - 1.0) * self.chip_gap,
            rows * self.chip + (rows - 1.0) * self.chip_gap,
        )
    }

    /// The body's size: GPUs above the core grid.
    fn body(&self, shape: &Shape) -> (f64, f64) {
        let (grid_w, grid_h) = self.grid(shape);
        let (chips_w, chips_h) = self.chips(shape);
        let between = if shape.gpus > 0 { self.step } else { 0.0 };
        (grid_w.max(chips_w), grid_h + chips_h + between)
    }

    fn tile(&self, node: &Node) -> (f64, f64) {
        let (w, h) = self.body(&Shape::of(node));
        let foot = if self.gauges { FOOT } else { BARE_FOOT };
        ((w + 2.0 * PAD).max(MIN_TILE_W), HEAD + h + foot)
    }
}

/// Places each group's tiles in a grid under its title, and groups side by side while they fit the
/// width.
fn pack<'a>(groups: &[NodeGroup<'a>], width: f64, fit: Fit) -> Board<'a> {
    let mut board = Board {
        tiles: Vec::new(),
        labels: Vec::new(),
        height: 0.0,
        style: match fit {
            Fit::Full(_) => Style::Full,
            Fit::Brief(brief) => Style::Brief {
                one_line: brief.one_line,
            },
        },
    };
    let (mut x, mut y, mut shelf) = (MARGIN, MARGIN, 0.0_f64);
    for (index, group) in groups.iter().enumerate() {
        let (tile_w, tile_h) = group
            .nodes
            .iter()
            .map(|node| match &fit {
                Fit::Full(pitch) => pitch.tile(node),
                Fit::Brief(brief) => brief.tile(node),
            })
            .fold((0.0_f64, 0.0_f64), |(w, h), (nw, nh)| {
                (w.max(nw), h.max(nh))
            });
        let count = group.nodes.len().max(1);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a small positive count"
        )]
        let fits = (((width - 2.0 * MARGIN + GAP) / (tile_w + GAP))
            .floor()
            .max(1.0)) as usize;
        let cols = count.min(fits);
        let rows = count.div_ceil(cols);
        #[expect(clippy::cast_precision_loss, reason = "a small count")]
        let (cols_f, rows_f) = (cols as f64, rows as f64);
        let block_w = (cols_f * tile_w + (cols_f - 1.0) * GAP).max(title_width(group));
        let block_h = LABEL + rows_f * tile_h + (rows_f - 1.0) * GAP;
        if x > MARGIN && x + block_w > width - MARGIN {
            x = MARGIN;
            y += shelf + SHELF_GAP;
            shelf = 0.0;
        }
        board.labels.push(Label {
            group: index,
            x,
            y,
            w: block_w,
        });
        for (i, node) in group.nodes.iter().enumerate() {
            #[expect(clippy::cast_precision_loss, reason = "a small count")]
            let (col, row) = ((i % cols) as f64, (i / cols) as f64);
            let frame = Rect {
                x: x + col * (tile_w + GAP),
                y: y + LABEL + row * (tile_h + GAP),
                w: tile_w,
                h: tile_h,
            };
            board.tiles.push(match &fit {
                Fit::Full(pitch) => place(node, frame, pitch),
                Fit::Brief(brief) => place_brief(node, frame, brief),
            });
        }
        x += block_w + GROUP_GAP;
        shelf = shelf.max(block_h);
    }
    board.height = y + shelf + MARGIN;
    board
}

impl Brief {
    /// The GPU dots' side and the tile's inset.
    fn sizes(&self) -> (f64, f64) {
        if self.one_line {
            (5.0, 5.0)
        } else {
            (7.0, PAD)
        }
    }

    /// The tile's size: wider than its least width when one line must fit the name, a bar of at least
    /// 30 pixels and the GPU dots.
    fn tile(&self, node: &Node) -> (f64, f64) {
        if !self.one_line {
            return (self.w, self.h);
        }
        let (side, inset) = self.sizes();
        #[expect(clippy::cast_precision_loss, reason = "a short name")]
        let name_w = node.name.0.chars().count() as f64 * BRIEF_CHAR;
        let gpus_w = f64::from(node.gpus) * (side + 2.0) + 3.0;
        (
            self.w.max(2.0 * inset + name_w + 5.0 + 30.0 + gpus_w),
            self.h,
        )
    }
}

/// A node's name, bar and GPUs inside a brief tile `frame`. GPUs sit at the right, and on one line
/// the bar runs between the name and them.
fn place_brief<'a>(node: &'a Node, frame: Rect, brief: &Brief) -> Tile<'a> {
    let (side, inset) = brief.sizes();
    let gpu_x = |i: u32| frame.x + frame.w - inset - f64::from(node.gpus - i) * (side + 2.0) + 2.0;
    let gpus_left = gpu_x(0) - if node.gpus > 0 { 3.0 } else { 0.0 };
    let gpus = (0..node.gpus)
        .map(|i| Rect {
            x: gpu_x(i),
            y: frame.y + if brief.one_line { 6.5 } else { 5.0 },
            w: side,
            h: side,
        })
        .collect();
    #[expect(clippy::cast_precision_loss, reason = "a short name")]
    let name_w = node.name.0.chars().count() as f64 * BRIEF_CHAR;
    let bar = if brief.one_line {
        let x = frame.x + inset + name_w + 5.0;
        Rect {
            x,
            y: frame.y + 5.0,
            w: (gpus_left - x).max(4.0),
            h: 8.0,
        }
    } else {
        Rect {
            x: frame.x + inset,
            y: frame.y + 20.0,
            w: frame.w - 2.0 * inset,
            h: 8.0,
        }
    };
    Tile {
        node,
        frame,
        name: (frame.x + inset, frame.y + 13.0),
        head_right: frame.x + frame.w - inset,
        cores: Vec::new(),
        bar: Some(bar),
        gpus,
        gauges: None,
    }
}

/// A node's cores and GPUs inside `frame`, centered.
fn place<'a>(node: &'a Node, frame: Rect, pitch: &Pitch) -> Tile<'a> {
    let shape = Shape::of(node);
    let (body_w, _) = pitch.body(&shape);
    let (grid_w, _) = pitch.grid(&shape);
    let (chips_w, chips_h) = pitch.chips(&shape);
    let left = frame.x + (frame.w - body_w) / 2.0;
    let top = frame.y + HEAD;
    let gpus = (0..shape.gpus)
        .map(|i| Rect {
            x: left
                + (body_w - chips_w) / 2.0
                + f64::from(i % shape.gpus_per_row) * (pitch.chip + pitch.chip_gap),
            y: top + f64::from(i / shape.gpus_per_row) * (pitch.chip + pitch.chip_gap),
            w: pitch.chip,
            h: pitch.chip,
        })
        .collect();
    let grid_top = if shape.gpus > 0 {
        top + chips_h + pitch.step
    } else {
        top
    };
    let grid_left = left + (body_w - grid_w) / 2.0;
    let socket_h = f64::from(shape.rows) * pitch.step - pitch.gap + pitch.socket_gap;
    let cores = (0..node.cores)
        .map(|core| {
            let socket = f64::from(core / shape.per_socket);
            let k = core % shape.per_socket;
            Rect {
                x: grid_left + f64::from(k % shape.cols) * pitch.step,
                y: grid_top + socket * socket_h + f64::from(k / shape.cols) * pitch.step,
                w: pitch.step - pitch.gap,
                h: pitch.step - pitch.gap,
            }
        })
        .collect();
    let gauges = pitch.gauges.then(|| {
        let first = frame.y + frame.h - FOOT + PAD + GAUGE_RISE;
        Gauges {
            x: frame.x + PAD,
            baselines: [first, first + GAUGE_ROW],
            right: frame.x + frame.w - PAD,
        }
    });
    Tile {
        node,
        frame,
        name: (frame.x + PAD, frame.y + 14.0),
        head_right: frame.x + frame.w - PAD,
        cores,
        bar: None,
        gpus,
        gauges,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NodeName, NodeState};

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

    fn group<'a>(name: &str, nodes: &'a [Node]) -> NodeGroup<'a> {
        NodeGroup {
            name: name.into(),
            nodes: nodes.iter().collect(),
        }
    }

    #[test]
    fn a_point_finds_its_core_its_gpu_or_its_tile() {
        let nodes = [node("z1", 4, 0), node("g1", 4, 2)];
        let groups = [group("cpu", &nodes[..1]), group("gpu", &nodes[1..])];
        let board = Board::fit(&groups, 800.0, 600.0);
        let middle = |rect: &Rect| (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
        let cpu = &board.tiles[0];
        let (x, y) = middle(&cpu.cores[3]);
        assert_eq!(board.spot_at(x, y), Some((&nodes[0], Spot::Core(3))));
        let (x, y) = middle(&board.tiles[1].gpus[1]);
        assert_eq!(board.spot_at(x, y), Some((&nodes[1], Spot::Gpu(1))));
        let gap_x = cpu.cores[0].x + cpu.cores[0].w + 0.5;
        assert_eq!(
            board.spot_at(gap_x, cpu.cores[0].y).map(|(_, spot)| spot),
            Some(Spot::Core(0)),
            "a point in the gap after a core"
        );
        let name = (cpu.frame.x + 2.0, cpu.frame.y + 2.0);
        assert_eq!(board.spot_at(name.0, name.1), Some((&nodes[0], Spot::Tile)));
        assert_eq!(board.spot_at(799.0, 599.0), None);
    }

    #[test]
    fn a_roomy_panel_gets_the_largest_cores() {
        let nodes = [node("z1", 52, 0)];
        let board = Board::fit(&[group("cpu", &nodes)], 1_000.0, 1_000.0);
        assert_eq!(board.style, Style::Full);
        let core = board.tiles[0].cores[0];
        assert_eq!(core.w, 16.0, "pitch 18 less a gap of 2");
        assert_eq!(board.tiles[0].cores.len(), 52);
    }

    #[test]
    fn cores_shrink_until_the_board_fits_then_go_brief() {
        let nodes: Vec<Node> = (0..40).map(|i| node(&format!("z{i}"), 52, 0)).collect();
        let groups = [group("cpu", &nodes)];
        let roomy = Board::fit(&groups, 1_400.0, 2_000.0);
        let tight = Board::fit(&groups, 1_400.0, 600.0);
        assert!(tight.tiles[0].cores[0].w < roomy.tiles[0].cores[0].w);
        assert!(tight.height <= 600.0);
        let cramped = Board::fit(&groups, 1_400.0, 150.0);
        assert!(matches!(cramped.style, Style::Brief { .. }));
        assert_eq!(cramped.tiles[0].cores, []);
    }

    #[test]
    fn sockets_stack_and_gpus_sit_above_the_cores() {
        let nodes = [node("g1", 16, 4)];
        let board = Board::fit(&[group("gpu", &nodes)], 600.0, 600.0);
        let tile = &board.tiles[0];
        let first_socket = tile.cores[0].y;
        let second_socket = tile.cores[8].y;
        assert!(second_socket > first_socket, "core 8 starts socket 1");
        assert_eq!(tile.gpus.len(), 4);
        assert!(tile.gpus.iter().all(|gpu| gpu.y < first_socket));
        for rect in tile.cores.iter().chain(&tile.gpus) {
            assert!(rect.x >= tile.frame.x && rect.x + rect.w <= tile.frame.x + tile.frame.w);
        }
    }

    #[test]
    fn small_groups_share_a_row_and_big_ones_wrap() {
        let cpu: Vec<Node> = (0..3).map(|i| node(&format!("c{i}"), 16, 0)).collect();
        let gpu = [node("g1", 16, 4)];
        let groups = [group("cpu", &cpu), group("gpu", &gpu)];
        let board = Board::fit(&groups, 2_000.0, 2_000.0);
        assert_eq!(board.labels[0].y, board.labels[1].y, "side by side");
        assert!(board.labels[1].x > board.labels[0].x + board.labels[0].w);
        let narrow = Board::fit(&groups, 300.0, 2_000.0);
        assert!(narrow.labels[1].y > narrow.labels[0].y, "wrapped");
    }

    #[test]
    fn a_one_node_group_leaves_room_for_its_title() {
        let skylake = [node("z1054", 36, 0)];
        let gpu = [node("g1", 16, 4)];
        let board = Board::fit(
            &[group("skylake", &skylake), group("gpu", &gpu)],
            2_000.0,
            2_000.0,
        );
        let first = &board.labels[0];
        assert!(first.w >= title_width(&group("skylake", &skylake)));
        assert!(
            board.labels[1].x >= first.x + first.w,
            "titles do not overlap"
        );
    }

    /// zlurm's node shapes in 2026: 24, 14 and 1 CPU nodes, then 9 V100 nodes and 3 big GPU nodes.
    fn zlurm() -> [Vec<Node>; 5] {
        let many = |count: usize, cores, gpus| -> Vec<Node> {
            (0..count)
                .map(|i| node(&format!("n{i}"), cores, gpus))
                .collect()
        };
        [
            many(24, 52, 0),
            many(14, 44, 0),
            many(1, 36, 0),
            many(9, 16, 4),
            vec![
                node("js029", 128, 8),
                node("js031", 128, 8),
                node("z028", 128, 6),
            ],
        ]
    }

    #[test]
    fn zlurm_fits_full_tiles_in_a_tv_die_panel() {
        let nodes = zlurm();
        let groups: Vec<NodeGroup> = nodes.iter().map(|nodes| group("g", nodes)).collect();
        let board = Board::fit(&groups, 1_330.0, 690.0);
        assert_eq!(board.style, Style::Full);
        let roomy = Board::fit(&groups, 1_330.0, 2_000.0);
        assert!(
            roomy.tiles[0].gauges.is_some(),
            "gauges come back when there is room"
        );
    }

    #[test]
    fn zlurm_fits_a_small_tv_in_one_line_tiles() {
        let nodes = zlurm();
        let groups: Vec<NodeGroup> = nodes.iter().map(|nodes| group("g", nodes)).collect();
        let board = Board::fit(&groups, 940.0, 400.0);
        assert!(board.height <= 400.0, "{}", board.height);
    }

    #[test]
    fn one_line_tiles_widen_to_keep_a_bar_beside_many_gpus() {
        let nodes = [node("js029", 128, 8)];
        let tile = place_brief(
            &nodes[0],
            Rect {
                x: 0.0,
                y: 0.0,
                w: BRIEFS[1].tile(&nodes[0]).0,
                h: 18.0,
            },
            &BRIEFS[1],
        );
        assert!(tile.bar.unwrap().w >= 30.0);
        assert!(
            tile.gpus
                .iter()
                .all(|gpu| gpu.x > tile.bar.unwrap().x + 30.0)
        );
    }

    #[test]
    fn runs_fill_the_bar_in_proportion_and_leave_the_free_part_last() {
        let nodes = [node("z1", 8, 0)];
        let board = Board::fit(&[group("cpu", &nodes)], 800.0, 10.0);
        let tile = &board.tiles[0];
        let bar = tile.bar.unwrap();
        let runs = tile.runs(['a', 'b', 'b', 'b']);
        assert_eq!(runs.iter().map(|(_, c)| *c).collect::<Vec<_>>(), ['b', 'a']);
        assert_eq!(runs[0].0.x, bar.x);
        assert_eq!(runs[1].0.x, bar.x + runs[0].0.w);
        assert!((runs[1].0.x + runs[1].0.w - (bar.x + bar.w / 2.0)).abs() < 1e-9);
    }
}
