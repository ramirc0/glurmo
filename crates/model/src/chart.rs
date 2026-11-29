//! Where the history chart's parts go: cores in use over time, stacked by user, with the queue's depth
//! in a strip below and a time axis under that. The views paint it.

use std::collections::HashMap;

use crate::layout::StackBy;
use crate::tiles::Rect;
use crate::usage::Usage;
use crate::{Cluster, UnixTime};

/// The width of the axis labels left of the graph.
pub const LABELS: f64 = 52.0;
/// The narrowest graph worth drawing.
pub const COLUMN: f64 = 3.0;
/// The height of the queue strip under the graph.
pub const QUEUE: f64 = 22.0;
/// The height of the time axis under the queue strip.
pub const AXIS: f64 = 18.0;
/// Seconds between time labels. The axis takes the shortest that keeps labels this far apart.
const LABEL_EVERY_S: [i64; 14] = [
    300, 600, 900, 1_800, 3_600, 7_200, 10_800, 21_600, 43_200, 86_400, 172_800, 604_800,
    1_209_600, 2_592_000,
];
const LABEL_GAP: f64 = 90.0;
/// Closer than this to the canvas's right edge, the hover line's time goes left of the line.
pub const FLIP: f64 = 170.0;
/// A day. Ticks this far apart or more label the date rather than the time.
pub const DAY_S: i64 = 86_400;

/// The stretch of time a chart shows.
///
/// # Examples
///
/// ```
/// use glurmo_model::chart::Stretch;
///
/// let day = Stretch { from: 0, span_s: 86_400 };
/// assert_eq!(day.from + day.span_s, 86_400);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stretch {
    /// Its start, in seconds since 1970.
    pub from: i64,
    /// Its length in seconds.
    pub span_s: i64,
}

/// One user's share of one step.
///
/// # Examples
///
/// ```
/// use glurmo_model::chart::Band;
/// use glurmo_model::tiles::Rect;
///
/// let band = Band { login: "otter", rect: Rect { x: 52.0, y: 10.0, w: 3.0, h: 20.0 } };
/// assert_eq!(band.login, "otter");
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band<'a> {
    /// Whose cores.
    pub login: &'a str,
    /// Where it goes.
    pub rect: Rect,
}

/// A time label on the axis.
///
/// # Examples
///
/// ```
/// use glurmo_model::UnixTime;
/// use glurmo_model::chart::Tick;
///
/// let tick = Tick { x: 100.0, at: UnixTime(3_600), dated: false };
/// assert!(!tick.dated);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tick {
    /// Where its text starts.
    pub x: f64,
    /// The moment it labels.
    pub at: UnixTime,
    /// Whether it labels a date rather than a time of day.
    pub dated: bool,
}

/// A chart laid out on a canvas: the graph right of [`LABELS`], the queue strip under it, then the axis.
///
/// # Examples
///
/// ```
/// use glurmo_model::chart::{Chart, LABELS, Stretch};
/// use glurmo_model::layout::StackBy;
/// use glurmo_model::usage::{Step, Usage};
/// use glurmo_model::{Cluster, UnixTime};
///
/// let step = |at, key: &str, core_s, wait_s| Step { at: UnixTime(at), key: key.into(), core_s, wait_s };
/// let usage = Usage {
///     from: UnixTime(0),
///     to: UnixTime(600),
///     step_s: 300,
///     steps: vec![step(0, "otter", 1_200, 0), step(300, "otter", 600, 300), step(300, "heron", 600, 0)],
/// };
/// let stretch = Stretch { from: 0, span_s: 600 };
/// let chart = Chart::lay_out(&usage, &Cluster::default(), StackBy::Name, stretch, 652.0, 140.0)
///     .unwrap();
/// assert_eq!(chart.scale, 4, "the peak, as no node is installed");
/// assert_eq!(chart.graph_h, 100.0);
/// assert_eq!(chart.bands.len(), 3);
/// assert_eq!((chart.bands[0].login, chart.bands[0].rect.h), ("otter", 100.0));
/// assert_eq!((chart.bands[1].login, chart.bands[1].rect.x), ("heron", LABELS + 300.0));
/// assert_eq!(chart.queue.len(), 1, "only the second step had tasks waiting");
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Chart<'a> {
    /// The core count at the graph's top: every node's cores, or the peak if more were held.
    pub scale: u64,
    /// The graph's height. The queue strip starts under it.
    pub graph_h: f64,
    /// Each step's users, stacked up from the graph's floor.
    pub bands: Vec<Band<'a>>,
    /// Each step's tasks waiting, as bars up from the strip's floor, scaled to the deepest.
    pub queue: Vec<Rect>,
    stretch: Stretch,
    graph_w: f64,
}

impl<'a> Chart<'a> {
    /// `usage` over `stretch` on a `width` by `height` canvas, its users stacked as `stack` says, or
    /// `None` when the canvas is too small for a graph. Every order holds still while the stretch
    /// does, so the bands keep their places as the chart redraws. A bar edges whole pixels from its
    /// step's start to the next one's, so neighbors meet and each keeps its place in time however
    /// the chart is panned or zoomed. The scale counts every node's cores, up or not, so it holds
    /// still as nodes fail.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::chart::{Chart, Stretch};
    /// use glurmo_model::layout::StackBy;
    /// use glurmo_model::usage::Usage;
    /// use glurmo_model::Cluster;
    ///
    /// let stretch = Stretch { from: 0, span_s: 600 };
    /// let usage = Usage::default();
    /// let cluster = Cluster::default();
    /// assert!(Chart::lay_out(&usage, &cluster, StackBy::Name, stretch, 40.0, 140.0).is_none());
    /// assert!(Chart::lay_out(&usage, &cluster, StackBy::Name, stretch, 400.0, 140.0).is_some());
    /// ```
    pub fn lay_out(
        usage: &'a Usage,
        cluster: &Cluster,
        stack: StackBy,
        stretch: Stretch,
        width: f64,
        height: f64,
    ) -> Option<Self> {
        let graph_w = width - LABELS;
        let graph_h = height - QUEUE - AXIS;
        if graph_w < COLUMN || graph_h < 10.0 {
            return None;
        }
        let Stretch { from, span_s } = stretch;
        let held = usage.totals(from, from + span_s);
        let seen: HashMap<&str, u32> = cluster
            .users
            .values()
            .map(|user| (user.login.0.as_str(), user.color_slot))
            .collect();
        let place = |login: &str| {
            stack.place(
                seen.get(login).copied(),
                held.get(login).copied().unwrap_or(0),
            )
        };
        let bars: Vec<_> = usage
            .bars(from, from + span_s)
            .into_iter()
            .map(|(at, column)| (at, column.stacked_by(place)))
            .collect();
        #[expect(clippy::cast_precision_loss, reason = "seconds in view fit in an f64")]
        let edge = |at: i64| {
            let across = (at - from) as f64 / span_s as f64;
            LABELS + (across * graph_w).clamp(0.0, graph_w).floor()
        };
        let installed: u64 = cluster.nodes.iter().map(|node| u64::from(node.cores)).sum();
        let peak = bars
            .iter()
            .map(|(_, column)| column.cores.iter().map(|(_, cores)| cores).sum::<u64>())
            .max()
            .unwrap_or(0);
        let scale = installed.max(peak).max(1);
        let deepest = bars
            .iter()
            .map(|(_, column)| column.waiting)
            .max()
            .unwrap_or(0)
            .max(1);
        let (mut bands, mut queue) = (Vec::new(), Vec::new());
        for (at, column) in &bars {
            let (x, right) = (edge(at.0), edge(at.0 + usage.step_s.max(1)));
            let mut y = graph_h;
            for &(login, cores) in column.cores.iter().filter(|(_, cores)| *cores > 0) {
                #[expect(clippy::cast_precision_loss, reason = "core counts fit in an f64")]
                let h = graph_h * cores as f64 / scale as f64;
                let rect = Rect {
                    x,
                    y: y - h,
                    w: right - x,
                    h,
                };
                bands.push(Band { login, rect });
                y -= h;
            }
            if column.waiting > 0 {
                let floor = graph_h + QUEUE - 4.0;
                #[expect(clippy::cast_precision_loss, reason = "counts fit in an f64")]
                let h = ((QUEUE - 8.0) * column.waiting as f64 / deepest as f64).max(1.0);
                queue.push(Rect {
                    x,
                    y: floor - h,
                    w: right - x,
                    h,
                });
            }
        }
        Some(Self {
            scale,
            graph_h,
            bands,
            queue,
            stretch,
            graph_w,
        })
    }

    /// Time labels on whole steps in a time zone `offset_s` seconds east of UTC, as often as they stay
    /// apart. Steps under a day label the time, and longer ones the date. The views drop labels that
    /// run past the graph's right edge, at [`Chart::right`].
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::chart::{Chart, LABELS, Stretch};
    /// use glurmo_model::layout::StackBy;
    /// use glurmo_model::usage::Usage;
    /// use glurmo_model::{Cluster, UnixTime};
    ///
    /// let (usage, cluster) = (Usage::default(), Cluster::default());
    /// let stretch = Stretch { from: 100, span_s: 86_400 };
    /// let chart = Chart::lay_out(&usage, &cluster, StackBy::Name, stretch, 52.0 + 960.0, 140.0)
    ///     .unwrap();
    /// let ticks = chart.ticks(0);
    /// assert_eq!(ticks[0].at, UnixTime(10_800), "every three hours keeps labels 90 px apart");
    /// assert_eq!(ticks.len(), 8);
    /// assert!(!ticks[0].dated);
    /// assert_eq!(chart.ticks(3_600)[0].at, UnixTime(7_200), "on whole hours an hour east");
    /// ```
    pub fn ticks(&self, offset_s: i64) -> Vec<Tick> {
        let Stretch { from, span_s } = self.stretch;
        #[expect(clippy::cast_precision_loss, reason = "seconds fit in an f64")]
        let per_second = self.graph_w / span_s as f64;
        let every = LABEL_EVERY_S
            .into_iter()
            .find(|every| {
                #[expect(clippy::cast_precision_loss, reason = "seconds fit in an f64")]
                let every = *every as f64;
                every * per_second >= LABEL_GAP
            })
            .unwrap_or(LABEL_EVERY_S[LABEL_EVERY_S.len() - 1]);
        let first = (from + offset_s).div_euclid(every) * every + every - offset_s;
        (first..from + span_s)
            .step_by(usize::try_from(every).unwrap_or(usize::MAX))
            .map(|at| Tick {
                #[expect(clippy::cast_precision_loss, reason = "seconds fit in an f64")]
                x: LABELS + (at - from) as f64 * per_second,
                at: UnixTime(at),
                dated: every >= DAY_S,
            })
            .collect()
    }

    /// The graph's right edge.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::chart::{Chart, Stretch};
    /// use glurmo_model::layout::StackBy;
    /// use glurmo_model::usage::Usage;
    /// use glurmo_model::Cluster;
    ///
    /// let (usage, cluster) = (Usage::default(), Cluster::default());
    /// let stretch = Stretch { from: 0, span_s: 600 };
    /// let chart = Chart::lay_out(&usage, &cluster, StackBy::Name, stretch, 400.0, 140.0).unwrap();
    /// assert_eq!(chart.right(), 400.0);
    /// ```
    pub fn right(&self) -> f64 {
        LABELS + self.graph_w
    }

    /// The moment at `x` across the canvas, or `None` off the graph's sides.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::chart::{Chart, LABELS, Stretch};
    /// use glurmo_model::layout::StackBy;
    /// use glurmo_model::usage::Usage;
    /// use glurmo_model::{Cluster, UnixTime};
    ///
    /// let (usage, cluster) = (Usage::default(), Cluster::default());
    /// let stretch = Stretch { from: 1_000, span_s: 600 };
    /// let chart =
    ///     Chart::lay_out(&usage, &cluster, StackBy::Name, stretch, LABELS + 600.0, 140.0).unwrap();
    /// assert_eq!(chart.moment(LABELS + 150.0), Some(UnixTime(1_150)));
    /// assert_eq!(chart.moment(LABELS - 1.0), None);
    /// assert_eq!(chart.moment(chart.right() + 1.0), None);
    /// ```
    pub fn moment(&self, x: f64) -> Option<UnixTime> {
        let across = (x - LABELS) / self.graph_w;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_precision_loss,
            reason = "seconds fit in an f64 and back"
        )]
        (0.0..=1.0).contains(&across).then(|| {
            UnixTime(self.stretch.from + (across * self.stretch.span_s as f64).round() as i64)
        })
    }
}
