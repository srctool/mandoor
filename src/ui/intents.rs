//! Explains the actions of a task by intent, for a user who does not know
//! their names yet. The buttons themselves stay where they are.
use super::*;
use mandoor::{
    engine::Task,
    intents::{Intent, cause},
};

impl Ui {
    pub(super) fn intents_button(&self, task: &Task, cx: &Ctx) -> Option<Button> {
        let open = self.intents == Some(task.id);
        let id = task.id;
        (open || !self.view.state.choices(task).is_empty()).then(|| {
            button(
                "which-action",
                "Which action fits?",
                open,
                cx,
                move |ui, _| ui.intents = (!open).then_some(id),
            )
            .aria_toggled(choice(open))
        })
    }
    pub(super) fn intents_panel(&self, task: &Task, cx: &Ctx) -> Option<Div> {
        if self.intents != Some(task.id) {
            return None;
        }
        let state = &self.view.state;
        let names = |ids: &[Id]| {
            let name = |id: &Id| format!("{} #{id}", state.workers[id].config.name);
            ids.iter().map(name).collect::<Vec<_>>().join(", ")
        };
        let note = |text: String| hint(text, cx).whitespace_normal();
        let choices = state.choices(task);
        let mut body = panel(cx);
        if choices.is_empty() {
            body = body.child(note("Nothing in this task can change now.".into()));
        }
        for intent in Intent::ALL {
            let mut group = choices.iter().filter(|c| c.intent == intent).peekable();
            if group.peek().is_none() {
                continue;
            }
            body = body.child(heading(intent.label()));
            if intent == Intent::Fix {
                let mut stopped: Vec<_> = group.clone().flat_map(|c| c.workers.iter()).collect();
                stopped.sort_unstable();
                stopped.dedup();
                for id in stopped {
                    let why = cause(&state.workers[id]).trim_end_matches('.').to_owned();
                    body = body.child(note(format!("{} · {why}", names(&[*id]))));
                }
            }
            for c in group {
                let mut reach = match c.workers.as_slice() {
                    [] => "For new work in this task".to_owned(),
                    workers => format!("For {}", names(workers)),
                };
                if let Some((how, others)) = &c.reaches {
                    reach.push_str(&format!(". {how}: {}", names(others)));
                }
                body = body.child(
                    col()
                        .gap_0p5()
                        .child(
                            div()
                                .whitespace_normal()
                                .child(format!("{} · {}", c.action, c.effect)),
                        )
                        .child(note(reach)),
                );
            }
        }
        Some(body)
    }
}
