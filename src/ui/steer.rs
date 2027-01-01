//! Tell running workers something new. This is not an answer to a request and
//! never an approval, so it stays apart from both.
use super::*;
use mandoor::steer::{Draft, Receipt, Review};
use std::{collections::BTreeSet, path::PathBuf};

const FIELDS: [&str; 3] = ["steer-text", "steer-replaces", "steer-files"];

pub(super) struct Steering {
    task: Id,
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

impl Ui {
    pub(super) fn close_steering(&mut self) {
        self.steering = None;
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
    fn update_draft(&self, cx: &App) -> Option<Draft> {
        let open = self.steering.as_ref()?;
        Some(Draft {
            task: open.task,
            workers: open.to.iter().copied().collect(),
            replaces: if open.correct {
                self.val("steer-replaces", cx)
            } else {
                String::new()
            },
            text: self.val("steer-text", cx),
            references: self
                .val("steer-files", cx)
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .collect(),
        })
    }
    /// Recipients that fit the text so far. Only the button selects them.
    fn suggested(&self, chosen: &BTreeSet<Id>, cx: &Ctx) -> Option<Div> {
        let found = self.view.state.suggest_recipients(&self.update_draft(cx)?);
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
        let correct = open.correct;
        let chosen = open.to.clone();
        let review = open.review.clone();
        let mut to = row().flex_wrap();
        for id in &self.view.state.tasks[&task].workers {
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
            .child(heading(if correct { "Steer" } else { "Add Context" }))
            .child(hint(
                "Choose who receives it. Workers that start later never get it by themselves.",
                cx,
            ))
            .child(to)
            .child(self.field(
                "steer-text",
                if correct {
                    "What should they do instead?"
                } else {
                    "What should they know?"
                },
                "",
                true,
                window,
                cx,
            ));
        if correct {
            body = body.child(self.field(
                "steer-replaces",
                "Which instruction does this replace?",
                "",
                false,
                window,
                cx,
            ));
        }
        body = body
            .child(self.field(
                "steer-files",
                "Project files, separated by commas (optional)",
                "",
                false,
                window,
                cx,
            ))
            .children(self.suggested(&chosen, cx))
            .child(
                row()
                    .child(button("steer-close", "Close", false, cx, |ui, _| {
                        ui.close_steering()
                    }))
                    .child(button(
                        "steer-review",
                        "Review update",
                        review.is_none(),
                        cx,
                        move |ui, cx| {
                            let Some(draft) = ui.update_draft(cx) else {
                                return;
                            };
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
                .child(review.message.clone())
                .child(row().child(button(
                    "steer-send",
                    "Send update",
                    true,
                    cx,
                    move |ui, cx| {
                        // Later edits are not in the reviewed text.
                        if ui.update_draft(cx).as_ref() != Some(&review.draft) {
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
            body = body.child(format!("{kind} #{} · {text}", update.id));
            for d in &update.deliveries {
                let (note, trouble) = match d.receipt {
                    Receipt::Queued => (" · before its next step", false),
                    Receipt::Failed => (" · the worker ended first", true),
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
