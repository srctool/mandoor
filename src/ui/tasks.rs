use super::*;
use gpui::component::switch::Switch;
use mandoor::proposal;
use mandoor::{engine::Task as Job, workspace};

const SCENARIOS: [Scenario; 16] = [
    Scenario::Complete,
    Scenario::Input,
    Scenario::Approval,
    Scenario::Confirmation,
    Scenario::Single,
    Scenario::Multiple,
    Scenario::Clarification,
    Scenario::Authentication,
    Scenario::Fail,
    Scenario::Pause,
    Scenario::RateLimit,
    Scenario::Disconnect,
    Scenario::Crash,
    Scenario::Flood,
    Scenario::Unknown,
    Scenario::Edit,
];
/// Accept the separators people type and the trailing slash of a folder.
fn split_scope(text: &str) -> Vec<String> {
    text.split(',')
        .map(|part| part.trim().trim_end_matches('/').to_owned())
        .filter(|part| !part.is_empty())
        .collect()
}
fn short(candidate: &str) -> &str {
    candidate.get(..12).unwrap_or(candidate)
}
fn release_panel(task: Id, candidate: String, cx: &Ctx) -> Div {
    let decide = |approved| {
        let candidate = candidate.clone();
        move |ui: &mut Ui, _: &mut Ctx| {
            ui.send(Cmd::Release {
                task,
                candidate: candidate.clone(),
                approved,
            })
        }
    };
    panel(cx)
        .border_color(tone(Status::WaitingApproval, cx))
        .child(
            row()
                .child(heading("Release decision"))
                .child(pad())
                .child(tag(Status::WaitingApproval, cx)),
        )
        .child(format!("Candidate {}", short(&candidate)))
        .child(hint(
            "Review the results below. Your decision applies to this candidate only and publishes nothing.",
            cx,
        ))
        .child(
            row()
                .child(button("release-approve", "Approve", true, cx, decide(true)))
                .child(button("release-reject", "Reject", false, cx, decide(false))),
        )
}
pub(super) fn optional(s: String) -> Option<String> {
    (!s.is_empty()).then_some(s)
}

impl Ui {
    pub(super) fn pick_project(&mut self, id: Id) {
        self.pickers.remove(&choices::Field::Roles);
        self.new_project = id;
        self.checks.clear();
        self.work.clear();
        self.release = false;
        if let Some(p) = self.view.state.projects.get(&id) {
            for role in &p.defaults {
                if self
                    .view
                    .coordinator
                    .as_ref()
                    .is_some_and(|c| p.role(c, role).is_ok_and(|(_, w)| w.disabled))
                {
                    continue;
                }
                self.work.push(Work {
                    assignment: Assignment {
                        role: role.clone(),
                        ..Default::default()
                    },
                    ..Default::default()
                })
            }
        }
        self.fields.retain(|k, _| k == "description");
    }
    pub(super) fn choose_mode(&mut self, mode: RunMode) {
        if let Some((id, _, _)) = self.review.take() {
            self.send(Cmd::DiscardReview(id));
        }
        self.run_mode = mode;
        self.checks.clear();
        self.error = None;
    }
    /// A shortcut for dependencies. Later waits for everything that could run
    /// at the same time. Earlier drops the last group it waits for.
    pub(super) fn move_stage(&mut self, index: usize, later: bool) {
        let order: Vec<_> = self.work.iter().map(|w| w.after.clone()).collect();
        let Ok(levels) = levels(&order) else {
            return;
        };
        let after = &mut self.work[index].after;
        if later {
            after.extend((0..levels.len()).filter(|i| *i != index && levels[*i] == levels[index]));
            after.sort();
        } else {
            after.retain(|i| levels[*i] + 1 != levels[index]);
        }
    }
    /// Roles that can take over ended work. The runtime checks the choice again.
    fn role_choices(&self, w: &Worker, cx: &mut Ctx) -> Div {
        let found = self.view.state.projects.get(&w.project);
        let Some((project, c)) = found.zip(self.view.coordinator.as_ref()) else {
            return div().child(hint("Select a coordinator first", cx));
        };
        let mut roles = row().flex_wrap();
        for id in project.enabled_roles(c) {
            let Ok((role, _)) = project.role(c, &id) else {
                continue;
            };
            if id == w.config.role {
                continue;
            }
            let worker = w.id;
            roles = roles.child(button(
                format!("reassign-{worker}-{id}"),
                role.name,
                false,
                cx,
                move |ui, _| {
                    ui.reassign = None;
                    ui.send(Cmd::Reassign(worker, id.clone()));
                },
            ));
        }
        div().flex().flex_col().gap_2().child(roles).child(hint(
            "Starts at once with the same instructions, files and write scope, and that role's own agent and model. The role needs the same write policy.",
            cx,
        ))
    }
    /// A writing worker's branch, files and worktree.
    fn workspace_info(&self, w: &Worker, cx: &mut Ctx) -> Option<Div> {
        let workspace = w.workspace.as_ref()?;
        let tree = workspace::tree(&self.paths, w.task, Some(w.id));
        let id = w.id;
        let result = if workspace.merged {
            "Combined"
        } else if w.needs_consent() {
            "Waiting for your decision"
        } else if w.merging() {
            "Combining"
        } else {
            "Not combined"
        };
        let mut info = div().flex().flex_col().gap_1().child(hint(
            format!(
                "{result} · Branch {} from {}",
                tree.branch,
                short(&workspace.base)
            ),
            cx,
        ));
        if !workspace.files.is_empty() {
            info = info.child(hint(
                format!("Changed · {}", workspace.files.join(", ")),
                cx,
            ));
        }
        if w.needs_consent() {
            info = info
                .child(
                    hint(
                        format!(
                            "Outside its write scope · {}. Accept to combine them, or retry the work.",
                            workspace.unexpected.join(", ")
                        ),
                        cx,
                    )
                    .text_color(cx.theme().warning),
                )
                .child(row().child(button(
                    format!("accept-changes-{id}"),
                    "Accept changes",
                    true,
                    cx,
                    move |ui, _| ui.send(Cmd::AcceptChanges(id)),
                )));
        }
        if let Some(reason) = &workspace.blocked {
            info = info.child(
                hint(
                    format!(
                        "{} Retry starts this work again on the combined result.",
                        reason.trim_end_matches('.').to_owned() + "."
                    ),
                    cx,
                )
                .text_color(cx.theme().warning),
            );
        }
        let place = match &workspace.place {
            Place::Open => format!("Worktree · {}", tree.path.display()),
            Place::Removing => "Removing its worktree".into(),
            Place::Kept(reason) => format!("Worktree · {}. {reason}", tree.path.display()),
            Place::Removed => "Worktree removed".into(),
        };
        info = info.child(hint(place, cx));
        let removable = w.status().terminal()
            && !w.merging()
            && !w.needs_consent()
            && match workspace.place {
                // Combined work is cleaned up when the task finishes.
                Place::Open => !workspace.merged,
                Place::Kept(_) => true,
                _ => false,
            };
        Some(info.when(removable, |info| {
            info.child(row().child(button(
                format!("remove-worktree-{id}"),
                "Remove worktree",
                false,
                cx,
                move |ui, _| ui.send(Cmd::RemoveWorktree(id)),
            )))
        }))
    }
    pub(super) fn item_name(&self, index: usize) -> String {
        let role = &self.work[index].assignment.role;
        let name = self
            .view
            .state
            .projects
            .get(&self.new_project)
            .zip(self.view.coordinator.as_ref())
            .and_then(|(p, c)| p.role(c, role).ok())
            .map_or_else(|| role.clone(), |(r, _)| r.name);
        format!("{} · {name}", index + 1)
    }
    pub(super) fn add_instance(&mut self, index: usize) {
        if self.work.len() >= 64 {
            self.error = Some("Maximum 64 instances per task".into());
            return;
        }
        self.work.push(Work {
            assignment: Assignment {
                role: self.work[index].assignment.role.clone(),
                ..Default::default()
            },
            after: self.work[index].after.clone(),
            ..Default::default()
        });
    }
    pub(super) fn task_draft(&self, cx: &App) -> Option<Draft> {
        let mut work = self.work.clone();
        let references = self.references(cx).unwrap_or_default();
        for (i, job) in work.iter_mut().enumerate() {
            if self.run_mode.read_only() {
                job.scenario = Scenario::Complete;
                job.after.clear();
            }
            let assignment = &mut job.assignment;
            let project = self.view.state.projects.get(&self.new_project)?;
            let worker = self
                .view
                .coordinator
                .as_ref()
                .and_then(|c| project.role(c, &assignment.role).ok())
                .map(|(_, w)| w)
                .unwrap_or_default();
            let agent = optional(self.val(&format!("agent{i}"), cx));
            let model = optional(self.val(&format!("model{i}"), cx));
            assignment.agent =
                agent.filter(|id| Some(id) != worker.agent.as_ref().or(project.agent.as_ref()));
            assignment.model =
                model.filter(|id| Some(id) != worker.model.as_ref().or(project.model.as_ref()));
            assignment.instructions = self.val(&format!("extra{i}"), cx);
            job.scope = if self.run_mode.read_only() {
                vec![]
            } else {
                split_scope(&self.val(&format!("scope{i}"), cx))
            };
            assignment.references = references.clone();
        }
        Some(Draft {
            mode: self.run_mode,
            project: self.new_project,
            description: self.val("description", cx),
            work,
            release: self.release && !self.run_mode.read_only(),
            attachments: self.attachments.clone(),
            repository: None,
        })
    }
    pub(super) fn submit_prompt(&mut self, cx: &mut Ctx) {
        if let Err(err) = self.references(cx) {
            self.error = Some(format!("{err:#}"));
            return;
        }
        let Some(draft) = self.task_draft(cx) else {
            return;
        };
        self.send(if self.run_mode.read_only() {
            Cmd::ReadOnly(draft)
        } else {
            Cmd::Preview(draft)
        });
    }
    pub(super) fn start_reviewed(&mut self) {
        if self.review_ready()
            && let Some((id, _, _)) = &self.review
        {
            self.send(Cmd::LaunchReviewed(*id))
        }
    }
    pub(super) fn carry(&mut self, task: &Job) {
        let next = match task.mode {
            RunMode::Ask => RunMode::Plan,
            RunMode::Plan => RunMode::Task,
            RunMode::Task => return,
        };
        let mut outputs = vec![];
        let mut proposal = None;
        for id in &task.workers {
            let (text, items) = proposal::split(&self.view.state.workers[id].progress.message);
            outputs.push(text);
            proposal = proposal.or(items.map(str::to_owned));
        }
        let outputs = outputs.join("\n");
        self.go(Page::New);
        self.pick_project(task.project);
        self.choose_mode(next);
        self.prompt_seed = format!("{}\n\n{outputs}", task.description);
        let roles = self
            .view
            .state
            .projects
            .get(&task.project)
            .zip(self.view.coordinator.as_ref())
            .map(|(p, c)| p.enabled_roles(c).into_iter().collect())
            .unwrap_or_default();
        match proposal.map(|items| proposal::parse(&items, &roles)) {
            Some(Ok(work)) => {
                self.work = work;
                self.assignments_open = true;
            }
            // The plan itself is still in the prompt.
            Some(Err(err)) => {
                self.error = Some(format!("The proposed work items were not used. {err:#}"))
            }
            None => {}
        }
    }
    fn check_list(&self, cx: &Ctx) -> Div {
        let mut list = panel(cx).child(heading("Launch checks"));
        for check in &self.checks {
            let color = match check.outcome {
                Outcome::Passed => cx.theme().success,
                Outcome::Failed => cx.theme().danger,
                Outcome::Unverified | Outcome::Warning => cx.theme().warning,
            };
            list = list.child(
                row()
                    .items_start()
                    .text_size(px(12.))
                    .child(
                        div()
                            .w(px(70.))
                            .flex_shrink_0()
                            .text_color(color)
                            .child(check.outcome.label()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(format!("{} · {}", check.name, check.reason)),
                    ),
            );
        }
        list
    }
    pub(super) fn task_form(&mut self, window: &mut Window, cx: &mut Ctx) -> Div {
        let mut modes = row().gap_0p5();
        for mode in [RunMode::Ask, RunMode::Plan, RunMode::Task] {
            modes = modes.child(
                button(
                    format!("mode-{mode:?}"),
                    format!("{mode:?}"),
                    mode == self.run_mode,
                    cx,
                    move |v, _| {
                        if v.run_mode != mode {
                            v.choose_mode(mode)
                        }
                    },
                )
                .aria_toggled(choice(mode == self.run_mode)),
            );
        }
        if let Some((_, draft, resolved)) = &self.review {
            let external = resolved.iter().any(|r| r.adapter == CODEX);
            let mut body = col()
                .child(modes)
                .child(heading(if external {
                    "Review before sending to Codex"
                } else {
                    "Review task · simulation"
                }))
                .child(draft.description.clone());
            if external {
                body = body.child(self.codex_review(cx));
            }
            let files = &draft.work[0].assignment.references;
            if !files.is_empty() {
                let files: Vec<_> = files.iter().map(|f| f.display().to_string()).collect();
                body = body.child(hint(format!("Referenced files · {}", files.join(", ")), cx));
            }
            body = body
                .children(self.attached(&draft.attachments, cx))
                .child(self.check_list(cx));
            if draft.release {
                body = body.child(hint("Ends with your release decision.", cx));
            }
            for (r, job) in resolved.iter().zip(&draft.work) {
                body = body
                    .child(heading(if r.adapter == CODEX {
                        format!("{:?} · Codex CLI", draft.mode)
                    } else {
                        {
                            let after: Vec<_> =
                                job.after.iter().map(|i| self.item_name(*i)).collect();
                            let wait = if after.is_empty() {
                                "Starts at once".into()
                            } else {
                                format!("Waits for {}", after.join(", "))
                            };
                            let scope = if job.scope.is_empty() {
                                String::new()
                            } else {
                                format!(" · May change {}", job.scope.join(", "))
                            };
                            format!("{wait}{scope} · Scenario · {:?}", job.scenario)
                        }
                    }))
                    .child(projects::effective(r, cx));
            }
            let actions = row().child(button("back", "Edit", false, cx, |v, _| {
                v.choose_mode(v.run_mode)
            }));
            return body.child(actions.when(self.review_ready(), |d| {
                d.child(button(
                    "launch",
                    if external {
                        "Send to Codex"
                    } else {
                        "Start task"
                    },
                    true,
                    cx,
                    |v, _| v.start_reviewed(),
                ))
            }));
        }
        let Some(p) = self.view.state.projects.get(&self.new_project).cloned() else {
            return panel(cx)
                .child(heading("Add a project to get started"))
                .child(goto("Add Project", Page::Project(0), cx));
        };
        let Some(c) = self.view.coordinator.clone() else {
            return col().child(goto("Set up coordinator", Page::Settings, cx));
        };
        let mut projects = row().flex_wrap();
        for (&id, project) in &self.view.state.projects {
            projects = projects.child(
                button(
                    format!("target{id}"),
                    project.name.clone(),
                    id == p.id,
                    cx,
                    move |v, _| v.pick_project(id),
                )
                .aria_toggled(choice(id == p.id)),
            );
        }
        let mut body = col()
            .gap_3()
            .child(modes)
            .child(hint(
                match self.run_mode {
                    RunMode::Ask => "Ask a question using read-only context. Codex requests require review.",
                    RunMode::Plan => "Draft steps, risks and checks. No changes will run.",
                    RunMode::Task => {
                        "Review assignments and permissions before starting the simulation."
                    }
                },
                cx,
            ))
            .child(self.prompt_field(window, cx))
            .child(self.attachment_row(cx))
            .child(heading("Project"))
            .child(projects)
            .child(hint(
                format!(
                    "{} / {} slots in use  ·  Mock supports all modes. Codex supports Ask and Plan.",
                    self.view.state.usage(p.id).0,
                    p.limit()
                ),
                cx,
            ))
            .child(
                row()
                    .child(heading(format!("{} worker(s)", self.work.len())))
                    .child(button(
                        "toggle-assignments",
                        if self.assignments_open {
                            "Hide assignments"
                        } else {
                            "Edit assignments"
                        },
                        false,
                        cx,
                        |v, _| v.assignments_open = !v.assignments_open,
                    )),
            );
        body = body.child(self.picker(choices::Field::Roles, window, cx));
        if !self.work.is_empty() {
            body = body.child(hint(
                "Deselect a role to remove all its instances. Edit assignments to repeat a role.",
                cx,
            ));
        }
        if !self.run_mode.read_only() {
            let on = self.release;
            body = body.child(
                row()
                    .child(
                        Switch::new("release")
                            .checked(on)
                            .tab_stop(true)
                            .label(if on {
                                "Release decision · On"
                            } else {
                                "Release decision · Off"
                            })
                            .accessibility_label("Ask for a release decision at the end")
                            .on_change(cx.listener(|ui, on: &bool, _, cx| {
                                ui.release = *on;
                                cx.notify();
                            })),
                    )
                    .child(hint(
                        "Waits for your approval. Needs a read-only worker that waits for every writer. Publishes nothing.",
                        cx,
                    )),
            );
        }
        if self.assignments_open {
            for (i, job) in self.work.clone().into_iter().enumerate() {
                let role = &job.assignment.role;
                let (name, settings) = p
                    .role(&c, role)
                    .map(|(r, s)| (r.name, s))
                    .unwrap_or_else(|_| (format!("Missing {role}"), Default::default()));
                let waits = self.picker(choices::Field::Waits(i), window, cx);
                let scope = (!self.run_mode.read_only()).then(|| {
                    self.field(
                        &format!("scope{i}"),
                        "Write scope (optional, such as src/api, docs)",
                        &job.scope.join(", "),
                        false,
                        window,
                        cx,
                    )
                });
                let edits = job.scenario == Scenario::Edit;
                let mut scenarios = row().flex_wrap();
                for scenario in SCENARIOS {
                    scenarios = scenarios.child(
                        button(
                            format!("scenario-{i}-{scenario:?}"),
                            format!("{scenario:?}"),
                            scenario == job.scenario,
                            cx,
                            move |v, _| v.work[i].scenario = scenario,
                        )
                        .aria_toggled(choice(scenario == job.scenario)),
                    )
                }
                let agent = settings
                    .agent
                    .or_else(|| p.agent.clone())
                    .unwrap_or_else(|| MOCK.into());
                let model = settings
                    .model
                    .or_else(|| p.model.clone())
                    .unwrap_or_default();
                body = body.child(
                    panel(cx)
                        .child(
                            row()
                                .child(heading(format!("{} · {name}", i + 1)))
                                .child(pad())
                                .child(button(
                                    format!("drop{i}"),
                                    "Remove",
                                    false,
                                    cx,
                                    move |v, _| v.drop_instance(i),
                                ))
                                .child(button(
                                    format!("repeat-{i}"),
                                    "Add instance",
                                    false,
                                    cx,
                                    move |ui, _| ui.add_instance(i),
                                )),
                        )
                        .child(
                            row()
                                .child(self.field(
                                    &format!("agent{i}"),
                                    "Agent ID",
                                    &agent,
                                    false,
                                    window,
                                    cx,
                                ))
                                .child(self.field(
                                    &format!("model{i}"),
                                    "Model (optional)",
                                    &model,
                                    false,
                                    window,
                                    cx,
                                )),
                        )
                        .child(self.field(
                            &format!("extra{i}"),
                            "Task-specific instructions",
                            &job.assignment.instructions,
                            true,
                            window,
                            cx,
                        ))
                        .when_some(scope, |d, scope| d.child(scope))
                        .when(!self.run_mode.read_only(), |d| {
                            d.child(
                                row()
                                    .child(div().flex_1().min_w_0().child(waits))
                                    .child(button(
                                        format!("earlier{i}"),
                                        "Earlier",
                                        false,
                                        cx,
                                        move |v, _| v.move_stage(i, false),
                                    ))
                                    .child(button(
                                        format!("later{i}"),
                                        "Later",
                                        false,
                                        cx,
                                        move |v, _| v.move_stage(i, true),
                                    ))
                                    .items_end(),
                            )
                            .child(hint("Mock scenario", cx))
                            .child(scenarios)
                            .when(edits, |panel| {
                                panel.child(hint("Commits one line to mandoor-simulation/ in a separate Git worktree. Your checkout stays unchanged.", cx))
                            })
                        }),
                );
            }
        }
        if !self.checks.is_empty() {
            body = body.child(self.check_list(cx));
        }
        body.child(
            row()
                .child(goto("Cancel", Page::Dashboard, cx))
                .child(button(
                    "review",
                    self.run_mode.action(),
                    true,
                    cx,
                    Ui::submit_prompt,
                )),
        )
    }
    pub(super) fn job_row(&self, t: &Job, cx: &Ctx) -> Div {
        let id = t.id;
        let mut statuses = row().flex_wrap();
        let mut seen = vec![];
        for member in &t.workers {
            let s = self.view.state.workers[member].status();
            if !seen.contains(&s) {
                statuses = statuses.child(tag(s, cx));
                seen.push(s);
            }
        }
        panel(cx)
            .child(
                row()
                    .child(heading(t.project_name.clone()))
                    .child(hint(
                        format!("{:?} #{id}   ·   {} workers", t.mode, t.workers.len()),
                        cx,
                    ))
                    .child(pad())
                    .child(statuses)
                    .child(button(
                        format!("details{id}"),
                        "Open",
                        false,
                        cx,
                        move |v, _| v.go(Page::Task(id)),
                    )),
            )
            .child(t.description.clone())
    }
    pub(super) fn tasks(&self, filter: Option<Status>, cx: &Ctx) -> Div {
        let mut list = col();
        if filter.is_none()
            || matches!(
                filter,
                Some(
                    Status::Interrupted | Status::Cancelled | Status::Queued | Status::RateLimited
                )
            )
        {
            let mut filters = row().child(goto("All", Page::Tasks(None), cx));
            for status in [
                Status::Queued,
                Status::Interrupted,
                Status::Cancelled,
                Status::RateLimited,
            ] {
                filters = filters.child(goto(status.label(), Page::Tasks(Some(status)), cx))
            }
            list = list.child(filters);
        }
        let mut n = 0;
        for t in self
            .view
            .state
            .tasks
            .values()
            .rev()
            .filter(|t| filter.is_none_or(|s| self.view.state.matches(t, s)))
        {
            list = list.child(self.job_row(t, cx));
            n += 1;
        }
        if n == 0 {
            list = list.child(hint("No tasks in this view.", cx));
        }
        list
    }
    fn session_info(&self, worker: Id, cx: &Ctx) -> Option<Div> {
        if let Some(usage) = &self.view.state.workers.get(&worker)?.token_usage {
            let cached = usage
                .cached_input_tokens
                .map_or_else(String::new, |n| format!(" ({n} cached)"));
            return Some(hint(
                format!(
                    "Tokens · {} input{cached} · {} output",
                    usage.input_tokens, usage.output_tokens
                ),
                cx,
            ));
        }
        let health = self.health.get(&worker)?;
        let status = if health.process_live {
            "Process running"
        } else {
            "Process status unconfirmed"
        };
        let mut text = format!("{status} · Last CLI activity {}s ago", health.quiet_seconds);
        if health.warning {
            text.push_str(" · No recent events. The runtime will keep waiting.");
        }
        Some(hint(text, cx).when(health.warning, |line| line.text_color(cx.theme().warning)))
    }
    pub(super) fn sessions(&self, cx: &Ctx) -> Div {
        let mut list = col();
        if self.view.state.workers.is_empty() {
            return list.child(hint("Sessions appear when a task starts.", cx));
        }
        for w in self.view.state.workers.values().rev() {
            let task = w.task;
            let worker = w.id;
            let label = if w.progress.request.is_some() {
                "Review request"
            } else {
                "View task"
            };
            let mut actions = row()
                .child(hint(
                    format!(
                        "Session {}  ·  {}  ·  Last confirmed step {}",
                        w.session, w.config.agent, w.progress.step
                    ),
                    cx,
                ))
                .child(pad());
            if w.status() == Status::Interrupted
                && w.config.adapter == CODEX
                && w.backend_pid.is_some()
            {
                actions = actions.child(button(
                    format!("close-interrupted-{worker}"),
                    "Verify stop & mark failed",
                    false,
                    cx,
                    move |ui, _| ui.send(Cmd::CloseInterrupted(worker)),
                ));
            }
            if self.view.state.can_resume(w) {
                actions = actions.child(button(
                    format!("resume-{worker}"),
                    "Resume simulation",
                    false,
                    cx,
                    move |v, _| v.send(Cmd::Resume(worker)),
                ));
            }
            let recovered = self.view.recovered.contains(&worker);
            list = list.child(
                panel(cx)
                    .child(
                        row()
                            .child(heading(format!(
                                "{} · {} #{}",
                                self.view.state.tasks[&task].project_name, w.config.name, worker
                            )))
                            .child(pad())
                            .when(recovered, |line| line.child(hint("Recovered", cx)))
                            .child(tag(w.status(), cx)),
                    )
                    .when_some(w.backend_session.clone(), |p, session| {
                        p.child(hint(format!("Codex thread · {session}"), cx))
                    })
                    .when_some(self.session_info(worker, cx), |p, line| p.child(line))
                    .child(proposal::split(&w.progress.message).0)
                    .child(actions.child(button(
                        format!("session-{worker}"),
                        label,
                        w.progress.request.is_some(),
                        cx,
                        move |v, _| v.open_worker(task, worker),
                    ))),
            );
        }
        list
    }
    pub(super) fn detail(&mut self, id: Id, window: &mut Window, cx: &mut Ctx) -> Div {
        let Some(task) = self.view.state.tasks.get(&id).cloned() else {
            return col().child(goto("All Tasks", Page::Tasks(None), cx));
        };
        let mut line = row()
            .child(heading(format!(
                "{:?} #{}  ·  {}",
                task.mode, task.id, task.project_name
            )))
            .child(pad())
            .child(goto("All Tasks", Page::Tasks(None), cx));
        if task
            .workers
            .iter()
            .any(|id| self.view.state.workers[id].can_cancel())
        {
            line = line.child(button("cancel", "Cancel task", false, cx, move |v, _| {
                v.send(Cmd::Cancel(id))
            }));
        }
        let mut list = col()
            .child(line)
            .child(task.description.clone())
            .when_some(self.timeline_summary(&task), |list, text| list.child(text))
            .children(self.attached(&task.attachments, cx));
        if self.view.state.awaiting_release(&task) {
            match self.view.state.candidate(&task) {
                Ok(candidate) => list = list.child(release_panel(id, candidate, cx)),
                Err(err) => list = list.child(hint(format!("Candidate unavailable · {err:#}"), cx)),
            }
        } else if let Some(decision) = &task.decision {
            list = list.child(hint(
                format!(
                    "Candidate {} · {}",
                    short(&decision.candidate),
                    if decision.approved {
                        "approved"
                    } else {
                        "rejected"
                    }
                ),
                cx,
            ));
        } else if task.release {
            list = list.child(hint("Ends with your release decision.", cx));
        }
        if let Some(folder) = &task.history {
            let keeps = |p: &Project| p.history == task.history;
            let project = self.view.state.projects.get(&task.project);
            list = if task.history_saved {
                list.child(hint(format!("Summary saved in {}", folder.display()), cx))
            } else if !project.is_some_and(keeps) {
                list.child(hint("Summary not saved. The project setting changed.", cx))
            } else if let Some(error) = self.history.get(&task.project) {
                list.child(projects::history_error(error, cx))
            } else {
                list.child(hint(
                    if task.release {
                        "A summary will be saved after your decision, or when a worker fails."
                    } else {
                        "A summary will be saved when this task finishes."
                    },
                    cx,
                ))
            };
        }
        if task.mode.read_only()
            && self.view.state.matches(&task, Status::Completed)
            && self.view.state.projects.contains_key(&task.project)
        {
            let label = if task.mode == RunMode::Ask {
                "Draft plan"
            } else {
                "Draft task"
            };
            let source = task.clone();
            list = list.child(row().child(button("carry", label, true, cx, move |ui, _| {
                ui.carry(&source)
            })));
        }
        if let Some(combined) = &task.combined {
            let branch = workspace::tree(&self.paths, task.id, None).branch;
            let merged = task
                .workers
                .iter()
                .filter(|id| {
                    let workspace = &self.view.state.workers[id].workspace;
                    workspace.as_ref().is_some_and(|w| w.merged)
                })
                .count();
            let mut info = panel(cx).child(heading("Combined result")).child(hint(
                format!(
                    "{merged} worker result(s) on branch {branch} at {}. Started from {}. {}",
                    short(&combined.tip),
                    short(&combined.repository.base),
                    if self.view.state.matches(&task, Status::Completed) {
                        "Merge it into your own branch when you are ready."
                    } else {
                        "More work is still open."
                    }
                ),
                cx,
            ));
            if let Place::Kept(reason) = &combined.place {
                info = info.child(hint(reason.clone(), cx).text_color(cx.theme().warning));
            }
            list = list.child(info);
        }
        let timeline = self.timeline_panel(&task, cx);
        let mut workers = task.workers;
        let multiple = workers.len() > 1;
        workers.sort_by_key(|id| Some(*id) != self.selected_worker);
        for worker in workers {
            let w = self.view.state.workers[&worker].clone();
            let waiting = self.view.state.waits_for(&w);
            let queued_behind = w.status() == Status::Queued && !waiting.is_empty();
            let mut card = panel(cx)
                .when(self.selected_worker == Some(worker), |d| {
                    d.border_color(tone(w.status(), cx))
                })
                .child(
                    row()
                        .child(heading(format!("{}  #{}", w.config.name, w.id)))
                        .child(hint(
                            format!(
                                "{} / {}   ·   Session {}",
                                w.config.agent, w.config.model, w.session
                            ),
                            cx,
                        ))
                        .child(pad())
                        .child(tag(w.status(), cx)),
                )
                .when_some(self.session_info(worker, cx), |p, line| p.child(line))
                .when(!queued_behind, |card| {
                    let (text, items) = proposal::split(&w.progress.message);
                    card.child(text).when(items.is_some(), |card| {
                        card.child(hint(
                            "Includes proposed work items. Draft task opens them for editing.",
                            cx,
                        ))
                    })
                });
            if queued_behind {
                let names: Vec<_> = waiting
                    .iter()
                    .map(|w| format!("{} #{}", w.config.name, w.id))
                    .collect();
                let names = names.join(", ");
                card = card.child(if self.view.state.held(&w) {
                    hint(
                        format!(
                            "Held by {names}. Retry the work that ended or cancel this worker."
                        ),
                        cx,
                    )
                    .text_color(cx.theme().warning)
                } else {
                    hint(format!("Waits for {names}"), cx)
                });
            }
            if let Some(next) = w.replaced_by {
                card = card.child(hint(format!("Retried as #{next}"), cx));
            }
            if self.view.state.can_retry(&w) {
                let open = self.reassign == Some(worker);
                let mut actions = row().flex_wrap().child(button(
                    format!("retry-{worker}"),
                    "Retry",
                    false,
                    cx,
                    move |ui, _| ui.send(Cmd::Retry(worker)),
                ));
                if w.assignment.is_some() {
                    actions = actions.child(
                        button(
                            format!("reassign-{worker}"),
                            "Choose another role",
                            open,
                            cx,
                            move |ui, _| ui.reassign = (!open).then_some(worker),
                        )
                        .aria_toggled(choice(open)),
                    );
                }
                card = card.child(actions);
                if open {
                    card = card.child(self.role_choices(&w, cx));
                }
            }
            if let Some(line) = self.workspace_info(&w, cx) {
                card = card.child(line);
            }
            let received = self.view.state.handoffs(&w);
            if !received.is_empty() {
                let from: Vec<_> = received
                    .iter()
                    .map(|w| format!("{} #{}", w.config.name, w.id))
                    .collect();
                card = card.child(hint(format!("Handoffs · {}", from.join(", ")), cx));
            }
            if multiple && w.can_cancel() {
                let session = w.session;
                card = card.child(row().child(button(
                    format!("cancel-worker-{worker}"),
                    "Cancel worker",
                    false,
                    cx,
                    move |ui, _| ui.send(Cmd::CancelWorker { worker, session }),
                )));
            }
            if w.status() == Status::Failed && !w.progress.acknowledged {
                card = card.child(row().child(button(
                    format!("ack{worker}"),
                    "Acknowledge failure",
                    false,
                    cx,
                    move |v, _| v.send(Cmd::Acknowledge(worker)),
                )));
            }
            if w.status() == Status::Interrupted
                && w.config.adapter == CODEX
                && let Some(pid) = w.backend_pid
            {
                card=card.child(hint(format!("Process {pid} · Closing this attempt records a failure and releases capacity only if the process has ended."),cx))
                    .child(button(format!("verify-stop-{worker}"),"Verify stop & mark failed",false,cx,move |ui,_|ui.send(Cmd::CloseInterrupted(worker))));
            }
            if self.view.state.can_resume(&w) {
                card = card.child(button(
                    format!("resume{worker}"),
                    "Resume simulation",
                    false,
                    cx,
                    move |v, _| v.send(Cmd::Resume(worker)),
                ));
            }
            if let Some(r) = w.progress.request {
                let request = r.id;
                let session = w.session;
                let answer = move |answer| {
                    Cmd::Reply(Reply {
                        worker,
                        session,
                        request,
                        answer,
                    })
                };
                card = card.child(hint(
                    format!(
                        "Request #{request}  ·  Waiting {}s",
                        runtime::now().saturating_sub(r.created) / 1000
                    ),
                    cx,
                ));
                if matches!(r.kind, Kind::Approval | Kind::Confirmation) {
                    let approval = r.kind == Kind::Approval;
                    card = card.child(
                        row()
                            .child(button(
                                format!("approve{request}"),
                                if approval { "Approve" } else { "Confirm" },
                                true,
                                cx,
                                move |v, _| v.send(answer(Answer::Decision(true))),
                            ))
                            .child(button(
                                format!("reject{request}"),
                                if approval { "Reject" } else { "Decline" },
                                false,
                                cx,
                                move |v, _| v.send(answer(Answer::Decision(false))),
                            )),
                    );
                } else if matches!(r.kind, Kind::Single | Kind::Multiple) {
                    card = card.child(self.picker(choices::Field::Answer(request), window, cx));
                    if !self.answer_values(request, cx).is_empty() {
                        card = card.child(button(
                            format!("submit{request}"),
                            "Submit & resume",
                            true,
                            cx,
                            move |v, cx| {
                                v.send(answer(Answer::Choice(v.answer_values(request, cx))))
                            },
                        ));
                    }
                } else if matches!(r.kind, Kind::Text | Kind::Clarification) {
                    let key = format!("answer{request}");
                    card = card
                        .child(self.field(&key, "Response", "", true, window, cx))
                        .child(button(
                            format!("submit{request}"),
                            "Submit & resume",
                            true,
                            cx,
                            move |v, cx| v.send(answer(Answer::Text(v.val(&key, cx)))),
                        ));
                }
            }
            list = list.child(card)
        }
        list.child(timeline)
    }
}
