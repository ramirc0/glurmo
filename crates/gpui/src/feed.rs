//! Where the view gets the cluster from: a glurmo server's stream, read through gpui's HTTP client.

use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result, bail, ensure};
use futures::AsyncReadExt;
use futures::future::{Either, select};
use glurmo_model::UnixTime;
use glurmo_model::sse::SseReader;
use glurmo_model::theme::{DEFAULT_THEME, Theme};
use glurmo_model::usage::{Step, Usage, step_for};
use gpui::{AsyncApp, WeakEntity};
use http_client::{AsyncBody, HttpClient, Request};

use crate::dashboard::{Dashboard, News, SPAN_S};

/// How long to wait before reconnecting, as the server's `retry` field also says.
const RETRY: Duration = Duration::from_secs(5);

/// How often usage history is read again.
const USAGE_EVERY: Duration = Duration::from_secs(60);

/// A stream that sends nothing for this long is dead. The server sends a keepalive every 15 s.
const SILENCE: Duration = Duration::from_secs(45);

/// Follows the stream of the server at `base` into `view` until the view goes away. A stream that
/// breaks is resumed after the last event that arrived.
pub async fn follow(
    http: Arc<dyn HttpClient>,
    base: String,
    view: WeakEntity<Dashboard>,
    cx: &mut AsyncApp,
) {
    let mut last_id = None;
    loop {
        let why = match read_stream(&*http, &base, &mut last_id, &view, cx).await {
            Ok(()) => "the server ended the stream".to_owned(),
            Err(error) => format!("{error:#}"),
        };
        if view
            .update(cx, |view, cx| {
                view.lost(why);
                cx.notify();
            })
            .is_err()
        {
            return;
        }
        cx.background_executor().timer(RETRY).await;
    }
}

/// Reads one connection's events into `view`, keeping `last_id` current.
async fn read_stream(
    http: &dyn HttpClient,
    base: &str,
    last_id: &mut Option<String>,
    view: &WeakEntity<Dashboard>,
    cx: &mut AsyncApp,
) -> Result<()> {
    let mut request =
        Request::get(format!("{base}/api/events")).header("Accept", "text/event-stream");
    if let Some(id) = last_id.as_deref() {
        request = request.header("Last-Event-ID", id);
    }
    let response = http.send(request.body(AsyncBody::empty())?).await?;
    ensure!(
        response.status().is_success(),
        "status {}",
        response.status()
    );
    view.update(cx, |view, cx| {
        view.connected();
        cx.notify();
    })?;
    let mut body = response.into_body();
    let mut reader = SseReader::default();
    let mut chunk = vec![0; 1 << 16];
    loop {
        let silence = cx.background_executor().timer(SILENCE);
        let length = match select(pin!(body.read(&mut chunk)), silence).await {
            Either::Left((length, _)) => length?,
            Either::Right(_) => bail!("nothing came for {} s", SILENCE.as_secs()),
        };
        if length == 0 {
            return Ok(());
        }
        let mut news = Vec::new();
        for event in reader.read(&chunk[..length]) {
            if event.id.is_some() {
                *last_id = event.id;
            }
            match event.kind.as_str() {
                "snapshot" => news.push(News::Snapshot(Box::new(
                    serde_json::from_str(&event.data).context("bad snapshot")?,
                ))),
                "delta" => news.push(News::Delta(
                    serde_json::from_str(&event.data).context("bad delta")?,
                )),
                _ => {}
            }
        }
        if !news.is_empty() {
            view.update(cx, |view, cx| {
                view.take_news(news);
                cx.notify();
            })?;
        }
    }
}

/// Reads the default theme from the server at `base` into `view`, trying again until it arrives.
pub async fn load_theme(
    http: Arc<dyn HttpClient>,
    base: String,
    view: WeakEntity<Dashboard>,
    cx: &mut AsyncApp,
) {
    let url = format!("{base}/api/themes/{DEFAULT_THEME}");
    loop {
        match read_json::<Theme>(&*http, &url).await {
            Ok(theme) => {
                let _ = view.update(cx, |view, cx| {
                    view.take_theme(theme);
                    cx.notify();
                });
                return;
            }
            Err(error) => log::warn!("cannot read the theme at {url}: {error:#}"),
        }
        cx.background_executor().timer(RETRY).await;
    }
}

/// Reads the last day of usage by login from the server at `base` into `view`, now and every minute,
/// until the view goes away.
pub async fn watch_usage(
    http: Arc<dyn HttpClient>,
    base: String,
    view: WeakEntity<Dashboard>,
    cx: &mut AsyncApp,
) {
    let step_s = step_for(SPAN_S);
    loop {
        let to = UnixTime::now().0;
        let from = to - SPAN_S;
        let url = format!("{base}/api/usage?from={from}&to={to}&step={step_s}&by=login");
        let usage = read_json::<Vec<Step>>(&*http, &url)
            .await
            .map(|steps| Usage {
                from: UnixTime(from),
                to: UnixTime(to),
                step_s,
                steps,
            })
            .map_err(|error| format!("{error:#}"));
        let taken = view.update(cx, |view, cx| {
            view.take_usage(usage);
            cx.notify();
        });
        if taken.is_err() {
            return;
        }
        cx.background_executor().timer(USAGE_EVERY).await;
    }
}

/// Reads `url` as JSON.
async fn read_json<T: serde::de::DeserializeOwned>(http: &dyn HttpClient, url: &str) -> Result<T> {
    let mut response = http.get(url, AsyncBody::empty(), true).await?;
    ensure!(
        response.status().is_success(),
        "status {}",
        response.status()
    );
    let mut body = Vec::new();
    response.body_mut().read_to_end(&mut body).await?;
    Ok(serde_json::from_slice(&body)?)
}
