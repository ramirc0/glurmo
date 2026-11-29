//! Replays history: a playhead moving through the changes fetched ahead of it, and the cells that
//! change hands as it passes them. The views fetch the changes, keep time and paint.

use std::collections::{BTreeMap, HashMap, VecDeque};

use crate::summary::Ticker;
use crate::{AttemptKey, Cluster, Delta, Event, Login, NodeName, Occupancies, Owner, UnixTime};

/// The speeds offered, in seconds of history per second.
pub const SPEEDS: [u32; 5] = [1, 10, 60, 600, 3_600];

/// A moment this close to now, in seconds, is shown live rather than replayed.
pub const NEAR_NOW_S: f64 = 60.0;

/// How long a start flashes and an end glows, in seconds of history, as in the mockup.
const FLASH_S: f64 = 45.0;
const AFTERGLOW_S: f64 = 150.0;

/// A replay this close to now has caught up, and the live view takes over.
const CAUGHT_UP_S: f64 = 15.0;

/// Wall seconds of history to fetch ahead of the playhead, within five minutes to six hours of history.
/// At the top speed an hour of history passes each second, so shorter fetches would stall the playhead.
const AHEAD_S: f64 = 120.0;
const WINDOW_S: (f64, f64) = (300.0, 21_600.0);

/// Where a replay is.
///
/// # Examples
///
/// ```
/// use glurmo_model::replay::Playhead;
///
/// let paused = Playhead { at: 1_700_000_000.5, speed: None };
/// assert_eq!(paused.speed, None);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Playhead {
    /// The moment shown, in seconds since the epoch.
    pub at: f64,
    /// Seconds of history per second, or `None` while paused.
    pub speed: Option<u32>,
}

impl Playhead {
    /// The moment shown, to the second.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::UnixTime;
    /// use glurmo_model::replay::Playhead;
    ///
    /// let playhead = Playhead { at: 1_700_000_000.9, speed: Some(60) };
    /// assert_eq!(playhead.time(), UnixTime(1_700_000_000));
    /// ```
    pub fn time(self) -> UnixTime {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "seconds since 1970 fit in an i64"
        )]
        let seconds = self.at.floor() as i64;
        UnixTime(seconds)
    }
}

/// A core or GPU on a node.
///
/// # Examples
///
/// ```
/// use glurmo_model::replay::Cell;
///
/// assert_ne!(Cell::Core(0), Cell::Gpu(0));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cell {
    /// A core, by index.
    Core(usize),
    /// A GPU, by index.
    Gpu(usize),
}

/// A cell that changed hands, which the tiles light for a while: a flash when a start takes it, and
/// the old holder's color fading when an end frees it.
///
/// # Examples
///
/// ```
/// use glurmo_model::Login;
/// use glurmo_model::replay::Effect;
///
/// let flash = Effect { started: true, at: 100.0, login: Login("otter".to_owned()) };
/// assert!(flash.started);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Effect {
    /// Whether a start took the cell, rather than an end freeing it.
    pub started: bool,
    /// When, in seconds since the epoch.
    pub at: f64,
    /// Who took or freed it.
    pub login: Login,
}

impl Effect {
    /// How strongly it shows with the playhead at `now`: 1 when fresh, falling to 0, or `None` when over.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::Login;
    /// use glurmo_model::replay::Effect;
    ///
    /// let flash = Effect { started: true, at: 100.0, login: Login("otter".to_owned()) };
    /// assert_eq!(flash.strength(100.0), Some(1.0));
    /// assert_eq!(flash.strength(400.0), None, "long over");
    /// ```
    pub fn strength(&self, now: f64) -> Option<f64> {
        let span = if self.started { FLASH_S } else { AFTERGLOW_S };
        let age = now - self.at;
        (0.0..=span).contains(&age).then(|| 1.0 - age / span)
    }
}

/// Cells that just changed hands, by node.
pub type Effects = BTreeMap<NodeName, HashMap<Cell, Effect>>;

/// What a replay keeps between frames: the changes fetched ahead of the playhead, and the cells that
/// just changed hands. A seek starts a new one.
///
/// # Examples
///
/// ```
/// use glurmo_model::replay::{Playhead, Reel};
///
/// let mut playhead = Playhead { at: 1_000.0, speed: Some(60) };
/// let mut reel = Reel::at(playhead.at);
/// assert_eq!(reel.advance(&mut playhead, 1.0, 50_000.0), Some(vec![]));
/// assert_eq!(playhead.at, 1_000.0, "held until the cluster there arrives");
/// ```
#[derive(Debug, Default)]
pub struct Reel {
    /// Fetched changes the playhead has not reached.
    deltas: VecDeque<Delta>,
    /// How far the fetched changes reach, in seconds since the epoch.
    fetched_to: f64,
    /// Whether the cluster at the playhead is on its way, which holds the playhead.
    loading: bool,
    /// Whether a window of changes is on its way.
    fetching: bool,
    /// Cells that just changed hands, by node.
    pub effects: Effects,
}

impl Reel {
    /// A replay from `at`, in seconds since the epoch, that holds its playhead until [`Reel::loaded`].
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::replay::Reel;
    ///
    /// assert!(Reel::at(1_000.0).effects.is_empty());
    /// ```
    pub fn at(at: f64) -> Self {
        Self {
            fetched_to: at.floor(),
            loading: true,
            ..Self::default()
        }
    }

    /// Lets the playhead move, now that the cluster at its moment arrived.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::replay::{Playhead, Reel};
    ///
    /// let mut playhead = Playhead { at: 1_000.0, speed: Some(60) };
    /// let mut reel = Reel::at(playhead.at);
    /// reel.loaded();
    /// reel.wind(vec![], 2_000);
    /// reel.advance(&mut playhead, 1.0, 50_000.0);
    /// assert_eq!(playhead.at, 1_060.0);
    /// ```
    pub fn loaded(&mut self) {
        self.loading = false;
    }

    /// Moves `playhead` on by `elapsed_s` seconds of wall time, no further than the changes fetched,
    /// and hands out the changes it passed. `None` means it caught up with `now`, in seconds since the
    /// epoch, and the live view should take over.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::replay::{Playhead, Reel};
    ///
    /// let mut playhead = Playhead { at: 1_000.0, speed: Some(600) };
    /// let mut reel = Reel::at(playhead.at);
    /// reel.loaded();
    /// reel.wind(vec![], 1_300);
    /// assert_eq!(reel.advance(&mut playhead, 1.0, 50_000.0), Some(vec![]));
    /// assert_eq!(playhead.at, 1_300.0, "held at the end of the changes fetched");
    /// assert_eq!(reel.advance(&mut playhead, 1.0, 1_320.0), None, "near now");
    /// ```
    pub fn advance(
        &mut self,
        playhead: &mut Playhead,
        elapsed_s: f64,
        now: f64,
    ) -> Option<Vec<Delta>> {
        if let Some(speed) = playhead.speed.filter(|_| !self.loading) {
            let next = (playhead.at + elapsed_s * f64::from(speed)).min(self.fetched_to);
            if caught_up(next, self.fetched_to, now) {
                return None;
            }
            playhead.at = playhead.at.max(next);
        }
        let mut due = Vec::new();
        while self
            .deltas
            .front()
            .is_some_and(|delta| seconds(delta.at) <= playhead.at)
        {
            due.extend(self.deltas.pop_front());
        }
        Some(due)
    }

    /// The next window of changes to fetch, from and to in seconds since the epoch, when the playing
    /// `playhead` nears the end of those fetched and none is on its way. The window grows with the
    /// speed, and stops short of `now`, because the server answers only up to its own clock. Marks it
    /// as on its way until [`Reel::wind`].
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::replay::{Playhead, Reel};
    ///
    /// let playhead = Playhead { at: 1_000.0, speed: Some(1) };
    /// let mut reel = Reel::at(playhead.at);
    /// assert_eq!(reel.next_window(playhead, 50_000.0), None, "loading");
    /// reel.loaded();
    /// assert_eq!(reel.next_window(playhead, 50_000.0), Some((1_000, 1_300)));
    /// assert_eq!(reel.next_window(playhead, 50_000.0), None, "on its way");
    /// ```
    pub fn next_window(&mut self, playhead: Playhead, now: f64) -> Option<(i64, i64)> {
        let speed = playhead.speed?;
        if self.loading || self.fetching {
            return None;
        }
        let window = (AHEAD_S * f64::from(speed)).clamp(WINDOW_S.0, WINDOW_S.1);
        let (from, to) = next_window(self.fetched_to, playhead.at, window, now)?;
        self.fetching = true;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "seconds since 1970 fit in an i64"
        )]
        Some((from as i64, to as i64))
    }

    /// Takes `deltas`, the changes fetched up to `to`, in seconds since the epoch.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::replay::{Playhead, Reel};
    ///
    /// let playhead = Playhead { at: 1_000.0, speed: Some(1) };
    /// let mut reel = Reel::at(playhead.at);
    /// reel.loaded();
    /// let (_, to) = reel.next_window(playhead, 50_000.0).unwrap();
    /// reel.wind(vec![], to);
    /// assert_eq!(reel.next_window(playhead, 50_000.0), None, "far enough ahead");
    /// ```
    pub fn wind(&mut self, deltas: Vec<Delta>, to: i64) {
        self.deltas.extend(deltas);
        #[expect(clippy::cast_precision_loss, reason = "seconds fit in an f64")]
        let to = to as f64;
        self.fetched_to = to;
        self.fetching = false;
    }

    /// Applies `due` to `cluster`, recording each in `ticker` if given, and lights the cells that
    /// changed hands.
    ///
    /// # Examples
    ///
    /// ```
    /// # let json = r#"{
    /// #     "key": {"job": 4242, "submit": 1700000000}, "array": null, "login": "otter",
    /// #     "partitions": ["5days"], "state": "running", "state_raw": "RUNNING", "cpus": 8,
    /// #     "mem_mb": 16000, "gpus": 0, "time_limit_s": 86400, "start": 1700000100, "end": null,
    /// #     "nodes": ["z1001"], "reason": null, "name": "align"
    /// # }"#;
    /// # let node = r#"{
    /// #     "name": "z1001", "partitions": ["5days"], "state": "idle", "flags": [], "state_raw": "IDLE",
    /// #     "reason": null, "cpus": 8, "cpus_alloc": 0, "sockets": 1, "cores": 4, "load": null,
    /// #     "mem_mb": 64000, "mem_alloc_mb": 0, "mem_free_mb": null, "gpus": 0, "gpus_used": 0,
    /// #     "gpu_model": null, "features": []
    /// # }"#;
    /// use glurmo_model::{Cluster, Delta, Event, NodeName, UnixTime};
    /// use glurmo_model::replay::{Cell, Reel};
    ///
    /// let mut cluster = Cluster { nodes: vec![serde_json::from_str(node).unwrap()], ..Cluster::default() };
    /// let attempt = serde_json::from_str(json).unwrap();
    /// let started = Delta { seq: 1, at: UnixTime(1_700_000_100), events: vec![Event::Started { attempt }] };
    /// let mut reel = Reel::default();
    /// reel.apply(&mut cluster, &[started], None);
    /// assert_eq!(cluster.nodes[0].cpus_alloc, 8);
    /// let flashes = &reel.effects[&NodeName("z1001".to_owned())];
    /// assert!(flashes[&Cell::Core(0)].started);
    /// ```
    pub fn apply(&mut self, cluster: &mut Cluster, due: &[Delta], mut ticker: Option<&mut Ticker>) {
        let mut taken: HashMap<AttemptKey, (f64, Login)> = HashMap::new();
        let mut freed: HashMap<AttemptKey, (f64, Login)> = HashMap::new();
        let before = cluster.occupancy();
        for delta in due {
            let at = seconds(delta.at);
            for event in &delta.events {
                match event {
                    Event::Started { attempt } => {
                        taken.insert(attempt.key, (at, attempt.login.clone()));
                    }
                    Event::Ended { key, .. } => {
                        if let Some(running) = cluster.running.get(key) {
                            freed.insert(*key, (at, running.attempt.login.clone()));
                        }
                    }
                    _ => {}
                }
            }
            if let Some(ticker) = ticker.as_deref_mut() {
                ticker.record(cluster, delta);
            }
            cluster.apply(delta);
        }
        cluster.tally_allocation();
        let after = cluster.occupancy();
        self.light(&before, &freed, false);
        self.light(&after, &taken, true);
        let now = due.last().map_or(0.0, |delta| seconds(delta.at));
        for cells in self.effects.values_mut() {
            cells.retain(|_, effect| effect.strength(now).is_some());
        }
        self.effects.retain(|_, cells| !cells.is_empty());
    }

    /// Lights the cells in `occupancy` that the attempts in `held` hold, as `started` or ended.
    fn light(
        &mut self,
        occupancy: &Occupancies,
        held: &HashMap<AttemptKey, (f64, Login)>,
        started: bool,
    ) {
        for (node, cells) in occupancy {
            let cores = cells
                .cores
                .iter()
                .enumerate()
                .map(|(i, owner)| (Cell::Core(i), owner));
            let gpus = cells
                .gpus
                .iter()
                .enumerate()
                .map(|(i, owner)| (Cell::Gpu(i), owner));
            for (cell, owner) in cores.chain(gpus) {
                if let Some(Owner::Attempt(key)) = owner
                    && let Some((at, login)) = held.get(key)
                {
                    let effect = Effect {
                        started,
                        at: *at,
                        login: login.clone(),
                    };
                    self.effects
                        .entry(node.clone())
                        .or_default()
                        .insert(cell, effect);
                }
            }
        }
    }
}

/// A time as fractional seconds since the epoch, as the playhead counts them.
fn seconds(time: UnixTime) -> f64 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "seconds since 1970 fit in an f64"
    )]
    let seconds = time.0 as f64;
    seconds
}

/// Whether a playhead moving to `next` has caught up with `now`, and the live view should take over.
/// Windows stop [`CAUGHT_UP_S`] short of now when fetched, so a playhead held at the end of the changes
/// fetched has caught up once that end lies within twice that of now.
fn caught_up(next: f64, fetched_to: f64, now: f64) -> bool {
    next >= now - CAUGHT_UP_S || (next >= fetched_to && fetched_to >= now - 2.0 * CAUGHT_UP_S)
}

/// The next window of changes to fetch after `fetched_to`, once the playhead at `at` comes within half
/// a `window` of it. It stops short of `now` by [`CAUGHT_UP_S`], because the server answers only up to
/// its own clock, and the live view takes over there anyway.
fn next_window(fetched_to: f64, at: f64, window: f64, now: f64) -> Option<(f64, f64)> {
    let to = (fetched_to + window).min(now - CAUGHT_UP_S).floor();
    (fetched_to - at < window / 2.0 && to > fetched_to).then_some((fetched_to, to))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_playhead_at_the_end_of_the_changes_fetched_near_now_has_caught_up() {
        let now = 10_000.0;
        let (_, to) = next_window(9_800.0, 9_700.0, 600.0, now - 1.0).unwrap_or_default();
        assert!(caught_up(to, to, now), "held at the last window's end");
        assert!(
            !caught_up(5_000.0, 5_000.0, now),
            "waiting for the next window"
        );
        assert!(!caught_up(9_900.0, 9_984.0, now), "still replaying");
        assert!(caught_up(9_990.0, 9_995.0, now));
    }

    #[test]
    fn windows_come_when_the_playhead_nears_their_end_and_stop_short_of_now() {
        let now = 10_000.0;
        assert_eq!(next_window(5_000.0, 4_000.0, 600.0, now), None, "far ahead");
        assert_eq!(
            next_window(5_000.0, 4_800.0, 600.0, now),
            Some((5_000.0, 5_600.0))
        );
        assert_eq!(
            next_window(9_800.0, 9_700.0, 600.0, now),
            Some((9_800.0, now - CAUGHT_UP_S)),
            "the server cannot answer past its own now"
        );
        assert_eq!(next_window(now - CAUGHT_UP_S, 9_980.0, 600.0, now), None);
    }

    #[test]
    fn a_paused_playhead_stays_and_takes_only_what_it_already_passed() {
        let delta = |at| Delta {
            seq: 1,
            at: UnixTime(at),
            events: vec![],
        };
        let mut playhead = Playhead {
            at: 1_000.0,
            speed: None,
        };
        let mut reel = Reel::at(playhead.at);
        reel.loaded();
        reel.wind(vec![delta(1_000), delta(1_001)], 2_000);
        let due = reel.advance(&mut playhead, 5.0, 50_000.0);
        assert_eq!(due.map(|due| due.len()), Some(1));
        assert_eq!(playhead.at, 1_000.0);
    }
}
