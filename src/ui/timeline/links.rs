//! The request and revision are snapshots. Only the exact pending request
//! may expose reply controls. Keep draft fields in the parent task view.
use super::*;
use mandoor::timeline::Target;

pub(super) struct Inspection {
    pub(super) source: usize,
    pub(super) worker: Id,
    session: Id,
    event: Id,
    back: FocusHandle,
}

impl View {
    pub(in crate::ui) fn inspecting(&self) -> bool {
        self.inspection.is_some()
    }

    fn follow(
        &mut self,
        index: usize,
        worker: Id,
        session: Id,
        event: Id,
        window: &mut Window,
        cx: &mut Ctx,
    ) {
        let back = cx.focus_handle();
        back.focus(window, cx);
        self.inspection = Some(Inspection {
            source: index,
            worker,
            session,
            event,
            back,
        });
    }

    fn back(&mut self, window: &mut Window, cx: &mut Ctx) {
        if let Some(link) = self.inspection.take()
            && let Some(origin) = self.open.get(&link.source)
        {
            origin.focus(window, cx);
        }
        cx.notify();
    }
}

impl Ui {
    pub(super) fn event_link(
        &self,
        task: &Job,
        index: usize,
        entry: &Entry,
        cx: &Ctx,
    ) -> Option<Div> {
        let focus = self.timeline.open.get(&index)?;
        let worker = entry.worker?;
        let w = self.view.state.workers.get(&worker)?;
        if w.task != task.id {
            return None;
        }
        let session = w.session;
        let event = entry.event;
        let label = match &entry.target {
            Some(Target::Request(r))
                if !r.expired(runtime::now()) && w.progress.request.as_ref() == Some(r) =>
            {
                "Open pending request"
            }
            Some(Target::Request(_)) => "View past request",
            Some(Target::Revision(_)) => "View combined revision",
            None if entry.replaces.is_some() => "View replacement worker",
            None if entry
                .reason
                .as_ref()
                .is_some_and(|r| !r.received_from.is_empty()) =>
            {
                "View receiving worker"
            }
            None if w.status().terminal() => "View worker result",
            None => "View worker",
        };
        let task_id = task.id;
        let link = styled_button(format!("event-link-{index}"), label, false, cx)
            .accessibility_label(format!(
                "{label} for {} #{worker}, event {event}",
                w.config.name
            ))
            .track_focus(focus)
            .on_click(cx.listener(move |ui, _, window, cx| {
                if ui.page == Page::Task(task_id)
                    && ui.timeline.open.contains_key(&index)
                    && ui
                        .view
                        .state
                        .workers
                        .get(&worker)
                        .is_some_and(|w| w.task == task_id && w.session == session)
                {
                    ui.timeline
                        .follow(index, worker, session, event, window, cx);
                    cx.notify();
                }
            }));
        Some(row().pl(px(100.)).pb_2().child(link))
    }

    pub(in crate::ui) fn inspected_event(
        &mut self,
        task: &Job,
        window: &mut Window,
        cx: &mut Ctx,
    ) -> Option<Div> {
        let link = self.timeline.inspection.as_ref()?;
        let worker = link.worker;
        let event = link.event;
        let back = styled_button("return-to-timeline", "Back to timeline", false, cx)
            .track_focus(&link.back)
            .accessibility_label(format!("Back to timeline, event {event}"))
            .on_click(cx.listener(|ui, _, window, cx| ui.timeline.back(window, cx)));
        let list = col()
            .min_w_0()
            .child(
                row()
                    .flex_wrap()
                    .child(back)
                    .child(hint(format!("Task #{} · Event {event}", task.id), cx)),
            )
            .on_key_down(cx.listener(|ui, e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape" {
                    ui.timeline.back(window, cx);
                    cx.stop_propagation();
                }
            }));
        let entry = self
            .timeline
            .data
            .as_ref()
            .filter(|t| t.task == task.id)
            .and_then(|t| t.entries.get(link.source))
            .filter(|e| e.worker == Some(worker) && e.event == event);
        let w = self
            .view
            .state
            .workers
            .get(&worker)
            .filter(|w| w.task == task.id && w.session == link.session);
        let (Some(entry), Some(w)) = (entry, w) else {
            return Some(list.child("This event is no longer available."));
        };
        let list = list.child(heading(entry.text.clone()).whitespace_normal());
        match &entry.target {
            Some(Target::Request(request))
                if request.expired(runtime::now())
                    || w.progress.request.as_ref() != Some(request) =>
            {
                let mut past = panel(cx)
                    .child(heading(format!("Request #{} · Closed", request.id)))
                    .child(request.message.clone());
                if let Some(receipt) = self
                    .timeline
                    .data
                    .as_ref()
                    .and_then(|t| t.receipts.get(&request.id))
                {
                    past = past
                        .child(heading(receipt.outcome.label()).whitespace_normal())
                        .child(hint(
                            format!(
                                "Event {} · {} · {}",
                                receipt.event,
                                day(receipt.at),
                                clock(receipt.at)
                            ),
                            cx,
                        ));
                } else if request.expired(runtime::now())
                    && w.progress.request.as_ref() == Some(request)
                {
                    past = past.child(hint(
                        "Reply deadline passed. Waiting for the runtime to record the outcome.",
                        cx,
                    ));
                }
                for option in &request.options {
                    past = past.child(hint(option.clone(), cx));
                }
                Some(
                    list.child(past)
                        .child(hint("This request no longer accepts a reply.", cx)),
                )
            }
            Some(Target::Revision(tip)) => {
                let copy = tip.clone();
                let info = panel(cx)
                    .child(heading("Combined revision"))
                    .child(hint(format!("mandoor/{}/combined", task.id), cx))
                    .child(
                        div()
                            .font_family(cx.theme().mono_font_family.clone())
                            .whitespace_normal()
                            .child(tip.clone()),
                    )
                    .child(hint(
                        if task.combined.as_ref().is_some_and(|c| c.tip == *tip) {
                            "This is the latest recorded revision."
                        } else {
                            "This revision is from an earlier merge."
                        },
                        cx,
                    ))
                    .child(row().child(button(
                        "copy-event-commit",
                        "Copy commit ID",
                        false,
                        cx,
                        move |ui, cx| ui.timeline.copy_text(copy.clone(), cx),
                    )));
                Some(list.child(info))
            }
            _ => Some(list.child(self.worker_card(worker, true, window, cx))),
        }
    }
}
