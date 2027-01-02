use super::*;
use mandoor::{autonomy::Level, engine::Task};

/// The highest level that tasks of this project may choose.
pub(super) fn limit(value: Option<Level>, cx: &Ctx) -> Div {
    let choices = std::iter::once(None).chain(Level::ALL.map(Some));
    let options = choices.map(|level| {
        let (key, title) = match level {
            None => ("unset".to_owned(), "Not set"),
            Some(level) => (format!("{level:?}").to_lowercase(), level.label()),
        };
        button(
            format!("autonomy-limit-{key}"),
            title,
            level == value,
            cx,
            move |ui, _| {
                ui.edit.autonomy = level;
            },
        )
        .aria_toggled(choice(level == value))
        .into_any_element()
    });
    col()
        .gap_1()
        .child(
            row()
                .flex_wrap()
                .child(hint("Autonomy limit", cx))
                .children(options),
        )
        .child(hint(value.unwrap_or_default().effect(), cx).whitespace_normal())
}

impl Ui {
    /// The level of a new Task, within the limit of its project.
    pub(super) fn autonomy_choices(&self, cx: &Ctx) -> Div {
        let project = self.view.state.projects.get(&self.new_project);
        let limit = project.and_then(|p| p.autonomy).unwrap_or_default();
        let usual = limit.min(Level::Supervised);
        let chosen = self.versions.autonomy;
        let levels = Level::ALL
            .into_iter()
            .filter(|level| *level <= limit && level.allows(RunMode::Task));
        let choices = std::iter::once(None).chain(levels.map(Some));
        let options = choices.map(|level| {
            let (key, title) = match level {
                None => ("project".to_owned(), format!("Project · {}", usual.label())),
                Some(level) => (format!("{level:?}").to_lowercase(), level.label().into()),
            };
            button(
                format!("autonomy-{key}"),
                title,
                level == chosen,
                cx,
                move |ui, _| {
                    ui.versions.autonomy = level;
                },
            )
            .aria_toggled(choice(level == chosen))
        });
        col()
            .gap_1()
            .child(
                row()
                    .flex_wrap()
                    .child(hint("Autonomy", cx))
                    .children(options),
            )
            .child(hint(chosen.unwrap_or(usual).effect(), cx).whitespace_normal())
    }
    /// The level of a started task and every start that waits for the user.
    pub(super) fn task_autonomy(&self, task: &Task, cx: &Ctx) -> Option<Div> {
        let level = task.autonomy?;
        let waiting = self.view.state.waiting_starts(task);
        let approvals = waiting.map(|w| {
            let id = w.id;
            button(
                format!("approve-start-{id}"),
                format!("Approve start · {} #{id}", w.config.name),
                false,
                cx,
                move |ui, _| ui.send(Cmd::ApproveStart(id)),
            )
        });
        Some(
            row()
                .flex_wrap()
                .child(format!("Autonomy · {}", level.label()))
                .children(approvals),
        )
    }
    /// Both equal failures and the ways to go on.
    pub(super) fn repeated_failures(&self, task: &Task, cx: &Ctx) -> Vec<Div> {
        let state = &self.view.state;
        let waiting = task.workers.iter().filter_map(|id| state.workers.get(id));
        let found = waiting.filter_map(|w| Some((w, state.repeated_failure(w)?)));
        let cards = found.map(|(w, failures)| {
            let (id, task) = (w.id, w.task);
            let attempts = failures.map(|failed| {
                let attempt = failed.id;
                let text = (failed.failed_check.as_ref()).map_or_else(String::new, |f| f.run.text());
                row()
                    .items_center()
                    .child(button(
                        format!("failed-attempt-{attempt}"),
                        format!("#{attempt}"),
                        false,
                        cx,
                        move |ui, _| ui.open_worker(task, attempt),
                    ))
                    .child(hint(text, cx).whitespace_normal().min_w_0().flex_1())
            });
            col()
                .gap_2()
                .p_3()
                .border_1()
                .border_color(cx.theme().warning)
                .rounded(px(6.))
                .child(heading(format!("{} failed twice in the same way", w.config.name)))
                .children(attempts)
                .child(
                    hint(
                        format!("#{id} waits for you. Use Steer or Replan to correct the instructions first, or resume it as it is. Other work goes on."),
                        cx,
                    )
                    .whitespace_normal(),
                )
                .child(
                    row()
                        .flex_wrap()
                        .child(button(format!("resume-repeated-{id}"), "Resume", true, cx, move |ui, _| {
                            ui.send(Cmd::Continue { task, worker: Some(id) })
                        }))
                        .child(button(format!("cancel-repeated-{id}"), "Cancel this item", false, cx, {
                            let session = w.session;
                            move |ui, _| ui.send(Cmd::CancelWorker { worker: id, session })
                        })),
                )
        });
        cards.collect()
    }
}
