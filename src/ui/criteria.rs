//! The list of results to agree on before a task starts.
use super::*;
use mandoor::criteria::{Criterion, Output, Progress};

const TEXT: &str = "criterion-text";
const CHECK: &str = "criterion-check";
const OUTPUT: &str = "criterion-output";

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
            if let Some(output) = &mut c.output {
                output.consumers = output
                    .consumers
                    .iter()
                    .filter_map(|id| moved(Some(*id)))
                    .collect();
            }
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
            if let Some(output) = &c.output {
                let mut consumers = row()
                    .flex_wrap()
                    .child(hint(format!("Uses {}", output.id), cx));
                for i in 0..self.work.len() {
                    let on = output.consumers.contains(&i);
                    if !on && (Some(i) == c.owner || Some(i) == c.verifier) {
                        continue;
                    }
                    consumers = consumers.child(
                        button(
                            format!("consumer-{n}-{i}"),
                            self.item_name(i),
                            on,
                            cx,
                            move |ui, _| {
                                if let Some(output) =
                                    ui.criteria.get_mut(n).and_then(|c| c.output.as_mut())
                                {
                                    if output.consumers.contains(&i) {
                                        output.consumers.retain(|&id| id != i);
                                    } else {
                                        output.consumers.push(i);
                                        output.consumers.sort_unstable();
                                    }
                                }
                            },
                        )
                        .aria_toggled(choice(on)),
                    );
                }
                body = body.child(consumers).child(
                    hint(
                        "Choose who uses the output. Each recipient must wait for the checker.",
                        cx,
                    )
                    .whitespace_normal(),
                );
            }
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
            .child(self.field(OUTPUT, "Shared output ID (optional)", "", false, window, cx))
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
    pub(super) fn edit_criterion(&mut self, n: usize, window: &mut Window, cx: &mut Ctx) {
        let Some(c) = self.criteria.get(n).cloned() else {
            return;
        };
        self.criterion = Some(n);
        for (key, value) in [
            (TEXT, c.text),
            (CHECK, c.check),
            (OUTPUT, c.output.map(|o| o.id).unwrap_or_default()),
        ] {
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
        let id = self.val(OUTPUT, cx).trim().to_owned();
        if !id.is_empty()
            && (!mandoor::config::valid_id(&id)
                || self.criteria.iter().enumerate().any(|(i, c)| {
                    Some(i) != self.criterion && c.output.as_ref().is_some_and(|o| o.id == id)
                }))
        {
            self.error = Some("Use a unique output ID with up to 96 lowercase letters, digits, hyphens or underscores".into());
            return;
        }
        let mut output = (!id.is_empty()).then_some(Output {
            id,
            consumers: vec![],
        });
        self.error = None;
        match self.criterion.take().and_then(|n| self.criteria.get_mut(n)) {
            Some(c) => {
                if let (Some(next), Some(old)) = (&mut output, c.output.take()) {
                    next.consumers = old.consumers;
                }
                (c.text, c.check, c.output) = (text, check, output);
            }
            None => self.criteria.push(Criterion {
                output,
                text,
                check,
                // One worker needs no choice.
                owner: (self.work.len() == 1).then_some(0),
                verifier: None,
            }),
        }
        self.fields.remove(TEXT);
        self.fields.remove(CHECK);
        self.fields.remove(OUTPUT);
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
            if let Some(output) = &c.output {
                let names = output
                    .consumers
                    .iter()
                    .map(|&i| self.item_name(i))
                    .collect::<Vec<_>>();
                body = body.child(
                    hint(format!("{} → {}", output.id, names.join(", ")), cx).whitespace_normal(),
                );
            }
        }
        Some(body)
    }
    /// Where each result stands in a task, and a way back for a rejected one.
    pub(super) fn task_criteria(
        &mut self,
        task: &mandoor::engine::Task,
        summary: &mandoor::results::Summary,
        window: &mut Window,
        cx: &mut Ctx,
    ) -> Option<Div> {
        if task.criteria.is_empty() {
            return None;
        }
        let mut body = panel(cx)
            .child(heading("What must be true at the end"))
            .child(format!(
                "{} of {} results verified by another worker",
                summary.passed,
                task.criteria.len()
            ));
        for &(n, progress) in &summary.results {
            let c = &task.criteria[n];
            let state = &self.view.state;
            let name = |id: Option<Id>| {
                id.and_then(|id| state.latest(id))
                    .map(|w| format!("{} #{}", w.config.name, w.id))
            };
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
            if let Some(now) = state.now_for(task, n) {
                let (id, worker) = (task.id, now.worker);
                let mut text = format!(
                    "{} · {} #{worker} · {}",
                    if now.decide { "Needs you" } else { "Now" },
                    state.workers[&worker].config.name,
                    now.status.label()
                );
                if let Some(reason) = now.reason {
                    text.push_str(&format!(" · {reason}"));
                }
                body = body.child(row().child(button(
                    format!("now-{n}"),
                    text,
                    false,
                    cx,
                    move |ui, _| ui.open_worker(id, worker),
                )));
            }
            if let Some(output) = &c.output {
                let names = output
                    .consumers
                    .iter()
                    .filter_map(|&id| name(Some(id)))
                    .collect::<Vec<_>>();
                body = body.child(
                    hint(format!("{} → {}", output.id, names.join(", ")), cx).whitespace_normal(),
                );
            }
            if let Some(v) = state.verdict(task, n) {
                let revision = v
                    .revision
                    .as_ref()
                    .map(|r| format!(" · Revision {r}"))
                    .unwrap_or_else(|| " · No recorded Git revision".into());
                body = body.child(
                    hint(
                        format!(
                            "Observed · {} · Attempt #{}{revision}",
                            v.observed, v.worker
                        ),
                        cx,
                    )
                    .whitespace_normal(),
                );
            } else if c.verifier.is_some() {
                body = body.child(
                    hint("No finding for this attempt yet.", cx).text_color(cx.theme().warning),
                );
            }
            let superseded = task
                .verdicts
                .iter()
                .filter(|v| v.criterion == n)
                .count()
                .saturating_sub(usize::from(state.verdict(task, n).is_some()));
            if superseded > 0 {
                body = body.child(hint(
                    format!("Earlier findings superseded · {superseded}"),
                    cx,
                ));
            }
            if state.can_return(task, n) {
                body = body.child(self.return_controls(task.id, n, false, window, cx));
            }
        }
        Some(body.child(hint(
            "The simulation decides what a reviewer finds. No check has run.",
            cx,
        )))
    }
    pub(super) fn return_controls(
        &mut self,
        task: Id,
        n: usize,
        revise: bool,
        window: &mut Window,
        cx: &mut Ctx,
    ) -> Div {
        let key = format!("return-text-{n}");
        let review_key = key.clone();
        let shown = self
            .returning
            .clone()
            .filter(|r| r.task == task && r.criterion == n && r.revision.is_some() == revise);
        let mut body = col()
            .gap_2()
            .child(self.field(
                &key,
                if revise {
                    "What should replace this result?"
                } else {
                    "What should the owner correct?"
                },
                "",
                false,
                window,
                cx,
            ))
            .child(row().child(button(
                format!("offer-return-{n}"),
                if revise {
                    "Review replacement"
                } else {
                    "Return for correction"
                },
                shown.is_none(),
                cx,
                move |ui, cx| {
                    ui.returning = None;
                    let correction = ui.val(&key, cx);
                    ui.send(if revise {
                        Cmd::OfferRevision {
                            task,
                            criterion: n,
                            correction,
                        }
                    } else {
                        Cmd::OfferReturn {
                            task,
                            criterion: n,
                            correction,
                        }
                    })
                },
            )));
        let Some(shown) = shown else {
            return body;
        };
        if let Some(impact) = &shown.revision {
            for (id, tree) in &impact.retained {
                let files = tree.files.join(", ");
                let head = tree.head.as_deref().unwrap_or_default();
                body = body.child(hint(format!(
                    "Keep unmerged edit #{id} at {head:.12} · {files}. Any pending approval expires. Its replacement starts in a new worktree and needs its own approval for changes outside scope."
                ),cx).whitespace_normal().text_color(cx.theme().warning));
            }
            let list = |ids: &[Id]| {
                if ids.is_empty() {
                    "none".to_owned()
                } else {
                    ids.iter()
                        .map(|id| format!("#{id}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                }
            };
            body = body.child(hint(format!(
                "New producer attempt #{} · Direct recipients {} · Downstream {}. Results {:?} and candidate {:.12} will need a new review.",
                impact.next_owner, list(&impact.direct), list(&impact.indirect), impact.results, impact.candidate
            ), cx).whitespace_normal().text_color(cx.theme().warning));
        }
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
            if revise {
                "Replace and repeat checks"
            } else {
                "Start the correction"
            },
            true,
            cx,
            move |ui, cx| {
                if ui.val(&review_key, cx).trim() != shown.correction {
                    ui.returning = None;
                    ui.error = Some("The instructions changed. Review them again.".into());
                    return;
                }
                ui.send(Cmd::Return(shown.clone()));
            },
        )))
    }
}
