//! Layouts: split trees of panels, in the style of rmpc.

use serde::{Deserialize, Serialize};

/// A named arrangement of panels.
///
/// # Examples
///
/// ```
/// use glurmo_model::layout::{Layout, Pane};
///
/// let layout = Layout { name: "bare".into(), root: Pane::Users };
/// assert_eq!(layout.root, Pane::Users);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    /// The name shown in pickers.
    pub name: String,
    /// The outermost pane.
    pub root: Pane,
}

/// Where a pane sits in a split tree: the index of each split's child on the way down from the root.
///
/// # Examples
///
/// ```
/// use glurmo_model::layout::Path;
///
/// let path = Path::root().child(1).child(0);
/// assert_eq!(path.parent(), Some((Path::root().child(1), 0)));
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Path(Vec<usize>);

impl Path {
    /// The root pane.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::layout::Path;
    ///
    /// assert_eq!(Path::root().parent(), None);
    /// ```
    pub fn root() -> Self {
        Self::default()
    }

    /// The `index`th child of the split here.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::layout::Path;
    ///
    /// assert_ne!(Path::root().child(0), Path::root());
    /// ```
    #[must_use]
    pub fn child(&self, index: usize) -> Self {
        let mut steps = self.0.clone();
        steps.push(index);
        Self(steps)
    }

    /// The split this pane sits in and its index there, or `None` for the root.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::layout::Path;
    ///
    /// assert_eq!(Path::root().child(2).parent(), Some((Path::root(), 2)));
    /// ```
    pub fn parent(&self) -> Option<(Self, usize)> {
        let (&last, rest) = self.0.split_last()?;
        Some((Self(rest.to_vec()), last))
    }

    /// Every pane from the root down to this one, this one last.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::layout::Path;
    ///
    /// let path = Path::root().child(1);
    /// assert_eq!(path.lineage(), [Path::root(), path]);
    /// ```
    pub fn lineage(&self) -> Vec<Self> {
        (0..=self.0.len())
            .map(|depth| Self(self.0[..depth].to_vec()))
            .collect()
    }

    /// Whether `other` is this pane or inside it.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::layout::Path;
    ///
    /// let split = Path::root().child(1);
    /// assert!(split.holds(&split.child(0)));
    /// assert!(!split.holds(&Path::root()));
    /// ```
    pub fn holds(&self, other: &Self) -> bool {
        other.0.starts_with(&self.0)
    }
}

/// A split into sized panes, or one panel.
///
/// # Examples
///
/// ```
/// use glurmo_model::layout::{Direction, Pane, Size};
///
/// let pane = Pane::Split(Direction::Vertical, vec![(Size::Length(1), Pane::Header), (Size::Fill(1), Pane::Users)]);
/// assert!(matches!(pane, Pane::Split(Direction::Vertical, _)));
///
/// let old: Pane = serde_json::from_str(r#"{"Die": {"group": "Hardware"}}"#).unwrap();
/// assert!(matches!(old, Pane::Tiles { .. }), "the name from before the rename still reads");
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pane {
    /// Panes side by side or stacked, each with its size.
    Split(Direction, Vec<(Size, Pane)>),
    /// The cluster name, the time and the totals.
    Header,
    /// The key bindings.
    Keys,
    /// Every core and GPU, a tile per node, colored by the palette. Layouts from before the rename
    /// call it `Die`.
    #[serde(alias = "Die")]
    Tiles {
        /// How to group nodes.
        group: Grouping,
    },
    /// Who holds how many cores and GPUs.
    Users,
    /// What each user group's members hold.
    Groups,
    /// Pending jobs.
    Queue {
        /// How to sum them.
        by: QueueBy,
    },
    /// Each partition's load and limits.
    Partitions,
    /// Node health.
    Nodes,
    /// Cores in use and queue depth over time.
    History {
        /// How far back to show.
        span: Span,
        /// The order its users stack in.
        #[serde(default)]
        stack: StackBy,
    },
    /// Your own jobs.
    Mine,
    /// Running and pending jobs, grouped, to search and filter.
    Jobs,
    /// Starts and ends as they happen.
    Ticker,
}

impl Pane {
    /// The pane at `path` inside this one, or `None` when the path leads nowhere.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::layout::{Direction, Pane, Path, Size};
    ///
    /// let root = Pane::Split(Direction::Vertical, vec![(Size::Length(1), Pane::Header), (Size::Fill(1), Pane::Users)]);
    /// assert_eq!(root.at(&Path::root().child(1)), Some(&Pane::Users));
    /// assert_eq!(root.at(&Path::root().child(1).child(0)), None, "a panel has no children");
    /// ```
    pub fn at(&self, path: &Path) -> Option<&Self> {
        path.0.iter().try_fold(self, |pane, &index| match pane {
            Self::Split(_, children) => children.get(index).map(|(_, child)| child),
            _ => None,
        })
    }

    /// The pane at `path` inside this one, to change, or `None` when the path leads nowhere.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::layout::{Direction, Pane, Path, Size};
    ///
    /// let mut root = Pane::Split(Direction::Vertical, vec![(Size::Fill(1), Pane::Header)]);
    /// *root.at_mut(&Path::root().child(0)).unwrap() = Pane::Keys;
    /// assert_eq!(root.at(&Path::root().child(0)), Some(&Pane::Keys));
    /// ```
    pub fn at_mut(&mut self, path: &Path) -> Option<&mut Self> {
        path.0.iter().try_fold(self, |pane, &index| match pane {
            Self::Split(_, children) => children.get_mut(index).map(|(_, child)| child),
            _ => None,
        })
    }

    /// The kind of pane, as layout files name it.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::layout::{Pane, QueueBy};
    ///
    /// assert_eq!(Pane::Queue { by: QueueBy::Login }.kind(), "Queue");
    /// ```
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Split(..) => "Split",
            Self::Header => "Header",
            Self::Keys => "Keys",
            Self::Tiles { .. } => "Tiles",
            Self::Users => "Users",
            Self::Groups => "Groups",
            Self::Queue { .. } => "Queue",
            Self::Partitions => "Partitions",
            Self::Nodes => "Nodes",
            Self::History { .. } => "History",
            Self::Mine => "Mine",
            Self::Jobs => "Jobs",
            Self::Ticker => "Ticker",
        }
    }

    /// The pane's kind and options in a few words.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::layout::{Direction, Pane, QueueBy, Size, Span, StackBy};
    ///
    /// let week = Pane::History { span: Span::Days(7), stack: StackBy::Biggest };
    /// assert_eq!(week.label(), "History, 7 d");
    /// assert_eq!(Pane::Queue { by: QueueBy::Login }.label(), "Queue by user");
    /// let split = Pane::Split(Direction::Horizontal, vec![(Size::Fill(1), Pane::Users)]);
    /// assert_eq!(split.label(), "1 side by side");
    /// ```
    pub fn label(&self) -> String {
        match self {
            Self::Split(Direction::Horizontal, children) => {
                format!("{} side by side", children.len())
            }
            Self::Split(Direction::Vertical, children) => format!("{} stacked", children.len()),
            Self::Tiles { group } => format!("Tiles by {}", group.words()),
            Self::Queue {
                by: QueueBy::Partition,
            } => "Queue by partition".to_owned(),
            Self::Queue { by: QueueBy::Login } => "Queue by user".to_owned(),
            Self::History {
                span: Span::Hours(hours),
                ..
            } => format!("History, {hours} h"),
            Self::History {
                span: Span::Days(days),
                ..
            } => format!("History, {days} d"),
            other => other.kind().to_owned(),
        }
    }

    /// The longest span of the history panels in this pane and those inside it, in seconds, or `None`
    /// when it holds none.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::layout::{Direction, Pane, Size, Span, StackBy};
    ///
    /// let history = |span| Pane::History { span, stack: StackBy::default() };
    /// let pane = Pane::Split(
    ///     Direction::Vertical,
    ///     vec![(Size::Fill(1), history(Span::Hours(6))), (Size::Fill(1), history(Span::Days(2)))],
    /// );
    /// assert_eq!(pane.longest_history(), Some(172_800));
    /// assert_eq!(Pane::Users.longest_history(), None);
    /// ```
    pub fn longest_history(&self) -> Option<i64> {
        match self {
            Self::Split(_, children) => children
                .iter()
                .filter_map(|(_, child)| child.longest_history())
                .max(),
            Self::History { span, .. } => Some(span.seconds()),
            _ => None,
        }
    }
}

/// Which way a split runs.
///
/// # Examples
///
/// ```
/// use glurmo_model::layout::Direction;
///
/// assert_ne!(Direction::Vertical, Direction::Horizontal);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    /// Panes stacked top to bottom.
    Vertical,
    /// Panes side by side.
    Horizontal,
}

/// A pane's share of its split. Each maps onto the ratatui constraint of the same name.
/// On the web, a length counts lines of monospace text.
///
/// # Examples
///
/// ```
/// use glurmo_model::layout::Size;
///
/// let size: Size = serde_json::from_str(r#"{"Percentage": 66}"#).unwrap();
/// assert_eq!(size, Size::Percentage(66));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Size {
    /// Exactly this many lines or columns.
    Length(u16),
    /// This percentage of the split.
    Percentage(u16),
    /// A share of the space left over, by weight.
    Fill(u16),
    /// At least this many lines or columns.
    Min(u16),
}

/// How a panel groups nodes or jobs.
///
/// # Examples
///
/// ```
/// use glurmo_model::layout::Grouping;
///
/// assert_eq!(serde_json::to_string(&Grouping::Hardware).unwrap(), r#""Hardware""#);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Grouping {
    /// By hardware: CPU generation, core count and GPU model.
    Hardware,
    /// By partition.
    Partition,
}

/// How the queue panel sums pending jobs.
///
/// # Examples
///
/// ```
/// use glurmo_model::layout::QueueBy;
///
/// assert_eq!(serde_json::to_string(&QueueBy::Login).unwrap(), r#""Login""#);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum QueueBy {
    /// One row per partition, with the most common reason to wait.
    Partition,
    /// One row per user.
    Login,
}

/// The order a history panel stacks its users in, from the bottom up.
///
/// # Examples
///
/// ```
/// use glurmo_model::layout::StackBy;
///
/// assert_eq!(StackBy::default(), StackBy::FirstSeen);
/// assert!(StackBy::Biggest.place(Some(3), 900) < StackBy::Biggest.place(Some(0), 100));
/// assert!(StackBy::FirstSeen.place(Some(0), 100) < StackBy::FirstSeen.place(Some(3), 900));
/// assert_eq!(StackBy::Name.place(Some(3), 900), StackBy::Name.place(None, 0));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StackBy {
    /// In the order glurmo first saw each user, which never changes.
    #[default]
    FirstSeen,
    /// Whoever held the most over the stretch shown, at the bottom.
    Biggest,
    /// By login.
    Name,
}

impl Grouping {
    /// The grouping in a word, lowercase.
    fn words(self) -> &'static str {
        match self {
            Self::Hardware => "hardware",
            Self::Partition => "partition",
        }
    }
}

impl StackBy {
    /// Where a user stacks, lowest at the bottom, given the slot they were first seen in and the
    /// core-seconds they held over the stretch shown. Users with one place stack by login.
    #[must_use]
    pub fn place(self, seen: Option<u32>, held_core_s: u64) -> u64 {
        match self {
            Self::FirstSeen => seen.map_or(u64::MAX, u64::from),
            Self::Biggest => u64::MAX - held_core_s,
            Self::Name => 0,
        }
    }
}

/// A stretch of time back from now.
///
/// # Examples
///
/// ```
/// use glurmo_model::layout::Span;
///
/// assert_eq!(serde_json::to_string(&Span::Hours(24)).unwrap(), r#"{"Hours":24}"#);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Span {
    /// Hours.
    Hours(u32),
    /// Days.
    Days(u32),
}

impl Span {
    /// The span in seconds.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::layout::Span;
    ///
    /// assert_eq!(Span::Hours(2).seconds(), 7_200);
    /// assert_eq!(Span::Days(1).seconds(), 86_400);
    /// ```
    pub fn seconds(self) -> i64 {
        match self {
            Self::Hours(hours) => i64::from(hours) * 3_600,
            Self::Days(days) => i64::from(days) * 86_400,
        }
    }
}

impl Pane {
    /// Every panel, with the options a new one starts with, as a panel builder offers them.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::layout::Pane;
    ///
    /// assert!(Pane::PANELS.iter().all(|panel| panel.kind() != "Split"));
    /// ```
    pub const PANELS: [Self; 12] = [
        Self::Header,
        Self::Tiles {
            group: Grouping::Hardware,
        },
        Self::Users,
        Self::Groups,
        Self::Queue {
            by: QueueBy::Partition,
        },
        Self::Partitions,
        Self::Nodes,
        Self::History {
            span: Span::Hours(24),
            stack: StackBy::FirstSeen,
        },
        Self::Mine,
        Self::Jobs,
        Self::Ticker,
        Self::Keys,
    ];

    /// The size of the pane at `path` in its split. The root has none.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::layout::{Direction, Pane, Path, Size};
    ///
    /// let root = Pane::Split(Direction::Vertical, vec![(Size::Length(2), Pane::Header)]);
    /// assert_eq!(root.size(&Path::root().child(0)), Some(Size::Length(2)));
    /// assert_eq!(root.size(&Path::root()), None);
    /// ```
    pub fn size(&self, path: &Path) -> Option<Size> {
        let (parent, index) = path.parent()?;
        match self.at(&parent)? {
            Self::Split(_, children) => children.get(index).map(|(size, _)| *size),
            _ => None,
        }
    }

    /// The size of the pane at `path` in its split, to change. The root has none.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::layout::{Direction, Pane, Path, Size};
    ///
    /// let mut root = Pane::Split(Direction::Vertical, vec![(Size::Length(2), Pane::Header)]);
    /// *root.size_mut(&Path::root().child(0)).unwrap() = Size::Fill(1);
    /// assert_eq!(root.size(&Path::root().child(0)), Some(Size::Fill(1)));
    /// ```
    pub fn size_mut(&mut self, path: &Path) -> Option<&mut Size> {
        let (parent, index) = path.parent()?;
        match self.at_mut(&parent)? {
            Self::Split(_, children) => children.get_mut(index).map(|(size, _)| size),
            _ => None,
        }
    }

    /// Puts a copy of the pane at `path` beside it, running `direction`, and gives back the copy's
    /// path. A split already running that way gains a pane. Otherwise the pane becomes a split of two.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::layout::{Direction, Pane, Path};
    ///
    /// let mut root = Pane::Users;
    /// let copy = root.split(&Path::root(), Direction::Vertical).unwrap();
    /// assert_eq!(root.at(&copy), Some(&Pane::Users));
    /// ```
    pub fn split(&mut self, path: &Path, direction: Direction) -> Option<Path> {
        if let Some((parent, index)) = path.parent()
            && let Some(Self::Split(running, children)) = self.at_mut(&parent)
            && *running == direction
        {
            let copy = children.get(index)?.1.clone();
            children.insert(index + 1, (Size::Fill(1), copy));
            return Some(parent.child(index + 1));
        }
        let pane = self.at_mut(path)?;
        let copy = pane.clone();
        *pane = Self::Split(
            direction,
            vec![(Size::Fill(1), copy.clone()), (Size::Fill(1), copy)],
        );
        Some(path.child(1))
    }

    /// Takes out the pane at `path` and gives back the path of the split it was in. A split left with
    /// one pane gives way to that pane. The root stays.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::layout::{Direction, Pane, Path};
    ///
    /// let mut root = Pane::Users;
    /// let copy = root.split(&Path::root(), Direction::Vertical).unwrap();
    /// assert_eq!(root.remove(&copy), Some(Path::root()));
    /// assert_eq!(root, Pane::Users);
    /// ```
    pub fn remove(&mut self, path: &Path) -> Option<Path> {
        let (parent, index) = path.parent()?;
        let split = self.at_mut(&parent)?;
        let Self::Split(_, children) = split else {
            return None;
        };
        if index >= children.len() {
            return None;
        }
        children.remove(index);
        if children.len() == 1 {
            let (_, only) = children.remove(0);
            *split = only;
        }
        Some(parent)
    }

    /// Swaps the panes at `a` and `b`, each keeping the size of the slot it moves into. Nothing happens
    /// when one holds the other.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::layout::{Direction, Pane, Path, Size};
    ///
    /// let mut root = Pane::Split(
    ///     Direction::Vertical,
    ///     vec![(Size::Length(2), Pane::Header), (Size::Fill(1), Pane::Users)],
    /// );
    /// let (top, bottom) = (Path::root().child(0), Path::root().child(1));
    /// assert!(root.swap(&top, &bottom));
    /// assert_eq!(root.at(&top), Some(&Pane::Users));
    /// assert!(!root.swap(&Path::root(), &top), "the root holds every pane");
    /// ```
    pub fn swap(&mut self, a: &Path, b: &Path) -> bool {
        if a.holds(b) || b.holds(a) {
            return false;
        }
        let (Some(first), Some(second)) = (self.at(a).cloned(), self.at(b).cloned()) else {
            return false;
        };
        if let Some(pane) = self.at_mut(a) {
            *pane = second;
        }
        if let Some(pane) = self.at_mut(b) {
            *pane = first;
        }
        true
    }
}

impl Size {
    /// The kinds of size, as layout files name them.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::layout::Size;
    ///
    /// assert_eq!(Size::KINDS[0], Size::Length(1).kind());
    /// ```
    pub const KINDS: [&'static str; 4] = ["Length", "Percentage", "Fill", "Min"];

    /// The kind of size, as layout files name it.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::layout::Size;
    ///
    /// assert_eq!(Size::Percentage(70).kind(), "Percentage");
    /// ```
    pub fn kind(self) -> &'static str {
        match self {
            Self::Length(_) => "Length",
            Self::Percentage(_) => "Percentage",
            Self::Fill(_) => "Fill",
            Self::Min(_) => "Min",
        }
    }

    /// Its number: lines or columns, a percentage, or a weight.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::layout::Size;
    ///
    /// assert_eq!(Size::Fill(2).count(), 2);
    /// ```
    pub fn count(self) -> u16 {
        match self {
            Self::Length(count)
            | Self::Percentage(count)
            | Self::Fill(count)
            | Self::Min(count) => count,
        }
    }

    /// The size of the kind named `kind` with number `count`, a percentage held to 100. A kind it does
    /// not know fills.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::layout::Size;
    ///
    /// assert_eq!(Size::of("Min", 10), Size::Min(10));
    /// assert_eq!(Size::of("Percentage", 250), Size::Percentage(100));
    /// ```
    pub fn of(kind: &str, count: u16) -> Self {
        match kind {
            "Length" => Self::Length(count),
            "Percentage" => Self::Percentage(count.min(100)),
            "Min" => Self::Min(count),
            _ => Self::Fill(count),
        }
    }
}

/// A split's sizes after the gap after pane `gap` was dragged, given each pane's length in pixels
/// before and after.
///
/// A length or percentage beside the gap scales with its pane. When both panes beside the gap fill,
/// every fill in the split is weighted by its share of the filled space, in percent. A minimum stays,
/// because its pane's length does not say what the minimum should be.
///
/// # Examples
///
/// ```
/// use glurmo_model::layout::{Size, dragged};
///
/// let sizes = [Size::Percentage(70), Size::Fill(1)];
/// assert_eq!(
///     dragged(&sizes, 0, &[700.0, 300.0], &[600.0, 400.0]),
///     [Size::Percentage(60), Size::Fill(1)]
/// );
/// ```
pub fn dragged(sizes: &[Size], gap: usize, before: &[f64], after: &[f64]) -> Vec<Size> {
    let beside = |index: usize| index == gap || index == gap + 1;
    let both_fill = matches!(
        (sizes.get(gap), sizes.get(gap + 1)),
        (Some(Size::Fill(_)), Some(Size::Fill(_)))
    );
    let filled: f64 = sizes
        .iter()
        .zip(after)
        .filter(|(size, _)| matches!(size, Size::Fill(_)))
        .map(|(_, length)| length)
        .sum();
    let scaled = |value: u16, index: usize| {
        let (from, to) = (before[index], after[index]);
        if from <= 0.0 {
            return value;
        }
        whole(f64::from(value) * to / from)
    };
    sizes
        .iter()
        .enumerate()
        .map(|(index, &size)| match size {
            Size::Length(lines) if beside(index) => Size::Length(scaled(lines, index)),
            Size::Percentage(share) if beside(index) => {
                Size::Percentage(scaled(share, index).min(100))
            }
            Size::Fill(_) if both_fill && filled > 0.0 => {
                Size::Fill(whole(100.0 * after[index] / filled))
            }
            other => other,
        })
        .collect()
}

/// `value` rounded to a whole number, at least 1.
fn whole(value: f64) -> u16 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to u16"
    )]
    let whole = value.round().clamp(1.0, f64::from(u16::MAX)) as u16;
    whole
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `Header` over `Tiles | (Users / Ticker)`, sized as the built-in layouts are.
    fn tree() -> Pane {
        Pane::Split(
            Direction::Vertical,
            vec![
                (Size::Length(2), Pane::Header),
                (
                    Size::Fill(1),
                    Pane::Split(
                        Direction::Horizontal,
                        vec![
                            (
                                Size::Percentage(70),
                                Pane::Tiles {
                                    group: Grouping::Hardware,
                                },
                            ),
                            (
                                Size::Fill(1),
                                Pane::Split(
                                    Direction::Vertical,
                                    vec![
                                        (Size::Length(12), Pane::Users),
                                        (Size::Fill(1), Pane::Ticker),
                                    ],
                                ),
                            ),
                        ],
                    ),
                ),
            ],
        )
    }

    fn path(steps: &[usize]) -> Path {
        steps
            .iter()
            .fold(Path::root(), |path, &index| path.child(index))
    }

    #[test]
    fn paths_find_panes_and_their_sizes() {
        let mut root = tree();
        assert_eq!(root.at(&path(&[1, 1, 1])), Some(&Pane::Ticker));
        assert_eq!(root.at(&path(&[0, 0])), None, "a panel has no children");
        assert_eq!(root.at(&path(&[5])), None);
        assert_eq!(
            root.size_mut(&path(&[1, 0])),
            Some(&mut Size::Percentage(70))
        );
        assert_eq!(root.size_mut(&Path::root()), None);
        assert_eq!(root.size(&path(&[1, 1, 0])), Some(Size::Length(12)));
        assert_eq!(root.size(&Path::root()), None);
        assert_eq!(path(&[1, 1]).parent(), Some((path(&[1]), 1)));
        assert_eq!(
            path(&[1, 1]).lineage(),
            [Path::root(), path(&[1]), path(&[1, 1])]
        );
    }

    #[test]
    fn splitting_the_way_the_parent_runs_adds_a_sibling() {
        let mut root = tree();
        let copy = root.split(&path(&[1, 1, 0]), Direction::Vertical).unwrap();
        assert_eq!(copy, path(&[1, 1, 1]));
        assert_eq!(root.at(&copy), Some(&Pane::Users));
        assert_eq!(root.at(&path(&[1, 1, 2])), Some(&Pane::Ticker));
        assert_eq!(root.size_mut(&copy), Some(&mut Size::Fill(1)));
    }

    #[test]
    fn splitting_across_the_parent_nests_a_split_in_the_same_slot() {
        let mut root = tree();
        let copy = root.split(&path(&[0]), Direction::Horizontal).unwrap();
        assert_eq!(copy, path(&[0, 1]));
        assert_eq!(root.size_mut(&path(&[0])), Some(&mut Size::Length(2)));
        assert_eq!(root.at(&path(&[0, 0])), Some(&Pane::Header));
        assert_eq!(root.at(&copy), Some(&Pane::Header));
    }

    #[test]
    fn the_root_panel_splits_too() {
        let mut root = Pane::Users;
        let copy = root.split(&Path::root(), Direction::Vertical).unwrap();
        assert_eq!(copy, path(&[1]));
        assert!(matches!(&root, Pane::Split(Direction::Vertical, children) if children.len() == 2));
    }

    #[test]
    fn removing_one_of_two_leaves_the_other_in_the_parents_slot() {
        let mut root = tree();
        assert_eq!(root.remove(&path(&[1, 1, 0])), Some(path(&[1, 1])));
        assert_eq!(root.at(&path(&[1, 1])), Some(&Pane::Ticker));
        assert_eq!(root.size_mut(&path(&[1, 1])), Some(&mut Size::Fill(1)));
        assert_eq!(root.remove(&Path::root()), None);
    }

    #[test]
    fn removing_one_of_three_keeps_the_split() {
        let mut root = tree();
        root.split(&path(&[1, 1, 0]), Direction::Vertical);
        root.remove(&path(&[1, 1, 0]));
        assert_eq!(root.at(&path(&[1, 1, 0])), Some(&Pane::Users));
        assert_eq!(root.at(&path(&[1, 1, 1])), Some(&Pane::Ticker));
    }

    #[test]
    fn swapping_moves_panes_between_slots_but_not_into_themselves() {
        let mut root = tree();
        assert!(root.swap(&path(&[0]), &path(&[1, 1, 1])));
        assert_eq!(root.at(&path(&[0])), Some(&Pane::Ticker));
        assert_eq!(root.at(&path(&[1, 1, 1])), Some(&Pane::Header));
        assert_eq!(root.size_mut(&path(&[0])), Some(&mut Size::Length(2)));
        let before = root.clone();
        assert!(!root.swap(&path(&[1]), &path(&[1, 0])));
        assert_eq!(root, before);
    }

    #[test]
    fn dragging_scales_lengths_and_percentages_and_leaves_one_fill_alone() {
        let sizes = [Size::Length(2), Size::Fill(1)];
        assert_eq!(
            dragged(&sizes, 0, &[40.0, 1000.0], &[61.0, 979.0]),
            [Size::Length(3), Size::Fill(1)]
        );
        let sizes = [Size::Percentage(70), Size::Fill(1)];
        assert_eq!(
            dragged(&sizes, 0, &[700.0, 300.0], &[600.0, 400.0]),
            [Size::Percentage(60), Size::Fill(1)]
        );
        let sizes = [Size::Min(10), Size::Length(4)];
        assert_eq!(
            dragged(&sizes, 0, &[300.0, 80.0], &[340.0, 40.0]),
            [Size::Min(10), Size::Length(2)]
        );
    }

    #[test]
    fn dragging_between_two_fills_weighs_every_fill_by_its_share() {
        let sizes = [
            Size::Length(12),
            Size::Fill(1),
            Size::Fill(1),
            Size::Fill(2),
        ];
        let after = [240.0, 150.0, 50.0, 200.0];
        assert_eq!(
            dragged(&sizes, 1, &[240.0, 100.0, 100.0, 200.0], &after),
            [
                Size::Length(12),
                Size::Fill(38),
                Size::Fill(13),
                Size::Fill(50)
            ]
        );
    }

    #[test]
    fn lengths_never_drop_to_zero() {
        assert_eq!(
            dragged(
                &[Size::Length(2), Size::Fill(1)],
                0,
                &[40.0, 600.0],
                &[2.0, 638.0]
            ),
            [Size::Length(1), Size::Fill(1)]
        );
    }

    #[test]
    fn every_panel_has_its_own_kind() {
        let mut kinds: Vec<_> = Pane::PANELS.iter().map(Pane::kind).collect();
        kinds.sort_unstable();
        kinds.dedup();
        assert_eq!(kinds.len(), Pane::PANELS.len());
    }

    #[test]
    fn sizes_come_apart_and_back() {
        for size in [
            Size::Length(2),
            Size::Percentage(70),
            Size::Fill(1),
            Size::Min(10),
        ] {
            assert_eq!(Size::of(size.kind(), size.count()), size);
        }
        assert_eq!(
            Size::KINDS.map(|kind| Size::of(kind, 1).kind()),
            Size::KINDS
        );
    }
}
