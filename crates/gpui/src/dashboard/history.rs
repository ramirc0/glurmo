//! The history panel: cores in use over the last day, stacked by user, with the queue's depth and a
//! time axis below. A line marks the moment under the pointer.

use glurmo_model::chart::{AXIS, Chart, FLIP, LABELS, QUEUE, Stretch};
use glurmo_model::layout::StackBy;
use glurmo_model::tiles::Rect;
use glurmo_model::units::thousands;
use glurmo_model::{Login, UnixTime};
use gpui::{
    Context, DispatchPhase, FontWeight, IntoElement, MouseMoveEvent, Pixels, Rgba, ShapedLine,
    SharedString, Size, TextRun, Window, canvas, div, font, prelude::*, px, rgb,
};

use super::Dashboard;
use crate::clock::{local, offset_s};
use crate::colors::{Colors, painted, rgba};
use crate::scene::Scene;

/// How far back the chart looks, as the jobs layout's `History(span: Hours(24))` asks.
pub const SPAN_S: i64 = 86_400;

/// The panel's height: twelve 20 px lines and its padding, as the web view sizes `Length(12)`.
const HEIGHT: f32 = 12. * 20. + 2. * 6.;

impl Dashboard {
    /// The history panel. Moving the pointer over the chart marks the moment under it.
    pub(super) fn history(colors: &Colors, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let chart = canvas(
            {
                let view = view.clone();
                move |bounds, window, cx| view.read(cx).chart(bounds.size, window)
            },
            move |bounds, scene: Scene, window, cx| {
                scene.paint(bounds.origin, window, cx);
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    let x = bounds
                        .contains(&event.position)
                        .then(|| event.position.x - bounds.origin.x);
                    view.update(cx, |this, cx| {
                        if this.history_pointer != x {
                            this.history_pointer = x;
                            cx.notify();
                        }
                    });
                });
            },
        )
        .size_full();
        div()
            .flex()
            .flex_col()
            .flex_none()
            .h(px(HEIGHT))
            .px(px(12.))
            .py(px(6.))
            .rounded(px(8.))
            .bg(colors.surface)
            .line_height(px(20.))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .mb(px(4.))
                    .text_size(px(11.))
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .text_color(colors.subtle)
                            .child("CORES IN USE"),
                    )
                    .child(
                        div()
                            .ml(px(10.))
                            .font_family(colors.mono.clone())
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.muted)
                            .child("stacked by user · queue in tasks"),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .debug_selector(|| "history".to_owned())
                    .child(chart),
            )
    }

    /// The chart on a canvas of `size`, with the line under the pointer, or a note of why there is
    /// none.
    fn chart(&self, size: Size<Pixels>, window: &Window) -> Scene {
        let mut scene = Scene::default();
        let (Some(theme), Some(colors), Some(coloring)) =
            (&self.theme, &self.colors, &self.coloring)
        else {
            return scene;
        };
        let text = |content: String, color: Rgba| {
            let content = SharedString::from(content);
            let run = TextRun {
                len: content.len(),
                font: gpui::Font {
                    weight: FontWeight::MEDIUM,
                    ..font(colors.mono.clone())
                },
                color: color.into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window
                .text_system()
                .shape_line(content, px(11.), &[run], None)
        };
        let usage = match &self.usage {
            Ok(usage) if !usage.steps.is_empty() => usage,
            unread => {
                let note = unread.as_ref().err().map_or_else(
                    || "no history here".to_owned(),
                    |error| format!("no history: {error}"),
                );
                scene.put(text(note, colors.muted), LABELS, 16.0);
                return scene;
            }
        };
        let (width, height) = (
            f64::from(f32::from(size.width)),
            f64::from(f32::from(size.height)),
        );
        let stretch = Stretch {
            from: usage.to.0 - SPAN_S,
            span_s: SPAN_S,
        };
        let Some(chart) = Chart::lay_out(
            usage,
            &self.cluster,
            StackBy::default(),
            stretch,
            width,
            height,
        ) else {
            return scene;
        };
        for band in &chart.bands {
            let color = if coloring.names_owners() {
                painted(
                    theme,
                    coloring,
                    coloring.user(&Login(band.login.to_owned())),
                )
            } else {
                colors.subtle
            };
            scene.fill(band.rect, 0., color);
        }
        let drain = rgba(&theme.state.drain);
        for rect in &chart.queue {
            scene.fill(*rect, 0., drain);
        }
        labels(
            &mut scene,
            &chart,
            UnixTime(stretch.from),
            height,
            |content| text(content, colors.muted),
        );
        if let Some(x) = self.history_pointer {
            let x = f64::from(f32::from(x));
            if let Some(at) = chart.moment(x) {
                let time = text(local(at, "%H:%M:%S"), rgb(0));
                cursor(&mut scene, time, x, height, width - x < FLIP);
            }
        }
        scene
    }
}

/// The scale and the time axis of `chart` on a canvas `height` tall, its times in the system's time
/// zone as it stood at `from`, each shaped by `text`. A time that would run past the graph is left out.
fn labels(
    scene: &mut Scene,
    chart: &Chart,
    from: UnixTime,
    height: f64,
    text: impl Fn(String) -> ShapedLine,
) {
    let mut right = |content: String, baseline: f64| {
        let line = text(content);
        let x = LABELS - 6.0 - f64::from(f32::from(line.width));
        scene.put(line, x, baseline);
    };
    right(thousands(chart.scale), 10.0);
    right("0".to_owned(), chart.graph_h);
    right("queue".to_owned(), chart.graph_h + QUEUE - 6.0);
    for tick in chart.ticks(offset_s(from)) {
        let format = if tick.dated { "%a %-d %b" } else { "%H:%M" };
        let line = text(local(tick.at, format));
        if tick.x + f64::from(f32::from(line.width)) <= chart.right() {
            scene.put(line, tick.x, height - 4.0);
        }
    }
}

/// The line at `x` down to the axis on a canvas `height` tall, in white edged with black so it shows
/// on light themes too, and `time` beside its top, or left of it when it would `flip`.
fn cursor(scene: &mut Scene, time: ShapedLine, x: f64, height: f64, flip: bool) {
    let white: Rgba = rgb(0xff_ff_ff);
    let edge = Rgba { a: 0.35, ..rgb(0) };
    let h = height - AXIS;
    scene.fill(
        Rect {
            x: x - 1.0,
            y: 0.0,
            w: 3.0,
            h,
        },
        0.,
        edge,
    );
    scene.fill(
        Rect {
            x,
            y: 0.0,
            w: 1.0,
            h,
        },
        0.,
        white,
    );
    let w = f64::from(f32::from(time.width)) + 10.0;
    let left = if flip { x - 6.0 - w } else { x + 6.0 };
    let ascent = f64::from(f32::from(time.ascent));
    let label_h = ascent + f64::from(f32::from(time.descent)) + 2.0;
    scene.fill(
        Rect {
            x: left,
            y: 0.0,
            w,
            h: label_h,
        },
        3.,
        white,
    );
    scene.put(time, left + 5.0, 1.0 + ascent);
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, TestAppContext, point, size};

    use super::*;
    use crate::fixtures;

    #[test]
    fn the_busy_day_stacks_every_user_who_held_cores() {
        let (usage, cluster) = (fixtures::usage(), fixtures::busy().cluster);
        let stretch = Stretch {
            from: usage.to.0 - SPAN_S,
            span_s: SPAN_S,
        };
        let chart =
            Chart::lay_out(&usage, &cluster, StackBy::default(), stretch, 1576.0, 216.0).unwrap();
        let mut logins: Vec<_> = chart.bands.iter().map(|band| band.login).collect();
        logins.sort_unstable();
        logins.dedup();
        assert_eq!(
            logins,
            ["heron", "ibis", "otter", "vole", "wren"],
            "newt only waits"
        );
        assert_ne!(chart.queue, []);
    }

    #[gpui::test]
    fn the_pointer_over_the_chart_marks_its_moment(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| fixtures::dashboard(cx));
        cx.simulate_resize(size(px(1600.), px(1000.)));
        cx.run_until_parked();
        let chart = cx.debug_bounds("history").expect("a history chart");
        cx.simulate_mouse_move(chart.center(), None, Modifiers::none());
        cx.run_until_parked();
        view.read_with(cx, |this, _| {
            assert_eq!(this.history_pointer, Some(chart.size.width / 2.));
        });
        cx.simulate_mouse_move(point(px(10.), px(10.)), None, Modifiers::none());
        cx.run_until_parked();
        view.read_with(cx, |this, _| assert_eq!(this.history_pointer, None));
    }
}
