//! The task's account of who did what, when and why.
use super::*;
use jiff::{Timestamp, ZonedDateTime, tz::TimeZone};
use mandoor::engine::Task as Job;
use mandoor::timeline::{self, Bar, Entry, Kind, Phase, Timeline};
use std::collections::BTreeSet;

/// Enough to scan quickly. Earlier entries load on request.
const PAGE: usize = 60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Filter {
    #[default]
    All,
    Delegations,
    Decisions,
    Problems,
}
impl Filter {
    fn accepts(self, kind: Kind) -> bool {
        match self {
            Self::All => true,
            Self::Delegations => kind == Kind::Delegation,
            Self::Decisions => kind == Kind::Decision,
            Self::Problems => kind == Kind::Problem,
        }
    }
}
#[derive(Default)]
pub(super) struct View {
    data: Option<Timeline>,
    filter: Filter,
    worker: Option<Id>,
    /// Expanded entries by their position in the full list.
    open: BTreeSet<usize>,
    shown: usize,
}
impl View {
    /// The task whose entries are missing or older than the current state.
    pub fn due(&self, page: &Page, revision: Id) -> Option<Id> {
        let Page::Task(task) = page else {
            return None;
        };
        self.data
            .as_ref()
            .is_none_or(|t| t.task != *task || t.revision != revision)
            .then_some(*task)
    }
    pub fn receive(&mut self, data: Timeline) {
        if self.data.as_ref().is_none_or(|t| t.task != data.task) {
            *self = Self {
                shown: PAGE,
                ..Self::default()
            };
        }
        self.data = Some(data);
    }
    fn visible(&self) -> Vec<(usize, &Entry)> {
        let entries = self.data.iter().flat_map(|t| &t.entries).enumerate();
        entries
            .filter(|(_, e)| self.filter.accepts(e.kind))
            .filter(|(_, e)| self.worker.is_none() || e.worker == self.worker)
            .collect()
    }
}
fn local(at: u64) -> ZonedDateTime {
    Timestamp::from_millisecond(at as i64)
        .unwrap_or_default()
        .to_zoned_datetime(TimeZone::system())
}
fn clock(at: u64) -> String {
    local(at).strftime("%H:%M:%S").to_string()
}
fn day(at: u64) -> String {
    local(at).strftime("%A, %-d %B %Y").to_string()
}
/// Only decisions by Mandoor or the user can lack a reason worth mentioning.
fn reason(entry: &Entry) -> Option<String> {
    match &entry.reason {
        Some(reason) => Some(reason.text.clone()),
        None => (entry.kind == Kind::Delegation).then(|| "No reason recorded".into()),
    }
}
fn plain(entries: &[(usize, &Entry)]) -> String {
    let mut text = String::new();
    let mut last = String::new();
    for (_, entry) in entries {
        let today = day(entry.at);
        if today != last {
            text.push_str(&format!("{today}\n"));
            last = today;
        }
        text.push_str(&format!(
            "{}  {}  {}\n",
            clock(entry.at),
            entry.kind.label(),
            entry.text
        ));
        if let Some(reason) = reason(entry) {
            text.push_str(&format!("          {reason}\n"));
        }
    }
    text
}
fn color(kind: Kind, cx: &App) -> Hsla {
    let t = cx.theme();
    match kind {
        Kind::Delegation => t.primary,
        Kind::Decision => t.magenta,
        Kind::Problem => t.danger,
        Kind::Progress => t.muted_foreground,
    }
}
fn phase_color(phase: Phase, cx: &App) -> Hsla {
    let t = cx.theme();
    match phase {
        Phase::Waiting => t.muted_foreground.opacity(0.35),
        Phase::Working => t.success,
        Phase::NeedsYou => t.warning,
    }
}
fn bars(bars: &[Bar], start: u64, end: u64, cx: &App) -> Div {
    let total = end.saturating_sub(start).max(1) as f32;
    let mut legend = row().flex_wrap();
    for phase in [Phase::Waiting, Phase::Working, Phase::NeedsYou] {
        legend = legend.child(
            row()
                .gap_1()
                .child(div().size(px(8.)).rounded_sm().bg(phase_color(phase, cx)))
                .child(hint(phase.label(), cx)),
        );
    }
    let mut chart = div().flex().flex_col().gap_1();
    for bar in bars {
        let mut track = div()
            .relative()
            .flex_1()
            .h(px(10.))
            .rounded_sm()
            .bg(cx.theme().secondary);
        let mut spent = [0; 3];
        for span in &bar.spans {
            let to = span.to.unwrap_or(end).max(span.from);
            spent[span.phase as usize] += to - span.from;
            let from = span.from.saturating_sub(start) as f32 / total;
            let width = (to - span.from) as f32 / total;
            track = track.child(
                div()
                    .absolute()
                    .top_0()
                    .h_full()
                    .left(relative(from.min(1.)))
                    .w(relative(width.min(1.)))
                    .min_w(px(1.))
                    .bg(phase_color(span.phase, cx)),
            );
        }
        let [waiting, working, you] = spent;
        let mut words = vec![format!("{} working", timeline::duration(working))];
        if waiting >= 1000 {
            words.push(format!("{} waiting", timeline::duration(waiting)));
        }
        if you >= 1000 {
            words.push(format!("{} on you", timeline::duration(you)));
        }
        chart = chart.child(
            row()
                .child(div().w(px(130.)).flex_shrink_0().child(bar.name.clone()))
                .child(track)
                .child(
                    div()
                        .w(px(230.))
                        .flex_shrink_0()
                        .child(hint(words.join(" · "), cx)),
                ),
        );
    }
    div().flex().flex_col().gap_2().child(legend).child(chart)
}
impl Ui {
    pub(super) fn timeline_summary(&self, task: &Job) -> Option<String> {
        let data = self.timeline.data.as_ref().filter(|t| t.task == task.id)?;
        Some(timeline::summary(
            &self.view.state,
            task,
            data,
            runtime::now(),
        ))
    }
    pub(super) fn timeline_panel(&self, task: &Job, cx: &mut Ctx) -> Div {
        let list = panel(cx).child(heading("Timeline"));
        let view = &self.timeline;
        let Some(data) = view.data.as_ref().filter(|t| t.task == task.id) else {
            return list.child(hint("Loading the timeline", cx));
        };
        let Some(first) = data.entries.first() else {
            return list.child(hint("No events yet", cx));
        };
        let open = data
            .bars
            .iter()
            .any(|b| b.spans.iter().any(|s| s.to.is_none()));
        let last = data.entries.iter().map(|e| e.at).max().unwrap_or(first.at);
        let end = if open { runtime::now() } else { last };
        let mut filters = row().flex_wrap();
        for filter in [
            Filter::All,
            Filter::Delegations,
            Filter::Decisions,
            Filter::Problems,
        ] {
            let on = view.filter == filter;
            filters = filters.child(
                button(
                    format!("timeline-{filter:?}"),
                    format!("{filter:?}"),
                    on,
                    cx,
                    move |ui, _| ui.timeline.filter = filter,
                )
                .aria_toggled(choice(on)),
            );
        }
        if data.bars.len() > 1 {
            for bar in &data.bars {
                let (id, on) = (bar.worker, view.worker == Some(bar.worker));
                filters = filters.child(
                    button(
                        format!("timeline-worker-{id}"),
                        bar.name.clone(),
                        on,
                        cx,
                        move |ui, _| ui.timeline.worker = (!on).then_some(id),
                    )
                    .aria_toggled(choice(on)),
                );
            }
        }
        let entries = view.visible();
        let text = plain(&entries);
        filters = filters.child(pad()).child(button(
            "timeline-copy",
            "Copy as text",
            false,
            cx,
            move |_, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())),
        ));
        let mut list = list
            .child(bars(&data.bars, first.at, end, cx))
            .child(
                hint(timeline::totals(&self.view.state, task, data, end), cx).whitespace_normal(),
            )
            .child(filters);
        if entries.is_empty() {
            return list.child(hint("No events match this filter", cx));
        }
        let hidden = entries.len().saturating_sub(view.shown);
        if hidden > 0 {
            list = list.child(row().child(button(
                "timeline-earlier",
                format!("Show earlier events ({hidden})"),
                false,
                cx,
                |ui, _| ui.timeline.shown += PAGE,
            )));
        }
        let mut heading_day = String::new();
        let mut rows = div().flex().flex_col();
        for (n, (index, entry)) in entries.iter().enumerate().skip(hidden) {
            let today = day(entry.at);
            if today != heading_day {
                rows = rows.child(div().py_1().child(hint(today.clone(), cx)));
                heading_day = today;
            }
            // Name long quiet periods instead of leaving a silent gap.
            let before = n.checked_sub(1).map(|n| entries[n].1.at);
            let gap = before.map_or(0, |at| entry.at.saturating_sub(at));
            if gap >= 5 * 60_000 && view.filter == Filter::All && view.worker.is_none() {
                rows = rows.child(div().pl(px(96.)).py_1().child(hint(
                    format!("{} without events", timeline::duration(gap)),
                    cx,
                )));
            }
            rows = rows.child(self.timeline_row(*index, entry, before, cx));
        }
        list.child(rows)
    }
    fn timeline_row(&self, index: usize, entry: &Entry, before: Option<u64>, cx: &Ctx) -> Button {
        let open = self.timeline.open.contains(&index);
        let color = color(entry.kind, cx);
        let strong = entry.kind != Kind::Progress;
        let why = reason(entry);
        let mut body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .pb_2()
            .text_left()
            .child(
                row()
                    .items_start()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .whitespace_normal()
                            .when(strong, |d| d.font_weight(FontWeight::MEDIUM))
                            .child(entry.text.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(11.))
                            .text_color(color)
                            .child(entry.kind.label()),
                    ),
            );
        if let Some(why) = &why {
            body = body.child(
                hint(why.clone(), cx)
                    .whitespace_normal()
                    .when(!open, |d| d.line_clamp(2)),
            );
        }
        if open {
            let mut more = vec![
                local(entry.at)
                    .strftime("%-d %B %Y, %H:%M:%S %Z")
                    .to_string(),
            ];
            if let Some(before) = before {
                let gap = entry.at.saturating_sub(before);
                more.push(format!(
                    "{} after the previous event",
                    timeline::duration(gap)
                ));
            }
            if let Some(reason) = &entry.reason {
                more.push(reason.source.label().into());
            }
            more.extend(entry.detail.clone());
            more.push(format!("Event {}", entry.event));
            body = body.child(hint(more.join(" · "), cx).whitespace_normal());
        }
        let label = format!(
            "{} {} {}. {}",
            clock(entry.at),
            entry.kind.label(),
            entry.text,
            why.unwrap_or_default()
        );
        control(format!("timeline-row-{index}"), label, cx)
            .w_full()
            .flex()
            // The line must reach the next row without gaps.
            .items_stretch()
            .justify_start()
            .gap_3()
            .rounded_md()
            .child(
                div()
                    .w(px(62.))
                    .flex_shrink_0()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(px(11.5))
                    .text_color(cx.theme().muted_foreground)
                    .child(clock(entry.at)),
            )
            .child(
                div()
                    .relative()
                    .w(px(9.))
                    .flex_shrink_0()
                    .child(
                        div()
                            .absolute()
                            .left(px(4.))
                            .top_0()
                            .bottom_0()
                            .w(px(1.))
                            .bg(cx.theme().border),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(5.))
                            .size(px(9.))
                            .rounded_full()
                            .bg(color),
                    ),
            )
            .child(body)
            .on_click(cx.listener(move |ui, _, _, cx| {
                if !ui.timeline.open.remove(&index) {
                    ui.timeline.open.insert(index);
                }
                cx.notify();
            }))
    }
}
