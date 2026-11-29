//! The history panel: cores in use, stacked by user, with the queue's depth and a time axis below. It
//! doubles as a timeline: the wheel pans it, shift or ctrl with the wheel zooms it, a drag selects a
//! stretch to zoom to, and a click replays the cluster from that moment. A line marks the moment under
//! the pointer, and another the moment a replay has reached.

use std::time::Duration;

use glurmo_model::chart::{
    AXIS, COLUMN, Chart, DAY_S, FLIP, LABELS, QUEUE, SPANS_S, Stretch, Timeline,
};
use glurmo_model::layout::StackBy;
use glurmo_model::replay::{NEAR_NOW_S, SPEEDS};
use glurmo_model::tiles::Rect;
use glurmo_model::units::{read_span, thousands, typed_span};
use glurmo_model::{Login, UnixTime};
use gpui::{
    Context, DispatchPhase, Div, Entity, Focusable, FontWeight, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Rgba, ScrollEvent, ShapedLine,
    SharedString, Size, TextRun, Window, canvas, div, font, prelude::*, px, rgb,
};

use super::{Dashboard, chip, control};
use crate::clock::{clock, local, offset_s};
use crate::colors::{Colors, painted};
use crate::feed;
use crate::field::{Edit, Field};
use crate::scene::{Scene, length};

/// The width of the span field, about five characters of the controls' text.
const SPAN_FIELD: f32 = 44.;

/// How long the timeline must rest before usage is read for it.
const SETTLE: Duration = Duration::from_millis(150);

/// How far the pointer moves before a press is a drag rather than a click.
const DRAG_PX: f32 = 4.;

/// How far a line of wheel scrolls.
const WHEEL_LINE: Pixels = px(20.);

/// A press on the chart, while the button is down.
pub struct Drag {
    /// Where it started across the chart, held to the graph.
    x: Pixels,
    /// The moment there.
    at: UnixTime,
    /// Where the pointer is now across the chart, held to the graph.
    to: Pixels,
    /// Whether it went far enough to select rather than click.
    moved: bool,
}

/// Where the pointer is on the chart, from its left edge, and the chart's width.
#[derive(Clone, Copy)]
struct Spot {
    x: Pixels,
    width: Pixels,
}

impl Dashboard {
    /// The history panel, its users stacked as `stack` says, with the chart's description and
    /// controls over it.
    pub(super) fn history(
        &self,
        stack: StackBy,
        colors: &Colors,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity();
        let chart = canvas(
            {
                let view = view.clone();
                move |bounds, window, cx| view.read(cx).chart(bounds.size, stack, window)
            },
            move |bounds, scene: Scene, window, cx| {
                scene.paint(bounds.origin, window, cx);
                let spot = move |position: gpui::Point<Pixels>| Spot {
                    x: position.x - bounds.origin.x,
                    width: bounds.size.width,
                };
                let on = {
                    let view = view.clone();
                    move |event: &MouseMoveEvent, phase, _: &mut Window, cx: &mut gpui::App| {
                        if phase == DispatchPhase::Bubble {
                            let inside = bounds.contains(&event.position);
                            view.update(cx, |this, cx| {
                                this.point_chart(spot(event.position), inside, cx);
                            });
                        }
                    }
                };
                window.on_mouse_event(on);
                let pressed = view.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble
                        && event.button == MouseButton::Left
                        && bounds.contains(&event.position)
                    {
                        pressed.update(cx, |this, _| this.press_chart(spot(event.position)));
                    }
                });
                let released = view.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                        released.update(cx, |this, cx| {
                            this.release_chart(spot(event.position), cx);
                        });
                    }
                });
                window.on_mouse_event(move |event: &ScrollEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble && bounds.contains(&event.position) {
                        view.update(cx, |this, cx| {
                            this.wheel_chart(spot(event.position), event, cx);
                        });
                    }
                });
            },
        )
        .size_full();
        div()
            .flex()
            .flex_col()
            .size_full()
            .px(px(12.))
            .py(px(6.))
            .rounded(px(8.))
            .bg(colors.surface)
            .line_height(px(20.))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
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
                            .child(self.describe()),
                    )
                    .child(self.chart_controls(colors, cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .debug_selector(|| "history".to_owned())
                    .child(chart),
            )
    }

    /// What the chart shows, and its end when it does not follow now.
    fn describe(&self) -> String {
        let to = self
            .timeline
            .end
            .map_or_else(String::new, |end| format!(" · to {}", clock(end)));
        format!("stacked by user · queue in tasks{to}")
    }

    /// The span field, then a chip back to now once the timeline is panned away, then pause, the
    /// speeds and back to live while a replay runs.
    fn chart_controls(&self, colors: &Colors, cx: &mut Context<Self>) -> Div {
        let span = self.span.focus_handle(cx);
        let field = control("span", false, colors)
            .w(px(SPAN_FIELD))
            .px(px(6.))
            .overflow_hidden()
            .debug_selector(|| "span".to_owned())
            .on_click(move |_, window, cx| window.focus(&span, cx))
            .child(self.span.clone());
        let group = div()
            .flex()
            .gap(px(4.))
            .ml(px(14.))
            .font_family(colors.mono.clone())
            .font_weight(FontWeight::MEDIUM)
            .child(field);
        let now = self.timeline.end.is_some().then(|| {
            chip("now", false, colors).on_click(cx.listener(|this, _, _, cx| {
                let timeline = Timeline {
                    end: None,
                    ..this.timeline
                };
                this.move_timeline(timeline, cx);
            }))
        });
        let Some(speed) = self.replay.as_ref().map(|replay| replay.playhead.speed) else {
            return group.children(now);
        };
        let speeds = SPEEDS.into_iter().map(|choice| {
            chip(format!("{choice}×"), speed == Some(choice), colors)
                .on_click(cx.listener(move |this, _, _, cx| this.play(Some(choice), cx)))
        });
        group
            .children(now)
            .child(
                chip("pause", speed.is_none(), colors)
                    .ml(px(10.))
                    .on_click(cx.listener(|this, _, _, cx| this.play(None, cx))),
            )
            .children(speeds)
            .child(
                chip("live", false, colors).on_click(cx.listener(|this, _, _, cx| this.live(cx))),
            )
    }

    /// Reads usage for the stretch the chart shows after `settle`, in place of any read waiting or on
    /// its way.
    pub fn read_usage(&mut self, settle: Duration, cx: &mut Context<Self>) {
        let http = cx.http_client();
        let server = self.server.clone();
        let (span_s, end) = (
            self.timeline
                .span_s
                .unwrap_or_else(|| self.history_span_s()),
            self.timeline.end,
        );
        self.usage_read = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(settle).await;
            let usage = feed::usage(&*http, &server, span_s, end).await;
            let _ = view.update(cx, |view, cx| {
                view.take_usage(usage);
                cx.notify();
            });
        }));
    }

    /// Shows `timeline` on the chart, and reads usage for it once it rests.
    fn move_timeline(&mut self, timeline: Timeline, cx: &mut Context<Self>) {
        if self.timeline == timeline {
            return;
        }
        self.timeline = timeline;
        self.show_span(cx);
        self.recolor();
        self.read_usage(SETTLE, cx);
        cx.notify();
    }

    /// The span the chart shows, as written in the span field.
    fn typed_chart_span(&self) -> String {
        typed_span(
            self.timeline
                .span_s
                .unwrap_or_else(|| self.history_span_s()),
        )
    }

    /// Writes the chart's span in the span field.
    pub(super) fn show_span(&self, cx: &mut Context<Self>) {
        let span = self.typed_chart_span();
        self.span.update(cx, |field, cx| field.set_text(span, cx));
    }

    /// Shows the span typed in `field` once it is committed, within the spans the timeline takes. Text
    /// that names no span gives way to the span shown. Text left as the field wrote it changes nothing,
    /// since it rounds a zoomed span.
    pub(super) fn edit_span(&mut self, field: &Entity<Field>, edit: Edit, cx: &mut Context<Self>) {
        if edit == Edit::Changed {
            return;
        }
        let text = field.read(cx).text();
        let edited = edit == Edit::Committed && text != self.typed_chart_span();
        let typed = read_span(text).filter(|_| edited);
        match typed {
            Some(span) => {
                let timeline = Timeline {
                    span_s: Some(span.clamp(SPANS_S.0, SPANS_S.1)),
                    ..self.timeline
                };
                self.move_timeline(timeline, cx);
            }
            None => self.show_span(cx),
        }
    }

    /// The stretch the chart shows, once usage has been read.
    fn shown(&self) -> Option<Stretch> {
        let usage = self.usage.as_ref().ok()?;
        Some(self.timeline.stretch(self.history_span_s(), usage))
    }

    /// The moment at `spot`, held to the graph, and how many seconds before the chart's end it is.
    /// `None` until usage is read, or when the chart is too narrow for a graph.
    fn moment_at(&self, spot: Spot) -> Option<(f64, f64)> {
        let shown = self.shown()?;
        let (x, width) = (
            f64::from(f32::from(spot.x)),
            f64::from(f32::from(spot.width)),
        );
        let graph_w = width - LABELS;
        if graph_w < COLUMN {
            return None;
        }
        #[expect(clippy::cast_precision_loss, reason = "seconds fit in an f64")]
        let (per_px, end) = (
            shown.span_s as f64 / graph_w,
            (shown.from + shown.span_s) as f64,
        );
        let before_end_s = (width - x.clamp(LABELS, width)) * per_px;
        Some((end - before_end_s, before_end_s))
    }

    /// Marks the moment under the pointer at `spot`, when it is `inside` the chart, and stretches a
    /// press into a selection once it moves far enough.
    fn point_chart(&mut self, spot: Spot, inside: bool, cx: &mut Context<Self>) {
        let x = inside.then_some(spot.x);
        let mut changed = self.history_pointer != x;
        self.history_pointer = x;
        if let Some(drag) = &mut self.drag {
            drag.to = spot.x.clamp(length(LABELS), spot.width);
            drag.moved |= (drag.to - drag.x).abs() > px(DRAG_PX);
            changed |= drag.moved;
        }
        if changed {
            cx.notify();
        }
    }

    /// Starts a press at `spot`.
    fn press_chart(&mut self, spot: Spot) {
        let Some((at, _)) = self.moment_at(spot) else {
            return;
        };
        let x = spot.x.max(length(LABELS));
        self.drag = Some(Drag {
            x,
            at: seconds(at),
            to: x,
            moved: false,
        });
    }

    /// Ends a press at `spot`: a drag zooms to the stretch it selected, and a click on the graph replays
    /// from the moment under it, or goes back to live near now.
    fn release_chart(&mut self, spot: Spot, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        cx.notify();
        let Some((at, _)) = self.moment_at(spot) else {
            return;
        };
        if drag.moved {
            let timeline = Timeline::spanning(drag.at, seconds(at), UnixTime::now());
            self.move_timeline(timeline, cx);
            return;
        }
        if spot.x < length(LABELS) || spot.x > spot.width {
            return;
        }
        #[expect(clippy::cast_precision_loss, reason = "seconds fit in an f64")]
        let now = UnixTime::now().0 as f64;
        if at >= now - NEAR_NOW_S {
            self.live(cx);
        } else {
            self.seek(at, cx);
        }
    }

    /// Pans the timeline by `event`'s wheel, or zooms it around the moment at `spot` with shift or
    /// ctrl held.
    fn wheel_chart(&mut self, spot: Spot, event: &ScrollEvent, cx: &mut Context<Self>) {
        let Some((_, before_end_s)) = self.moment_at(spot) else {
            return;
        };
        let Some(shown) = self.shown() else {
            return;
        };
        // gpui counts a wheel turned down as negative, where browsers and the timeline count it as
        // positive.
        let delta = -event.delta.pixel_delta(WHEEL_LINE);
        let (x, y) = (f64::from(f32::from(delta.x)), f64::from(f32::from(delta.y)));
        let now = UnixTime::now();
        let modifiers = event.modifiers;
        let timeline = if modifiers.shift || modifiers.control {
            let wheel = if y == 0.0 { x } else { y };
            self.timeline
                .zoomed(self.history_span_s(), wheel, before_end_s, now)
        } else {
            let wheel = if x.abs() > y.abs() { x } else { y };
            let graph_w = f64::from(f32::from(spot.width)) - LABELS;
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_precision_loss,
                reason = "seconds fit in an f64 and back"
            )]
            let by_s = (wheel * shown.span_s as f64 / graph_w) as i64;
            self.timeline.panned(by_s, now)
        };
        self.move_timeline(timeline, cx);
    }

    /// The chart on a canvas of `size`, its users stacked as `stack` says, with the line under the pointer, the playhead, and a drag's
    /// selection, or a note of why there is none.
    fn chart(&self, size: Size<Pixels>, stack: StackBy, window: &Window) -> Scene {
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
        let stretch = self.timeline.stretch(self.history_span_s(), usage);
        let Some(chart) = Chart::lay_out(usage, &self.cluster, stack, stretch, width, height)
        else {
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
        for rect in &chart.queue {
            scene.fill(*rect, 0., colors.drain);
        }
        for rect in &chart.unread {
            scene.fill(*rect, 0., colors.overlay);
        }
        labels(
            &mut scene,
            &chart,
            UnixTime(stretch.from),
            height,
            |content| text(content, colors.muted),
        );
        if let Some(drag) = self.drag.as_ref().filter(|drag| drag.moved) {
            selection(&mut scene, drag, height);
        }
        if let Some(replay) = &self.replay {
            playhead(&mut scene, &chart, stretch, replay.playhead.at, colors.text);
        }
        if let Some(x) = self.history_pointer {
            let x = f64::from(f32::from(x));
            if let Some(at) = chart.moment(x) {
                let format = if stretch.span_s > DAY_S {
                    "%a %-d %b %H:%M:%S"
                } else {
                    "%H:%M:%S"
                };
                let time = text(local(at, format), rgb(0));
                cursor(&mut scene, time, x, height, width - x < FLIP);
            }
        }
        scene
    }
}

/// `at`, in seconds since the epoch, to the second.
fn seconds(at: f64) -> UnixTime {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "seconds since 1970 fit in an i64"
    )]
    UnixTime(at.floor() as i64)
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

/// A line at `at`, in seconds since the epoch, down to the axis of `chart`, which shows `stretch`, when
/// it falls on the graph.
fn playhead(scene: &mut Scene, chart: &Chart, stretch: Stretch, at: f64, color: Rgba) {
    #[expect(clippy::cast_precision_loss, reason = "seconds fit in an f64")]
    let share = (at - stretch.from as f64) / stretch.span_s as f64;
    if (0.0..=1.0).contains(&share) {
        let x = LABELS + share * (chart.right() - LABELS);
        let line = Rect {
            x: x - 1.0,
            y: 0.0,
            w: 2.0,
            h: chart.graph_h + QUEUE,
        };
        scene.fill(line, 0., color);
    }
}

/// The stretch `drag` selected, down to the axis on a canvas `height` tall, shaded between two edges.
fn selection(scene: &mut Scene, drag: &Drag, height: f64) {
    let (a, b) = (f64::from(f32::from(drag.x)), f64::from(f32::from(drag.to)));
    let (left, right) = (a.min(b), a.max(b));
    let h = height - AXIS;
    let white = |alpha| Rgba {
        a: alpha,
        ..rgb(0xff_ff_ff)
    };
    let shade = Rect {
        x: left,
        y: 0.0,
        w: right - left,
        h,
    };
    scene.fill(shade, 0., white(0.12));
    for x in [left, right - 1.0] {
        scene.fill(
            Rect {
                x,
                y: 0.0,
                w: 1.0,
                h,
            },
            0.,
            white(0.6),
        );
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
    use std::rc::Rc;

    use gpui::{Modifiers, TestAppContext, point, size};

    use super::*;
    use crate::fixtures;

    #[test]
    fn the_busy_day_stacks_every_user_who_held_cores() {
        let (usage, cluster) = (fixtures::usage(), fixtures::busy().cluster);
        let stretch = Timeline::default().stretch(DAY_S, &usage);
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

    /// The busy fixture in a 1600 by 1000 window, with the chart's bounds.
    fn chart_window(
        cx: &mut TestAppContext,
    ) -> (
        gpui::Entity<Dashboard>,
        &mut gpui::VisualTestContext,
        gpui::Bounds<Pixels>,
    ) {
        cx.update(fixtures::serve_the_past);
        let (view, cx) = cx.add_window_view(|_, cx| fixtures::dashboard(cx));
        cx.simulate_resize(size(px(1600.), px(1000.)));
        cx.run_until_parked();
        let chart = cx.debug_bounds("history").expect("a history chart");
        (view, cx, chart)
    }

    fn wheel(at: gpui::Point<Pixels>, lines: f32, modifiers: Modifiers) -> ScrollEvent {
        ScrollEvent {
            position: at,
            delta: gpui::ScrollDelta::Lines(point(0., lines)),
            modifiers,
            ..ScrollEvent::default()
        }
    }

    #[gpui::test]
    fn moving_the_timeline_keeps_the_tiles_while_their_colors_hold(cx: &mut TestAppContext) {
        let (view, cx, chart) = chart_window(cx);
        let painted = |view: &gpui::Entity<Dashboard>, cx: &mut gpui::VisualTestContext| {
            view.read_with(cx, |this, _| {
                this.scene.as_ref().map(|(_, _, scene)| Rc::clone(scene))
            })
        };
        let before = painted(&view, cx).expect("painted tiles");
        cx.simulate_event(wheel(chart.center(), 3., Modifiers::none()));
        view.read_with(cx, |this, _| assert!(this.timeline.end.is_some(), "panned"));
        let after = painted(&view, cx).expect("painted tiles");
        assert!(
            Rc::ptr_eq(&before, &after),
            "the palette colors by user slot, so nothing changed"
        );
    }

    #[gpui::test]
    fn the_wheel_pans_the_chart_back_and_now_brings_it_back(cx: &mut TestAppContext) {
        let (view, cx, chart) = chart_window(cx);
        assert!(cx.debug_bounds("now").is_none(), "following now");
        let end = UnixTime::now().0;
        cx.simulate_event(wheel(chart.center(), 1., Modifiers::none()));
        let panned = view.read_with(cx, |this, _| this.timeline);
        #[expect(clippy::cast_precision_loss, reason = "seconds fit in an f64")]
        let per_px = DAY_S as f64 / (f64::from(f32::from(chart.size.width)) - LABELS);
        #[expect(clippy::cast_possible_truncation, reason = "seconds fit in an i64")]
        let back = (20. * per_px) as i64;
        let panned_to = panned.end.expect("an end").0;
        assert!(
            (end - back..end - back + 5).contains(&panned_to),
            "a line up goes back from now"
        );
        assert_eq!(panned.span_s, None);
        cx.run_until_parked();
        let now = cx.debug_bounds("now").expect("a now chip");
        cx.simulate_click(now.center(), Modifiers::none());
        view.read_with(cx, |this, _| assert_eq!(this.timeline, Timeline::default()));
    }

    #[gpui::test]
    fn shift_with_the_wheel_zooms_and_keeps_following_now(cx: &mut TestAppContext) {
        let (view, cx, chart) = chart_window(cx);
        cx.simulate_event(wheel(chart.center(), 5., Modifiers::shift()));
        view.read_with(cx, |this, _| {
            let span = this.timeline.span_s.expect("a span");
            assert!((70_000..71_000).contains(&span), "zoomed in to {span}");
            assert_eq!(this.timeline.end, None);
        });
    }

    #[gpui::test]
    fn a_drag_across_the_chart_zooms_to_what_it_selected(cx: &mut TestAppContext) {
        let (view, cx, chart) = chart_window(cx);
        let (from, to) = (
            chart.center() - point(px(200.), px(0.)),
            chart.center() + point(px(100.), px(0.)),
        );
        let moment = |view: &gpui::Entity<Dashboard>, cx: &mut gpui::VisualTestContext, at| {
            view.read_with(cx, |this, _| {
                let spot = Spot {
                    x: at - chart.origin.x,
                    width: chart.size.width,
                };
                seconds(this.moment_at(spot).expect("a moment").0)
            })
        };
        let (start, end) = (moment(&view, cx, from.x), moment(&view, cx, to.x));
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
        view.read_with(cx, |this, _| {
            assert!(this.drag.as_ref().is_some_and(|drag| drag.moved));
        });
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
        view.read_with(cx, |this, _| {
            assert_eq!(this.timeline.span_s, Some(end.0 - start.0));
            assert_eq!(this.timeline.end, Some(end));
            assert!(this.drag.is_none());
            assert!(this.replay.is_none(), "a drag does not replay");
        });
    }

    /// What the span field holds.
    fn span_text(view: &gpui::Entity<Dashboard>, cx: &mut gpui::VisualTestContext) -> String {
        view.read_with(cx, |this, cx| this.span.read(cx).text().to_owned())
    }

    #[gpui::test]
    fn a_span_typed_and_entered_sets_the_chart_and_other_text_gives_way(cx: &mut TestAppContext) {
        let (view, cx, _) = chart_window(cx);
        assert_eq!(span_text(&view, cx), "1d");
        let field = cx.debug_bounds("span").expect("a span field");
        cx.simulate_click(field.center(), Modifiers::none());
        cx.simulate_keystrokes("end backspace backspace");
        cx.simulate_input("6h");
        cx.simulate_keystrokes("enter");
        view.read_with(cx, |this, _| assert_eq!(this.timeline.span_s, Some(21_600)));
        assert_eq!(span_text(&view, cx), "6h");
        cx.simulate_input("x");
        cx.simulate_keystrokes("enter");
        assert_eq!(
            span_text(&view, cx),
            "6h",
            "no span is named, so the shown one stays"
        );
        cx.simulate_input("9");
        cx.simulate_keystrokes("escape");
        assert_eq!(span_text(&view, cx), "6h");
        cx.simulate_click(field.center(), Modifiers::none());
        cx.simulate_keystrokes("end backspace backspace");
        cx.simulate_input("900d");
        let chart = cx.debug_bounds("history").expect("a chart");
        cx.simulate_click(chart.center(), Modifiers::none());
        assert_eq!(
            span_text(&view, cx),
            "90d",
            "a click away commits, within the longest span"
        );
    }

    #[gpui::test]
    fn zooming_writes_the_span_in_its_field(cx: &mut TestAppContext) {
        let (view, cx, chart) = chart_window(cx);
        cx.simulate_event(wheel(chart.center(), 5., Modifiers::shift()));
        assert_eq!(span_text(&view, cx), "20h", "to the nearest hour");
    }

    #[gpui::test]
    fn a_long_zoom_reads_in_days_and_survives_an_unedited_commit(cx: &mut TestAppContext) {
        let (view, cx, chart) = chart_window(cx);
        for _ in 0..4 {
            cx.simulate_event(wheel(chart.center(), -5., Modifiers::shift()));
        }
        let zoomed = view.read_with(cx, |this, _| this.timeline.span_s.expect("a zoom"));
        assert!(
            zoomed > 2 * 86_400 && zoomed % 86_400 != 0,
            "days and a part: {zoomed} s"
        );
        let typed = span_text(&view, cx);
        assert!(typed.ends_with('d'), "{typed}");
        let field = cx.debug_bounds("span").expect("a span field");
        cx.simulate_click(field.center(), Modifiers::none());
        cx.simulate_keystrokes("enter");
        view.read_with(cx, |this, _| assert_eq!(this.timeline.span_s, Some(zoomed)));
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
