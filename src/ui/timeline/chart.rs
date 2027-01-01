//! Two projections of the same recorded intervals. Only By time uses a shared clock.
use super::*;

const PHASES: [Phase; 3] = [Phase::Working, Phase::Waiting, Phase::NeedsYou];

fn color(phase: Phase, cx: &App) -> Hsla {
    let theme = cx.theme();
    match phase {
        Phase::Working => theme.success,
        Phase::Waiting => theme.muted_foreground,
        Phase::NeedsYou => theme.warning,
    }
}

fn elapsed(ms: u64) -> String {
    let seconds = ms / 1000;
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

pub(super) fn timer(ms: u64, scale: f32, cx: &App) -> Div {
    div()
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(px(12. * scale))
        .whitespace_nowrap()
        .child(if ms > 0 && ms < 1000 {
            "<1 s".to_owned()
        } else {
            elapsed(ms)
        })
}

fn segment(phase: Phase, offset: u64, length: u64, total: u64, cx: &App) -> Div {
    let fraction = |n: u64| n as f32 / total.max(1) as f32;
    div()
        .absolute()
        .top_0()
        .h_full()
        .left(relative(fraction(offset)))
        .w(relative(fraction(length)))
        .bg(color(phase, cx))
}

fn columns(mut line: Div, times: Option<[u64; 3]>, scale: f32, cx: &App) -> Div {
    for phase in PHASES {
        let cell = row()
            .gap_1()
            .justify_end()
            .flex_shrink_0()
            .w(px(if phase == Phase::NeedsYou { 108. } else { 74. } * scale));
        line = line.child(match times {
            None => cell
                .child(
                    div()
                        .size(px(7. * scale))
                        .rounded_full()
                        .bg(color(phase, cx)),
                )
                .child(
                    hint(phase.label(), cx)
                        .text_size(px(12. * scale))
                        .whitespace_nowrap(),
                ),
            Some(times) => match times[phase as usize] {
                0 => cell.child(hint("—", cx).text_size(px(12. * scale))),
                ms => cell.child(timer(ms, scale, cx)),
            },
        });
    }
    line
}

pub(super) fn workers(
    bars: &[Bar],
    start: u64,
    end: u64,
    by_time: bool,
    scale: f32,
    cx: &App,
) -> Div {
    let name = || {
        div()
            .w(px(120. * scale))
            .flex_shrink_0()
            .whitespace_normal()
    };
    let axis = row()
        .flex_1()
        .justify_between()
        .text_size(px(11. * scale))
        .text_color(cx.theme().muted_foreground);
    let axis = if by_time {
        axis.child(clock(start)).child(clock(end))
    } else {
        axis.child("Share of worker time")
    };
    let header = row()
        .pb_1()
        .child(name().child(hint("Worker", cx).text_size(px(12. * scale))))
        .child(axis);
    let mut chart = col()
        .gap_1()
        .min_w(px(552. * scale))
        .child(columns(header, None, scale, cx));
    let mut totals = [0; 3];
    for bar in bars {
        let times = bar.phase_times(end);
        let mut track = div()
            .relative()
            .flex_1()
            .h(px(8. * scale))
            .rounded_full()
            .overflow_hidden()
            .bg(cx.theme().secondary);
        if by_time {
            let total = end.saturating_sub(start);
            for span in &bar.spans {
                let from = span.from.max(start);
                let to = span.to.unwrap_or(end).min(end);
                if to > from {
                    track = track.child(segment(span.phase, from - start, to - from, total, cx));
                }
            }
        } else {
            let total = times.iter().sum();
            let mut offset = 0;
            for phase in PHASES {
                let length = times[phase as usize];
                if length > 0 {
                    track = track.child(segment(phase, offset, length, total, cx));
                    offset += length;
                }
            }
        }
        let line = row()
            .py_1()
            .child(name().child(bar.name.clone()))
            .child(track);
        chart = chart.child(columns(line, Some(times), scale, cx));
        for (sum, time) in totals.iter_mut().zip(times) {
            *sum += time;
        }
    }
    if bars.len() > 1 {
        let total = row()
            .pt_2()
            .mt_1()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(hint("Combined worker time", cx).text_size(px(12. * scale)))
            .child(pad());
        chart = chart.child(columns(total, Some(totals), scale, cx));
    }
    div().min_w_0().child(
        div()
            .id("timeline-bars")
            .w_full()
            .min_w_0()
            .overflow_x_scrollbar()
            .child(chart),
    )
}

#[cfg(test)]
mod tests {
    use super::elapsed;
    #[test]
    fn elapsed_keeps_seconds_and_never_wraps_at_midnight() {
        for (ms, label) in [
            (0, "00:00:00"),
            (59_999, "00:00:59"),
            (60_000, "00:01:00"),
            (61_000, "00:01:01"),
            (3_661_000, "01:01:01"),
            (90_000_000, "25:00:00"),
        ] {
            assert_eq!(elapsed(ms), label);
        }
    }
}
