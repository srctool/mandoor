//! All Tasks with a local search.
use super::*;
use mandoor::timeline::Found;

impl Ui {
    /// One timeline opens at once. More than one is the user's choice.
    pub(super) fn receive_events(&mut self, cmd: &Cmd, found: Vec<Found>, failed: bool) {
        let Cmd::FindEvent(event) = cmd else { return };
        if failed || self.page != Page::Tasks(None) {
            return;
        }
        match &found[..] {
            [only] => self.open_event(only.task, *event),
            _ => self.events = Some((*event, found)),
        }
    }
    fn open_event(&mut self, task: Id, event: Id) {
        self.events = None;
        self.go(Page::Task(task));
        self.timeline.look_for(event);
    }
    /// An event ID is not part of the state, so the runtime looks it up.
    fn event_search(&self, query: &str, cx: &Ctx) -> Option<Div> {
        let event = mandoor::search::number(query.trim())?;
        let found = self.events.as_ref().filter(|(id, _)| *id == event);
        let Some((_, places)) = found else {
            let label = format!("Open event {event} in its timeline");
            return Some(
                row().child(button("find-event", label, false, cx, move |ui, _| {
                    ui.send(Cmd::FindEvent(event))
                })),
            );
        };
        if places.is_empty() {
            return Some(hint(format!("No timeline shows event {event}."), cx));
        }
        let mut list = col().gap_2().child(hint(
            format!(
                "Event {event} appears in {} timelines. Choose one.",
                places.len()
            ),
            cx,
        ));
        for place in places {
            let task = place.task;
            list = list.child(
                row()
                    .flex_wrap()
                    .child(
                        hint(
                            format!(
                                "Task #{task} · {} · {}",
                                timeline::moment(place.at),
                                place.text
                            ),
                            cx,
                        )
                        .whitespace_normal(),
                    )
                    .child(button(
                        format!("event-in-{task}"),
                        "Open event",
                        false,
                        cx,
                        move |ui, _| ui.open_event(task, event),
                    )),
            );
        }
        Some(list)
    }
    pub(super) fn all_tasks(&mut self, window: &mut Window, cx: &mut Ctx) -> Div {
        let total = self.view.state.tasks.len();
        if total == 0 {
            return self.tasks(None, cx);
        }
        let field = self.field(
            "task-search",
            "Search by project, brief, role, commit, or the ID of a task, attempt or event",
            "",
            false,
            window,
            cx,
        );
        let query = self.val("task-search", cx);
        if query.trim().is_empty() {
            return col().child(field).child(self.tasks(None, cx));
        }
        let found = self.view.state.search(&query);
        let mut list = col()
            .child(field)
            .children(self.event_search(&query, cx))
            .child(hint(
                if found.is_empty() {
                    "No task matches every word.".into()
                } else {
                    format!("{} of {total} tasks", found.len())
                },
                cx,
            ));
        for hit in found {
            let Some(task) = self.view.state.tasks.get(&hit.task) else {
                continue;
            };
            let id = hit.task;
            let mut card = self.job_row(task, cx);
            for (worker, why) in hit.attempts {
                let w = &self.view.state.workers[&worker];
                let state = if w.replaced_by.is_some() {
                    "Replaced"
                } else {
                    self.view.state.display_status(w).label()
                };
                card = card.child(
                    row()
                        .flex_wrap()
                        .child(
                            hint(
                                format!("{} #{worker} · {state} · Matches {why}", w.config.name),
                                cx,
                            )
                            .whitespace_normal(),
                        )
                        .child(button(
                            format!("found-{worker}"),
                            "Open attempt",
                            false,
                            cx,
                            move |ui, _| ui.open_worker(id, worker),
                        )),
                );
            }
            list = list.child(card);
        }
        list
    }
}
