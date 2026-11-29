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
