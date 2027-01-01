//! Questions about what the brief leaves open. Answers go into the brief,
//! where the user can edit them until the task starts.
use super::*;

fn key(index: usize) -> String {
    format!("ask-{index}")
}
impl Ui {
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
        for (i, q) in open.iter().enumerate() {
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
