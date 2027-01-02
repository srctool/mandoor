//! The task's account of who did what, when and why.
use super::*;
use gpui::base::InteractiveElementExt as _;
use jiff::{Timestamp, ZonedDateTime, tz::TimeZone};
use mandoor::engine::Task as Job;
use mandoor::timeline::{self, Bar, Entry, Kind, Phase, Timeline};
mod chart;
mod links;
#[cfg(debug_assertions)]
pub(super) mod smoke;
#[cfg(debug_assertions)]
pub(super) use smoke::{smoke, smoke_handoffs, smoke_links};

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
    #[cfg(debug_assertions)]
    probe: Option<smoke::Probe>,
    data: Option<Timeline>,
    filter: Filter,
    large_text: bool,
    by_time: bool,
    worker: Option<Id>,
    /// Expanded entries by their position in the full list.
    open: HashMap<usize, FocusHandle>,
    inspection: Option<links::Inspection>,
    shown: usize,
    scroll: ScrollHandle,
    /// Matching entries already visible when the reader left the bottom.
    frozen: Option<usize>,
    away_from_top: bool,
    /// The event to open once its timeline is loaded.
    target: Option<Id>,
    /// It was just opened, so the page scrolls to it once.
    arrived: bool,
}
impl View {
    pub(super) fn decisions(&self, task: Id, revision: Id) -> Option<Vec<(Id, timeline::Receipt)>> {
        mandoor::results::recent_decisions(task, revision, self.data.as_ref()?)
    }
    /// Missing while the timeline of this task still loads.
    pub(super) fn approved(&self, task: Id) -> Option<Vec<(Id, &str)>> {
        Some(self.data.as_ref().filter(|t| t.task == task)?.approved())
    }
    fn copy_text(&mut self, text: String, cx: &mut Ctx) {
        let item = ClipboardItem::new_string(text);
        #[cfg(debug_assertions)]
        if let Some(probe) = &mut self.probe {
            probe.copied = Some(item);
            return;
        }
        cx.write_to_clipboard(item);
    }

    fn scale(&self, cx: &App) -> f32 {
        cx.text_scale_factor()
            .max(if self.large_text { 1.5 } else { 1.0 })
    }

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
    pub fn receive(&mut self, data: Timeline, cx: &App) {
        let reset = self.data.as_ref().is_none_or(|t| t.task != data.task);
        if reset {
            *self = Self {
                shown: PAGE,
                target: self.target,
                ..Self::default()
            };
        }
        let prior = self.visible().len();
        self.data = Some(data);
        let count = self.visible().len();
        if reset || count < prior {
            self.latest();
        } else if count > prior {
            if self.at_end() && !self.inspecting() {
                self.latest();
            } else {
                self.frozen.get_or_insert(prior);
            }
        }
        if let Some(event) = self.target.take() {
            self.open_event(event, cx);
        }
    }
    /// Expands the row of one event among all entries.
    fn open_event(&mut self, event: Id, cx: &App) {
        (self.filter, self.worker, self.frozen) = (Filter::All, None, None);
        let entries = self.visible();
        let Some(position) = entries.iter().position(|(_, e)| e.event == event) else {
            return;
        };
        let count = entries.len();
        let shown = self.shown.max(count - position).min(count);
        let found = groups(&entries[count - shown..])
            .map(|batch| (batch[0].0, batch.last().unwrap().0))
            .enumerate()
            .find(|(_, (_, last))| *last >= position);
        if let Some((row, (first, _))) = found {
            self.shown = shown;
            self.frozen = Some(count);
            self.away_from_top = false;
            self.open.insert(first, cx.focus_handle());
            self.scroll.scroll_to_top_of_item(row);
            self.arrived = true;
        }
    }
    /// Once after the event was opened, with the focus of its link.
    pub(super) fn arrived(&mut self) -> Option<FocusHandle> {
        if !std::mem::take(&mut self.arrived) {
            return None;
        }
        self.open.values().next().cloned()
    }
    pub(super) fn look_for(&mut self, event: Id) {
        *self = Self {
            target: Some(event),
            ..Self::default()
        };
    }
    #[cfg(debug_assertions)]
    pub(super) fn first(&self, task: Id) -> Option<Id> {
        let data = self.data.as_ref().filter(|t| t.task == task)?;
        data.entries.first().map(|e| e.event)
    }
    #[cfg(debug_assertions)]
    pub(super) fn opened(&self, index: usize) -> bool {
        self.open.contains_key(&index)
    }
    #[cfg(debug_assertions)]
    pub(super) fn focused(&self, index: usize, window: &Window) -> bool {
        self.open.get(&index).is_some_and(|f| f.is_focused(window))
    }
    fn at_end(&self) -> bool {
        self.scroll.max_offset().y + self.scroll.offset().y <= px(2.)
    }
    fn latest(&mut self) {
        self.frozen = None;
        self.shown = PAGE;
        self.away_from_top = false;
        self.scroll.scroll_to_bottom();
    }
    fn earlier(&mut self, preserve: bool) {
        let count = self.frozen.unwrap_or_else(|| self.visible().len());
        let added = count.saturating_sub(self.shown).min(PAGE);
        if added > 0 {
            // Keep the current top row in view when prepending older entries.
            let anchor = if preserve {
                let entries = self.visible();
                let start = count - self.shown;
                let first = groups(&entries[start..count])
                    .nth(self.scroll.top_item())
                    .map_or(entries[start].0, |g| g[0].0);
                groups(&entries[start - added..count])
                    .take_while(|g| g.last().unwrap().0 < first)
                    .count()
            } else {
                0
            };
            self.shown += added;
            self.scroll.scroll_to_top_of_item(anchor);
            self.away_from_top = false;
        }
    }
    fn problem(&mut self, position: usize) {
        let count = self.visible().len();
        self.frozen = None;
        self.shown = self.shown.max(count.saturating_sub(position));
        self.away_from_top = false;
        let first = count.saturating_sub(self.shown);
        let target = groups(&self.visible()[first..position]).count();
        self.scroll.scroll_to_top_of_item(target);
    }
    /// Runs with the task's existing refresh. Handles wheel, keyboard and
    /// scrollbar movement, including the last event in an idle task.
    pub fn poll_scroll(&mut self) {
        if self.inspecting() || self.scroll.bounds().size.height <= px(0.) {
            return;
        }
        if self.frozen.is_some() && self.at_end() {
            self.latest();
        } else if self.scroll.offset().y < -px(2.) {
            self.away_from_top = true;
        } else if self.away_from_top && !self.at_end() {
            self.earlier(true);
            self.away_from_top = false;
        }
    }
    fn copy_loaded(&self) -> String {
        let entries = self.visible();
        let end = self.frozen.unwrap_or(entries.len());
        plain(&entries[end.saturating_sub(self.shown)..end])
    }
    fn visible(&self) -> Vec<(usize, &Entry)> {
        let entries = self.data.iter().flat_map(|t| &t.entries).enumerate();
        entries
            .filter(|(_, e)| self.filter.accepts(e.kind))
            // A handoff appears under both the sending and receiving worker.
            .filter(|(_, e)| {
                self.worker.is_none_or(|id| {
                    e.worker == Some(id)
                        || e.replaces == Some(id)
                        || e.reason
                            .as_ref()
                            .is_some_and(|r| r.received_from.contains(&id))
                })
            })
            .collect()
    }
}
/// Keep every event in the journal and clipboard. Collapse adjacent, identical
/// progress in the rendered list only, without merging days or long gaps.
fn groups<'a>(entries: &'a [(usize, &'a Entry)]) -> impl Iterator<Item = &'a [(usize, &'a Entry)]> {
    entries.chunk_by(|(i, a), (j, b)| {
        *j == i + 1
            && a.kind == Kind::Progress
            && a.kind == b.kind
            && a.worker == b.worker
            && a.text == b.text
            && a.reason == b.reason
            && a.target == b.target
            && a.detail == b.detail
            && b.at.abs_diff(a.at) < 5 * 60_000
            && day(a.at) == day(b.at)
    })
}
fn local(at: u64) -> ZonedDateTime {
    Timestamp::from_millisecond(at as i64)
        .unwrap_or_default()
        .to_zoned_datetime(TimeZone::system())
}
fn clock(at: u64) -> String {
    let pattern = if mandoor::platform::twelve_hour_clock() {
        "%I:%M:%S %p"
    } else {
        "%H:%M:%S"
    };
    local(at).strftime(pattern).to_string()
}
fn day(at: u64) -> String {
    local(at).strftime("%A, %-d %B %Y").to_string()
}
/// Date and time of something outside a timeline.
pub(super) fn moment(at: u64) -> String {
    format!("{}, {}", day(at), clock(at))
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
        let view = &self.timeline;
        let scale = view.scale(cx);
        let list = panel(cx).min_w_0().text_size(px(13. * scale));
        let title = heading("Timeline").text_size(px(14. * scale));
        let Some(data) = view.data.as_ref().filter(|t| t.task == task.id) else {
            return list.child(title).child(hint("Loading the timeline", cx));
        };
        if data.entries.is_empty() {
            return list.child(title).child(hint("No events yet", cx));
        }
        let end = data.end_at(&self.view.state, task, runtime::now());
        let mut modes = row().gap_1();
        for (label, by_time) in [("By phase", false), ("By time", true)] {
            let active = view.by_time == by_time;
            modes = modes.child(
                button(label, label, active, cx, move |ui, _| {
                    ui.timeline.by_time = by_time
                })
                .aria_toggled(choice(active))
                .h_auto()
                .min_h(px(29.))
                .text_size(px(12. * scale)),
            );
        }
        let list = list.child(
            row()
                .flex_wrap()
                .child(title)
                .child(hint("Elapsed", cx).text_size(px(12. * scale)))
                .child(chart::timer(end.saturating_sub(task.created), scale, cx))
                .child(pad())
                .child(modes)
                .child(
                    button(
                        "timeline-text",
                        "Larger text",
                        view.large_text,
                        cx,
                        |ui, _| {
                            ui.timeline.large_text = !ui.timeline.large_text;
                        },
                    )
                    .aria_toggled(choice(view.large_text)),
                ),
        );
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
                    move |ui, _| {
                        ui.timeline.filter = filter;
                        ui.timeline.latest();
                    },
                )
                .text_size(px(12. * scale))
                .h_auto()
                .min_h(px(29.))
                .max_w_full()
                .whitespace_normal()
                .aria_toggled(choice(on)),
            );
        }
        if data.bars.len() > 1 {
            for bar in &data.bars {
                let (id, on) = (bar.worker, view.worker == Some(bar.worker));
                let filter = button(
                    format!("timeline-worker-{id}"),
                    bar.name.clone(),
                    on,
                    cx,
                    move |ui, _| {
                        ui.timeline.worker = (!on).then_some(id);
                        ui.timeline.latest();
                    },
                )
                .text_size(px(12. * scale))
                .h_auto()
                .min_h(px(29.))
                .max_w_full()
                .whitespace_normal()
                .aria_toggled(choice(on));
                filters = filters.child(filter);
            }
        }
        let entries = view.visible();

        filters = filters.child(pad()).child(button(
            "timeline-copy",
            "Copy as text",
            false,
            cx,
            |ui, cx| ui.timeline.copy_text(ui.timeline.copy_loaded(), cx),
        ));
        let mut list = list
            .child(chart::workers(
                &data.bars,
                task.created,
                end,
                view.by_time,
                scale,
                cx,
            ))
            .when_some(
                timeline::task_notes(&self.view.state, task),
                |list, notes| {
                    list.child(
                        hint(notes, cx)
                            .text_size(px(12. * scale))
                            .whitespace_normal(),
                    )
                },
            )
            .child(filters);
        if entries.is_empty() {
            return list.child(hint("No events match this filter", cx));
        }
        let end = view.frozen.unwrap_or(entries.len());
        let unread = entries.len() - end;
        let hidden = end.saturating_sub(view.shown);
        let mut navigation = row().flex_wrap();
        if hidden > 0 {
            navigation = navigation.child(button(
                "timeline-earlier",
                format!("Show earlier ({hidden})"),
                false,
                cx,
                |ui, _| ui.timeline.earlier(false),
            ));
        }
        if let Some(position) = entries.iter().position(|(_, e)| e.kind == Kind::Problem) {
            navigation = navigation.child(button(
                "timeline-problem",
                "Jump to first problem",
                false,
                cx,
                move |ui, _| ui.timeline.problem(position),
            ));
        }
        let label = if unread == 0 {
            "Jump to latest".to_string()
        } else {
            format!("Jump to latest · {unread} new")
        };
        navigation = navigation.child(pad()).child(button(
            "timeline-latest",
            label,
            unread > 0,
            cx,
            |ui, _| ui.timeline.latest(),
        ));
        list = list.child(navigation);
        let mut heading_day = String::new();
        let mut rows = div()
            .id("timeline-entries")
            .relative()
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .max_h(px(340.))
            .overflow_y_scroll()
            .track_scroll(&view.scroll)
            .lock_scroll_axis();
        let entries = &entries[..end];
        let mut previous = hidden.checked_sub(1).map(|n| entries[n].1.at);
        for batch in groups(&entries[hidden..]) {
            let (_, entry) = batch[0];
            // A single scroll child per group makes jump targets independent
            // of date headings, quiet gaps and expanded detail rows.
            let mut group = div().flex().flex_col().min_w_0().pr_3().flex_shrink_0();
            let today = day(entry.at);
            if today != heading_day {
                group = group.child(
                    div()
                        .py_1()
                        .child(hint(today.clone(), cx).text_size(px(12. * scale))),
                );
                heading_day = today;
            }
            // Name long quiet periods instead of leaving a silent gap.
            let before = previous;
            previous = batch.last().map(|(_, e)| e.at);
            if view.filter == Filter::All
                && view.worker.is_none()
                && let Some(label) = before.and_then(|from| data.quiet_period(from, entry.at))
            {
                group = group.child(
                    div().pl(px(108.)).py_1().child(
                        hint(label, cx)
                            .text_size(px(12. * scale))
                            .whitespace_normal(),
                    ),
                );
            }
            let group = group.child(self.timeline_row(batch, before, cx));
            rows = rows.child(group.children(self.event_link(task, batch[0].0, entry, cx)));
        }
        list.child(rows.vertical_scrollbar(&view.scroll))
    }
    fn timeline_row(&self, batch: &[(usize, &Entry)], before: Option<u64>, cx: &Ctx) -> Button {
        let (index, entry) = batch[0];
        let scale = self.timeline.scale(cx);
        let title = if batch.len() > 1 {
            format!("{} · {} updates", entry.text, batch.len())
        } else {
            entry.text.clone()
        };
        let open = self.timeline.open.contains_key(&index);
        let color = color(entry.kind, cx);
        let strong = entry.kind != Kind::Progress;
        let icon = match entry.kind {
            Kind::Delegation => Icon::Users,
            Kind::Decision => Icon::ShieldCheck,
            Kind::Problem => Icon::CircleX,
            Kind::Progress => Icon::Activity,
        };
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
                    .when(scale > 1.3, |r| r.flex_col_reverse().gap_1())
                    .child(
                        div()
                            .when(scale <= 1.3, |d| d.flex_1())
                            .when(scale > 1.3, |d| d.w_full())
                            .min_w_0()
                            .whitespace_normal()
                            .when(strong, |d| d.font_weight(FontWeight::MEDIUM))
                            .child(title.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(11. * scale))
                            .text_color(color)
                            .child(entry.kind.label()),
                    ),
            );
        if let Some(why) = &why {
            body = body.child(
                hint(why.clone(), cx)
                    .text_size(px(12. * scale))
                    .whitespace_normal()
                    .when(!open, |d| d.line_clamp(2)),
            );
        }
        let mut details = String::new();
        if open {
            let mut more = vec![format!(
                "{} {} {}",
                day(entry.at),
                clock(entry.at),
                local(entry.at).strftime("%Z")
            )];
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
            if let Some(worker) = entry.worker.and_then(|id| self.view.state.workers.get(&id))
                && worker.config.adapter == CODEX
            {
                more.push(format!(
                    "Account · {}",
                    self.account_name(worker.config.account.as_deref())
                ));
            }
            more.push(format!("Event {}", entry.event));
            for (_, update) in &batch[1..] {
                more.push(format!("{} · Event {}", clock(update.at), update.event));
            }
            details = more.join(" · ");
            body = body.child(
                hint(details.clone(), cx)
                    .text_size(px(12. * scale))
                    .whitespace_normal(),
            );
        }
        let label = format!(
            "{} {} {}. {} {details}",
            clock(entry.at),
            entry.kind.label(),
            title,
            why.unwrap_or_default()
        );
        let button = control(format!("timeline-row-{index}"), label, cx);
        button
            .aria_expanded(open)
            .w_full()
            .flex()
            // The line must reach the next row without gaps.
            .items_stretch()
            .justify_start()
            .gap_3()
            .rounded_md()
            .child(
                div()
                    .w(px(scale
                        * if mandoor::platform::twelve_hour_clock() {
                            85.
                        } else {
                            62.
                        }))
                    .flex_shrink_0()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(px(11.5 * scale))
                    .text_color(cx.theme().muted_foreground)
                    .child(clock(entry.at)),
            )
            .child(
                div()
                    .relative()
                    .w(px(18.))
                    .flex_shrink_0()
                    .child(
                        div()
                            .absolute()
                            .left(px(8.5))
                            .top_0()
                            .bottom_0()
                            .w(px(1.))
                            .bg(cx.theme().border),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(1.))
                            .size(px(18.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(color)
                            .bg(cx.theme().popover)
                            .child(icon),
                    ),
            )
            .child(body)
            .on_click(cx.listener(move |ui, _, _, cx| {
                if ui.timeline.open.remove(&index).is_none() {
                    ui.timeline.open.insert(index, cx.focus_handle());
                }
                cx.notify();
            }))
    }
}
