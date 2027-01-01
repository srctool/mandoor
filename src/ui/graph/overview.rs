use super::*;

fn priority(status: Status) -> u8 {
    match status {
        Status::WaitingApproval => 0,
        Status::WaitingInput => 1,
        Status::Failed => 2,
        Status::Interrupted => 3,
        Status::Queued => 5,
        _ => 4,
    }
}

pub(super) struct Activity<'a> {
    project: &'a Project,
    pub(super) workers: Vec<Id>,
    pub(super) releases: Vec<Id>,
}
impl Activity<'_> {
    fn active(&self) -> bool {
        !self.workers.is_empty() || !self.releases.is_empty()
    }
}

// A release decision belongs to the whole task. Keep it visible even when
// the last worker has finished, without inventing an occupied slot.
pub(super) fn activity(state: &State) -> Vec<Activity<'_>> {
    let mut rows: BTreeMap<_, _> = state
        .projects
        .iter()
        .map(|(id, project)| {
            (
                *id,
                Activity {
                    project,
                    workers: vec![],
                    releases: vec![],
                },
            )
        })
        .collect();
    for w in state.workers.values().filter(|w| w.visible()) {
        if let Some(row) = rows.get_mut(&w.project) {
            row.workers.push(w.id);
        }
    }
    for t in state.tasks.values().filter(|t| state.awaiting_release(t)) {
        if let Some(row) = rows.get_mut(&t.project) {
            row.releases.push(t.id);
        }
    }
    let mut projects: Vec<_> = rows.into_values().collect();
    for entry in &mut projects {
        entry
            .workers
            .sort_by_key(|id| priority(state.display_status(&state.workers[id])));
    }
    projects.sort_by_key(|row| {
        if row.releases.is_empty() {
            row.workers
                .first()
                .map_or(6, |id| priority(state.display_status(&state.workers[id])))
        } else {
            0
        }
    });
    projects
}

impl Ui {
    pub(super) fn overview(&self, cx: &Ctx) -> Div {
        let state = &self.view.state;
        let t = cx.theme();
        let hover = t.secondary;
        let mut list = panel(cx).p_0().gap_0().overflow_hidden();
        let projects = activity(state);
        let active = projects.partition_point(Activity::active);
        let idle = projects.len() - active;
        let can_hide = active > 0 && idle > 0;
        let open_idle = projects[active..]
            .iter()
            .any(|row| Some(row.project.id) == self.graph.open_project);
        let show_idle = !can_hide || self.graph.show_idle || open_idle;
        for (
            idx,
            Activity {
                project,
                workers: ids,
                releases,
            },
        ) in projects.into_iter().enumerate()
        {
            let pid = project.id;
            let open = self.graph.open_project == Some(pid);
            if ids.is_empty() && releases.is_empty() && !show_idle {
                continue;
            }
            let used = ids
                .iter()
                .filter(|id| state.workers[id].occupies_slot())
                .count();
            let limit = project.limit();
            let mut states = row().flex_wrap().flex_1().min_w_0();
            if ids.is_empty() && releases.is_empty() {
                states = states.child(hint("Idle", cx));
            }
            if !releases.is_empty() {
                states = states.child(
                    hint(format!("Need Approval · {} release(s)", releases.len()), cx)
                        .text_color(tone(Status::WaitingApproval, cx)),
                );
            }
            for (s, n) in counts(state, &ids) {
                states = states.child(
                    div()
                        .text_size(px(12.))
                        .text_color(tone(s, cx))
                        .child(format!("{n} {}", s.label())),
                );
            }
            let capacity = row()
                .w(px(132.))
                .justify_end()
                .child(
                    div()
                        .w(px(55.))
                        .h(px(5.))
                        .rounded_full()
                        .bg(t.border)
                        .child(
                            div()
                                .h_full()
                                .rounded_full()
                                .bg(t.info)
                                .w(relative((used as f32 / limit as f32).min(1.))),
                        ),
                )
                .child(hint(format!("{used}/{limit} slots"), cx).whitespace_nowrap());
            let line = control(format!("activity-{pid}"), project.name.clone(), cx)
                .aria_expanded(open)
                .justify_start()
                .w_full()
                .px_3()
                .py_3()
                .gap_3()
                .when(idx > 0, |d| d.border_t_1().border_color(t.border))
                .when(open, |d| d.bg(t.secondary))
                .hover(move |s| s.bg(hover))
                .child(
                    row()
                        .w(relative(0.29))
                        .min_w_0()
                        .child(if open {
                            Icon::ChevronDown
                        } else {
                            Icon::ChevronRight
                        })
                        .child(
                            div()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(project.name.clone()),
                        ),
                )
                .child(states)
                .child(capacity)
                .on_click(cx.listener(move |ui, _, _, cx| {
                    ui.graph.open_project = (!open).then_some(pid);
                    cx.notify();
                }));
            list = list.child(line);
            if !open {
                continue;
            }
            for task in releases {
                list = list.child(
                    row()
                        .pl_8()
                        .pr_3()
                        .py_2()
                        .child(heading(format!("Release decision · Task #{task}")))
                        .child(pad())
                        .child(crate::ui::tasks::review_release(
                            task,
                            &state.tasks[&task].project_name,
                            cx,
                        )),
                );
            }
            for id in ids {
                let worker = &state.workers[&id];
                let task = worker.task;
                list = list.child(
                    control(
                        format!("activity-worker-{id}"),
                        format!(
                            "{} #{id} · {}",
                            worker.config.name,
                            state.display_status(worker).label()
                        ),
                        cx,
                    )
                    .justify_start()
                    .gap_2()
                    .w_full()
                    .pl_8()
                    .pr_3()
                    .py_2()
                    .hover(move |s| s.bg(hover))
                    .child(
                        div()
                            .w(relative(0.28))
                            .truncate()
                            .child(format!("{} #{id}", worker.config.name)),
                    )
                    .child(
                        hint(state.tasks[&task].description.clone(), cx)
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .child(tag(state.display_status(worker), cx))
                    .child(Icon::ChevronRight)
                    .on_click(cx.listener(move |ui, _, _, cx| {
                        ui.open_worker(task, id);
                        cx.notify();
                    })),
                );
            }
            list = list.child(
                row()
                    .pl_8()
                    .pr_3()
                    .py_2()
                    .child(hint(format!("Max Workers · {limit}"), cx))
                    .child(pad())
                    .child(goto("Project settings", Page::Project(pid), cx)),
            );
        }
        if can_hide {
            let label = if show_idle {
                "Hide idle projects".to_owned()
            } else {
                format!("Show idle projects ({idle})")
            };
            list = list.child(
                row()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(t.border)
                    .child(button("toggle-idle", label, false, cx, move |ui, _| {
                        ui.graph.show_idle = !show_idle;
                        if open_idle {
                            ui.graph.open_project = None;
                        }
                    })),
            );
        }
        list
    }
}
