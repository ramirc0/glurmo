//! glurmo's desktop view: a native window, drawn with gpui, that follows a glurmo server. `--help`
//! prints how to run it. `RUST_LOG=info` logs what it does, such as the GPU it draws with.

mod clock;
mod colors;
mod dashboard;
mod feed;
mod field;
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

/// Loads the fonts, opens the window and starts following what `asked` names.
fn run(http: Arc<dyn HttpClient>, asked: Run) {
    let Run {
        server,
        layout,
        me,
        theme,
        palette,
        read_only,
        at,
        speed,
    } = asked;
    gpui_platform::application()
        .with_http_client(http)
        .run(move |cx: &mut App| {
            add_fonts(cx);
            field::bind_keys(cx);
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
                    cx.spawn(async move |view, cx| feed::watch_usage(view, cx).await)
                        .detach();
                    cx.spawn({
                        let server = server.clone();
                        async move |view, cx| feed::follow(http, server, view, cx).await
                    })
                    .detach();
                    cx.spawn(async move |view, cx| keep_time(view, cx).await)
                        .detach();
                    let mut view = Dashboard::new(server.clone(), layout.clone(), cx);
                    if let Ok(dir) = glurmo_config::dir() {
                        view.save_in(dir);
                    }
                    view.read_library(cx);
                    if let Some(me) = me.clone() {
                        view.name_me(me);
                    }
                    if let Some(theme) = theme.clone() {
                        view.pick_theme(theme);
                    }
                    if let Some(palette) = palette.clone() {
                        view.pick_palette(palette);
                    }
                    if read_only {
                        view.set_read_only(true, cx);
                    }
                    if let Some(at) = at {
                        view.seek(at, cx);
                        view.play(speed, cx);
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

/// The layout shown unless one is named, as in the web view.
const DEFAULT_LAYOUT: &str = "web";

/// How to run the view, as `--help` prints it.
const USAGE: &str =
    "usage: glurmo-gpui [--layout NAME] [--theme NAME] [--palette NAME] [--me LOGIN] [--read-only]
                   [--at TIME [--speed SPEED]] [SERVER]

Follows the glurmo server at SERVER, by default http://127.0.0.1:8765, in a window.

  --layout NAME   shows the server's layout NAME, by default web
  --theme NAME    paints with the server's theme NAME, by default miami
  --palette NAME  colors users with the server's palette NAME, by default the theme's own
  --me LOGIN      names you in the users panel, your jobs and the job list's mine chip
  --read-only     ignores hover and steps the highlight through users, for a wall display
  --at TIME       replays the cluster from TIME: seconds since 1970, 2026-11-14T22:50:00Z,
                  or 2026-11-14 17:50 in this system's time zone
  --speed SPEED   plays the replay at SPEED seconds of history per second, else paused
  -h, --help      prints this

l steps through the layouts, t through the themes and p through the palettes. f fills the
window with the panel under the pointer, and f or Escape brings the layout back. e builds a
layout, and saves it under layouts/ in glurmo's configuration directory on this machine. While a replay
runs, Escape goes back to live, 0 pauses, and 1 to 5 pick 1, 10, 60, 600 or 3600 seconds of
history per second.";

/// What the command line asks for.
#[derive(Debug, PartialEq)]
enum Asked {
    /// Open the window.
    Run(Run),
    /// Print how to run the view.
    Help,
}

/// What to show in the window.
#[derive(Debug, PartialEq)]
struct Run {
    /// The server to follow.
    server: String,
    /// The name of the layout to show.
    layout: String,
    /// The user's login, if named.
    me: Option<Login>,
    /// The name of the theme to paint with, if not the default.
    theme: Option<String>,
    /// The name of the palette to color users with, if not the theme's own.
    palette: Option<String>,
    /// Whether to start read-only, as a wall display.
    read_only: bool,
    /// A moment to replay from, in seconds since the epoch.
    at: Option<f64>,
    /// How fast to replay it, or paused.
    speed: Option<u32>,
}

/// What `arguments` ask for, or why they make no sense.
fn read(mut arguments: impl Iterator<Item = String>) -> Result<Asked, String> {
    let (mut server, mut layout, mut me, mut at, mut speed) = (None, None, None, None, None);
    let (mut theme, mut palette, mut read_only) = (None, None, false);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "-h" | "--help" => return Ok(Asked::Help),
            "--layout" => layout = Some(arguments.next().ok_or("--layout needs a name")?),
            "--me" => me = Some(Login(arguments.next().ok_or("--me needs a login")?)),
            "--theme" => theme = Some(arguments.next().ok_or("--theme needs a name")?),
            "--palette" => palette = Some(arguments.next().ok_or("--palette needs a name")?),
            "--read-only" => read_only = true,
            "--at" => {
                let time = arguments.next().ok_or("--at needs a time")?;
                at = Some(clock::read(&time).ok_or(format!("no time {time:?}"))?);
            }
            "--speed" => {
                let given = arguments.next().ok_or("--speed needs a speed")?;
                let read = given.parse().ok().filter(|speed| *speed > 0);
                speed = Some(read.ok_or(format!("no speed {given:?}"))?);
            }
            option if option.starts_with('-') => return Err(format!("no option {option}")),
            _ if server.is_some() => return Err(format!("a second server, {argument}")),
            _ => server = Some(argument),
        }
    }
    if speed.is_some() && at.is_none() {
        return Err("--speed needs --at".to_owned());
    }
    let server = server.unwrap_or_else(|| "http://127.0.0.1:8765".to_owned());
    Ok(Asked::Run(Run {
        server: server.trim_end_matches('/').to_owned(),
        layout: layout.unwrap_or_else(|| DEFAULT_LAYOUT.to_owned()),
        me,
        theme,
        palette,
        read_only,
        at,
        speed,
    }))
}

#[expect(
    clippy::print_stderr,
    reason = "the command line's mistakes go to stderr"
)]
fn main() {
    env_logger::init();
    let asked = match read(std::env::args().skip(1)) {
        Ok(Asked::Run(asked)) => asked,
        Ok(Asked::Help) => {
            println!("{USAGE}");
            return;
        }
        Err(mistake) => {
            eprintln!("glurmo-gpui: {mistake}\n\n{USAGE}");
            std::process::exit(2);
        }
    };
    let http =
        reqwest_client::ReqwestClient::user_agent("glurmo-gpui").expect("an HTTP client builds");
    run(Arc::new(http), asked);
}

#[cfg(test)]
mod tests {
    use gpui::{
        HeadlessAppContext, KeyDownEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent,
        MouseMoveEvent, MouseUpEvent, PlatformInput, WindowHandle,
    };

    use super::*;

    #[test]
    fn the_command_line_names_a_server_and_maybe_a_user() {
        let read = |line: &str| read(line.split_whitespace().map(str::to_owned));
        let run = |server: &str, me: Option<&str>| {
            Ok(Asked::Run(Run {
                server: server.to_owned(),
                layout: DEFAULT_LAYOUT.to_owned(),
                me: me.map(|login| Login(login.to_owned())),
                theme: None,
                palette: None,
                read_only: false,
                at: None,
                speed: None,
            }))
        };
        assert_eq!(read(""), run("http://127.0.0.1:8765", None));
        assert_eq!(
            read("--me wren http://z:9/"),
            run("http://z:9", Some("wren"))
        );
        assert_eq!(
            read("http://z:9 --me wren"),
            run("http://z:9", Some("wren"))
        );
    }

    #[test]
    fn the_command_line_picks_a_theme_and_a_palette() {
        let asked = read(
            ["--theme", "rose-pine", "--palette", "mono"]
                .map(str::to_owned)
                .into_iter(),
        );
        let Ok(Asked::Run(run)) = asked else {
            panic!("a run");
        };
        assert_eq!(run.theme.as_deref(), Some("rose-pine"));
        assert_eq!(run.palette.as_deref(), Some("mono"));
        assert!(!run.read_only);
        let read = |line: &str| read(line.split_whitespace().map(str::to_owned));
        assert_eq!(read("--theme"), Err("--theme needs a name".to_owned()));
    }

    #[test]
    fn the_command_line_makes_the_view_read_only() {
        let Ok(Asked::Run(run)) = read(["--read-only".to_owned()].into_iter()) else {
            panic!("a run");
        };
        assert!(run.read_only);
    }

    #[test]
    fn the_command_line_asks_for_a_replay() {
        let asked = read(
            ["--at", "1794696400", "--speed", "60"]
                .map(str::to_owned)
                .into_iter(),
        );
        let Ok(Asked::Run(run)) = asked else {
            panic!("a run");
        };
        assert_eq!((run.at, run.speed), (Some(1_794_696_400.0), Some(60)));
    }

    #[test]
    fn the_command_line_asks_for_help_or_fails_on_what_it_cannot_read() {
        let read = |line: &str| read(line.split_whitespace().map(str::to_owned));
        assert_eq!(read("--help"), Ok(Asked::Help));
        assert_eq!(read("http://z:9 -h"), Ok(Asked::Help));
        assert_eq!(read("--me"), Err("--me needs a login".to_owned()));
        assert_eq!(read("--sped 3"), Err("no option --sped".to_owned()));
        assert_eq!(read("--at 100 --speed 0"), Err("no speed \"0\"".to_owned()));
        assert_eq!(read("--speed 60"), Err("--speed needs --at".to_owned()));
        assert_eq!(read("--at soon"), Err("no time \"soon\"".to_owned()));
        assert_eq!(
            read("http://a http://b"),
            Err("a second server, http://b".to_owned())
        );
    }

    /// Renders the window offscreen and saves it as `target/shot.png`, then with the pointer on a
    /// held core as `target/shot-hover.png`, then on the history chart as `target/shot-chart.png`,
    /// then a second into a replay at 60× from a click there as `target/shot-replay.png`, then in the
    /// tui, tv and web layouts as `target/shot-tui.png` and so on, then with the chart zoomed out past
    /// the usage read as `target/shot-unread.png`, then in rose-pine with the mono palette as
    /// `target/shot-theme.png`, then with the gear's menu listing the themes as `target/shot-menu.png`,
    /// then building a layout with the history picked as `target/shot-editor.png`. Run it on a
    /// software Vulkan driver, so it claims no GPU:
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
                cx.new(fixtures::dashboard)
            })
            .unwrap();
        let shot = save(&mut cx, window, "shot");
        let (core, _) = cx
            .update(|cx| window.read(cx).map(Dashboard::a_held_core))
            .unwrap();
        send(&mut cx, window, [moved(core)]);
        save(&mut cx, window, "shot-hover");
        let on_chart = gpui::point(px(1480.), px(900.));
        send(&mut cx, window, [moved(on_chart)]);
        save(&mut cx, window, "shot-chart");
        cx.update(fixtures::serve_the_past);
        send(&mut cx, window, click(on_chart));
        cx.update(|cx| window.update(cx, |view, _, cx| view.play(Some(60), cx)))
            .unwrap();
        for _ in 0..60 {
            std::thread::sleep(Duration::from_millis(16));
            cx.run_until_parked();
        }
        save(&mut cx, window, "shot-replay");
        for layout in ["tui", "tv", "web"] {
            send(&mut cx, window, [key("l")]);
            save(&mut cx, window, &format!("shot-{layout}"));
        }
        let zoom = PlatformInput::Scroll(gpui::ScrollEvent {
            position: gpui::point(px(800.), px(900.)),
            delta: gpui::ScrollDelta::Lines(gpui::point(0., -20.)),
            modifiers: Modifiers::shift(),
            ..Default::default()
        });
        send(&mut cx, window, [zoom]);
        save(&mut cx, window, "shot-unread");
        send(&mut cx, window, [key("t"), key("p"), key("p")]);
        save(&mut cx, window, "shot-theme");
        send(&mut cx, window, click(gpui::point(px(1576.), px(24.))));
        send(&mut cx, window, click(gpui::point(px(1460.), px(60.))));
        save(&mut cx, window, "shot-menu");
        send(&mut cx, window, [key("escape"), key("e")]);
        send(&mut cx, window, click(gpui::point(px(400.), px(900.))));
        save(&mut cx, window, "shot-editor");
        let background = *shot.get_pixel(10, 10);
        assert!(
            shot.pixels().any(|pixel| *pixel != background),
            "the screenshot is blank"
        );
    }

    /// The pointer moving to `position`.
    fn moved(position: gpui::Point<gpui::Pixels>) -> PlatformInput {
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: None,
            modifiers: Modifiers::none(),
        })
    }

    /// A left click at `position`.
    fn click(position: gpui::Point<gpui::Pixels>) -> [PlatformInput; 2] {
        [
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::none(),
                click_count: 1,
                first_mouse: false,
            }),
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::none(),
                click_count: 1,
            }),
        ]
    }

    /// A press of `key`.
    fn key(key: &'static str) -> PlatformInput {
        PlatformInput::KeyDown(KeyDownEvent {
            keystroke: Keystroke::parse(key).unwrap(),
            is_held: false,
            prefer_character_input: false,
        })
    }

    /// Hands `inputs` to `window` in turn, and lets it settle.
    fn send(
        cx: &mut HeadlessAppContext,
        window: WindowHandle<Dashboard>,
        inputs: impl IntoIterator<Item = PlatformInput>,
    ) {
        for input in inputs {
            cx.update_window(window.into(), |_, window, cx| {
                window.dispatch_event(input, cx)
            })
            .unwrap();
        }
        cx.run_until_parked();
    }

    /// Lets `window` settle, then saves it as `target/NAME.png` and hands the image back.
    fn save(
        cx: &mut HeadlessAppContext,
        window: WindowHandle<Dashboard>,
        name: &str,
    ) -> image::RgbaImage {
        cx.run_until_parked();
        let shot = cx.capture_screenshot(window.into()).unwrap();
        shot.save(format!("{}/target/{name}.png", env!("CARGO_MANIFEST_DIR")))
            .unwrap();
        shot
    }
}
