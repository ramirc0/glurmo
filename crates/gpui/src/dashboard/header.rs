//! The header: the cluster and the time, the cores and GPUs held, the job counts, and any trouble.

use glurmo_model::summary::{self, Tally};
use glurmo_model::units::{percent, since, thousands};
use gpui::{Div, FontWeight, IntoElement, Rgba, div, prelude::*, px, relative};

use super::{Dashboard, LINE, Link, PAD};
use crate::clock::clock;
use crate::colors::Colors;

impl Dashboard {
    /// The cluster over the time, then a caption over a value for each count, with bars for what
    /// jobs hold, and trouble on the right.
    pub(super) fn header(&self, colors: &Colors) -> impl IntoElement {
        let cores = summary::cores(&self.cluster, &self.occupancy);
        let gpus = summary::gpus(&self.cluster, &self.occupancy);
        let playhead = self.replay.as_ref().map(|replay| replay.playhead);
        let when = match playhead {
            Some(playhead) => clock(playhead.time()),
            None if self.cluster.at.is_some() => clock(self.now),
            None => "waiting for the first sample".to_owned(),
        };
        let badge = playhead.map(|playhead| {
            let speed = playhead
                .speed
                .map_or_else(|| "PAUSED".to_owned(), |speed| format!("{speed}×"));
            div()
                .px(px(6.))
                .rounded(px(4.))
                .bg(colors.drain)
                .text_color(colors.base)
                .text_size(px(10.))
                .font_weight(FontWeight::BOLD)
                .debug_selector(|| "replay".to_owned())
                .child(format!("REPLAY · {speed}"))
        });
        let brand = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(19.))
                            .font_weight(FontWeight::BOLD)
                            .child(self.name.clone()),
                    )
                    .children(badge),
            )
            .child(
                div()
                    .font_family(colors.mono.clone())
                    .text_size(px(12.))
                    .text_color(colors.subtle)
                    .child(when),
            );
        let fill = |slot: usize| colors.users.get(slot).copied().unwrap_or(colors.text);
        div()
            .flex()
            .size_full()
            .items_center()
            .gap(px(36.))
            .pl(px(16.))
            // Clear of the gear, which sits over the header's right end.
            .pr(px(PAD + LINE + 16.))
            .py(px(6.))
            .rounded(px(8.))
            .bg(colors.surface)
            .line_height(px(LINE))
            .overflow_hidden()
            .child(brand)
            .child(stat("CORES HELD", held(cores, fill(0), colors), colors))
            .when(gpus.total > 0, |header| {
                header.child(stat("GPUS HELD", held(gpus, fill(1), colors), colors))
            })
            .child(stat(
                "RUNNING",
                value(thousands(self.cluster.running.len() as u64), colors),
                colors,
            ))
            .child(stat(
                "PENDING TASKS",
                value(thousands(summary::pending_tasks(&self.cluster)), colors),
                colors,
            ))
            .children(self.trouble().map(|trouble| {
                div()
                    .ml_auto()
                    .min_w_0()
                    .px(px(10.))
                    .py(px(4.))
                    .rounded(px(4.))
                    .bg(colors.down)
                    .text_color(colors.base)
                    .font_weight(FontWeight::SEMIBOLD)
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(trouble)
            }))
    }

    /// What keeps the view from being current, and for how long, if anything.
    fn trouble(&self) -> Option<String> {
        let first_line = |text: &str| text.lines().next().unwrap_or_default().to_owned();
        match (&self.link, &self.cluster.outage) {
            (Link::Connecting, _) => Some("connecting to the server".to_owned()),
            (Link::Lost { since: then, why }, _) => Some(format!(
                "server unreachable for {}: {}",
                since(*then, self.now),
                first_line(why)
            )),
            (Link::Live, Some(outage)) => Some(format!(
                "no answer from Slurm for {}: {}",
                since(outage.since, self.now),
                first_line(&outage.error)
            )),
            (Link::Live, None) => None,
        }
    }
}

/// A caption over its value.
fn stat(caption: &'static str, value: Div, colors: &Colors) -> Div {
    div()
        .flex()
        .flex_col()
        .whitespace_nowrap()
        .child(
            div()
                .text_size(px(10.))
                .font_weight(FontWeight::BOLD)
                .text_color(colors.muted)
                .child(caption),
        )
        .child(value)
}

/// A count in the value face.
fn value(text: String, colors: &Colors) -> Div {
    div()
        .flex()
        .items_baseline()
        .font_family(colors.mono.clone())
        .text_size(px(18.))
        .child(text)
}

/// What `tally` holds out of its total, and a bar filled to that share in `fill`.
fn held(tally: Tally, fill: Rgba, colors: &Colors) -> Div {
    #[expect(clippy::cast_precision_loss, reason = "a percentage")]
    let share = percent(tally.held, tally.total).min(100) as f32 / 100.;
    let bar = div()
        .w(px(64.))
        .h(px(4.))
        .rounded(px(2.))
        .bg(colors.overlay)
        .overflow_hidden()
        .child(div().h_full().w(relative(share)).bg(fill));
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .child(
            value(thousands(tally.held), colors).child(
                div()
                    .text_size(px(13.))
                    .text_color(colors.muted)
                    .child(format!(" / {}", thousands(tally.total))),
            ),
        )
        .child(bar)
}

#[cfg(test)]
mod tests {
    use glurmo_model::UnixTime;
    use gpui::AppContext as _;

    use crate::fixtures;

    #[test]
    fn a_lost_server_counts_from_its_first_break() {
        let mut cx = gpui::TestAppContext::single();
        let view = cx.update(|cx| cx.new(fixtures::dashboard));
        view.update(&mut cx, |view, _| {
            let then = view.now;
            view.lost("connection refused".to_owned());
            view.tick(UnixTime(then.0 + 90));
            view.lost("connection reset\nby peer".to_owned());
            assert_eq!(
                view.trouble().as_deref(),
                Some("server unreachable for 1m: connection reset")
            );
            view.connected();
            assert_eq!(view.trouble(), None);
        });
    }
}
