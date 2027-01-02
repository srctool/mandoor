//! Questions about what the brief leaves open. Answers go into the brief,
//! where the user can edit them until the task starts.
use super::*;

fn key(index: usize) -> String {
    format!("ask-{index}")
}
impl Ui {
    // The indices used by the form are presentation order. Carry typed
    // answers over by question and source only, never by the old index.
    pub(super) fn set_questions(&mut self, next: Vec<mandoor::interview::Question>) {
        let mut typed = self
            .questions
            .iter()
            .filter(|q| q.answer.is_none())
            .enumerate()
            .filter_map(|(i, q)| {
                self.fields
                    .remove(&key(i))
                    .map(|field| ((q.text.clone(), q.note), field))
            })
            .collect::<std::collections::BTreeMap<_, _>>();
        self.fields.retain(|name, _| !name.starts_with("ask-"));
        for (i, q) in next.iter().filter(|q| q.answer.is_none()).enumerate() {
            if let Some(field) = typed.remove(&(q.text.clone(), q.note)) {
                self.fields.insert(key(i), field);
            }
        }
        self.questions = next;
    }

    /// Nothing for a clear brief.
    pub(super) fn interview(&mut self, window: &mut Window, cx: &mut Ctx) -> Option<Div> {
        let remember = self.remember;
        let (open, answered): (Vec<_>, Vec<_>) = self
            .questions
            .clone()
            .into_iter()
            .partition(|q| q.answer.is_none());
        if open.is_empty() && answered.is_empty() {
            return None;
        }
        let mut body = panel(cx).child(heading("Questions for the Product Owner"));
        for q in answered {
            body = body
                .child(hint(q.text, cx))
                .child(q.answer.unwrap_or_default());
        }
        if open.is_empty() {
            return Some(
                body.child(
                    row().child(
                        button(
                            "remember-answers",
                            if remember {
                                "Save answers to Project Memory · On"
                            } else {
                                "Save answers to Project Memory · Off"
                            },
                            remember,
                            cx,
                            |ui, cx| {
                                ui.remember = !ui.remember;
                                ui.review_again(cx);
                            },
                        )
                        .aria_toggled(choice(remember)),
                    ),
                ),
            );
        }
        let conflicts = self
            .task_draft(cx)
            .map(|d| {
                let items = mandoor::interview::instructions(&d);
                mandoor::interview::conflicts(&d.description, &items, &self.memory.recalled)
            })
            .unwrap_or_default();
        for (i, q) in open.iter().enumerate() {
            if let Some(conflict) = conflicts.get(&q.text) {
                if conflict.requested.is_empty() && !conflict.assigned.is_empty() {
                    body = body.child(hint("The brief does not choose a value.", cx));
                } else if conflict.requested.is_empty() {
                    body = body.child(
                        hint(
                            "The recalled notes disagree. The brief does not choose a value.",
                            cx,
                        )
                        .whitespace_normal(),
                    );
                } else {
                    body = body.child(
                        hint(format!("Brief · {}", conflict.requested.join(" · ")), cx)
                            .whitespace_normal(),
                    );
                }
                for (id, value) in &conflict.saved {
                    body = body.child(
                        hint(format!("Project note #{id} · {value}"), cx).whitespace_normal(),
                    );
                }
                for (item, value) in &conflict.assigned {
                    let text = format!("Instructions of {} · {value}", self.item_name(*item));
                    body = body.child(hint(text, cx).whitespace_normal());
                }
                let roles = (0..self.work.len())
                    .map(|i| self.item_name(i))
                    .collect::<Vec<_>>();
                body = body.child(
                    hint(
                        format!(
                            "One answer applies to this brief for {}. Saved notes stay unchanged.",
                            roles.join(", ")
                        ),
                        cx,
                    )
                    .whitespace_normal(),
                );
            }
            if let Some(conflict) = conflicts.get(&q.text)
                && !conflict.assigned.is_empty()
            {
                body = body.child(self.decision_options(i, &q.text, conflict, cx));
            }
            let must = self.required.contains(&q.text);
            let text = q.text.clone();
            body = body.child(
                row()
                    .items_end()
                    .child(self.field(&key(i), &q.text, "", false, window, cx))
                    .child(
                        button(
                            format!("require-{i}"),
                            if must { "Required" } else { "Optional" },
                            must,
                            cx,
                            move |ui, cx| {
                                match ui.required.iter().position(|q| *q == text) {
                                    Some(found) => {
                                        ui.required.remove(found);
                                    }
                                    None => ui.required.push(text.clone()),
                                }
                                ui.review_again(cx);
                            },
                        )
                        .aria_toggled(choice(must))
                        .accessibility_label(format!(
                            "Needs an answer before the start: {}",
                            q.text
                        )),
                    ),
            );
        }
        body = body.child(hint(
            "Answers join the brief, and you review it again. Only a required question holds the start.",
            cx,
        ));
        Some(body.child(row().child(
            styled_button("add-answers", "Add answers to the brief", true, cx).on_click(
                cx.listener(move |ui, _, window, cx| {
                    ui.add_answers(&open, window, cx);
                    cx.notify();
                }),
            ),
        )))
    }
    /// Each stated value with the instructions it would change. Mandoor does
    /// not recommend one.
    fn decision_options(
        &self,
        index: usize,
        question: &str,
        conflict: &mandoor::interview::Conflict,
        cx: &Ctx,
    ) -> Div {
        let names = |items: &[usize]| {
            let names: Vec<_> = items.iter().map(|i| self.item_name(*i)).collect();
            names.join(", ")
        };
        let mut options = col().gap_1();
        let option =
            |id: String, label: String, effect: String, answer: String, value: Option<String>| {
                let question = question.to_owned();
                row()
                    .flex_wrap()
                    .child(styled_button(id, label, false, cx).on_click(cx.listener(
                        move |ui, _, window, cx| {
                            ui.decide(&question, &answer, value.as_deref(), window, cx);
                            cx.notify();
                        },
                    )))
                    .child(hint(effect, cx).whitespace_normal())
            };
        for (n, (value, changes)) in conflict.options().into_iter().enumerate() {
            let effect = if changes.is_empty() {
                "Changes no instructions".into()
            } else {
                format!("Changes the instructions of {}", names(&changes))
            };
            options = options.child(option(
                format!("decide-{index}-{n}"),
                format!("Use “{value}” for everyone"),
                effect,
                value.clone(),
                Some(value),
            ));
        }
        if let Some((shared, differ)) = conflict.exceptions() {
            let items: Vec<_> = differ.iter().map(|(item, _)| *item).collect();
            let parts: Vec<_> = (differ.iter())
                .map(|(item, value)| format!("{value} for {}", self.item_name(*item)))
                .collect();
            options = options.child(option(
                format!("decide-{index}-exception"),
                format!("Keep an exception for {}", names(&items)),
                format!("Everyone else uses “{shared}”"),
                format!("{shared}, except {}", parts.join(" and ")),
                None,
            ));
        }
        options
    }

    /// Put the answer in the brief. A value also replaces what single items say.
    fn decide(
        &mut self,
        question: &str,
        answer: &str,
        value: Option<&str>,
        window: &mut Window,
        cx: &mut Ctx,
    ) {
        let (Some(prompt), Some(draft)) = (self.prompt_state(), self.task_draft(cx)) else {
            return;
        };
        if let Some(value) = value {
            for (i, job) in draft.work.iter().enumerate() {
                let old = &job.assignment.instructions;
                let new = mandoor::interview::settle(old, question, value);
                if new != *old {
                    self.work[i].assignment.instructions = new;
                    self.fields.remove(&format!("extra{i}"));
                }
            }
        }
        let brief = mandoor::interview::answer(&draft.description, question, answer);
        self.error = None;
        prompt.update(cx, |state, cx| state.set_value(brief, window, cx));
        self.review_again(cx);
    }

    fn add_answers(
        &mut self,
        open: &[mandoor::interview::Question],
        window: &mut Window,
        cx: &mut Ctx,
    ) {
        let Some(prompt) = self.prompt_state() else {
            return;
        };
        let before = self.val("description", cx);
        let mut brief = before.clone();
        for (i, q) in open.iter().enumerate() {
            let answer = self.val(&key(i), cx);
            if !answer.is_empty() {
                brief = mandoor::interview::answer(&brief, &q.text, &answer);
            }
        }
        if brief == before {
            self.error = Some("Write at least one answer first".into());
            return;
        }
        self.error = None;
        self.fields.retain(|key, _| !key.starts_with("ask-"));
        prompt.update(cx, |state, cx| state.set_value(brief, window, cx));
        self.review_again(cx);
    }
}
