//! Tell running workers something new. This is not an answer to a request and
//! never an approval, so it stays apart from both.
use super::*;
use mandoor::steer::{Draft, Receipt, Review};
use std::{collections::BTreeSet, path::PathBuf};

const FIELDS: [&str; 3] = ["steer-text", "steer-replaces", "steer-files"];

pub(super) struct Steering {
    pub(super) task: Id,
    pub(super) follow_up: Option<(Id, Id)>,
    to: BTreeSet<Id>,
    /// Replace an earlier instruction instead of adding to it.
    correct: bool,
    review: Option<Box<Review>>,
}

/// Controls for work that is still going on, for the task or for one worker.
pub(super) fn controls(state: &State, target: kill::Target, cx: &Ctx) -> Vec<Button> {
    let (task, worker) = target;
    let workers: Vec<_> = state.tasks[&task]
        .workers
        .iter()
        .filter(|id| worker.is_none_or(|w| w == **id))
        .filter_map(|id| state.workers.get(id))
        .collect();
    let suffix = worker.map_or_else(|| format!("task-{task}"), |id| format!("worker-{id}"));
    let mut found = vec![];
    let to: BTreeSet<Id> = workers
        .iter()
        .filter(|w| w.can_steer())
        .map(|w| w.id)
        .collect();
    if !to.is_empty() {
        for (id, correct, label) in [
            ("add-context", false, "Add Context"),
            ("steer", true, "Steer"),
        ] {
            let to = to.clone();
            let id = format!("{id}-{suffix}");
            found.push(button(id, label, false, cx, move |ui, _| {
                ui.close_steering();
                // The editor is at the top of the page.
                ui.task_scroll.set_offset(Default::default());
                ui.steering = Some(Steering {
                    task,
                    follow_up: None,
                    to: to.clone(),
                    correct,
                    review: None,
                });
            }));
        }
    }
    if workers.iter().any(|w| w.can_pause()) {
        let id = format!("pause-{suffix}");
        found.push(button(id, "Pause", false, cx, move |ui, _| {
            ui.send(Cmd::Pause { task, worker })
        }));
    }
    if workers.iter().any(|w| w.hold.is_some()) {
        let id = format!("continue-{suffix}");
        found.push(button(id, "Resume", false, cx, move |ui, _| {
            ui.send(Cmd::Continue { task, worker })
        }));
    }
    found
}

pub(super) fn follow_up_button(w: &Worker, cx: &Ctx) -> Button {
    let (worker, task, session) = (w.id, w.task, w.session);
    button(
        format!("follow-up-{worker}"),
        "Follow up",
        false,
        cx,
        move |ui, _| {
            ui.close_steering();
            ui.task_scroll.set_offset(Default::default());
            ui.steering = Some(Steering {
                task,
                to: [worker].into(),
                correct: false,
                review: None,
                follow_up: Some((worker, session)),
            });
        },
    )
    .accessibility_label(format!(
        "Follow up on {} #{worker} in a fresh session",
        w.config.name
    ))
}

impl Ui {
    pub(super) fn follow_up_request(&self, cx: &App) -> Option<mandoor::continuation::Request> {
        let target = self.steering.as_ref()?.follow_up?;
        Some(self.continuation(target, self.update_draft(cx).ok()?, cx))
    }
    fn continuation(
        &self,
        (worker, session): (Id, Id),
        draft: Draft,
        cx: &App,
    ) -> mandoor::continuation::Request {
        mandoor::continuation::Request {
            worker,
            session,
            text: draft.text,
            replaces: self.val("steer-replaces", cx),
            references: draft.references,
        }
    }

    pub(super) fn close_steering(&mut self) {
        self.steering = None;
        self.attachment_epoch = self.attachment_epoch.wrapping_add(1);
        self.pending_attachments = 0;
        self.attachments.clear();
        self.mentions = Default::default();
        for key in FIELDS {
            self.fields.remove(key);
        }
    }
    /// The answer to a review. An older one must not replace the open editor.
    pub(super) fn reviewed_update(&mut self, found: Box<Review>) {
        if let Some(open) = self
            .steering
            .as_mut()
            .filter(|s| s.task == found.draft.task)
        {
            open.review = Some(found);
        }
    }
    #[cfg(debug_assertions)]
    pub(super) fn has_reviewed_update(&self) -> bool {
        self.steering.as_ref().is_some_and(|s| s.review.is_some())
    }
    fn update_draft(&self, cx: &App) -> Result<Draft> {
        let open = self
            .steering
            .as_ref()
            .context("The update editor is closed")?;
        ensure!(
            self.pending_attachments == 0,
            "Wait for the attachments to finish copying."
        );
        ensure!(
            open.follow_up.is_none() || self.attachments.is_empty(),
            "Follow-ups accept project references only."
        );
        let mut references = self.references(cx)?;
        for path in self
            .val("steer-files", cx)
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
        {
            if !references.contains(&path) {
                references.push(path);
            }
        }
        Ok(Draft {
            task: open.task,
            workers: open.to.iter().copied().collect(),
            replaces: if open.correct {
                self.val("steer-replaces", cx)
            } else {
                String::new()
            },
            text: self.val("steer-text", cx),
            attachments: self.attachments.clone(),
            references,
        })
    }
    /// Recipients that fit the text so far. Only the button selects them.
    fn suggested(&self, chosen: &BTreeSet<Id>, cx: &Ctx) -> Option<Div> {
        let found = self
            .view
            .state
            .suggest_recipients(&self.update_draft(cx).ok()?);
        let to: BTreeSet<Id> = found.iter().map(|(id, _)| *id).collect();
        if to.is_empty() || to == *chosen {
            return None;
        }
        let list: Vec<_> = found
            .iter()
            .map(|(id, why)| {
                let name = &self.view.state.workers[id].config.name;
                format!("{name} #{id} {why}")
            })
            .collect();
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(hint(format!("Suggested · {}", list.join(" · ")), cx))
                .child(row().child(button(
                    "steer-suggest",
                    "Select the suggested workers",
                    false,
                    cx,
                    move |ui, _| {
                        if let Some(open) = &mut ui.steering {
                            open.review = None;
                            open.to = to.clone();
                        }
                    },
                ))),
        )
    }
    pub(super) fn steering_panel(
        &mut self,
        task: Id,
        window: &mut Window,
        cx: &mut Ctx,
    ) -> Option<Div> {
        let open = self.steering.as_ref().filter(|s| s.task == task)?;
        let fresh = open.follow_up;
        let correct = open.correct;
        let chosen = open.to.clone();
        let review = open.review.clone();
        let mut to = row().flex_wrap();
        for id in &self.view.state.tasks[&task].workers {
            if fresh.is_some() {
                break;
            }
            let Some(w) = self.view.state.workers.get(id).filter(|w| w.can_steer()) else {
                continue;
            };
            let id = *id;
            let on = chosen.contains(&id);
            to = to.child(button(
                format!("steer-to-{id}"),
                format!("{} {} #{id}", if on { "✓" } else { "+" }, w.config.name),
                false,
                cx,
                move |ui, _| {
                    if let Some(open) = &mut ui.steering {
                        open.review = None;
                        if !open.to.remove(&id) {
                            open.to.insert(id);
                        }
                    }
                },
            ));
        }
        let mut body = panel(cx)
            .child(heading(if let Some((worker, _)) = fresh {
                format!("Follow up on worker #{worker}")
            } else if correct { "Steer".into() } else { "Add Context".into() }))
            .child(hint(if fresh.is_some() {
                "Review the earlier answer and your update before sending a new read-only prompt. This uses model quota."
            } else {
                "Choose who receives it. Workers that start later never get it by themselves."
            }, cx).whitespace_normal())
            .child(to)
            .child(self.reference_field(
                if fresh.is_some() {
                    "What should the new session cover?"
                } else if correct {
                    "What should they do instead?"
                } else {
                    "What should they know?"
                },
                "",
                window,
                cx,
            ));
        if correct || fresh.is_some() {
            body = body.child(self.field(
                "steer-replaces",
                if correct {
                    "Which instruction does this replace?"
                } else {
                    "Earlier instruction to replace (optional)"
                },
                "",
                false,
                window,
                cx,
            ));
        }
        body = body
            .child(self.field(
                "steer-files",
                "Use @ in the message or list project files here, separated by commas",
                "",
                false,
                window,
                cx,
            ))
            .when(fresh.is_none(), |d| {
                d.child(self.attachment_row(cx))
                    .children(self.suggested(&chosen, cx))
            })
            .child(
                row()
                    .child(button("steer-close", "Close", false, cx, |ui, _| {
                        ui.close_steering()
                    }))
                    .child(button(
                        "steer-review",
                        if fresh.is_some() {
                            "Review follow-up"
                        } else {
                            "Review update"
                        },
                        review.is_none(),
                        cx,
                        move |ui, cx| {
                            let draft = match ui.update_draft(cx) {
                                Ok(draft) => draft,
                                Err(error) => {
                                    ui.error = Some(error.to_string());
                                    return;
                                }
                            };
                            if let Some(target) = ui.steering.as_ref().and_then(|s| s.follow_up) {
                                ui.send(Cmd::ReviewContinuation(
                                    ui.continuation(target, draft, cx),
                                ));
                                return;
                            }
                            if correct && draft.replaces.trim().is_empty() {
                                ui.error = Some("Name the instruction that this replaces".into());
                                return;
                            }
                            if let Some(open) = &mut ui.steering {
                                open.review = None;
                            }
                            ui.send(Cmd::ReviewUpdate(draft));
                        },
                    )),
            );
        let Some(review) = review else {
            return Some(body);
        };
        let names: Vec<_> = review
            .recipients
            .iter()
            .map(|r| format!("{} #{}", r.name, r.worker))
            .collect();
        Some(
            body.child(heading(format!("Goes to {}", names.join(", "))))
                .child(hint(
                    "Each gets exactly this text in its current session, before its next step.",
                    cx,
                ))
                .children(self.attached(&review.draft.attachments, cx))
                .child(review.message.clone())
                .child(row().child(button(
                    "steer-send",
                    "Send update",
                    true,
                    cx,
                    move |ui, cx| {
                        // Later edits are not in the reviewed text.
                        if ui.update_draft(cx).ok().as_ref() != Some(&review.draft) {
                            if let Some(open) = &mut ui.steering {
                                open.review = None;
                            }
                            ui.error = Some("The update changed. Review it again.".into());
                            return;
                        }
                        ui.send(Cmd::SendUpdate(review.clone()));
                    },
                ))),
        )
    }
    /// What was sent before, with the receipt of each worker.
    pub(super) fn updates(&self, task: &mandoor::engine::Task, cx: &Ctx) -> Option<Div> {
        if task.updates.is_empty() {
            return None;
        }
        let mut body = panel(cx).child(heading("Updates to workers"));
        for update in &task.updates {
            let text = update
                .message
                .lines()
                .skip(1)
                .find(|line| !line.trim().is_empty())
                .unwrap_or_default();
            let kind = if update.correction {
                "Correction"
            } else {
                "Context"
            };
            body = body
                .child(format!("{kind} #{} · {text}", update.id))
                .children(self.attached(&update.attachments, cx));
            for d in &update.deliveries {
                let (note, trouble) = match d.receipt {
                    Receipt::Queued => (" · before its next step", false),
                    Receipt::Failed => (" · the worker ended first", true),
                    Receipt::AttachmentUnavailable => {
                        (" · file missing or changed, attach it again", true)
                    }
                    Receipt::Unconfirmed => {
                        (" · the receipt was lost, and it is not sent again", true)
                    }
                    Receipt::Sent | Receipt::Acknowledged => ("", false),
                };
                let line = hint(
                    format!(
                        "{} #{} · {}{note}",
                        d.to.name,
                        d.to.worker,
                        d.receipt.label()
                    ),
                    cx,
                );
                body = body.child(if trouble {
                    line.text_color(cx.theme().warning)
                } else {
                    line
                });
            }
        }
        Some(body)
    }
}
