//! Replays history: the cluster at a past moment, then its changes at a chosen speed. The live stream
//! carries on underneath, set aside, so going back to live is instant. `glurmo_model::replay` moves the
//! playhead and lights cells. This module fetches and keeps time.

use glurmo_model::replay::{Playhead, Reel};
use glurmo_model::summary::Ticker;
use glurmo_model::{Cluster, Delta};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::feed::fetch;
use crate::state::State;

/// The live view, kept current while a replay has the screen.
struct Aside {
    cluster: Cluster,
    ticker: Ticker,
}

/// What a replay keeps between frames.
#[derive(Default)]
pub struct Engine {
    /// Counts seeks, so answers to an old one are dropped.
    generation: u64,
    /// The live view while a replay has the screen.
    aside: Option<Aside>,
    /// The changes ahead of the playhead, and the cells that just changed hands.
    pub reel: Reel,
    /// Whether frames are running.
    animating: bool,
    /// When the last frame ran, in milliseconds since the epoch.
    last_frame_ms: Option<f64>,
}

impl Engine {
    /// Applies `change` to the live view a replay set aside, or hands it back when none is.
    fn change_aside<F: FnOnce(&mut Cluster, &mut Ticker)>(&mut self, change: F) -> Option<F> {
        let Some(aside) = &mut self.aside else {
            return Some(change);
        };
        change(&mut aside.cluster, &mut aside.ticker);
        None
    }
}

/// Changes the live view: the one set aside while a replay has the screen, or else the one shown.
pub fn update_live(state: State, change: impl FnOnce(&mut Cluster, &mut Ticker)) {
    let mut unapplied = None;
    state
        .engine
        .update_value(|engine| unapplied = engine.change_aside(change));
    if let Some(change) = unapplied {
        state
            .ticker
            .update(|ticker| state.cluster.update(|cluster| change(cluster, ticker)));
    }
}

/// Shows the cluster at `at`, in seconds since the epoch, setting the live view aside the first time.
/// A replay already playing keeps its speed.
pub fn seek(state: State, at: f64) {
    let generation = state.engine.with_value(|engine| engine.generation) + 1;
    let aside = Aside {
        cluster: state.cluster.get_untracked(),
        ticker: state.ticker.get_untracked(),
    };
    state.engine.update_value(|engine| {
        engine.aside.get_or_insert(aside);
        engine.generation = generation;
        engine.reel = Reel::at(at);
        engine.last_frame_ms = None;
    });
    let speed = state
        .replay
        .get_untracked()
        .and_then(|playhead| playhead.speed);
    state.replay.set(Some(Playhead { at, speed }));
    let time = Playhead { at, speed }.time().0;
    spawn_local(async move {
        let past = fetch::<Cluster>(&format!("/api/past?at={time}")).await;
        if !current(state, generation) {
            return;
        }
        match past {
            Ok(cluster) => {
                state.cluster.try_set(cluster);
                state.ticker.try_set(Ticker::default());
                state.engine.update_value(|engine| engine.reel.loaded());
            }
            Err(error) => {
                web_sys::console::warn_1(&format!("cannot replay: {error}").into());
                live(state);
            }
        }
    });
    animate(state);
}

/// Plays at `speed`, or pauses at `None`.
pub fn play(state: State, speed: Option<u32>) {
    state
        .engine
        .update_value(|engine| engine.last_frame_ms = None);
    state.replay.update(|playhead| {
        if let Some(playhead) = playhead {
            playhead.speed = speed;
        }
    });
}

/// Goes back to the live view.
pub fn live(state: State) {
    let mut aside = None;
    state.engine.update_value(|engine| {
        engine.generation += 1;
        engine.reel = Reel::default();
        aside = engine.aside.take();
    });
    if let Some(aside) = aside {
        state.cluster.try_set(aside.cluster);
        state.ticker.try_set(aside.ticker);
    }
    state.replay.try_set(None);
}

fn current(state: State, generation: u64) -> bool {
    state
        .engine
        .try_with_value(|engine| engine.generation == generation)
        .unwrap_or(false)
}

/// Runs a frame each time the browser paints, while a replay lasts.
fn animate(state: State) {
    let started = state
        .engine
        .try_update_value(|engine| !std::mem::replace(&mut engine.animating, true))
        .unwrap_or(false);
    if started {
        request_animation_frame(move || frame(state));
    }
}

fn frame(state: State) {
    if state.replay.try_get_untracked().flatten().is_none() {
        state.engine.update_value(|engine| engine.animating = false);
        return;
    }
    advance(state);
    request_animation_frame(move || frame(state));
}

/// Moves the playhead on by the time since the last frame, applies the changes it passed, and fetches
/// more ahead of it.
fn advance(state: State) {
    let Some(mut playhead) = state.replay.get_untracked() else {
        return;
    };
    let before = playhead;
    let now_ms = js_sys::Date::now();
    let now = now_ms / 1_000.0;
    let mut due = None;
    let mut window = None;
    state.engine.update_value(|engine| {
        let elapsed_s = engine
            .last_frame_ms
            .map_or(0.0, |last| (now_ms - last) / 1_000.0);
        engine.last_frame_ms = Some(now_ms);
        due = engine.reel.advance(&mut playhead, elapsed_s, now);
        window = engine.reel.next_window(playhead, now);
    });
    let Some(due) = due else {
        live(state);
        return;
    };
    if playhead != before {
        state.replay.set(Some(playhead));
    }
    if !due.is_empty() {
        apply(state, &due);
    }
    if let Some(window) = window {
        fetch_window(state, window);
    }
}

/// Applies `due` to the cluster shown, with its ticker, and lights the cells that changed hands.
fn apply(state: State, due: &[Delta]) {
    // The reel comes out while the signals change, since what they wake may read the engine.
    let mut reel = Reel::default();
    state
        .engine
        .update_value(|engine| std::mem::swap(&mut reel, &mut engine.reel));
    state.ticker.update(|ticker| {
        state
            .cluster
            .update(|cluster| reel.apply(cluster, due, Some(ticker)));
    });
    state
        .engine
        .update_value(|engine| std::mem::swap(&mut reel, &mut engine.reel));
}

/// Fetches the changes from and to the times in `window`.
fn fetch_window(state: State, (from, to): (i64, i64)) {
    let generation = state.engine.with_value(|engine| engine.generation);
    spawn_local(async move {
        let url = format!("/api/past/events?from={from}&to={to}");
        let deltas = fetch::<Vec<Delta>>(&url).await;
        if !current(state, generation) {
            return;
        }
        match deltas {
            Ok(deltas) => state
                .engine
                .update_value(|engine| engine.reel.wind(deltas, to)),
            Err(error) => {
                web_sys::console::warn_1(&format!("cannot replay further: {error}").into());
                live(state);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use glurmo_model::UnixTime;

    use super::*;

    fn note_ten(cluster: &mut Cluster, _: &mut Ticker) {
        cluster.at = Some(UnixTime(10));
    }

    #[test]
    fn live_changes_go_aside_only_while_a_replay_holds_the_screen() {
        let mut engine = Engine::default();
        assert!(
            engine.change_aside(note_ten).is_some(),
            "with nothing aside, the change comes back for the screen"
        );
        engine.aside = Some(Aside {
            cluster: Cluster::default(),
            ticker: Ticker::default(),
        });
        assert!(engine.change_aside(note_ten).is_none());
        assert_eq!(
            engine.aside.map(|aside| aside.cluster.at),
            Some(Some(UnixTime(10)))
        );
    }
}
