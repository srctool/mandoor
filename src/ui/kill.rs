//! Ending work the user no longer trusts. One confirmation, no typed reason,
//! because the agent keeps working in the meantime.
use super::*;

/// The task, and one worker or all that have not ended.
pub(super) type Target = (Id, Option<Id>);

/// The evidence for a closer look. It never decides anything.
pub(super) fn off_track(w: &Worker, cx: &Ctx) -> Option<Div> {
    (!w.status().terminal() && w.killed.is_none() && !w.off_track.is_empty()).then(|| {
        hint(
            format!(
                "⚠ May be off track · {} #{} changed files outside its write scope: {}. It keeps working until you decide.",
                w.config.name,
                w.id,
                w.off_track.join(", ")
            ),
            cx,
        )
        .text_color(cx.theme().warning)
    })
}
pub(super) fn ask(target: Target, again: bool, cx: &Ctx) -> Button {
    let (id, label) = match target {
        (_, Some(worker)) if again => (format!("kill-worker-{worker}"), "Try the kill again"),
        (task, None) => (format!("kill-task-{task}"), "Kill task"),
        (_, Some(worker)) => (format!("kill-worker-{worker}"), "Kill worker"),
    };
    button(id, label, false, cx, move |ui, _| {
        if ui.page != Page::Task(target.0) {
            ui.go(Page::Task(target.0));
        }
        ui.kill = Some(target);
    })
}
/// A status with the words for a kill, when there was one.
pub(super) fn status(state: &State, w: &Worker, cx: &App) -> Div {
    let status = state.display_status(w);
    match (w.kill_label(), w.hold_label()) {
        (Some(label), _) => tagged(status, label, cx),
        // Not in the color of work that goes on.
        (_, Some(label)) => tagged(Status::Queued, label, cx),
        _ => tag(status, cx),
    }
}
impl Ui {
    pub(super) fn kill_panel(&self, target: Target, cx: &Ctx) -> Option<Div> {
        if self.kill != Some(target) {
            return None;
        }
        let (task, worker) = target;
        let state = &self.view.state;
        let names: Vec<_> = state.tasks[&task]
            .workers
            .iter()
            .filter(|id| worker.is_none_or(|w| w == **id))
            .filter_map(|id| state.workers.get(id))
            .filter(|w| w.can_kill())
            .map(|w| format!("{} #{}", w.config.name, w.id))
            .collect();
        if names.is_empty() {
            return None;
        }
        let what = match worker {
            Some(_) => "this worker".to_owned(),
            None => format!("task #{task}"),
        };
        Some(
            panel(cx)
                .child(heading(format!("Kill {what}?")))
                .child(format!("Stops now · {}", names.join(", ")))
                .child(hint(
                    "Open requests close without approval, and unfinished results are not used. Files stay in their worktrees. Actions that already ran cannot be undone.",
                    cx,
                ))
                .children(self.approved_actions(task, |id| worker.is_none_or(|w| w == id), cx))
                .child(
                    row()
                        .child(button("kill-back", "Keep working", false, cx, |ui, _| {
                            ui.kill = None
                        }))
                        .child(button("kill-now", format!("Kill {what}"), true, cx, move |ui, _| {
                            ui.kill = None;
                            ui.send(Cmd::Kill { task, worker });
                        })),
                ),
        )
    }
    /// What may already have happened outside of Mandoor.
    fn approved_actions(&self, task: Id, of: impl Fn(Id) -> bool, cx: &Ctx) -> Option<Div> {
        let mut found = self.timeline.approved(task)?;
        found.retain(|(worker, _)| of(*worker));
        (!found.is_empty()).then(|| {
            col()
                .gap_1()
                .child(
                    hint("You approved these actions. They may have run, and a kill cannot undo them:", cx)
                        .text_color(cx.theme().warning),
                )
                .children(found.into_iter().map(|(worker, text)| {
                    hint(format!("#{worker} · {text}"), cx).whitespace_normal()
                }))
        })
    }
    /// After a confirmed kill: why it happened, and how to start again.
    pub(super) fn after_kill(
        &mut self,
        task: &mandoor::engine::Task,
        window: &mut Window,
        cx: &mut Ctx,
    ) -> Option<Div> {
        let state = &self.view.state;
        let workers = || task.workers.iter().filter_map(|id| state.workers.get(id));
        let restartable = workers().any(|w| state.can_restart(w));
        let discardable = workers().any(|w| w.can_discard());
        if !restartable && !discardable {
            return None;
        }
        let id = task.id;
        let mut reasons = row().flex_wrap();
        for (n, text) in [
            "Did not follow instructions",
            "Made things up",
            "Changed the wrong files",
            "Stuck",
        ]
        .into_iter()
        .enumerate()
        {
            reasons = reasons.child(button(
                format!("kill-reason-{n}"),
                text,
                false,
                cx,
                move |ui, _| {
                    ui.send(Cmd::KillReason {
                        task: id,
                        text: text.into(),
                    })
                },
            ));
        }
        let shown = self.restart.clone().filter(|r| r.task == id);
        let mut body = panel(cx)
            .child(heading("Killed work"))
            .child(hint(
                "Why did you kill it? Optional, saved in the timeline.",
                cx,
            ))
            .child(reasons)
            .child(self.field("kill-why", "In your own words", "", false, window, cx))
            .child(row().child(button(
                "kill-reason-own",
                "Save reason",
                false,
                cx,
                move |ui, cx| {
                    ui.send(Cmd::KillReason {
                        task: id,
                        text: ui.val("kill-why", cx),
                    })
                },
            )));
        let killed = |id| (self.view.state.workers.get(&id)).is_some_and(|w| w.killed.is_some());
        body = body.children(self.approved_actions(id, killed, cx));
        if discardable {
            body = body.child(self.killed_changes(id, cx));
        }
        if !restartable {
            return Some(body);
        }
        body = body
            .child(self.field(
                "correction",
                "What should the next attempt do differently?",
                "",
                true,
                window,
                cx,
            ))
            .child(row().child(button(
                "offer-restart",
                "Review restart",
                shown.is_none(),
                cx,
                move |ui, cx| {
                    ui.restart = None;
                    ui.send(Cmd::OfferRestart {
                        task: id,
                        worker: None,
                        correction: ui.val("correction", cx),
                    })
                },
            )));
        let Some(restart) = shown else {
            return Some(body);
        };
        body = body
            .child(heading(format!("Starts again · {} worker(s)", restart.items.len())))
            .child(format!("Correction · {}", restart.correction))
            .child(hint(
                "Each gets a fresh session from the last combined revision, with the original brief and this correction. Output and approvals of the killed attempt are left out.",
                cx,
            ));
        for item in &restart.items {
            body = body.child(projects::effective(&item.config, cx));
        }
        Some(body.child(row().child(button(
            "restart-killed",
            "Restart with corrections",
            true,
            cx,
            move |ui, _| ui.send(Cmd::Restart(restart.clone())),
        ))))
    }
    /// What killed work left behind, and a confirmed way to delete it.
    fn killed_changes(&self, task: Id, cx: &mut Ctx) -> Div {
        let shown = self.changes.as_ref().filter(|c| c.task == task).cloned();
        let mut body = div().flex().flex_col().gap_2().child(row().child(button(
            "view-changes",
            "View changes",
            false,
            cx,
            move |ui, _| {
                ui.discard = false;
                ui.send(Cmd::ViewChanges(task))
            },
        )));
        let Some(changes) = shown else {
            return body;
        };
        let list = |label: &str, names: &[String], cx: &Ctx| {
            (!names.is_empty()).then(|| hint(format!("{label} · {}", names.join(", ")), cx))
        };
        for item in &changes.items {
            let found = &item.found;
            let name = &self.view.state.workers[&item.worker].config.name;
            body = body
                .child(format!("{name} #{}", item.worker))
                .child(hint(format!("Branch {}", item.branch), cx))
                .children(list("Commits", &found.steps, cx))
                .children(list("Committed files", &found.files, cx))
                .children(list("Not committed", &found.left, cx))
                .children(list("Ignored by Git", &found.ignored, cx));
        }
        if !self.discard {
            return body.child(row().child(button(
                "discard-changes",
                "Discard changes",
                false,
                cx,
                |ui, _| ui.discard = true,
            )));
        }
        let count = changes.items.len();
        body.child(
            hint(
                format!("Delete {count} worktree(s) and their branches with everything listed here? This cannot be undone. The combined branch and your own checkout stay as they are."),
                cx,
            )
            .text_color(cx.theme().warning),
        )
        .child(
            row()
                .child(button("keep-changes", "Keep changes", false, cx, |ui, _| {
                    ui.discard = false
                }))
                .child(button(
                    "delete-changes",
                    "Delete permanently",
                    true,
                    cx,
                    move |ui, _| ui.send(Cmd::DiscardChanges(changes.clone())),
                )),
        )
    }
}
