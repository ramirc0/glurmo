//! glurmo's experimental gpui view: one crate for a native window and a page in the browser.

use std::borrow::Cow;

use gpui::{App, Application, Context, Window, WindowOptions, div, prelude::*, rgb};

/// The faces the themes name, as OpenType: gpui reads no WOFF2, and the browser offers it no system fonts.
const FONTS: [&[u8]; 6] = [
    include_bytes!("../fonts/hanken-grotesk-400.otf"),
    include_bytes!("../fonts/hanken-grotesk-500.otf"),
    include_bytes!("../fonts/hanken-grotesk-600.otf"),
    include_bytes!("../fonts/hanken-grotesk-700.otf"),
    include_bytes!("../fonts/commit-mono-400.otf"),
    include_bytes!("../fonts/commit-mono-700.otf"),
];

/// A first window, to prove the toolchain.
struct Hello;

impl Render for Hello {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgb(0x1a_1b_26))
            .text_color(rgb(0xc0_ca_f5))
            .font_family("Hanken Grotesk")
            .text_3xl()
            .child("glurmo")
    }
}

/// Loads the fonts and opens the window.
fn run(app: Application) {
    app.run(|cx: &mut App| {
        let fonts = FONTS.iter().map(|face| Cow::Borrowed(*face)).collect();
        cx.text_system()
            .add_fonts(fonts)
            .expect("the embedded fonts load");
        cx.open_window(WindowOptions::default(), |_, cx| cx.new(|_| Hello))
            .expect("a window opens");
        cx.activate(true);
    });
}

fn main() {
    #[cfg(target_family = "wasm")]
    {
        gpui_platform::web_init();
        run(gpui_platform::single_threaded_web());
    }
    #[cfg(not(target_family = "wasm"))]
    run(gpui_platform::application());
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui::{HeadlessAppContext, px, size};

    use super::*;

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
        cx.update(|cx| {
            let fonts = FONTS.iter().map(|face| Cow::Borrowed(*face)).collect();
            cx.text_system().add_fonts(fonts).unwrap();
        });
        let window = cx
            .open_window(size(px(800.), px(500.)), |_, cx| cx.new(|_| Hello))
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
