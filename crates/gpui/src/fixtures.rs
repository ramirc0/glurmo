//! The busy replay's last state, a day of its usage, and the miami theme, as the server sends them.

use glurmo_model::theme::Theme;
use glurmo_model::usage::{Step, Usage};
use glurmo_model::{Snapshot, UnixTime};
use gpui::App;
use serde::Deserialize;

use crate::dashboard::{Dashboard, News};

/// The busy fixture's last snapshot, served by `glurmo serve --replay`.
pub fn busy() -> Snapshot {
    serde_json::from_str(include_str!("../tests/fixtures/busy-snapshot.json")).unwrap()
}

/// The miami theme, as `/api/themes/miami` sends it.
pub fn miami() -> Theme {
    serde_json::from_str(include_str!("../tests/fixtures/miami.json")).unwrap()
}

/// A day of the busy replay's usage by login, as `/api/usage` sent it, with the stretch asked for.
pub fn usage() -> Usage {
    #[derive(Deserialize)]
    struct Asked {
        from: i64,
        to: i64,
        step_s: i64,
        steps: Vec<Step>,
    }
    let asked: Asked =
        serde_json::from_str(include_str!("../tests/fixtures/busy-usage.json")).unwrap();
    Usage {
        from: UnixTime(asked.from),
        to: UnixTime(asked.to),
        step_s: asked.step_s,
        steps: asked.steps,
    }
}

/// A view of the busy fixture in miami, following the stream, with a day of usage.
pub fn dashboard(cx: &App) -> Dashboard {
    let mut view = Dashboard::new(cx);
    view.take_theme(miami());
    view.take_news(vec![News::Snapshot(Box::new(busy()))]);
    view.take_usage(Ok(usage()));
    view.connected();
    view.tick(busy().cluster.at.expect("the fixture was sampled"));
    view
}
