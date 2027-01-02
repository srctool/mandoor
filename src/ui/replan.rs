//! Edits the part of a running plan that has not started.
use super::*;
use mandoor::replan::{Plan, Review, Step};

pub(super) struct Replanning {
    plan: Plan,
    review: Option<Box<Review>>,
}
const PREFIX: &str = "replan-";

impl Ui {
    pub(super) fn close_replan(&mut self) {
        self.replan = None;
        self.fields.retain(|key, _| !key.starts_with(PREFIX));
    }
    pub(super) fn reviewed_plan(&mut self, found: Box<Review>) {
        if let Some(open) = self
            .replan
            .as_mut()
            .filter(|r| r.plan.task == found.plan.task)
        {
            open.review = Some(found);
        }
    }
    #[cfg(debug_assertions)]
    pub(super) fn plan_differences(&self) -> Option<&[String]> {
        let review = self.replan.as_ref()?.review.as_ref()?;
        Some(&review.differences)
    }
    /// A pending release can still have a shared result revised.
    pub(super) fn replan_button(&self, task: &mandoor::engine::Task, cx: &Ctx) -> Option<Button> {
        let state = &self.view.state;
        if self.replan.is_some()
            || (!state.can_change_plan(task)
                && !(0..task.criteria.len()).any(|n| state.can_revise(task, n)))
        {
            return None;
        }
        let id = task.id;
        Some(button("replan", "Replan", false, cx, move |ui, _| {
            ui.close_replan();
            let state = &ui.view.state;
            let plan = state.tasks.get(&id).map(|task| state.plan(task));
            ui.replan = plan.map(|plan| Replanning { plan, review: None });
        }))
    }
    /// Keeps the text in the fields, which then start again from the new plan.
    fn reshape(&mut self, cx: &App, change: impl FnOnce(&mut Plan)) {
        let Some(mut plan) = self.edited_plan(cx) else {
            return;
        };
        let task = plan.task;
        change(&mut plan);
        self.close_replan();
        if self.view.state.tasks.contains_key(&task) {
            self.replan = Some(Replanning { plan, review: None });
        }
    }
    /// The plan with the text that is in the fields now.
    fn edited_plan(&self, cx: &App) -> Option<Plan> {
        let mut plan = self.replan.as_ref()?.plan.clone();
        let read = |key: String, old: &str| {
            if self.fields.contains_key(&key) {
                self.val(&key, cx)
            } else {
                old.to_owned()
            }
        };
        for step in &mut plan.steps {
            let id = step.worker;
            step.instructions = read(format!("{PREFIX}text-{id}"), &step.instructions);
            step.scope =
                tasks::split_scope(&read(format!("{PREFIX}scope-{id}"), &step.scope.join(", ")));
        }
        for (n, c) in plan.criteria.iter_mut().enumerate() {
            c.text = read(format!("{PREFIX}result-{n}"), &c.text);
            c.check = read(format!("{PREFIX}check-{n}"), &c.check);
        }
        Some(plan)
    }
    /// Who delivers and who checks one result. Only waiting work can.
    fn result_people(&self, plan: &Plan, n: usize, members: &[(Id, String)], cx: &Ctx) -> Div {
        let c = &plan.criteria[n];
        let mut body = div().flex().flex_col().gap(px(8.));
        for (key, label, chosen) in [
            ("owner", "Delivered by", c.owner),
            ("verifier", "Checked by", c.verifier),
        ] {
            let mut choices = row().flex_wrap().child(hint(label, cx));
            for step in &plan.steps {
                let id = step.worker;
                let Some((_, name)) = members.iter().find(|(w, _)| *w == id) else {
                    continue;
                };
                let on = chosen == Some(id);
                let change = move |ui: &mut Ui, _: &mut Ctx| {
                    let Some(open) = &mut ui.replan else { return };
                    open.review = None;
                    let Some(c) = open.plan.criteria.get_mut(n) else {
                        return;
                    };
                    let place = match key {
                        "owner" => &mut c.owner,
                        _ => &mut c.verifier,
                    };
                    *place = (!on).then_some(id);
                };
                let key = format!("replan-{key}-{n}-{id}");
                choices = choices
                    .child(button(key, name.clone(), on, cx, change).aria_toggled(choice(on)));
            }
            body = body.child(choices);
        }
        body
    }
    pub(super) fn replan_panel(
        &mut self,
        task: &mandoor::engine::Task,
        window: &mut Window,
        cx: &mut Ctx,
    ) -> Option<Div> {
        let open = self.replan.as_ref().filter(|r| r.plan.task == task.id)?;
        if self.view.state.awaiting_release(task) {
            let mut body = panel(cx)
                .child(heading("Replan a checked result"))
                .child(hint("Review who needs to repeat their work before replacing a result. No files will be edited.", cx).whitespace_normal());
            for (n, c) in task.criteria.iter().enumerate() {
                if self.view.state.can_revise(task, n) {
                    body = body
                        .child(format!("{}. {}", n + 1, c.text))
                        .child(self.return_controls(task.id, n, true, window, cx));
                }
            }
            return Some(body.child(row().child(button(
                "replan-close",
                "Close",
                false,
                cx,
                |ui, _| {
                    ui.returning = None;
                    ui.close_replan();
                },
            ))));
        }
        let plan = open.plan.clone();
        let review = open.review.clone();
        let next = self.view.state.next_worker(task);
        let roles: Vec<(String, String)> = self
            .view
            .state
            .projects
            .get(&task.project)
            .zip(self.view.coordinator.as_ref())
            .map(|(p, c)| {
                let name = |id: &String| Some(p.role(c, id).ok()?.0.name.clone());
                p.enabled_roles(c)
                    .into_iter()
                    .filter_map(|id| Some((id.clone(), name(&id)?)))
                    .collect()
            })
            .unwrap_or_default();
        let mut members: Vec<(Id, String)> = task
            .workers
            .iter()
            .filter_map(|id| self.view.state.workers.get(id))
            .filter(|w| w.replaced_by.is_none() && !w.dropped && !plan.drop.contains(&w.id))
            .map(|w| (w.id, format!("{} #{}", w.config.name, w.id)))
            .collect();
        for step in &plan.steps {
            let Some(role) = &step.role else { continue };
            let name = roles.iter().find(|(id, _)| id == role);
            let name = name.map_or(role, |(_, name)| name);
            members.push((step.worker, format!("{name} #{} (new)", step.worker)));
        }
        let name = |id: Id| {
            members
                .iter()
                .find(|(w, _)| *w == id)
                .map(|(_, name)| name.clone())
                .unwrap_or_default()
        };
        let mut body = panel(cx).child(heading("Replan")).child(hint(
            "Only work that has not started can change or go away. Everything else goes on.",
            cx,
        ));
        for (n, c) in task.criteria.iter().enumerate() {
            if self.view.state.can_revise(task, n) {
                body = body.child(heading(format!("Replace checked result · {}",c.text)))
                    .child(hint("Queued recipients will wait for the new check. Finish or cancel affected work already running before you replace this result.", cx).whitespace_normal())
                    .child(self.return_controls(task.id,n,true,window,cx));
            }
        }
        for (n, step) in plan.steps.iter().enumerate() {
            let id = step.worker;
            let mut waits = row().flex_wrap().child(hint("Waits for", cx));
            for (other, label) in members.iter().filter(|(other, _)| *other != id) {
                let (other, on) = (*other, step.after.contains(other));
                waits = waits.child(
                    button(
                        format!("replan-wait-{id}-{other}"),
                        label.clone(),
                        on,
                        cx,
                        move |ui, _| {
                            let Some(open) = &mut ui.replan else { return };
                            open.review = None;
                            let Some(step) = open.plan.steps.get_mut(n) else {
                                return;
                            };
                            match step.after.iter().position(|id| *id == other) {
                                Some(found) => {
                                    step.after.remove(found);
                                }
                                None => step.after.push(other),
                            }
                        },
                    )
                    .aria_toggled(choice(on)),
                );
            }
            body = body
                .child(
                    row()
                        .justify_between()
                        .child(heading(name(id)))
                        .child(button(
                            format!("replan-remove-{id}"),
                            "Remove",
                            false,
                            cx,
                            move |ui, cx| ui.reshape(cx, |plan| remove(plan, id)),
                        )),
                )
                .child(waits)
                .child(self.field(
                    &format!("{PREFIX}scope-{id}"),
                    "Write scope, separated by commas",
                    &step.scope.join(", "),
                    false,
                    window,
                    cx,
                ))
                .child(self.field(
                    &format!("{PREFIX}text-{id}"),
                    "Instructions",
                    &step.instructions,
                    true,
                    window,
                    cx,
                ));
        }
        for (n, c) in plan.criteria.iter().enumerate() {
            if !self.view.state.can_change_result(c, next) {
                continue;
            }
            body = body
                .child(self.field(
                    &format!("{PREFIX}result-{n}"),
                    &format!("Result {}", n + 1),
                    &c.text,
                    false,
                    window,
                    cx,
                ))
                .child(self.field(
                    &format!("{PREFIX}check-{n}"),
                    &format!("Check for result {}", n + 1),
                    &c.check,
                    false,
                    window,
                    cx,
                ))
                .child(self.result_people(&plan, n, &members, cx))
                .child(row().child(button(
                    format!("replan-drop-result-{n}"),
                    format!("Remove result {}", n + 1),
                    false,
                    cx,
                    move |ui, cx| {
                        ui.reshape(cx, |plan| {
                            plan.criteria.remove(n);
                        })
                    },
                )));
        }
        let mut more = row().flex_wrap().child(hint("Add work for", cx));
        for (role, label) in roles {
            more = more.child(button(
                format!("replan-add-{role}"),
                label,
                false,
                cx,
                move |ui, cx| {
                    ui.reshape(cx, |plan| {
                        let new = plan.steps.iter().filter(|s| s.role.is_some()).count();
                        plan.steps.push(Step {
                            worker: next + new as Id,
                            role: Some(role.clone()),
                            instructions: String::new(),
                            scope: vec![],
                            after: vec![],
                        });
                    })
                },
            ));
        }
        body = body.child(more).child(row().child(button(
            "replan-add-result",
            "Add a result",
            false,
            cx,
            |ui, cx| ui.reshape(cx, |plan| plan.criteria.push(Default::default())),
        )));
        body = body.child(
            row()
                .child(button("replan-close", "Close", false, cx, |ui, _| {
                    ui.returning = None;
                    ui.close_replan()
                }))
                .child(button(
                    "replan-review",
                    "Review changes",
                    review.is_none(),
                    cx,
                    |ui, cx| {
                        let Some(plan) = ui.edited_plan(cx) else {
                            return;
                        };
                        if let Some(open) = &mut ui.replan {
                            open.review = None;
                        }
                        ui.send(Cmd::ReviewPlan(plan));
                    },
                )),
        );
        let Some(review) = review else {
            return Some(body);
        };
        body = body.child(heading("Changes to the plan"));
        for line in &review.differences {
            body = body.child(format!("• {line}"));
        }
        Some(body.child(row().child(button(
            "replan-apply",
            "Apply these changes",
            true,
            cx,
            move |ui, cx| {
                if ui.edited_plan(cx).as_ref() != Some(&review.plan) {
                    if let Some(open) = &mut ui.replan {
                        open.review = None;
                    }
                    ui.error = Some("The plan changed. Review it again.".into());
                    return;
                }
                ui.send(Cmd::Replan(review.clone()));
            },
        ))))
    }
}

/// New work has the last numbers, so the ones after it move up.
fn remove(plan: &mut Plan, id: Id) {
    let Some(at) = plan.steps.iter().position(|s| s.worker == id) else {
        return;
    };
    let new = plan.steps.remove(at).role.is_some();
    if !new {
        plan.drop.push(id);
    }
    for c in &mut plan.criteria {
        for person in [&mut c.owner, &mut c.verifier] {
            match person {
                Some(other) if *other == id => *person = None,
                Some(other) if new && *other > id => *other -= 1,
                _ => {}
            }
        }
    }
    for step in &mut plan.steps {
        step.after.retain(|other| *other != id);
        if new {
            let moved = step.after.iter_mut().chain([&mut step.worker]);
            moved
                .filter(|other| **other > id)
                .for_each(|other| *other -= 1);
        }
    }
}
