//! A failed check after a merge, next to the same command on the base.
use super::*;
use mandoor::base_check::{MAX_RUNS, Step, Verdict};

fn short(commit: &str) -> &str {
    commit.get(..8).unwrap_or(commit)
}

impl Ui {
    pub(super) fn base_check(&self, w: &Worker, cx: &Ctx) -> Option<Div> {
        let failure = w.failed_check.as_ref()?;
        let combined = self.view.state.tasks.get(&w.task)?.combined.as_ref()?;
        let (check, base) = (&combined.base_check, short(&combined.repository.base));
        let (id, task) = (w.id, w.task);
        let text = |text: String| hint(text, cx).whitespace_normal();
        let mut list = col()
            .gap_1()
            .child(heading("Compare with base"))
            .child(text(format!(
                "Command · {} · Failed on {}",
                combined.check.as_deref().unwrap_or_default(),
                short(&failure.candidate)
            )));
        if let Some(verdict) = self.view.state.base_verdict(w) {
            let warn = matches!(verdict, Verdict::OnlyCandidate);
            list = list.child(
                text(format!("{} · {}.", verdict.label(), verdict.meaning()))
                    .when(warn, |line| line.text_color(cx.theme().warning)),
            );
        }
        if let Some(run) = check.runs.last() {
            list = list.child(text(format!(
                "Run {} on base {base} · {}",
                check.runs.len(),
                run.text()
            )));
        }
        list = match check.step {
            Step::Running => list.child(
                row()
                    .child(text(format!("Running on base {base}")))
                    .child(button(
                        format!("stop-base-{id}"),
                        "Stop this check",
                        false,
                        cx,
                        move |ui, _| ui.send(Cmd::StopBaseCheck(task)),
                    )),
            ),
            Step::Stopping => list.child(text("Stopping the check".into())),
            Step::Idle if check.runs.len() >= MAX_RUNS => list,
            Step::Idle => list
                    .child(text(format!(
                        "Runs this command on base {base} in a new folder, for at most 10 minutes. The folder is deleted afterwards. Other merges of this task wait. The result never replaces the required check."
                    )))
                    .child(row().child(button(
                        format!("check-base-{id}"),
                        if check.runs.is_empty() {
                            "Run on base"
                        } else {
                            "Run on base again"
                        },
                        false,
                        cx,
                        move |ui, _| ui.send(Cmd::CheckBase(task)),
                    ))),
        };
        Some(list)
    }
}
