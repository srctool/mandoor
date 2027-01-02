use super::*;
use gpui::component::switch::Switch;
use mandoor::proposal;
use mandoor::{engine::Task as Job, workspace};

pub(super) fn missed_updates(old: Id, current: Id, cx: &App) -> impl IntoElement {
    let message = format!(
        "Worker #{current} did not receive updates sent to #{old}. Send them again if they still apply."
    );
    hint(message.clone(), cx)
        .id(format!("missed-updates-{current}"))
        .role(gpui::Role::Note)
        .aria_label(message)
        .whitespace_normal()
        .text_color(cx.theme().warning)
}

const SCENARIOS: [Scenario; 18] = [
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
    Scenario::Steps,
    Scenario::SlowEdit,
];
/// Accept the separators people type and the trailing slash of a folder.
pub(super) fn split_scope(text: &str) -> Vec<String> {
    text.split(',')
        .map(|part| part.trim().trim_end_matches('/').to_owned())
        .filter(|part| !part.is_empty())
        .collect()
}
fn short(candidate: &str) -> &str {
    candidate.get(..12).unwrap_or(candidate)
}
pub(super) fn review_release(task: Id, project: &str, cx: &Ctx) -> Button {
    button(
        format!("review-release-{task}"),
        "Review release",
        false,
        cx,
        move |ui, _| ui.go(Page::Task(task)),
    )
    .accessibility_label(format!("Review release for task #{task} in {project}"))
}

fn release_panel(job: &Job, state: &State, candidate: String, cx: &Ctx) -> Div {
    let task = job.id;
    let project = &job.project_name;
    let commit = job.combined.as_ref().map(|c| c.tip.as_str());
    let missing = state.missing_reviews(job);
    let pending = state.unverified_results(job);
    let checks = job
        .workers
        .iter()
        .map(|id| &state.workers[id])
        .filter(|w| {
            w.replaced_by.is_none()
                && !w.dropped
                && w.done()
                && w.review
                    .as_ref()
                    .is_some_and(|r| Some(r.commit.as_str()) == commit)
        })
        .map(|w| format!("{} #{}", w.config.name, w.id))
        .collect::<Vec<_>>();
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
    let label = |action: &str| {
        let mut label = format!(
            "{action} release for task #{task} in {project}, candidate {}",
            short(&candidate)
        );
        if let Some(tip) = commit {
            label.push_str(&format!(", combined commit {}", short(tip)));
        }
        label
    };
    panel(cx)
        .border_color(tone(Status::WaitingApproval, cx))
        .child(
            row()
                .child(heading("Release decision"))
                .child(pad())
                .child(tag(Status::WaitingApproval, cx)),
        )
        .child(match commit {
            Some(tip) => format!("Candidate {} · Combined commit {}", short(&candidate), short(tip)),
            None => format!("Candidate {}", short(&candidate)),
        })
        .when(!checks.is_empty(), |p| p.child(hint(
            format!("Simulated checks on this commit · {}", checks.join(", ")), cx
        ).whitespace_normal()))
        .child(hint(
            "Review the results below. Your decision applies to this candidate only and publishes nothing.",
            cx,
        ))
        .when(!pending.is_empty(), |p| p.child(hint(
            format!("Results {pending:?} need a current independent check. Review the results below before approval."),
            cx
        ).whitespace_normal().text_color(cx.theme().warning)))
        .when(!missing.is_empty() && pending.is_empty(), |p| p.child(hint(
            format!("No recorded input revision for checks {missing:?}. Reject this candidate and run a new task."),
            cx
        ).text_color(cx.theme().warning)))
        .child(
            row()
                .when(missing.is_empty() && pending.is_empty(), |r| r.child(button("release-approve", "Approve", true, cx, decide(true)).accessibility_label(label("Approve"))))
                .child(button("release-reject", "Reject", false, cx, decide(false)).accessibility_label(label("Reject"))),
        )
}
pub(super) fn optional(s: String) -> Option<String> {
    (!s.is_empty()).then_some(s)
}

impl Ui {
    pub(super) fn pick_project(&mut self, id: Id) {
        self.pickers.remove(&choices::Field::Roles);
        if self.new_project != id {
            self.mentions = Default::default();
        }
        self.comparison = Default::default();
        self.versions = Default::default();
        self.workflows = Default::default();
        self.new_project = id;
        self.memory = Default::default();
        self.remember = false;
        self.criteria.clear();
        self.criterion = None;
        self.required.clear();
        self.questions.clear();
        self.checks.clear();
        self.work.clear();
        self.release = false;
        self.versions.autonomy = None;
        if let Some(p) = self.view.state.projects.get(&id) {
            self.versions.budget = p.token_budget.map(|n| n.to_string()).unwrap_or_default();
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
        self.fields
            .retain(|k, _| k == "description" || k.starts_with("answer"));
    }
    pub(super) fn choose_mode(&mut self, mode: RunMode) {
        if let Some((id, _, _)) = self.review.take()
            && id != LOCAL_PREVIEW
        {
            self.send(Cmd::DiscardReview(id));
        }
        self.workflows.close();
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
        } else if self.view.state.waiting_for_merge(w).is_some() {
            "Queued for integration"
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
        if let Some(owner) = self.view.state.waiting_for_merge(w) {
            info = info.child(hint(
                format!("Waiting for worker #{owner} to finish integration"),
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
        info = info.children(self.base_check(w, cx));
        let place = match &workspace.place {
            Place::Open => format!("Worktree · {}", tree.path.display()),
            Place::Removing => "Removing its worktree".into(),
            Place::Discarding { .. } => "Deleting its changes".into(),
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
        // Opening a version publishes its model before the next render
        // mounts the text inputs. An empty mounted field is still an edit.
        let field_or_seed = |key: &str, seed: &str| {
            if self.fields.contains_key(key) {
                self.val(key, cx)
            } else {
                seed.to_owned()
            }
        };
        let references = self
            .fields
            .contains_key("description")
            .then(|| self.references(cx).unwrap_or_default());
        for (i, job) in work.iter_mut().enumerate() {
            if self.run_mode.read_only() {
                job.scenario = Scenario::Complete;
                job.proposed = None;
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
            if self.fields.contains_key(&format!("agent{i}")) {
                assignment.agent = optional(self.val(&format!("agent{i}"), cx))
                    .filter(|id| Some(id) != worker.agent.as_ref().or(project.agent.as_ref()));
            }
            if self.fields.contains_key(&format!("model{i}")) {
                assignment.model = optional(self.val(&format!("model{i}"), cx))
                    .filter(|id| Some(id) != worker.model.as_ref().or(project.model.as_ref()));
            }
            if self.fields.contains_key(&format!("extra{i}")) {
                assignment.instructions = self.val(&format!("extra{i}"), cx);
            }
            job.scope = if self.run_mode.read_only() {
                vec![]
            } else {
                if self.fields.contains_key(&format!("scope{i}")) {
                    split_scope(&self.val(&format!("scope{i}"), cx))
                } else {
                    job.scope.clone()
                }
            };
            if self.run_mode.read_only() {
                assignment.exclusive.clear();
            } else if self.fields.contains_key(&format!("resources{i}")) {
                let value = self.val(&format!("resources{i}"), cx);
                assignment.exclusive = if value.is_empty() {
                    vec![]
                } else {
                    value.split(',').map(|r| r.trim().to_owned()).collect()
                };
            }
            if self.run_mode.read_only() {
                assignment.planned.clear();
            } else if self.fields.contains_key(&format!("planned{i}")) {
                assignment.planned = split_scope(&self.val(&format!("planned{i}"), cx));
            }
            if let Some(references) = &references {
                assignment.references.clone_from(references);
            }
        }
        Some(Draft {
            saved_version: if self.run_mode == RunMode::Task {
                self.versions.version
            } else {
                None
            },
            workflow: self.workflows.applied.clone(),
            mode: self.run_mode,
            project: self.new_project,
            description: field_or_seed("description", &self.prompt_seed),
            work,
            release: self.release && !self.run_mode.read_only(),
            attempt_limit: if self.run_mode == RunMode::Task {
                optional(field_or_seed("attempt-limit", &self.versions.limit))
                    .map(|n| n.parse().unwrap_or(0))
            } else {
                None
            },
            token_budget: if self.run_mode == RunMode::Task {
                optional(field_or_seed("token-budget", &self.versions.budget))
                    .map(|n| n.parse().unwrap_or(0))
            } else {
                None
            },
            autonomy: (self.versions.autonomy).filter(|_| self.run_mode == RunMode::Task),
            attachments: self.attachments.clone(),
            without: self.memory.without.clone(),
            no_memory: self.memory.off,
            remember: self.remember,
            criteria: if self.run_mode == RunMode::Task {
                self.criteria.clone()
            } else {
                vec![]
            },
            required: self.required.clone(),
            ..Default::default()
        })
    }
    pub(super) fn submit_prompt(&mut self, cx: &mut Ctx) {
        if self.pending_attachments != 0 {
            self.error = Some("Wait for the attachments to finish copying.".into());
            return;
        }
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
    /// Show the changed prompt. Unlike a submit, this never starts Ask or Plan.
    /// Roles that fit the files of a work item better. The user decides.
    fn suggested_roles(&self, cx: &Ctx) -> Option<Div> {
        if self.suggestions.is_empty() {
            return None;
        }
        let mut body = panel(cx).child(heading("Suggested workers"));
        for s in &self.suggestions {
            let Some(item) = self.work.get(s.work) else {
                continue;
            };
            let (work, role) = (s.work, s.role.clone());
            let current = item.assignment.role.clone();
            body = body.child(
                row()
                    .flex_wrap()
                    .child(format!(
                        "{} → {} · found {}",
                        self.item_name(s.work),
                        s.name,
                        s.evidence.display()
                    ))
                    .child(pad())
                    .child(button(
                        format!("use-role-{work}"),
                        format!("Use {}", s.name),
                        false,
                        cx,
                        move |ui, cx| {
                            // The list may have changed since the review.
                            if let Some(item) = ui.work.get_mut(work)
                                && item.assignment.role == current
                            {
                                item.assignment.role = role.clone();
                            }
                            ui.suggestions.clear();
                            ui.review_again(cx);
                        },
                    )),
            );
        }
        Some(body)
    }
    pub(super) fn review_again(&mut self, cx: &mut Ctx) {
        if self.pending_attachments != 0 {
            self.error = Some("Wait for the attachments to finish copying.".into());
            return;
        }
        if let Err(err) = self.references(cx) {
            self.error = Some(format!("{err:#}"));
            return;
        }
        if let Some(draft) = self.task_draft(cx) {
            self.send(Cmd::Preview(draft));
        }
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
            if self.view.state.workers[id].replaced_by.is_some() {
                continue;
            }
            let (text, items) = proposal::split(&self.view.state.workers[id].progress.message);
            outputs.push(text);
            if task.mode == RunMode::Plan && task.proposer() == Some(*id) {
                proposal = items.map(str::to_owned);
            }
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
        let proposed = proposal
            .map(|items| Ok((proposal::parse(&items, &roles)?, proposal::results(&items)?)));
        match proposed {
            Some(Ok((mut work, criteria))) => {
                self.criteria = criteria;
                if let Some(worker) = task.proposer()
                    && !task.roles.is_empty()
                {
                    for (index, job) in work.iter_mut().enumerate() {
                        job.proposed = Some(proposal::Source {
                            plan: task.id,
                            worker,
                            item: index + 1,
                        });
                    }
                }
                self.work = work;
                self.assignments_open = true;
            }
            // The plan itself is still in the prompt.
            Some(Err::<_, anyhow::Error>(err)) => {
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
            if self.review.is_none()
                && check.outcome == Outcome::Failed
                && let Some(report) = &check.context
            {
                list = list.children(self.context_sources(report.item, cx));
            }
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
        let filter = self.filter_field(window, cx);
        let interview = self.interview(window, cx);
        if let Some((id, draft, resolved)) = &self.review {
            let local = *id == LOCAL_PREVIEW;
            let external = resolved.iter().any(|r| r.adapter == CODEX);
            let mut body = col()
                .child(modes)
                .child(heading(if local {
                    format!("{:?} · Local preview · Nothing will be sent", draft.mode)
                } else {
                    format!(
                        "Review {:?} · {}",
                        draft.mode,
                        guidance::execution_label(resolved.iter().map(|r| r.adapter.as_str()))
                    )
                }))
                .child(draft.description.clone())
                .child(self.before_start(draft, resolved, local, cx));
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
                .child(self.readiness(cx))
                .when(draft.mode == RunMode::Task, |body| {
                    body.child(self.comparison.panel(cx))
                })
                .children(self.first_round(draft, resolved, cx))
                .child(hint(self.request_total(draft, resolved), cx).whitespace_normal())
                .children(interview)
                .children(self.reviewed_criteria(draft, cx))
                .children(self.suggested_roles(cx))
                .children(self.smaller_team(draft, cx))
                .children(self.recalled_notes(cx))
                .child(self.check_list(cx));
            let visible = self.filtered_items(draft, cx);
            body = body
                .children(filter)
                .children(self.hidden_items(draft.work.len() - visible.len(), cx));
            for index in visible {
                let (r, job) = (&resolved[index], &draft.work[index]);
                body = body
                    .child(heading(
                        if let Some(provider) =
                            mandoor::providers::Provider::from_adapter(&r.adapter)
                        {
                            format!("{:?} · {}", draft.mode, provider.label())
                        } else if r.adapter == CODEX {
                            format!("{:?} · Codex CLI", draft.mode)
                        } else {
                            {
                                let after: Vec<_> =
                                    job.after.iter().map(|i| self.item_name(*i)).collect();
                                let wait = if after.is_empty() {
                                    "No prerequisites".into()
                                } else {
                                    format!("Waits for {}", after.join(", "))
                                };
                                let scope = if job.scope.is_empty() {
                                    String::new()
                                } else {
                                    format!(" · May change {}", job.scope.join(", "))
                                };
                                let needs = &job.assignment.exclusive;
                                let resources = if needs.is_empty() {
                                    String::new()
                                } else {
                                    format!(" · Exclusive use · {}", needs.join(", "))
                                };
                                let inputs = if job.assignment.planned.is_empty() {
                                    String::new()
                                } else {
                                    let files = job.assignment.planned.join(", ");
                                    format!(" · Planned inputs · {files}")
                                };
                                format!(
                                    "{} · {wait}{scope}{resources}{inputs} · Scenario · {:?}",
                                    self.item_name(index),
                                    job.scenario
                                )
                            }
                        },
                    ))
                    .children(
                        self.needed_for(draft, index)
                            .map(|line| hint(line, cx).whitespace_normal()),
                    )
                    .when_some(self.account_line(r, cx), |p, line| p.child(line))
                    .child(hint(self.request_line(draft, resolved, index), cx).whitespace_normal())
                    .children(self.context_sources(index, cx))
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
                guidance::mode_hint(self.run_mode,&self.val("description",cx)),
                cx,
            ).whitespace_normal())
            .child(self.prompt_field(window, cx))
            .child(self.attachment_row(cx))
            // What holds the start comes first.
            .when(!self.checks.is_empty(), |d| {
                d.child(self.readiness(cx)).children(self.repairs(cx)).children(interview)
            })
            .child(heading("Project"))
            .child(projects)
            .children(self.draft_controls(cx))
            .children(self.workflows(&c,cx))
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
        let nobody = (self.view.coordinator.as_ref())
            .is_some_and(|c| !c.roles.is_empty() && p.enabled_roles(c).is_empty());
        if nobody {
            body = body.child(
                row()
                    .flex_wrap()
                    .child(
                        hint("No worker is on in this project.", cx).text_color(cx.theme().warning),
                    )
                    .child(button(
                        "choose-workers",
                        "Choose workers",
                        true,
                        cx,
                        |ui, cx| ui.leave_for_settings(None, cx),
                    )),
            );
        }
        body = body.child(self.picker(choices::Field::Roles, window, cx));
        if !self.work.is_empty() {
            body = body.child(hint(
                "Deselect a role to remove all its instances. Edit assignments to repeat a role.",
                cx,
            ));
        }
        if !self.run_mode.read_only() {
            let seed = self.versions.limit.clone();
            body=body.child(self.field("attempt-limit","Task attempt limit (optional, 1–100)",&seed,false,window,cx))
                .child(hint("Each start counts once, including retries. At the limit, queued work waits for your approval.",cx).whitespace_normal());
            let seed = self.versions.budget.clone();
            body = body
                .child(self.field(
                    "token-budget",
                    "Token budget (optional, shared by all workers)",
                    &seed,
                    false,
                    window,
                    cx,
                ))
                .child(
                    hint(
                        "A planning limit. Each start reserves its request and an answer until the agent reports its use. Running work always finishes. Only simulated agents support it now.",
                        cx,
                    )
                    .whitespace_normal(),
                );
            body = body.child(self.autonomy_choices(cx));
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
        if let Some(draft) = self.task_draft(cx) {
            body = body.children(self.smaller_team(&draft, cx));
        }
        if self.run_mode == RunMode::Task {
            body = body
                .children(self.order_writers(cx))
                .child(self.criteria_editor(window, cx));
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
                let resources = (!self.run_mode.read_only()).then(|| {
                    self.field(
                        &format!("resources{i}"),
                        "Exclusive resources (optional, such as emulator-1, port-8080)",
                        &job.assignment.exclusive.join(", "),
                        false,
                        window,
                        cx,
                    )
                });
                // Nothing can be created before the first item.
                let planned = (!self.run_mode.read_only() && !job.after.is_empty()).then(|| {
                    self.field(
                        &format!("planned{i}"),
                        "Planned inputs (files that earlier items create, such as docs/api.yaml)",
                        &job.assignment.planned.join(", "),
                        false,
                        window,
                        cx,
                    )
                });
                let edits = job.scenario.edits();
                let focus = self.focus_input.as_ref() == Some(&format!("scenario{i}"));
                if focus {
                    self.focus_input = None
                }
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
                        .when(focus && scenario == job.scenario, |b| {
                            review::focus_group(b, window, cx)
                        })
                        .aria_toggled(choice(scenario == job.scenario)),
                    )
                }
                let account = self
                    .account_choices(super::accounts::Target::Work(i), window, cx)
                    .map(|line| {
                        let focus = self.focus_input.as_ref() == Some(&format!("account{i}"));
                        if focus {
                            self.focus_input = None;
                        }
                        review::reveal(line, focus, &self.editor_scroll)
                    });
                let agent = job
                    .assignment
                    .agent
                    .clone()
                    .or(settings.agent)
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
                                .child(self.model_field(models::Slot::Work(i), &model, window,cx)),
                        )
                        .children(account.filter(|_|self.run_mode.read_only()))
                        .child(self.field(
                            &format!("extra{i}"),
                            "Task-specific instructions",
                            &job.assignment.instructions,
                            true,
                            window,
                            cx,
                        ))
                        .when_some(scope, |d, scope| d.child(scope))
                        .children(resources)
                        .children(planned)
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
                            .child(review::reveal(scenarios,focus,&self.editor_scroll))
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
        let completed = self.view.state.matches(t, Status::Completed);
        if self.view.state.awaiting_release(t) {
            statuses = statuses.child(tag(Status::WaitingApproval, cx));
        }
        for member in &t.workers {
            let w = &self.view.state.workers[member];
            if w.replaced_by.is_some() {
                continue;
            }
            let s = self.view.state.display_status(w);
            if s == Status::Completed && !completed {
                continue;
            }
            if !seen.contains(&s) {
                statuses = statuses.child(tag(s, cx));
                seen.push(s);
            }
        }
        let mut card = panel(cx)
            .child(
                row()
                    .flex_wrap()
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
            .child(t.description.clone());
        if let Page::Tasks(Some(filter @ (Status::WaitingApproval | Status::WaitingInput))) =
            self.page
        {
            card = card.child(self.request_links(t, filter, cx));
        }
        if self.page == Page::Tasks(Some(Status::Running)) {
            let workers = t.workers.iter().map(|id| &self.view.state.workers[id]);
            card = card
                .children(workers.filter_map(|w| kill::off_track(w, cx)))
                .child(row().child(kill::ask((id, None), false, cx)));
        }
        card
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
            let label = if w.progress.request.is_some() || w.needs_consent() {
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
                            .child(tag(self.view.state.display_status(w), cx)),
                    )
                    .when_some(w.backend_session.clone(), |p, session| {
                        p.child(hint(format!("Codex thread · {session}"), cx))
                    })
                    .when_some(self.account_line(&w.config, cx), |p, line| p.child(line))
                    .when_some(self.session_info(worker, cx), |p, line| p.child(line))
                    .child(proposal::split(&w.progress.message).0)
                    .child(actions.child(button(
                        format!("session-{worker}"),
                        label,
                        w.progress.request.is_some() || w.needs_consent(),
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
        if let Some(request) = &self.following
            && let Some((token, draft, configs)) = &self.review
            && let Some(source) = self.view.state.workers.get(&request.worker)
            && let Some(config) = configs.first()
        {
            let changed = !self.view.state.can_follow_up(source)
                || self.view.generation != *token
                || self.follow_up_request(cx).as_ref() != Some(request);
            let mut body = col()
                .child(heading(format!("Review follow-up · {:?} #{id} · {}",task.mode,task.project_name)))
                .child(format!("{} #{} · Account {}", source.config.name, source.id,
                    self.account_name(config.account.as_deref())))
                .child(hint("This sends the original prompt, the earlier answer and your update to a fresh session. The earlier answer stays in the timeline.",cx).whitespace_normal())
                .child(draft.description.clone())
                .child(self.codex_review(cx))
                .child(self.check_list(cx));
            if task.mode == RunMode::Plan && task.proposer() == Some(source.id) {
                body = body.child(
                    hint(format!("Available roles · {}", task.roles.join(", ")), cx)
                        .whitespace_normal(),
                );
            }
            return body
                .child(projects::effective(config, cx))
                .when(changed, |d| {
                    d.child(hint(
                        "This review expired. Return to the editor and review again.",
                        cx,
                    ))
                })
                .child(
                    row()
                        .flex_wrap()
                        .child(button(
                            "edit-follow-up",
                            "Back to edit",
                            false,
                            cx,
                            |ui, _| {
                                if let Some((token, _, _)) = ui.review.take() {
                                    ui.send(Cmd::DiscardReview(token));
                                }
                                ui.following = None;
                            },
                        ))
                        .when(!changed && self.review_ready(), |d| {
                            d.child(button(
                                "send-follow-up",
                                "Send follow-up to Codex",
                                true,
                                cx,
                                |ui, cx| {
                                    if ui.follow_up_request(cx) == ui.following
                                        && ui.following.is_some()
                                    {
                                        ui.start_reviewed();
                                    }
                                },
                            ))
                        }),
                );
        }
        if let Some(worker) = self.switching
            && let Some((token, draft, configs)) = &self.review
            && let Some(w) = self.view.state.workers.get(&worker)
            && let Some(next) = configs.first()
        {
            let changed = !self.view.state.can_switch(w) || self.view.generation != *token;
            return col().child(heading(format!("Review account change · {:?} #{} · {}",task.mode,id,task.project_name)))
                .child(format!("{} #{} · {} → {}",w.config.name,worker,self.account_name(w.config.account.as_deref()),self.account_name(next.account.as_deref())))
                .child(hint("This starts a new attempt with the same instructions. Other workers keep their accounts.",cx))
                .child(draft.description.clone())
                .child(self.codex_review(cx))
                .child(self.check_list(cx))
                .child(projects::effective(next,cx))
                .when(changed,|d|d.child(hint("The task changed. Return to task details and check its status.",cx)))
                .child(row().child(button("back-account","Back",false,cx, |ui,_|{
                    if let Some((id,_,_))=ui.review.take(){ui.send(Cmd::DiscardReview(id));}
                    ui.switching=None;
                })).when(!changed && self.review_ready(),|d|d.child(button("launch-account","Switch & send to Codex",true,cx,|ui,_|ui.start_reviewed()))));
        }
        if let Some(inspected) = self.inspected_event(&task, window, cx) {
            return inspected;
        }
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
        let after_kill = self.after_kill(&task, window, cx);
        let steering = self.steering_panel(id, window, cx);
        let summary = self.view.state.session_summary(&task);
        let criteria = self.task_criteria(&task, &summary, window, cx);
        let replan = self.replan_panel(&task, window, cx);
        let killable = |id| self.view.state.workers[id].can_kill();
        if task.workers.iter().any(killable) {
            line = line.child(kill::ask((id, None), false, cx));
        }
        let mut list = col()
            .child(line)
            .children(self.kill_panel((id, None), cx))
            .children(after_kill)
            .child(
                row()
                    .flex_wrap()
                    .children(steer::controls(&self.view.state, (id, None), cx))
                    .children(self.replan_button(&task, cx))
                    .children(self.compare_button(&task, cx))
                    .children(self.intents_button(&task, cx)),
            )
            .children(self.intents_panel(&task, cx))
            .children(self.result_card(&task, cx))
            .child(self.session_panel(&task, &summary, cx))
            .children(steering)
            .children(replan)
            .children(criteria)
            .children(self.updates(&task, cx))
            .child(task.description.clone())
            .when_some(task.saved_version, |list, version| {
                list.child(hint(format!("Started from saved draft #{version}"), cx))
            })
            .when_some(self.timeline_summary(&task), |list, text| list.child(text))
            .children(self.attached(&task.attachments, cx));
        if let Some(limit) = task.attempt_limit {
            let id = task.id;
            let mut usage = row()
                .flex_wrap()
                .child(format!("Worker attempts · {} of {limit}", task.attempts));
            if self.view.state.awaiting_attempt(&task) {
                usage = usage.child(tag(Status::WaitingApproval, cx)).child(button(
                    format!("approve-attempt-{id}"),
                    format!("Approve one more attempt · raise to {}", limit + 1),
                    false,
                    cx,
                    move |ui, _| ui.send(Cmd::ApproveAttempt { task: id, limit }),
                ));
            }
            list = list.child(usage);
        }
        list = list
            .children(self.task_autonomy(&task, cx))
            .children(self.repeated_failures(&task, cx))
            .children(self.task_tokens(&task, cx));
        if self.view.state.awaiting_release(&task) {
            match self.view.state.candidate(&task) {
                Ok(candidate) => {
                    list = list.child(release_panel(&task, &self.view.state, candidate, cx))
                }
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
            let failed = task
                .workers
                .iter()
                .map(|id| &self.view.state.workers[id])
                .filter(|w| {
                    w.replaced_by.is_none()
                        && w.review.is_some()
                        && matches!(w.status(), Status::Failed | Status::Cancelled)
                })
                .map(|w| format!("{} #{}", w.config.name, w.id))
                .collect::<Vec<_>>();
            list = if failed.is_empty() {
                list.child(hint("Ends with your release decision.", cx))
            } else {
                list.child(
                    hint(
                        format!(
                            "Release blocked · Retry these checks after inspection · {}",
                            failed.join(", ")
                        ),
                        cx,
                    )
                    .text_color(cx.theme().warning)
                    .whitespace_normal(),
                )
            };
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
        if self.view.state.matches(&task, Status::Completed)
            && self.view.state.projects.contains_key(&task.project)
        {
            let (project, id) = (task.project, task.id);
            list = list.child(
                row()
                    .child(button(
                        "remember",
                        "Remember a decision",
                        false,
                        cx,
                        move |ui, _| ui.open_memory(project, Some(id)),
                    ))
                    .child(hint(
                        "Saves a private note for later prompts in this project",
                        cx,
                    )),
            );
        }
        if self.view.state.projects.contains_key(&task.project)
            && mandoor::memory::draft(&self.view.state, &task).is_some()
        {
            let id = task.id;
            list = list.child(
                row()
                    .child(button(
                        "draft-note",
                        "Draft a note from the result",
                        false,
                        cx,
                        move |ui, _| ui.draft_note(id),
                    ))
                    .child(hint("Nothing is saved until you confirm it", cx)),
            );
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
                    } else if self.view.state.awaiting_release(&task) {
                        "Waiting for your release decision."
                    } else if task.decision.as_ref().is_some_and(|d| !d.approved) {
                        "Release rejected. This branch is preserved for review."
                    } else if summary.remaining.is_empty() {
                        "Review the outstanding checks before release."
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
        let arrived = self.timeline.arrived();
        let timeline = self.timeline_panel(&task, cx);
        let timeline = review::reveal(timeline, arrived.is_some(), &self.task_scroll);
        if let Some(focus) = arrived {
            window.defer(cx, move |w, cx| focus.focus(w, cx));
        }
        let mut workers = task.workers;
        let multiple = workers.len() > 1;
        workers.sort_by_key(|id| {
            let worker = &self.view.state.workers[id];
            if Some(*id) == self.selected_worker {
                0
            } else if worker.replaced_by.is_some() {
                4
            } else if matches!(
                self.view.state.display_status(worker),
                Status::WaitingApproval | Status::WaitingInput
            ) {
                1
            } else if worker.visible() {
                2
            } else {
                3
            }
        });
        for worker in workers {
            list = list.child(self.worker_card(worker, multiple, window, cx));
        }
        list.child(timeline)
    }

    pub(super) fn worker_card(
        &mut self,
        worker: Id,
        multiple: bool,
        window: &mut Window,
        cx: &mut Ctx,
    ) -> Div {
        let w = self.view.state.workers[&worker].clone();
        let waiting = self.view.state.waits_for(&w);
        let queued_behind = w.status() == Status::Queued && !waiting.is_empty();
        let mut card = panel(cx)
            .when(self.selected_worker == Some(worker), |d| {
                d.border_color(tone(self.view.state.display_status(&w), cx))
            })
            .child(
                row()
                    .flex_wrap()
                    .child(heading(format!("{}  #{}", w.config.name, w.id)).whitespace_normal())
                    .child(hint(
                        format!(
                            "{} / {}   ·   Session {}",
                            w.config.agent, w.config.model, w.session
                        ),
                        cx,
                    ))
                    .child(pad())
                    .child(kill::status(&self.view.state, &w, cx)),
            )
            .when_some(self.account_line(&w.config, cx), |p, line| p.child(line))
            .when_some(self.switch_options(&w, cx), |p, line| p.child(line))
            .when_some(self.session_info(worker, cx), |p, line| p.child(line))
            .when(!queued_behind && w.progress.request.is_none(), |card| {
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
            card = card.child(if let Some(blocker) = self.view.state.blocker(&w) {
                hint(
                    format!(
                        "Held by {} #{}. Retry that work or cancel this worker.",
                        blocker.config.name, blocker.id
                    ),
                    cx,
                )
                .text_color(cx.theme().warning)
            } else {
                hint(format!("Waits for {names}"), cx)
            });
        }
        if let Some(check) = &w.review {
            let label = if w.done() {
                "Verified combined commit"
            } else if check.submitted.is_some() {
                "Result pending Git verification"
            } else {
                "Assigned combined commit"
            };
            card = card.child(hint(format!("{label} · {}", short(&check.commit)), cx));
        }
        if let Some(next) = w.replaced_by {
            card = card.child(hint(format!("Replaced by #{next}"), cx));
        }
        if let Some(old) = self.view.state.updates_left_behind(&w) {
            card = card.child(missed_updates(old, w.id, cx));
        }
        if let Some(point) = &w.checkpoint {
            let steps = point.steps.len();
            card = card.child(hint(
                format!(
                    "Continued from {} #{} after {steps} finished step(s) · Commit {}",
                    point.agent,
                    point.source,
                    short(&point.commit)
                ),
                cx,
            ));
        }
        if self.view.state.can_recheck(&w) {
            card = card.child(button(
                format!("recheck-{worker}"),
                "Check latest revision",
                true,
                cx,
                move |ui, _| ui.send(Cmd::Retry(worker)),
            ));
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
            if self.view.state.can_hand_off(&w) {
                actions = actions.child(self.handoff_toggle(worker, cx));
            }
            card = card.child(actions);
            if open {
                card = card.child(self.role_choices(&w, cx));
            }
            card = card.children(self.handoff_panel(&w, cx));
        }
        if let Some(line) = self.workspace_info(&w, cx) {
            card = card.child(line);
        }
        if !w.exclusive().is_empty() {
            let status = if w.reserves_resources() {
                "Reserved"
            } else if w.status() == Status::Queued {
                "Needs"
            } else {
                "Released"
            };
            card = card.child(
                hint(format!("{status} · {}", w.exclusive().join(", ")), cx).whitespace_normal(),
            );
        }
        for input in &w.inputs {
            card = card.child(
                hint(
                    format!(
                        "Input · {} from #{} · checked by #{}",
                        input.id, input.producer, input.verifier
                    ),
                    cx,
                )
                .whitespace_normal(),
            );
        }
        let received = self.view.state.handoffs(&w);
        if !received.is_empty() {
            let from: Vec<_> = received
                .iter()
                .map(|w| format!("{} #{}", w.config.name, w.id))
                .collect();
            card = card.child(hint(format!("Handoffs · {}", from.join(", ")), cx));
        }
        let mut controls = row().flex_wrap();
        if self.view.state.can_follow_up(&w) {
            controls = controls.child(steer::follow_up_button(&w, cx));
        } else if w.config.can().follow_up && w.replaced_by.is_none() && !w.status().terminal() {
            card = card.child(hint("Live input is unavailable. Follow up in a fresh session once the answer is complete.",cx).whitespace_normal());
        }
        if w.status().terminal() {
            let project = w.project;
            controls = controls.child(button(
                format!("later-from-{worker}"),
                "Save for later",
                false,
                cx,
                move |ui, _| ui.open_follow_ups(project, Some(worker)),
            ));
        }
        if multiple && w.can_cancel() {
            let session = w.session;
            controls = controls.child(button(
                format!("cancel-worker-{worker}"),
                "Cancel worker",
                false,
                cx,
                move |ui, _| ui.send(Cmd::CancelWorker { worker, session }),
            ));
        }
        if multiple {
            let target = (w.task, Some(worker));
            controls = controls.children(steer::controls(&self.view.state, target, cx));
        }
        if (multiple || w.killed.is_some() || !w.off_track.is_empty()) && w.can_kill() {
            let target = (w.task, Some(worker));
            controls = controls.child(kill::ask(target, w.killed.is_some(), cx));
            card = card
                .children(kill::off_track(&w, cx))
                .child(controls)
                .children(self.kill_panel(target, cx));
        } else {
            card = card.child(controls);
        }
        if self.view.state.display_status(&w) == Status::Failed && !w.progress.acknowledged {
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
            card = card.child(row().child(button(
                format!("resume{worker}"),
                "Resume simulation",
                false,
                cx,
                move |v, _| v.send(Cmd::Resume(worker)),
            )));
        }
        if let Some(request) = &w.progress.request {
            card = card.child(self.request_controls(&w, request, window, cx));
        }
        card
    }
}
