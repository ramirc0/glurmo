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
/// The shortest and longest spans a timeline zooms to: an hour, and 90 days.
pub const SPANS_S: (i64, i64) = (3_600, 90 * 86_400);
/// How much one pixel of wheel zooms.
const ZOOM_PER_PX: f64 = 0.002;

/// What a chart's timeline was moved to show: a span, and an end.
///
/// # Examples
///
/// ```
/// use glurmo_model::chart::Timeline;
///
/// let following = Timeline::default();
/// assert_eq!((following.span_s, following.end), (None, None));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[must_use]
pub struct Timeline {
    /// How long, in seconds, or `None` for the view's own span.
    pub span_s: Option<i64>,
    /// Where it ends, or `None` to follow now.
    pub end: Option<UnixTime>,
}

impl Timeline {
    /// The stretch it shows of `usage`, `span_s` long unless a span was picked. While it follows now,
    /// it ends where `usage` was read up to.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::UnixTime;
    /// use glurmo_model::chart::{Stretch, Timeline};
    /// use glurmo_model::usage::Usage;
    ///
    /// let usage = Usage { to: UnixTime(90_000), ..Usage::default() };
    /// let stretch = Timeline::default().stretch(86_400, &usage);
    /// assert_eq!(stretch, Stretch { from: 3_600, span_s: 86_400 });
    /// let panned = Timeline { span_s: Some(3_600), end: Some(UnixTime(50_000)) };
    /// assert_eq!(panned.stretch(86_400, &usage), Stretch { from: 46_400, span_s: 3_600 });
    /// ```
    pub fn stretch(self, span_s: i64, usage: &Usage) -> Stretch {
        let span_s = self.span_s.unwrap_or(span_s);
        let end = self.end.map_or(usage.to.0, |end| end.0);
        Stretch {
            from: end - span_s,
            span_s,
        }
    }

    /// Moved `by_s` seconds later, following now again once it reaches `now`.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::UnixTime;
    /// use glurmo_model::chart::Timeline;
    ///
    /// let now = UnixTime(100_000);
    /// let back = Timeline::default().panned(-3_600, now);
    /// assert_eq!(back.end, Some(UnixTime(96_400)));
    /// assert_eq!(back.panned(7_200, now).end, None, "past now, it follows now");
    /// ```
    pub fn panned(self, by_s: i64, now: UnixTime) -> Self {
        let end = self.end.unwrap_or(now).0;
        Self {
            end: follow(end + by_s, now),
            ..self
        }
    }

    /// Zoomed by `wheel_px` pixels of wheel, out for more than 0, around the moment `before_end_s`
    /// before its end, which stays where it was. It spans `span_s` unless a span was picked. One that
    /// follows now goes on following it.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::UnixTime;
    /// use glurmo_model::chart::Timeline;
    ///
    /// let now = UnixTime(1_000_000);
    /// let following = Timeline::default().zoomed(86_400, -100_000.0, 0.0, now);
    /// assert_eq!(following, Timeline { span_s: Some(3_600), end: None }, "no shorter than an hour");
    /// let panned = Timeline { span_s: Some(7_200), end: Some(UnixTime(500_000)) };
    /// let zoomed = panned.zoomed(86_400, -346.6, 3_600.0, now);
    /// assert_eq!(zoomed.span_s, Some(3_600), "halved");
    /// assert_eq!(zoomed.end, Some(UnixTime(498_200)), "the middle stays put");
    /// ```
    pub fn zoomed(self, span_s: i64, wheel_px: f64, before_end_s: f64, now: UnixTime) -> Self {
        let span = self.span_s.unwrap_or(span_s);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_precision_loss,
            reason = "seconds fit in an f64 and back"
        )]
        let zoomed =
            ((span as f64 * (wheel_px * ZOOM_PER_PX).exp()) as i64).clamp(SPANS_S.0, SPANS_S.1);
        let end = self.end.unwrap_or(now).0;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_precision_loss,
            reason = "seconds fit in an f64 and back"
        )]
        let anchored = end - (before_end_s * (1.0 - zoomed as f64 / span as f64)) as i64;
        Self {
            span_s: Some(zoomed),
            end: self.end.and_then(|_| follow(anchored, now)),
        }
    }

    /// The timeline that shows moments `a` and `b` edge to edge, as a drag selects them. A stretch
    /// shorter than the shortest span widens around its middle, and one longer than the longest keeps
    /// its end. It follows now once it reaches `now`.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::UnixTime;
    /// use glurmo_model::chart::Timeline;
    ///
    /// let now = UnixTime(1_000_000);
    /// let picked = Timeline::spanning(UnixTime(30_000), UnixTime(10_000), now);
    /// assert_eq!(picked, Timeline { span_s: Some(20_000), end: Some(UnixTime(30_000)) });
    /// let short = Timeline::spanning(UnixTime(10_000), UnixTime(10_600), now);
    /// assert_eq!(short, Timeline { span_s: Some(3_600), end: Some(UnixTime(12_100)) });
    /// let long = Timeline::spanning(UnixTime(0), UnixTime(100 * 86_400), UnixTime(i64::MAX));
    /// assert_eq!(long, Timeline { span_s: Some(90 * 86_400), end: Some(UnixTime(100 * 86_400)) });
    /// ```
    pub fn spanning(a: UnixTime, b: UnixTime, now: UnixTime) -> Self {
        let (from, to) = (a.0.min(b.0), a.0.max(b.0));
        let span = (to - from).clamp(SPANS_S.0, SPANS_S.1);
        let end = if to - from < span {
            from + (to - from) / 2 + span / 2
        } else {
            to
        };
        Self {
            span_s: Some(span),
            end: follow(end, now),
        }
    }
}

/// An end at `end`, or `None` to follow now once it reaches `now`.
fn follow(end: i64, now: UnixTime) -> Option<UnixTime> {
    (end < now.0).then_some(UnixTime(end))
}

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
    /// The graph and queue strip where the stretch runs past the usage read for it, so that an empty
    /// stretch there means not read yet rather than idle.
    pub unread: Vec<Rect>,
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
        let unread = [
            (from, from.max(usage.from.0)),
            (usage.to.0.min(from + span_s), from + span_s),
        ]
        .into_iter()
        .map(|(start, end)| (edge(start), edge(end)))
        .filter(|(x, right)| right > x)
        .map(|(x, right)| Rect {
            x,
            y: 0.0,
            w: right - x,
            h: graph_h + QUEUE,
        })
        .collect();
        Some(Self {
            scale,
            graph_h,
            bands,
            queue,
            unread,
            stretch,
            graph_w,
        })
    }

    /// Time labels on whole steps in a time zone `offset_s` seconds east of UTC, as often as they stay
    /// apart. Steps under a day label the time, and longer ones the date. On a chart longer than a day,
    /// midnights label the date too, so the days can be told apart. The views drop labels that run
    /// past the graph's right edge, at [`Chart::right`].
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
                dated: every >= DAY_S || (span_s > DAY_S && (at + offset_s) % DAY_S == 0),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_the_usage_does_not_cover_is_unread() {
        let usage = Usage {
            from: UnixTime(1_000),
            to: UnixTime(2_000),
            step_s: 100,
            ..Usage::default()
        };
        let cluster = Cluster::default();
        let lay_out = |from, span_s| {
            let stretch = Stretch { from, span_s };
            let chart = Chart::lay_out(
                &usage,
                &cluster,
                StackBy::Name,
                stretch,
                LABELS + 200.0,
                140.0,
            );
            chart.unwrap().unread
        };
        let tall = 140.0 - AXIS;
        assert_eq!(
            lay_out(500, 2_000),
            [
                Rect {
                    x: LABELS,
                    y: 0.0,
                    w: 50.0,
                    h: tall
                },
                Rect {
                    x: LABELS + 150.0,
                    y: 0.0,
                    w: 50.0,
                    h: tall
                },
            ],
            "a quarter either side"
        );
        assert_eq!(lay_out(1_000, 1_000), [], "covered");
        assert_eq!(
            lay_out(3_000, 1_000),
            [Rect {
                x: LABELS,
                y: 0.0,
                w: 200.0,
                h: tall
            }],
            "all of it, once"
        );
    }

    #[test]
    fn a_chart_over_a_day_long_dates_its_midnights() {
        let (usage, cluster) = (Usage::default(), Cluster::default());
        let stretch = Stretch {
            from: 0,
            span_s: 8 * DAY_S,
        };
        let chart = Chart::lay_out(
            &usage,
            &cluster,
            StackBy::Name,
            stretch,
            LABELS + 1_900.0,
            140.0,
        )
        .unwrap();
        let ticks = chart.ticks(0);
        assert_eq!(ticks[1].at, UnixTime(DAY_S), "every 12 hours");
        let dated: Vec<_> = ticks.iter().map(|tick| tick.dated).collect();
        assert_eq!(
            dated[..4],
            [false, true, false, true],
            "midnights carry the date"
        );
    }

    #[test]
    fn a_day_long_chart_labels_only_times() {
        let (usage, cluster) = (Usage::default(), Cluster::default());
        let stretch = Stretch {
            from: 0,
            span_s: DAY_S,
        };
        let chart = Chart::lay_out(
            &usage,
            &cluster,
            StackBy::Name,
            stretch,
            LABELS + 960.0,
            140.0,
        )
        .unwrap();
        assert!(chart.ticks(0).iter().all(|tick| !tick.dated));
    }
}
