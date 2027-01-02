//! Keep an unfinished answer in the current window only. It belongs to one
//! exact request, never to the role, card position or current task filter.
use super::*;
use mandoor::engine::Task as Job;

/// Keep only the IDs until the first fresh snapshot arrives. A connection
/// failure cannot serve as an acknowledgement or trigger an automatic retry.
pub(super) struct LostCommand {
    queued: bool,
    reply: Option<RequestKey>,
}

impl LostCommand {
    pub(super) fn capture(in_flight: &Cmd, queue: &mut Option<Cmd>) -> Option<Self> {
        // A click may arrive while a poll or timeline request is in flight.
        let pending = queue.take();
        let cmd = pending.as_ref().unwrap_or(in_flight);
        if matches!(cmd, Cmd::Poll(..) | Cmd::Get | Cmd::Timeline(_)) {
            return None;
        }
        Some(Self {
            queued: pending.is_some(),
            reply: match cmd {
                Cmd::Reply(r) => Some(r.key()),
                _ => None,
            },
        })
    }

    pub(super) fn reconcile(self, state: &State) -> String {
        let Some(key) = self.reply else {
            return if self.queued {
                "Disconnected before sending your action. Review it and try again.".into()
            } else {
                "The connection dropped before the runtime replied. Check the result before trying again.".into()
            };
        };
        let scope = format!("Request #{} · Worker #{}", key.request, key.worker);
        let result = if state.unconfirmed.get(&key.worker) == Some(&key) {
            "Approval recorded. Delivery unconfirmed. Review the interrupted worker in Sessions."
        } else if state.workers.get(&key.worker).is_some_and(|w| {
            w.session == key.session
                && w.progress
                    .request
                    .as_ref()
                    .is_some_and(|r| r.id == key.request && !r.expired(runtime::now()))
        }) {
            if self.queued {
                "Disconnected before sending your reply. The request is still open. Review your answer."
            } else {
                "The runtime still shows this request as open. Review your answer before trying again."
            }
        } else {
            "This request is no longer open. Check its timeline for the recorded outcome."
        };
        format!("{scope} · {result} No automatic retry.")
    }
}

impl Ui {
    pub(super) fn discard_closed_answers(&mut self, next: &State) {
        for worker in self.view.state.workers.values() {
            let Some(request) = &worker.progress.request else {
                continue;
            };
            if !next.workers.get(&worker.id).is_some_and(|current| {
                current.project == worker.project
                    && current.task == worker.task
                    && current.session == worker.session
                    && current.progress.request.as_ref() == Some(request)
            }) {
                self.fields.remove(&format!("answer{}", request.id));
                self.pickers.remove(&choices::Field::Answer(request.id));
            }
        }
    }

    /// One task card in the queue, with a separate route to each open item.
    pub(super) fn request_links(&self, task: &Job, status: Status, cx: &Ctx) -> Div {
        let id = task.id;
        let mut links = row().flex_wrap();
        if status == Status::WaitingApproval && self.view.state.awaiting_release(task) {
            links = links.child(tasks::review_release(id, &task.project_name, cx));
        }
        if status == Status::WaitingApproval && self.view.state.awaiting_attempt(task) {
            links = links.child(button(
                format!("attempt-review-{id}"),
                "Review attempt limit",
                false,
                cx,
                move |ui, _| ui.go(Page::Task(id)),
            ));
        }
        let starts = self.view.state.waiting_starts(task).count();
        if status == Status::WaitingApproval && starts > 0 {
            links = links.child(button(
                format!("starts-review-{id}"),
                format!(
                    "Review {starts} waiting start{}",
                    if starts == 1 { "" } else { "s" }
                ),
                false,
                cx,
                move |ui, _| ui.go(Page::Task(id)),
            ));
        }
        let repeated = (task.workers.iter()).any(|id| {
            self.view
                .state
                .repeated_failure(&self.view.state.workers[id])
                .is_some()
        });
        if status == Status::WaitingInput && repeated {
            links = links.child(button(
                format!("failures-review-{id}"),
                "Review repeated failure",
                false,
                cx,
                move |ui, _| ui.go(Page::Task(id)),
            ));
        }
        if status == Status::WaitingApproval && self.view.state.awaiting_tokens(task).is_some() {
            links = links.child(button(
                format!("tokens-review-{id}"),
                "Review token budget",
                false,
                cx,
                move |ui, _| ui.go(Page::Task(id)),
            ));
        }
        for worker in task
            .workers
            .iter()
            .map(|id| &self.view.state.workers[id])
            .filter(|w| {
                w.replaced_by.is_none()
                    && !self.view.state.needs_allowance(w)
                    && self.view.state.repeated_failure(w).is_none()
                    && self.view.state.display_status(w) == status
            })
        {
            let target = worker.id;
            let label = if worker.needs_consent() {
                "Review changes"
            } else {
                "Review request"
            };
            links = links.child(
                button(
                    format!("request-{target}"),
                    format!("{label} · {} #{target}", worker.config.name),
                    false,
                    cx,
                    move |ui, _| ui.open_worker(id, target),
                )
                .max_w_full()
                .h_auto()
                .min_h(px(29.))
                .whitespace_normal()
                .accessibility_label(format!(
                    "{label} for {} #{target}, task #{id} in {}",
                    worker.config.name, task.project_name
                )),
            );
        }
        links
    }

    pub(super) fn request_controls(
        &mut self,
        w: &Worker,
        r: &Request,
        window: &mut Window,
        cx: &mut Ctx,
    ) -> Div {
        let worker = w.id;
        let task = &self.view.state.tasks[&w.task];
        let request = r.id;
        let session = w.session;
        let reply = move |answer| {
            Cmd::Reply(Reply {
                worker,
                session,
                request,
                answer,
            })
        };
        let scope = format!(
            "{} · Task #{} · {} #{worker} · {}",
            task.project_name, w.task, w.config.name, w.config.agent
        );
        let now = runtime::now();
        let mut timing = format!(
            "Request #{request} · Waiting {}s",
            now.saturating_sub(r.created) / 1000
        );
        if let Some(deadline) = r.expires {
            if r.expired(now) {
                timing.push_str(" · Reply deadline passed");
            } else {
                timing.push_str(&format!(
                    " · {}s left to reply",
                    (deadline - now).div_ceil(1000)
                ));
            }
        }
        let area = col()
            .min_w_0()
            .gap_1()
            .border_t_1()
            .border_color(cx.theme().border)
            .pt_2()
            .child(hint(scope.clone(), cx).whitespace_normal())
            .child(heading(r.message.clone()).whitespace_normal())
            .child(hint(timing, cx).whitespace_normal());
        if r.expired(now) {
            return area;
        }
        let label = |action: &str| format!("{action} request #{request} · {scope}");
        match r.kind {
            Kind::Approval | Kind::Confirmation => {
                let (yes, no) = if r.kind == Kind::Approval {
                    ("Approve", "Reject")
                } else {
                    ("Confirm", "Decline")
                };
                let lines = self.view.state.disclosure(w, r);
                let stated = !lines.is_empty();
                let area = area
                    .children(lines.into_iter().map(|line| {
                        row()
                            .items_start()
                            .child(hint(line.label, cx).w(px(150.)).flex_shrink_0())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .whitespace_normal()
                                    .when(line.notice, |d| d.text_color(cx.theme().warning))
                                    .child(line.text),
                            )
                    }))
                    .when(stated, |area| {
                        area.child(hint(
                            "These are statements of the agent. Mandoor has not checked them.",
                            cx,
                        ))
                    });
                area.child(
                    row()
                        .flex_wrap()
                        .child(
                            button(format!("approve{request}"), yes, true, cx, move |ui, _| {
                                ui.send(reply(Answer::Decision(true)))
                            })
                            .accessibility_label(label(yes)),
                        )
                        .child(
                            button(format!("reject{request}"), no, false, cx, move |ui, _| {
                                ui.send(reply(Answer::Decision(false)))
                            })
                            .accessibility_label(label(no)),
                        ),
                )
            }
            Kind::Single | Kind::Multiple => {
                let area = area.child(self.picker(choices::Field::Answer(request), window, cx));
                if self.answer_values(request, cx).is_empty() {
                    return area;
                }
                area.child(
                    row().child(
                        button(
                            format!("submit{request}"),
                            "Submit & resume",
                            true,
                            cx,
                            move |ui, cx| {
                                ui.send(reply(Answer::Choice(ui.answer_values(request, cx))))
                            },
                        )
                        .accessibility_label(label("Submit and resume")),
                    ),
                )
            }
            Kind::Text | Kind::Clarification => {
                let key = format!("answer{request}");
                let area = area.child(self.field(&key, "Response", "", true, window, cx));
                let value = self.val(&key, cx);
                if value.is_empty() {
                    return area;
                }
                if value.len() > 16384 {
                    return area.child(
                        hint("Shorten your response to 16 KiB or less.", cx)
                            .text_color(cx.theme().warning),
                    );
                }
                area.child(
                    row().child(
                        button(
                            format!("submit{request}"),
                            "Submit & resume",
                            true,
                            cx,
                            move |ui, cx| ui.send(reply(Answer::Text(ui.val(&key, cx)))),
                        )
                        .accessibility_label(label("Submit and resume")),
                    ),
                )
            }
            Kind::Authentication | Kind::Unknown | Kind::Quota => area,
        }
    }
}
