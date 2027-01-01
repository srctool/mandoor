//! The list of results to agree on before a task starts.
use super::*;
use mandoor::criteria::{Criterion, Progress};

const TEXT: &str = "criterion-text";
const CHECK: &str = "criterion-check";

impl Ui {
    /// Positions move when a worker leaves the draft.
    pub(super) fn forget_owner(&mut self, index: usize) {
        let moved = |item: Option<usize>| match item {
            Some(i) if i == index => None,
            Some(i) if i > index => Some(i - 1),
            same => same,
        };
        for c in &mut self.criteria {
            c.owner = moved(c.owner);
            c.verifier = moved(c.verifier);
        }
    }
    fn people(&self, n: usize, checks: bool, chosen: Option<usize>, cx: &Ctx) -> Div {
        let (kind, title) = if checks {
            ("reviewer", "Checked by")
        } else {
            ("owner", "Owner")
        };
        let mut list = row().flex_wrap().child(hint(title, cx));
        for i in 0..self.work.len() {
            let on = chosen == Some(i);
            list = list.child(
                button(
                    format!("{kind}-{n}-{i}"),
                    self.item_name(i),
                    on,
                    cx,
                    move |ui, _| {
                        if let Some(c) = ui.criteria.get_mut(n) {
                            let field = if checks {
                                &mut c.verifier
                            } else {
                                &mut c.owner
                            };
                            *field = (*field != Some(i)).then_some(i);
                        }
                    },
                )
                .aria_toggled(choice(on)),
            );
        }
        list
    }
    /// The editor in New Task. Nothing is sent or started here.
    pub(super) fn criteria_editor(&mut self, window: &mut Window, cx: &mut Ctx) -> Div {
        let mut body = panel(cx).child(heading("What must be true at the end")).child(hint(
            "Optional. Each result needs an owner and a way to check it before the task can start.",
            cx,
        ));
        for (n, c) in self.criteria.clone().into_iter().enumerate() {
            body = body
                .child(
                    row()
                        .flex_wrap()
                        .child(format!("{}. {}", n + 1, c.text))
                        .child(pad())
                        .child(
                            styled_button(format!("criterion-edit-{n}"), "Edit", false, cx)
                                .on_click(cx.listener(move |ui, _, window, cx| {
                                    ui.edit_criterion(n, window, cx)
                                })),
                        )
                        .child(button(
                            format!("criterion-remove-{n}"),
                            "Remove",
                            false,
                            cx,
                            move |ui, _| {
                                if n < ui.criteria.len() {
                                    ui.criteria.remove(n);
                                }
                                ui.criterion = None;
                            },
                        )),
                )
                .child(if c.check.is_empty() {
                    hint("No check yet", cx).text_color(cx.theme().warning)
                } else {
                    hint(format!("Check · {}", c.check), cx)
                })
                .child(self.people(n, false, c.owner, cx))
                .child(self.people(n, true, c.verifier, cx));
        }
        let editing = self.criterion;
        body.child(self.field(TEXT, "Result", "", false, window, cx))
            .child(self.field(
                CHECK,
                "How to check it, and what it must show",
                "",
                false,
                window,
                cx,
            ))
            .child(
                row().child(
                    styled_button(
                        "criterion-save",
                        if editing.is_some() {
                            "Save result"
                        } else {
                            "Add result"
                        },
                        false,
                        cx,
                    )
                    .on_click(cx.listener(|ui, _, _, cx| {
                        ui.save_criterion(cx);
                        cx.notify();
                    })),
                ),
            )
    }
    fn edit_criterion(&mut self, n: usize, window: &mut Window, cx: &mut Ctx) {
        let Some(c) = self.criteria.get(n).cloned() else {
            return;
        };
        self.criterion = Some(n);
        for (key, value) in [(TEXT, c.text), (CHECK, c.check)] {
            if let Some(Field::Line(e)) = self.fields.get(key) {
                e.update(cx, |state, cx| state.set_value(value, window, cx));
            }
        }
        cx.notify();
    }
    fn save_criterion(&mut self, cx: &mut Ctx) {
        let (text, check) = (self.val(TEXT, cx), self.val(CHECK, cx));
        if text.trim().is_empty() {
            self.error = Some("Write the result first".into());
            return;
        }
        self.error = None;
        match self.criterion.take().and_then(|n| self.criteria.get_mut(n)) {
            Some(c) => (c.text, c.check) = (text, check),
            None => self.criteria.push(Criterion {
                text,
                check,
                // One worker needs no choice.
                owner: (self.work.len() == 1).then_some(0),
                verifier: None,
            }),
        }
        self.fields.remove(TEXT);
        self.fields.remove(CHECK);
    }
    /// One line that says whether the task can start, and if not, why.
    pub(super) fn readiness(&self, cx: &Ctx) -> Div {
        let failed = self.checks.iter().find(|c| c.outcome == Outcome::Failed);
        let (title, color) = match failed {
            Some(c) if c.name == mandoor::preflight::NEED_INPUT => {
                (format!("Need Input · {}", c.reason), cx.theme().warning)
            }
            Some(c) => (
                format!("Blocked · {} · {}", c.name, c.reason),
                cx.theme().danger,
            ),
            None if self.review_ready() => ("Ready to start".into(), cx.theme().success),
            None => ("Not ready yet".into(), cx.theme().muted_foreground),
        };
        heading(title).whitespace_normal().text_color(color)
    }
    /// The reviewed list. It cannot change without another review.
    pub(super) fn reviewed_criteria(&self, draft: &Draft, cx: &Ctx) -> Option<Div> {
        if draft.criteria.is_empty() {
            return None;
        }
        let mut body = panel(cx).child(heading("What must be true at the end"));
        for (n, c) in draft.criteria.iter().enumerate() {
            let name = |item: Option<usize>| item.map(|i| self.item_name(i));
            let reviewer = name(c.verifier).map_or_else(
                || " · No independent check".into(),
                |r| format!(" · Checked by {r}"),
            );
            body = body
                .child(format!("{}. {}", n + 1, c.text))
                .child(hint(
                    format!("Owner {}{reviewer}", name(c.owner).unwrap_or_default()),
                    cx,
                ))
                .child(hint(format!("Check · {}", c.check), cx));
        }
        Some(body)
    }
    /// Where each result stands in a task, and a way back for a rejected one.
    pub(super) fn task_criteria(
        &mut self,
        task: &mandoor::engine::Task,
        window: &mut Window,
        cx: &mut Ctx,
    ) -> Option<Div> {
        if task.criteria.is_empty() {
            return None;
        }
        let mut body = panel(cx).child(heading("What must be true at the end"));
        for (n, c) in task.criteria.iter().enumerate() {
            let state = &self.view.state;
            let name = |id: Option<Id>| {
                id.and_then(|id| state.latest(id))
                    .map(|w| format!("{} #{}", w.config.name, w.id))
            };
            let progress = state.progress(task, n);
            let line = hint(
                format!(
                    "{} · Owner {}{}",
                    progress.label(),
                    name(c.owner).unwrap_or_default(),
                    name(c.verifier)
                        .map(|r| format!(" · Checked by {r}"))
                        .unwrap_or_default()
                ),
                cx,
            );
            body = body
                .child(format!("{}. {}", n + 1, c.text))
                .child(match progress {
                    Progress::Stopped | Progress::Rejected => line.text_color(cx.theme().danger),
                    Progress::Reported | Progress::Outdated => line.text_color(cx.theme().warning),
                    Progress::Passed => line.text_color(cx.theme().success),
                    Progress::Open => line,
                })
                .child(hint(format!("Check · {}", c.check), cx));
            if let Some(v) = state.verdict(task, n) {
                let revision = v
                    .revision
                    .as_ref()
                    .map(|r| format!(" · Revision {r:.12}"))
                    .unwrap_or_default();
                body = body.child(hint(format!("Found · {}{revision}", v.observed), cx));
            }
            if state.can_return(task, n) {
                body = body.child(self.return_controls(task.id, n, window, cx));
            }
        }
        Some(body.child(hint(
            "The simulation decides what a reviewer finds. No check has run.",
            cx,
        )))
    }
    fn return_controls(&mut self, task: Id, n: usize, window: &mut Window, cx: &mut Ctx) -> Div {
        let key = format!("return-text-{n}");
        let shown = self
            .returning
            .clone()
            .filter(|r| r.task == task && r.criterion == n);
        let mut body = col()
            .gap_2()
            .child(self.field(
                &key,
                "What should the owner correct?",
                "",
                false,
                window,
                cx,
            ))
            .child(row().child(button(
                format!("offer-return-{n}"),
                "Return for correction",
                shown.is_none(),
                cx,
                move |ui, cx| {
                    ui.returning = None;
                    ui.send(Cmd::OfferReturn {
                        task,
                        criterion: n,
                        correction: ui.val(&key, cx),
                    })
                },
            )));
        let Some(shown) = shown else {
            return body;
        };
        let names: Vec<_> = shown
            .items
            .iter()
            .map(|item| format!("{} #{}", item.config.name, item.worker))
            .collect();
        body = body
            .child(format!("Correction · {}", shown.correction))
            .child(hint(
                format!(
                    "Runs again · {}. The owner gets the correction, and the others get its new result. Everything else stays as it is.",
                    names.join(", ")
                ),
                cx,
            ));
        body.child(row().child(button(
            format!("return-now-{n}"),
            "Start the correction",
            true,
            cx,
            move |ui, _| ui.send(Cmd::Return(shown.clone())),
        )))
    }
}
