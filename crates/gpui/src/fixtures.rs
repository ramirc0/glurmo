//! The busy replay's last state, a day of its usage, the miami and rose-pine themes, and the shipped
//! palettes and layouts, as the server sends them, and a server that answers with them.

use std::collections::BTreeMap;

use glurmo_model::layout::Layout;
use glurmo_model::palette::Palette;
use glurmo_model::theme::Theme;
use glurmo_model::usage::{Step, Usage};
use glurmo_model::{AttemptKey, Delta, Event, Snapshot, UnixTime};
use gpui::{App, Context};
use http_client::{AsyncBody, FakeHttpClient, Response};
use serde::Deserialize;

use crate::dashboard::{Dashboard, News};

/// The busy fixture's last snapshot, served by `glurmo serve --replay`.
pub fn busy() -> Snapshot {
    serde_json::from_str(include_str!("../tests/fixtures/busy-snapshot.json")).unwrap()
}

/// The layouts glurmo ships, as `/api/layouts` sends them.
pub fn layouts() -> BTreeMap<String, Layout> {
    serde_json::from_str(include_str!("../tests/fixtures/layouts.json")).unwrap()
}

/// The miami and rose-pine themes, as `/api/themes` would send them alone.
pub fn themes() -> BTreeMap<String, Theme> {
    serde_json::from_str(include_str!("../tests/fixtures/themes.json")).unwrap()
}

/// The palettes glurmo ships, as `/api/palettes` sends them.
pub fn palettes() -> BTreeMap<String, Palette> {
    serde_json::from_str(include_str!("../tests/fixtures/palettes.json")).unwrap()
}

/// A day of the busy replay's usage by login, as `/api/usage` sent it, with the stretch asked for.
#[derive(Deserialize)]
struct Asked {
    from: i64,
    to: i64,
    step_s: i64,
    steps: Vec<Step>,
}

fn asked() -> Asked {
    serde_json::from_str(include_str!("../tests/fixtures/busy-usage.json")).unwrap()
}

/// A day of the busy replay's usage by login.
pub fn usage() -> Usage {
    let asked = asked();
    Usage {
        from: UnixTime(asked.from),
        to: UnixTime(asked.to),
        step_s: asked.step_s,
        steps: asked.steps,
    }
}

/// A view of the busy fixture in miami, following the stream, with a day of usage.
pub fn dashboard(cx: &mut Context<Dashboard>) -> Dashboard {
    crate::field::bind_keys(cx);
    let mut view = Dashboard::new(String::new(), "jobs".to_owned(), cx);
    view.take_library(themes(), palettes(), layouts(), cx);
    view.take_news(vec![News::Snapshot(Box::new(busy()))]);
    view.take_usage(Ok(usage()));
    view.connected();
    view.tick(busy().cluster.at.expect("the fixture was sampled"));
    view
}

/// The running attempt with the lowest key in the busy fixture, which the past server ends.
pub fn ending() -> AttemptKey {
    let cluster = busy().cluster;
    *cluster.running.keys().next().expect("a running job")
}

/// Answers the view's reads as a server with history would: the busy snapshot at any past moment,
/// [`ending`] ending 30 s into each window of changes, the busy day's usage for any stretch, and the
/// fixture's themes, palettes and layouts.
pub fn serve_the_past(cx: &mut App) {
    let http = FakeHttpClient::create(|request| async move {
        let uri = request.uri();
        let query = |name: &str| {
            let pair = uri
                .query()?
                .split('&')
                .find(|pair| pair.starts_with(name))?;
            pair.split_once('=')?.1.parse::<i64>().ok()
        };
        let body = match uri.path() {
            "/api/past" => include_str!("../tests/fixtures/busy-snapshot.json").to_owned(),
            "/api/past/events" => {
                let at = UnixTime(query("from").expect("a window") + 30);
                let events = vec![Event::Ended {
                    key: ending(),
                    at,
                    state: None,
                }];
                serde_json::to_string(&[Delta { seq: 1, at, events }])?
            }
            "/api/usage" => serde_json::to_string(&asked().steps)?,
            "/api/themes" => include_str!("../tests/fixtures/themes.json").to_owned(),
            "/api/palettes" => include_str!("../tests/fixtures/palettes.json").to_owned(),
            "/api/layouts" => include_str!("../tests/fixtures/layouts.json").to_owned(),
            path => panic!("no route {path}"),
        };
        Ok(Response::builder()
            .status(200)
            .body(AsyncBody::from(body))?)
    });
    cx.set_http_client(http);
}
