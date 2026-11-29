//! glurmo's desktop view: a native window, drawn with gpui, that follows the server named by its
//! argument, by default `http://127.0.0.1:8765`. `--me LOGIN` names the user, as the web view's `?me=`
//! does. `RUST_LOG=info` logs what it does, such as the GPU it draws with.

mod clock;
mod colors;
mod dashboard;
mod feed;
#[cfg(test)]
mod fixtures;
mod jobs;
mod scene;
mod tiles;
mod tip;

use std::borrow::Cow;
use std::sync::Arc;
use std::time::Duration;

use glurmo_model::{Login, UnixTime};
use gpui::{
    App, AsyncApp, Bounds, TitlebarOptions, WeakEntity, WindowBounds, WindowOptions, prelude::*,
    px, size,
};
use http_client::HttpClient;

use crate::dashboard::Dashboard;

/// The faces the themes name, as OpenType, which gpui reads where it reads no WOFF2. Embedded, so text
/// looks the same whatever fonts the system has.
const FONTS: [&[u8]; 7] = [
    include_bytes!("../fonts/hanken-grotesk-400.otf"),
    include_bytes!("../fonts/hanken-grotesk-500.otf"),
    include_bytes!("../fonts/hanken-grotesk-600.otf"),
    include_bytes!("../fonts/hanken-grotesk-700.otf"),
    include_bytes!("../fonts/commit-mono-400.otf"),
    include_bytes!("../fonts/commit-mono-700.otf"),
    include_bytes!("../fonts/commit-mono-400-italic.otf"),
];

/// Loads the fonts, opens the window and starts following `server`, as `me` if named.
fn run(http: Arc<dyn HttpClient>, server: String, me: Option<Login>) {
    gpui_platform::application()
        .with_http_client(http)
        .run(move |cx: &mut App| {
            add_fonts(cx);
            let bounds = Bounds::centered(None, size(px(1600.), px(1000.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("glurmo".into()),
                    ..TitlebarOptions::default()
                }),
                app_id: Some("glurmo".to_owned()),
                ..WindowOptions::default()
            };
            cx.open_window(options, |_, cx| {
                cx.new(|cx| {
                    let http = cx.http_client();
                    cx.spawn({
                        let (http, server) = (http.clone(), server.clone());
                        async move |view, cx| feed::load_theme(http, server, view, cx).await
                    })
                    .detach();
                    cx.spawn({
                        let (http, server) = (http.clone(), server.clone());
                        async move |view, cx| feed::watch_usage(http, server, view, cx).await
                    })
                    .detach();
                    cx.spawn(async move |view, cx| feed::follow(http, server, view, cx).await)
                        .detach();
                    cx.spawn(async move |view, cx| keep_time(view, cx).await)
                        .detach();
                    let mut view = Dashboard::new(cx);
                    if let Some(me) = me {
                        view.name_me(me);
                    }
                    view
                })
            })
            .expect("a window opens");
            cx.activate(true);
        });
}

/// Moves `view`'s clock on every second until the view goes away.
async fn keep_time(view: WeakEntity<Dashboard>, cx: &mut AsyncApp) {
    loop {
        cx.background_executor().timer(Duration::from_secs(1)).await;
        let ticked = view.update(cx, |view, cx| {
            view.tick(UnixTime::now());
            cx.notify();
        });
        if ticked.is_err() {
            return;
        }
    }
}

/// Adds the embedded faces to gpui's text system.
fn add_fonts(cx: &mut App) {
    let fonts = FONTS.iter().map(|face| Cow::Borrowed(*face)).collect();
    cx.text_system()
        .add_fonts(fonts)
        .expect("the embedded fonts load");
}

/// The server and the user that `arguments` name, as `[--me LOGIN] [SERVER]`.
fn read(mut arguments: impl Iterator<Item = String>) -> (String, Option<Login>) {
    let (mut server, mut me) = (None, None);
    while let Some(argument) = arguments.next() {
        if argument == "--me" {
            me = arguments.next().map(Login);
        } else {
            server = Some(argument);
        }
    }
    let server = server.unwrap_or_else(|| "http://127.0.0.1:8765".to_owned());
    (server.trim_end_matches('/').to_owned(), me)
}

fn main() {
    env_logger::init();
    let (server, me) = read(std::env::args().skip(1));
    let http =
        reqwest_client::ReqwestClient::user_agent("glurmo-gpui").expect("an HTTP client builds");
    run(Arc::new(http), server, me);
}

#[cfg(test)]
mod tests {
    use gpui::{HeadlessAppContext, Modifiers, MouseMoveEvent, PlatformInput};

    use super::*;

    #[test]
    fn the_command_line_names_a_server_and_maybe_a_user() {
        let read = |line: &str| read(line.split_whitespace().map(str::to_owned));
        assert_eq!(read(""), ("http://127.0.0.1:8765".to_owned(), None));
        let wren = Some(Login("wren".to_owned()));
        assert_eq!(
            read("--me wren http://z:9/"),
            ("http://z:9".to_owned(), wren.clone())
        );
        assert_eq!(
            read("http://z:9 --me wren"),
            ("http://z:9".to_owned(), wren)
        );
    }

    /// Renders the window offscreen and saves it as `target/shot.png`, then with the pointer on a
    /// held core as `target/shot-hover.png`, then on the history chart as `target/shot-chart.png`. Run it on a software Vulkan driver, so it claims no GPU:
    /// `just gpui-shot`.
    #[test]
    #[ignore = "needs a Vulkan driver"]
    fn the_window_renders_offscreen() {
        let text_system = Arc::new(gpui_wgpu::CosmicTextSystem::new_without_system_fonts(
            "Hanken Grotesk",
        ));
        let mut cx = HeadlessAppContext::with_platform(
            text_system,
            Arc::new(()),
            gpui_platform::current_headless_renderer,
        );
        cx.update(add_fonts);
        let window = cx
            .open_window(size(px(1600.), px(1000.)), |_, cx| {
                cx.new(|cx| fixtures::dashboard(cx))
            })
            .unwrap();
        cx.run_until_parked();
        let shot = cx.capture_screenshot(window.into()).unwrap();
        shot.save(concat!(env!("CARGO_MANIFEST_DIR"), "/target/shot.png"))
            .unwrap();
        let (core, _) = cx
            .update(|cx| window.read(cx).map(Dashboard::a_held_core))
            .unwrap();
        let hover = MouseMoveEvent {
            position: core,
            pressed_button: None,
            modifiers: Modifiers::none(),
        };
        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_event(PlatformInput::MouseMove(hover), cx)
        })
        .unwrap();
        cx.run_until_parked();
        cx.capture_screenshot(window.into())
            .unwrap()
            .save(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/target/shot-hover.png"
            ))
            .unwrap();
        let on_chart = MouseMoveEvent {
            position: gpui::point(px(1480.), px(900.)),
            pressed_button: None,
            modifiers: Modifiers::none(),
        };
        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_event(PlatformInput::MouseMove(on_chart), cx)
        })
        .unwrap();
        cx.run_until_parked();
        cx.capture_screenshot(window.into())
            .unwrap()
            .save(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/target/shot-chart.png"
            ))
            .unwrap();
        let background = *shot.get_pixel(10, 10);
        assert!(
            shot.pixels().any(|pixel| *pixel != background),
            "the screenshot is blank"
        );
    }
}
