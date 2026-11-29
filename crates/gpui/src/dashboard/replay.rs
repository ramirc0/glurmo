//! Replays history: the cluster at a past moment, then its changes at a chosen speed. The live stream
//! carries on underneath, set aside, so going back to live is instant. `glurmo_model::replay` moves the
//! playhead and lights cells. This module fetches and keeps time.

use std::time::{Duration, Instant};

use glurmo_model::replay::{Playhead, Reel};
use glurmo_model::summary::Ticker;
use glurmo_model::{Cluster, Delta, UnixTime};
use gpui::{Context, Task};

use super::Dashboard;
use crate::feed::read_json;

/// How often the playhead moves.
const FRAME: Duration = Duration::from_millis(16);

/// A replay in progress. Dropping it stops its frames and drops what it was fetching.
pub struct Replay {
    /// Where it is.
    pub playhead: Playhead,
    /// The changes ahead of the playhead, and the cells that just changed hands.
    pub reel: Reel,
    /// The live view, kept current underneath.
    pub aside: Aside,
    /// When the last frame ran.
    last_frame: Option<Instant>,
    /// The cluster at the playhead or the next changes, on their way.
    fetch: Option<Task<()>>,
    /// Moves the playhead until dropped.
    #[expect(dead_code, reason = "held only to be dropped with the replay")]
    frames: Task<()>,
}

/// The live view a replay set aside.
pub struct Aside {
    /// The cluster.
    pub cluster: Cluster,
    /// Its starts and ends.
    pub ticker: Ticker,
}

impl Dashboard {
    /// Shows the cluster at `at`, in seconds since the epoch, setting the live cluster aside the first
    /// time. A replay already playing keeps its speed.
    pub fn seek(&mut self, at: f64, cx: &mut Context<Self>) {
        let (aside, speed) = self.replay.take().map_or_else(
            || {
                let aside = Aside {
                    cluster: self.cluster.clone(),
                    ticker: self.ticker.clone(),
                };
                (aside, None)
            },
            |replay| (replay.aside, replay.playhead.speed),
        );
        let playhead = Playhead { at, speed };
        let url = format!("{}/api/past?at={}", self.server, playhead.time().0);
        let http = cx.http_client();
        let load = cx.spawn(async move |view, cx| {
            let past = read_json::<Cluster>(&*http, &url).await;
            let _ = view.update(cx, |this, cx| match past {
                Ok(cluster) => this.show_past(cluster, cx),
                Err(error) => {
                    log::warn!("cannot replay: {error:#}");
                    this.live(cx);
                }
            });
        });
        let frames = cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor().timer(FRAME).await;
                if view.update(cx, Self::advance).is_err() {
                    return;
                }
            }
        });
        self.replay = Some(Replay {
            playhead,
            reel: Reel::at(at),
            aside,
            last_frame: None,
            fetch: Some(load),
            frames,
        });
        cx.notify();
    }

    /// Plays at `speed`, or pauses at `None`.
    pub fn play(&mut self, speed: Option<u32>, cx: &mut Context<Self>) {
        if let Some(replay) = &mut self.replay {
            replay.playhead.speed = speed;
            replay.last_frame = None;
            cx.notify();
        }
    }

    /// Goes back to the live cluster.
    pub fn live(&mut self, cx: &mut Context<Self>) {
        if let Some(replay) = self.replay.take() {
            self.cluster = replay.aside.cluster;
            self.ticker = replay.aside.ticker;
            self.occupancy = self.cluster.occupancy();
            self.refresh();
            cx.notify();
        }
    }

    /// Shows `cluster`, the cluster at the playhead, and lets the playhead move.
    fn show_past(&mut self, cluster: Cluster, cx: &mut Context<Self>) {
        let Some(replay) = &mut self.replay else {
            return;
        };
        replay.reel.loaded();
        replay.last_frame = None;
        replay.fetch = None;
        self.cluster = cluster;
        self.ticker = Ticker::default();
        self.occupancy = self.cluster.occupancy();
        self.refresh();
        cx.notify();
    }

    /// Moves the playhead on by the time since the last frame, applies the changes it passed, and
    /// fetches more ahead of it. Goes live once it catches up with now.
    fn advance(&mut self, cx: &mut Context<Self>) {
        let Some(replay) = &mut self.replay else {
            return;
        };
        let frame = cx.background_executor().now();
        let elapsed_s = replay
            .last_frame
            .map_or(0.0, |last| frame.duration_since(last).as_secs_f64());
        replay.last_frame = Some(frame);
        #[expect(clippy::cast_precision_loss, reason = "seconds fit in an f64")]
        let now = UnixTime::now().0 as f64;
        let before = replay.playhead;
        let Some(due) = replay.reel.advance(&mut replay.playhead, elapsed_s, now) else {
            self.live(cx);
            return;
        };
        if let Some(window) = replay.reel.next_window(replay.playhead, now) {
            replay.fetch = Some(Self::fetch_window(&self.server, window, cx));
        }
        let moved = replay.playhead != before;
        if !due.is_empty() {
            replay
                .reel
                .apply(&mut self.cluster, &due, Some(&mut self.ticker));
            self.occupancy = self.cluster.occupancy();
            self.refresh();
        } else if !replay.reel.effects.is_empty() {
            // The cells that changed hands fade as the playhead moves on.
            self.scene = None;
        }
        if moved || !due.is_empty() {
            cx.notify();
        }
    }

    /// Fetches the changes from and to the times in `window` from `server` into the replay.
    fn fetch_window(server: &str, (from, to): (i64, i64), cx: &mut Context<Self>) -> Task<()> {
        let url = format!("{server}/api/past/events?from={from}&to={to}");
        let http = cx.http_client();
        cx.spawn(async move |view, cx| {
            let deltas = read_json::<Vec<Delta>>(&*http, &url).await;
            let _ = view.update(cx, |this, cx| match deltas {
                Ok(deltas) => {
                    if let Some(replay) = &mut this.replay {
                        replay.reel.wind(deltas, to);
                    }
                }
                Err(error) => {
                    log::warn!("cannot replay further: {error:#}");
                    this.live(cx);
                }
            });
        })
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, px, size};

    use super::*;
    use crate::dashboard::News;
    use crate::fixtures;

    /// The busy fixture in a 1600 by 1300 window, with a server that answers for the past.
    fn busy_window(cx: &mut TestAppContext) -> (Entity<Dashboard>, &mut VisualTestContext) {
        cx.update(fixtures::serve_the_past);
        let (view, cx) = cx.add_window_view(|_, cx| fixtures::dashboard(cx));
        cx.simulate_resize(size(px(1600.), px(1300.)));
        cx.run_until_parked();
        (view, cx)
    }

    /// Lets `wall` time pass, a frame at a time.
    fn pass(wall: Duration, cx: &mut VisualTestContext) {
        let mut passed = Duration::ZERO;
        while passed < wall {
            cx.executor().advance_clock(FRAME);
            cx.run_until_parked();
            passed += FRAME;
        }
    }

    fn playhead(view: &Entity<Dashboard>, cx: &mut VisualTestContext) -> Playhead {
        view.read_with(cx, |this, _| {
            this.replay.as_ref().expect("a replay").playhead
        })
    }

    #[gpui::test]
    fn a_click_on_the_chart_replays_from_there_and_escape_goes_back_to_live(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = busy_window(cx);
        let ending = fixtures::ending();
        let chart = cx.debug_bounds("history").expect("a history chart");
        cx.simulate_click(chart.center(), Modifiers::none());
        let start = playhead(&view, cx);
        assert_eq!(start.speed, None, "paused");
        assert!(cx.debug_bounds("replay").is_some(), "a badge");
        pass(Duration::from_millis(500), cx);
        assert_eq!(playhead(&view, cx), start, "a paused replay holds still");
        cx.simulate_keystrokes("3");
        pass(Duration::from_secs(1), cx);
        let moved = playhead(&view, cx);
        assert_eq!(moved.speed, Some(60));
        assert!(
            (55.0..=65.0).contains(&(moved.at - start.at)),
            "a second at 60× moved {} s",
            moved.at - start.at
        );
        view.read_with(cx, |this, _| {
            assert!(
                !this.cluster.running.contains_key(&ending),
                "the past ended it"
            );
            let effects = &this.replay.as_ref().expect("a replay").reel.effects;
            assert!(!effects.is_empty(), "the cells it freed glow");
        });
        cx.simulate_keystrokes("escape");
        view.read_with(cx, |this, _| {
            assert!(this.replay.is_none());
            assert!(this.cluster.running.contains_key(&ending), "live again");
        });
        assert!(cx.debug_bounds("replay").is_none());
    }

    #[gpui::test]
    fn keys_typed_in_the_search_leave_the_replay_alone(cx: &mut TestAppContext) {
        let (view, cx) = busy_window(cx);
        view.update(cx, |this, cx| this.seek(1_794_696_400.0, cx));
        cx.run_until_parked();
        let search = cx.debug_bounds("search").expect("a search field");
        cx.simulate_click(search.center(), Modifiers::none());
        cx.simulate_input("3");
        assert_eq!(playhead(&view, cx).speed, None, "still paused");
        view.read_with(cx, |this, _| assert_eq!(this.picks.text, "3"));
        cx.simulate_keystrokes("escape");
        assert!(
            view.read_with(cx, |this, _| this.replay.is_some()),
            "escape left the search, not the replay"
        );
        cx.simulate_keystrokes("escape");
        assert!(view.read_with(cx, |this, _| this.replay.is_none()));
    }

    #[gpui::test]
    fn the_ticker_follows_the_cluster_on_screen(cx: &mut TestAppContext) {
        let (view, cx) = busy_window(cx);
        let ending = fixtures::ending();
        let at = UnixTime(1_794_700_000);
        let end = Delta {
            seq: 2,
            at,
            events: vec![glurmo_model::Event::Ended {
                key: ending,
                at,
                state: None,
            }],
        };
        let ticks = |view: &Entity<Dashboard>, cx: &mut VisualTestContext| {
            view.read_with(cx, |this, _| {
                let ticks = this.ticker.iter();
                ticks
                    .map(|tick| (tick.at, tick.started))
                    .collect::<Vec<_>>()
            })
        };
        view.update(cx, |this, _| this.take_news(vec![News::Delta(end.clone())]));
        assert_eq!(ticks(&view, cx), [(at, false)]);
        view.update(cx, |this, cx| this.seek(1_794_696_400.0, cx));
        cx.run_until_parked();
        assert_eq!(ticks(&view, cx), [], "the past starts with no ticks");
        view.update(cx, |this, _| {
            this.take_news(vec![News::Delta(Delta { seq: 3, ..end })]);
        });
        assert_eq!(ticks(&view, cx), [], "live ticks go aside");
        cx.simulate_keystrokes("3");
        pass(Duration::from_secs(1), cx);
        let replayed = ticks(&view, cx);
        assert_eq!(replayed.len(), 1, "the past ended a job: {replayed:?}");
        assert!(!replayed[0].1);
        cx.simulate_keystrokes("escape");
        assert_eq!(ticks(&view, cx), [(at, false)], "live again");
    }

    #[gpui::test]
    fn the_stream_goes_aside_while_a_replay_has_the_screen(cx: &mut TestAppContext) {
        let (view, cx) = busy_window(cx);
        let ending = fixtures::ending();
        view.update(cx, |this, cx| this.seek(1_794_696_400.0, cx));
        cx.run_until_parked();
        let at = UnixTime(1_794_700_000);
        let delta = Delta {
            seq: 2,
            at,
            events: vec![glurmo_model::Event::Ended {
                key: ending,
                at,
                state: None,
            }],
        };
        view.update(cx, |this, _| this.take_news(vec![News::Delta(delta)]));
        view.read_with(cx, |this, _| {
            assert!(
                this.cluster.running.contains_key(&ending),
                "the screen keeps the past"
            );
        });
        view.update(cx, Dashboard::live);
        view.read_with(cx, |this, _| {
            assert!(
                !this.cluster.running.contains_key(&ending),
                "the live end shows"
            );
        });
    }
}
