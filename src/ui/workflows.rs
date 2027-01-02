//! Local planning. Opening a preset never replaces work or contacts a provider.
use super::*;
use mandoor::rehearsal::{Rehearsal, Trial};
use mandoor::workflow::{ModuleChoice, ModuleSelection, Simulation, Stamp};

pub(super) struct Pending {
    generation: u64,
    project: Id,
    brief: String,
    id: String,
    selected: ModuleSelection,
    choice: ModuleChoice,
}

#[derive(Default)]
pub(super) struct Workflows {
    open: bool,
    loading: Option<Arc<()>>,
    pub(super) pending: Option<Pending>,
    pub(super) rehearsal: Option<(u64, Rehearsal)>,
    pub(super) trial: Trial,
    pub(super) preview: Option<(u64, Simulation)>,
    pub(super) applied: Option<Stamp>,
}

impl Workflows {
    pub(super) fn close(&mut self) {
        self.open = false;
        self.loading = None;
        self.pending = None;
        self.preview = None;
        self.rehearsal = None;
        self.trial = Trial::default();
    }
}

impl Ui {
    fn simulate_workflow(&mut self, id: String, selected: ModuleSelection, cx: &mut Ctx) {
        let Some(project) = self.view.state.projects.get(&self.new_project).cloned() else {
            return;
        };
        let Some(c) = self.view.coordinator.clone() else {
            return;
        };
        let brief = self.val("description", cx);
        if brief.is_empty() {
            self.error = Some("Describe the task before choosing a workflow.".into());
            return;
        }
        let token = Arc::new(());
        let generation = self.view.generation;
        self.error = None;
        self.workflows.preview = None;
        self.workflows.rehearsal = None;
        self.workflows.pending = None;
        self.workflows.loading = Some(token.clone());
        let project_id = project.id;
        let request = (id.clone(), brief.clone(), selected.clone());
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    c.simulate_with_modules(&project, &brief, Some(&id), &selected)
                })
                .await;
            let _ = this.update(cx, |ui, cx| {
                if !ui
                    .workflows
                    .loading
                    .as_ref()
                    .is_some_and(|current| Arc::ptr_eq(current, &token))
                {
                    return;
                }
                ui.workflows.loading = None;
                let (id, brief, selected) = request;
                if ui.new_project != project_id
                    || ui.view.generation != generation
                    || ui.val("description", cx) != brief
                {
                    ui.error = Some("The brief or project changed. Choose a preset again.".into());
                    cx.notify();
                    return;
                }
                match result {
                    Ok(plan) => ui.workflows.preview = Some((generation, plan)),
                    Err(e) => match e.downcast::<ModuleChoice>() {
                        Ok(choice) => {
                            ui.workflows.pending = Some(Pending {
                                generation,
                                project: project_id,
                                brief,
                                id,
                                selected,
                                choice,
                            })
                        }
                        Err(e) => ui.error = Some(format!("{e:#}")),
                    },
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn use_workflow(&mut self, cx: &Ctx) {
        let Some((generation, plan)) = self.workflows.preview.take() else {
            return;
        };
        let draft = plan.draft;
        if self.view.generation != generation
            || draft.project != self.new_project
            || self.run_mode != RunMode::Task
            || self.val("description", cx) != draft.description
        {
            self.error = Some("The brief or project changed. Simulate the workflow again.".into());
            return;
        }
        self.workflows.close();
        self.workflows.applied = draft.workflow.clone();
        self.assignments_open = true;
        self.replace_items(draft);
    }

    fn rehearse(&mut self, cx: &mut Ctx) {
        if let Err(error) = self.references(cx) {
            self.error = Some(format!("{error:#}"));
            return;
        }
        let Some(draft) = self.task_draft(cx) else {
            return;
        };
        let Some(c) = self.view.coordinator.clone() else {
            return;
        };
        let Ok(capacity) = self.view.state.capacity(draft.project) else {
            return;
        };
        let p = self.view.state.projects[&draft.project].clone();
        let generation = self.view.generation;
        let token = Arc::new(());
        self.error = None;
        self.workflows.close();
        self.workflows.open = true;
        self.workflows.loading = Some(token.clone());
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { Rehearsal::prepare(draft, &c, &p, capacity) })
                .await;
            let _ = this.update(cx, |ui, cx| {
                if !ui
                    .workflows
                    .loading
                    .as_ref()
                    .is_some_and(|current| Arc::ptr_eq(current, &token))
                {
                    return;
                }
                ui.workflows.loading = None;
                match result {
                    Ok(plan) => ui.workflows.rehearsal = Some((generation, plan)),
                    Err(error) => ui.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn rehearsal_panel(&self, cx: &Ctx) -> Option<Div> {
        let (generation, plan) = self.workflows.rehearsal.as_ref()?;
        if *generation != self.view.generation || self.task_draft(cx).as_ref() != Some(plan.draft())
        {
            return Some(panel(cx).child(hint("The draft changed. Rehearse it again.", cx)));
        }
        let trial = self.workflows.trial;
        let view = plan.project(trial);
        let mut body = panel(cx).child(heading("Draft rehearsal"))
            .child(hint("Capacity snapshot only. Later groups assume earlier work finishes and slots become free. No checks have run.", cx).whitespace_normal())
            .child(view.capacity)
            .child(row().flex_wrap()
                .child(button("trial-slot", "Try one slot", trial.one_slot, cx, |ui, _| {
                    ui.workflows.trial.one_slot = !ui.workflows.trial.one_slot;
                }).aria_toggled(choice(trial.one_slot)))
                .child(button("trial-reset", "Reset trial", false, cx, |ui, _| ui.workflows.trial = Trial::default())));
        let mut items = row().flex_wrap();
        let mut failures = row().flex_wrap();
        for (i, job) in plan.draft().work.iter().enumerate() {
            let chosen = trial.unavailable == Some(i);
            items = items.child(
                button(
                    format!("trial-item-{i}"),
                    format!("{} · {}", i + 1, job.assignment.role),
                    chosen,
                    cx,
                    move |ui, _| {
                        let t = &mut ui.workflows.trial;
                        t.unavailable = (!chosen).then_some(i);
                        if t.failed == Some(i) {
                            t.failed = None;
                        }
                    },
                )
                .aria_toggled(choice(chosen)),
            );
            let failed = trial.failed == Some(i);
            failures = failures.child(
                button(
                    format!("trial-fail-{i}"),
                    format!("{} · {}", i + 1, job.assignment.role),
                    failed,
                    cx,
                    move |ui, _| {
                        let t = &mut ui.workflows.trial;
                        t.failed = (!failed).then_some(i);
                        if t.unavailable == Some(i) {
                            t.unavailable = None;
                        }
                    },
                )
                .aria_toggled(choice(failed)),
            );
        }
        body = body
            .child(hint(
                "Choose one item to make unavailable in this trial.",
                cx,
            ))
            .child(items)
            .child(hint(
                "Choose an item that starts and fails in this trial.",
                cx,
            ))
            .child(failures);
        for problem in view.issues {
            body = body.child(
                hint(problem, cx)
                    .text_color(cx.theme().warning)
                    .whitespace_normal(),
            );
        }
        for (i, reason) in view.holds {
            body =
                body.child(hint(format!("Item {} held · {reason}", i + 1), cx).whitespace_normal());
        }
        for (index, group) in view.groups.iter().enumerate() {
            let names = group
                .iter()
                .map(|&i| {
                    let job = &plan.draft().work[i];
                    let mut name = format!("{} {}", i + 1, job.assignment.role);
                    if !job.assignment.exclusive.is_empty() {
                        name.push_str(&format!(
                            " (reserves {})",
                            job.assignment.exclusive.join(", ")
                        ));
                    }
                    if !job.after.is_empty() {
                        let required = job
                            .after
                            .iter()
                            .map(|n| (n + 1).to_string())
                            .collect::<Vec<_>>();
                        name.push_str(&format!(" (after {})", required.join(", ")));
                    }
                    name
                })
                .collect::<Vec<_>>()
                .join(" · ");
            body = body.child(format!("Group {} · {names}", index + 1));
        }
        for message in view.verification {
            body = body.child(hint(message, cx).whitespace_normal());
        }
        Some(body)
    }
    pub(super) fn workflows(&self, c: &Coordinator, cx: &Ctx) -> Option<Div> {
        let presets = c.catalog.presets().next().is_some();
        if self.run_mode != RunMode::Task || (!presets && self.work.is_empty()) {
            return None;
        }
        let open = self.workflows.open;
        let mut body = col().gap_2().child(row().child(button(
            "workflows",
            if open {
                "Keep current plan"
            } else {
                "Simulate workflow"
            },
            false,
            cx,
            move |ui, _| {
                if open {
                    ui.workflows.close();
                } else {
                    ui.workflows.open = true;
                }
            },
        )));
        if !open {
            return Some(body);
        }
        if !self.work.is_empty() {
            body = body
                .child(row().child(button(
                    "rehearse",
                    "Rehearse current draft",
                    false,
                    cx,
                    |ui, cx| ui.rehearse(cx),
                )))
                .children(self.rehearsal_panel(cx));
        }
        if !presets {
            return Some(body.when(self.workflows.loading.is_some(), |d| {
                d.child(hint("Checking assignments…", cx))
            }));
        }
        let brief = self.val("description", cx);
        let suggested = c.catalog.recommend(&brief);
        let mut choices = row().flex_wrap();
        for (id, name) in c.catalog.presets() {
            let id = id.to_owned();
            let preferred = suggested.is_some_and(|(choice, _)| choice == id);
            choices = choices.child(button(
                format!("workflow-{id}"),
                name.to_owned(),
                preferred,
                cx,
                move |ui, cx| ui.simulate_workflow(id.clone(), ModuleSelection::new(), cx),
            ));
        }
        let reason = match suggested {
            Some((id, key)) => format!(
                "Suggested {} because the brief includes “{key}”.",
                c.catalog.presets().find(|(x, _)| *x == id)?.1
            ),
            None => "Choose a preset to preview its work and checks.".into(),
        };
        body = body
            .child(hint(reason, cx).whitespace_normal())
            .child(choices);
        let project = self.view.state.projects.get(&self.new_project);
        if let Some((id, project)) = suggested.map(|(id, _)| id).zip(project) {
            let off = c.catalog.roles(id).into_iter().filter_map(|id| {
                let (role, settings) = project.role(c, &id).ok()?;
                settings.disabled.then_some(role.name)
            });
            let off: Vec<_> = off.collect();
            if !off.is_empty() {
                body = body.child(
                    row()
                        .flex_wrap()
                        .child(
                            hint(
                                format!("It needs workers that are off · {}", off.join(", ")),
                                cx,
                            )
                            .whitespace_normal()
                            .text_color(cx.theme().warning),
                        )
                        .child(button(
                            "workflow-workers",
                            "Choose workers",
                            false,
                            cx,
                            |ui, cx| ui.leave_for_settings(None, cx),
                        )),
                );
            }
        }
        if self.workflows.loading.is_some() {
            body = body.child(hint("Checking modules and assignments…", cx));
        }
        if let Some(pending) = &self.workflows.pending {
            if pending.generation != self.view.generation
                || pending.project != self.new_project
                || pending.brief != brief
            {
                return Some(body.child(hint(
                    "The brief or project changed. Choose a preset again.",
                    cx,
                )));
            }
            let tech = pending.choice.technology;
            let mut folders = row().flex_wrap();
            for (n, dir) in pending.choice.directories.iter().enumerate() {
                let mut selected = pending.selected.clone();
                selected.insert(tech, dir.clone());
                let id = pending.id.clone();
                let label = if dir == std::path::Path::new(".") {
                    "Project root (.)".to_owned()
                } else {
                    dir.display().to_string()
                };
                folders = folders.child(button(
                    format!("workflow-module-{n}"),
                    label,
                    false,
                    cx,
                    move |ui, cx| ui.simulate_workflow(id.clone(), selected.clone(), cx),
                ));
            }
            body = body.child(
                panel(cx)
                    .child(heading(format!("Choose a {tech:?} module")))
                    .child(
                        hint(
                            format!(
                                "These folders contain a matching {}. Choose one for this plan.",
                                tech.manifest()
                            ),
                            cx,
                        )
                        .whitespace_normal(),
                    )
                    .child(folders),
            );
        }
        if let Some((generation, plan)) = &self.workflows.preview {
            if self.view.generation == *generation && plan.draft.description == brief {
                let label = if self.work.is_empty() && self.criteria.is_empty() {
                    "Use this plan"
                } else {
                    "Replace assignments and results"
                };
                body = body.child(
                    panel(cx)
                        .child(heading("Workflow preview"))
                        .child(hint(plan.summary.clone(), cx).whitespace_normal())
                        .child(
                            hint(
                                "You can edit the plan before review. Nothing has started.",
                                cx,
                            )
                            .whitespace_normal(),
                        )
                        .child(
                            row().child(button("workflow-apply", label, true, cx, |ui, cx| {
                                ui.use_workflow(cx)
                            })),
                        ),
                );
            } else {
                body = body.child(hint(
                    "The brief or project changed. Choose a preset again.",
                    cx,
                ));
            }
        }
        Some(body)
    }
}
