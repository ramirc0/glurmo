//! glurmo's experimental gpui view: one crate for a native window and a page in the browser.
//!
//! Natively it follows the server named by its one argument, by default `http://127.0.0.1:8765`. In the
//! browser it follows the server that served the page.

mod colors;
mod dashboard;
mod feed;
#[cfg(test)]
mod fixtures;
mod jobs;
mod tiles;

use std::borrow::Cow;
use std::sync::Arc;

use gpui::{App, Application, Bounds, WindowBounds, WindowOptions, prelude::*, px, size};
use http_client::HttpClient;

use crate::dashboard::Dashboard;

/// The faces the themes name, as OpenType: gpui reads no WOFF2, and the browser offers it no system fonts.
const FONTS: [&[u8]; 6] = [
    include_bytes!("../fonts/hanken-grotesk-400.otf"),
    include_bytes!("../fonts/hanken-grotesk-500.otf"),
    include_bytes!("../fonts/hanken-grotesk-600.otf"),
    include_bytes!("../fonts/hanken-grotesk-700.otf"),
    include_bytes!("../fonts/commit-mono-400.otf"),
    include_bytes!("../fonts/commit-mono-700.otf"),
];

/// Loads the fonts, opens the window and starts following `server`.
fn run(app: Application, http: Arc<dyn HttpClient>, server: String) {
    app.with_http_client(http).run(move |cx: &mut App| {
        add_fonts(cx);
        let bounds = Bounds::centered(None, size(px(1600.), px(1000.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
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
                cx.spawn(async move |view, cx| feed::follow(http, server, view, cx).await)
                    .detach();
                Dashboard::new()
            })
        })
        .expect("a window opens");
        cx.activate(true);
    });
}

/// Adds the embedded faces to gpui's text system.
fn add_fonts(cx: &mut App) {
    let fonts = FONTS.iter().map(|face| Cow::Borrowed(*face)).collect();
    cx.text_system()
        .add_fonts(fonts)
        .expect("the embedded fonts load");
}

#[cfg(target_family = "wasm")]
fn main() {
    gpui_platform::web_init();
    let app = gpui_platform::single_threaded_web();
    let http = Arc::new(gpui_web::FetchHttpClient::new(
        app.foreground_executor().to_send(),
    ));
    let origin = web_sys::window()
        .and_then(|window| window.location().origin().ok())
        .unwrap_or_default();
    run(app, http, origin);
}

#[cfg(not(target_family = "wasm"))]
fn main() {
    let server = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "http://127.0.0.1:8765".to_owned());
    let http =
        reqwest_client::ReqwestClient::user_agent("glurmo-gpui").expect("an HTTP client builds");
    run(
        gpui_platform::application(),
        Arc::new(http),
        server.trim_end_matches('/').to_owned(),
    );
}

#[cfg(test)]
mod tests {
    use gpui::HeadlessAppContext;

    use super::*;
    use crate::dashboard::News;

    /// Renders the window offscreen and saves it as `target/shot.png`. Run it on a software Vulkan
    /// driver, so it claims no GPU: `just gpui-shot`.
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
                cx.new(|_| {
                    let mut view = Dashboard::new();
                    view.take_theme(fixtures::miami());
                    view.take_news(vec![News::Snapshot(Box::new(fixtures::busy()))]);
                    view.connected();
                    view
                })
            })
            .unwrap();
        cx.run_until_parked();
        let shot = cx.capture_screenshot(window.into()).unwrap();
        shot.save(concat!(env!("CARGO_MANIFEST_DIR"), "/target/shot.png"))
            .unwrap();
        let background = *shot.get_pixel(10, 10);
        assert!(
            shot.pixels().any(|pixel| *pixel != background),
            "the screenshot is blank"
        );
    }
}
