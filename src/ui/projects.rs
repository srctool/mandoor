use super::choices::Field as ChoiceField;
use super::{tasks::optional, *};
use gpui::component::switch::Switch;

fn policy(value: Policy, role: bool, cx: &Ctx) -> Div {
    let mut controls = row().flex_wrap().child(hint("Write policy", cx));
    for mode in [Policy::Allow, Policy::Ask, Policy::Deny] {
        let title = match mode {
            Policy::Allow => "Inherit",
            Policy::Ask => "Require approval",
            Policy::Deny => "Deny",
        };
        controls = controls.child(
            button(
                format!("mode{role}-{mode:?}"),
                title,
                mode == value,
                cx,
                move |ui, _| {
                    if role {
                        ui.role_draft.writes = mode
                    } else {
                        ui.edit.writes = mode
                    }
                },
            )
            .aria_toggled(choice(mode == value)),
        )
    }
    controls
}
pub(super) fn history_error(error: &str, cx: &App) -> Div {
    div()
        .text_size(px(12.))
        .text_color(cx.theme().warning)
        .child(format!(
            "Task history needs attention. Mandoor will retry. {error}"
        ))
}
pub(super) fn effective(r: &Resolved, cx: &Ctx) -> Div {
    let caps = r.can();
    let features = |available: bool| {
        caps.features()
            .into_iter()
            .filter_map(|(name, on)| (available == on).then_some(name))
            .collect::<Vec<_>>()
            .join(" · ")
    };
    let mut panel = panel(cx)
        .child(heading(format!("{}  ·  {}", r.name, r.role)))
        .when(!r.parents.is_empty(), |d| {
            d.child(hint(
                format!("Specialization   {} → {}", r.parents.join(" → "), r.name),
                cx,
            ))
        })
        .when(!r.platforms.is_empty(), |d| {
            d.child(hint(
                format!("Target platforms   {}", r.platforms.join(" · ")),
                cx,
            ))
        })
        .child(format!(
            "Agent  {} ({})   ·   Model  {} ({})",
            r.agent,
            r.sources.agent.label(),
            r.model,
            r.sources.model.label()
        ))
        .child(format!(
            "Write policy  {}   ·   {}",
            r.writes.label(),
            r.sources.writes.label()
        ));
    let local = mandoor::providers::Provider::from_adapter(&r.adapter);
    if r.adapter == MOCK {
        panel = panel
            .child(hint(
                "Mock only simulates write operations. Project files stay unchanged.",
                cx,
            ))
            .child(hint(format!("Supported   {}", features(true)), cx));
    } else if r.adapter == CODEX {
        panel = panel
            .child(hint(
                "Codex CLI · Ask and Plan enforce read-only access. Task is unavailable.",
                cx,
            ))
            .child(hint(format!("Supported   {}", features(true)), cx));
    } else if let Some(provider) = local {
        panel = panel.child(hint(
            format!(
                "{} · Ask and Plan context preview only. Execution is disabled.",
                provider.label()
            ),
            cx,
        ));
    } else {
        panel = panel.child(div().text_color(cx.theme().danger).child(format!(
            "Adapter {} is unavailable. Launch blocked.",
            r.adapter
        )));
    }
    if local.is_none()
        && let Err(e) = caps.verify_policy(r.writes)
    {
        panel = panel.child(div().text_color(cx.theme().danger).child(e.to_string()));
    }
    panel
        .child(hint(format!("Unavailable   {}", features(false)), cx))
        .child(heading("Resolved instructions and references"))
        .child(hint(r.context_usage(), cx))
        .child(div().text_size(px(12.)).child(r.context.clone()))
}
impl Ui {
    pub(super) fn projects(&self, cx: &Ctx) -> Div {
        let mut list = col().child(row().child(goto("Add Project", Page::Project(0), cx)));
        if self.view.state.projects.is_empty() {
            list = list.child(hint(
                "Register a working directory to customize workers and start tasks.",
                cx,
            ));
        }
        for p in self.view.state.projects.values() {
            let (slots, queued) = self.view.state.usage(p.id);
            let missing = self
                .view
                .coordinator
                .as_ref()
                .map_or(0, |c| p.missing(c).len());
            list = list.child(
                panel(cx)
                    .child(
                        row()
                            .child(heading(p.name.clone()))
                            .child(pad())
                            .child(hint(
                                format!("{slots}/{} slots  ·  {queued} queued", p.limit()),
                                cx,
                            ))
                            .child(button(format!("memory-{}", p.id), "Memory", false, cx, {
                                let id = p.id;
                                move |ui, _| ui.open_memory(id, None)
                            }))
                            .child(button(
                                format!("follow-ups-{}", p.id),
                                "Follow-ups",
                                false,
                                cx,
                                {
                                    let id = p.id;
                                    move |ui, _| ui.open_follow_ups(id, None)
                                },
                            ))
                            .child(goto("Edit", Page::Project(p.id), cx)),
                    )
                    .child(hint(p.root.display().to_string(), cx))
                    .child(button(
                        format!("check-project-{}", p.id),
                        "Check project",
                        false,
                        cx,
                        {
                            let id = p.id;
                            move |ui, cx| {
                                ui.go(Page::Project(id));
                                ui.inspect_project(cx);
                            }
                        },
                    ))
                    .when_some(self.history.get(&p.id), |card, error| {
                        card.child(history_error(error, cx))
                    })
                    .when(missing > 0, |card| {
                        card.child(
                            div()
                                .text_size(px(12.))
                                .text_color(cx.theme().warning)
                                .child(format!(
                                    "{missing} setting(s) refer to missing workers or agents"
                                )),
                        )
                    }),
            );
        }
        list
    }
    fn project_inputs(&self, cx: &App) -> Result<Project> {
        let mut p = self.edit.clone();
        p.name = self.val("name", cx);
        p.root = self.val("root", cx).into();
        p.context = self.val("context", cx);
        p.max_workers = optional(self.val("max", cx))
            .map(|s| s.parse::<u16>())
            .transpose()
            .context("Max Workers must be a positive integer")?;
        ensure!(p.limit() > 0, "Max Workers must be positive");
        p.mock_reply_timeout_seconds = optional(self.val("mock-timeout", cx))
            .map(|s| s.parse())
            .transpose()
            .context("Enter a positive number of seconds or leave the simulation timeout blank")?;
        p.agent = optional(self.val("agent", cx));
        p.model = optional(self.val("model", cx));
        p.token_budget = optional(self.val("default-tokens", cx))
            .map(|s| s.parse())
            .transpose()
            .context("Enter the token budget as a positive number or leave it blank")?;
        mandoor::budget::check(p.token_budget)?;
        p.history = optional(self.val("history", cx)).map(Into::into);
        p.check = optional(self.val("check", cx));
        p.history_commit &= p.history.is_some();
        Ok(p)
    }
    pub(super) fn start_role(&mut self, id: String, settings: WorkerSettings) {
        self.remove_role = None;
        let local = id.strip_prefix("local:");
        self.role_special = local
            .and_then(|key| self.edit.local.get(key))
            .map(|role| role.special.clone())
            .unwrap_or_default();
        self.role = Some(id);
        self.role_draft = settings;
        self.role_name = None;
        self.pickers.remove(&ChoiceField::WorkerFiles);
        self.fields.retain(|k, _| !k.starts_with("role-"));
        self.error = None;
    }
    pub(super) fn apply_role(&self, cx: &App) -> Result<(Project, String)> {
        let mut p = self.project_inputs(cx)?;
        let mut id = self.role.clone().context("Select a worker")?;
        let mut settings = self.role_draft.clone();
        settings.instructions = self.val("role-context", cx);
        settings.agent = optional(self.val("role-agent", cx));
        settings.model = optional(self.val("role-model", cx));
        if id.is_empty() {
            let key = self.val("role-key", cx);
            ensure!(
                valid_id(&key) && !p.local.contains_key(&key),
                "Choose a unique local ID with lowercase letters, digits, hyphens or underscores"
            );
            id = format!("local:{key}");
        }
        if let Some(key) = id.strip_prefix("local:") {
            let name = self.val("role-name", cx);
            ensure!(!name.is_empty(), "Enter a role name");
            let special = Specialization {
                requires: self.role_special.requires,
                parent: optional(self.val("role-parent", cx)),
                files: self
                    .val("role-files", cx)
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(Into::into)
                    .collect(),
            };
            p.local.insert(
                key.into(),
                LocalRole {
                    name,
                    special,
                    settings,
                },
            );
            p.lineage(
                self.view
                    .coordinator
                    .as_ref()
                    .unwrap_or(&Coordinator::default()),
                &id,
            )?;
        } else {
            p.overrides.insert(id.clone(), settings);
        }
        Ok((p, id))
    }
    fn role_editor(&mut self, id: String, window: &mut Window, cx: &mut Ctx) -> Div {
        let c = self.view.coordinator.clone().unwrap_or_default();
        let local = id.is_empty() || id.starts_with("local:");
        let name = self
            .edit
            .role(&c, &id)
            .map(|(r, _)| r.name)
            .unwrap_or_default();
        let draft = self.role_draft.clone();
        let mut form = col().gap_3().child(heading(if id.is_empty() {
            "Add local worker".to_owned()
        } else {
            format!("Customize {name}")
        }));
        if id.is_empty() {
            form = form.child(self.field(
                "role-key",
                "Local ID (e.g. accessibility-reviewer)",
                "",
                false,
                window,
                cx,
            ));
        }
        if local {
            let special = self.role_special.clone();
            let files: Vec<_> = special
                .files
                .iter()
                .map(|f| f.display().to_string())
                .collect();
            form = form
                .child(self.field(
                    "role-name",
                    "Name",
                    self.role_name.clone().as_deref().unwrap_or(&name),
                    false,
                    window,
                    cx,
                ))
                .child(
                    row()
                        .child(self.field(
                            "role-parent",
                            "Specializes worker ID · blank keeps it standalone",
                            special.parent.as_deref().unwrap_or_default(),
                            false,
                            window,
                            cx,
                        ))
                        .child(self.field(
                            "role-files",
                            "Suggest it for folders with (e.g. project.godot)",
                            &files.join(", "),
                            false,
                            window,
                            cx,
                        )),
                );
        }
        form = form
            .child(self.field(
                "role-context",
                "Additional instructions for this project",
                &draft.instructions,
                true,
                window,
                cx,
            ))
            .child(self.picker(ChoiceField::WorkerFiles, window, cx))
            .child(
                row()
                    .child(self.field(
                        "role-agent",
                        "Agent ID · blank inherits project",
                        draft.agent.as_deref().unwrap_or_default(),
                        false,
                        window,
                        cx,
                    ))
                    .child(self.model_field(
                        models::Slot::Worker,
                        draft.model.as_deref().unwrap_or_default(),
                        window,
                        cx,
                    )),
            )
            .when_some(
                self.account_choices(super::accounts::Target::Role, window, cx),
                |d, choices| d.child(choices),
            )
            .child(policy(draft.writes, true, cx))
            .child(
                row()
                    .child(button("discard-role", "Back", false, cx, |ui, _| {
                        ui.role = None;
                        ui.error = None;
                    }))
                    .child(button(
                        "apply",
                        "Apply to project draft",
                        true,
                        cx,
                        |ui, cx| match ui.apply_role(cx) {
                            Ok((p, _)) => {
                                ui.edit = p;
                                ui.role = None;
                                ui.error = None;
                            }
                            Err(err) => ui.error = Some(format!("{err:#}")),
                        },
                    )),
            );
        form = form.children(self.role_history(&id, cx));
        let preview = self.apply_role(cx).and_then(|(mut p, key)| {
            p.validate()?;
            p.resolve(
                &c,
                &Assignment {
                    role: key,
                    ..Default::default()
                },
            )
        });
        let change = (self.apply_role(cx))
            .map(|(next, key)| self.edit.role_change(&next, &c, &key))
            .unwrap_or_default();
        if !change.is_empty() {
            form = form.child(
                panel(cx)
                    .child(heading("What this changes"))
                    .children(change.into_iter().map(|(label, text)| {
                        row()
                            .items_start()
                            .child(hint(label, cx).w(px(150.)).flex_shrink_0())
                            .child(div().flex_1().min_w_0().whitespace_normal().child(text))
                    }))
                    .child(hint("Work that already started keeps its settings.", cx)),
            );
        }
        form = form.child(heading("Effective configuration"));
        match preview {
            Ok(r) => form.child(effective(&r.with_local_model(&self.view.provider_clis), cx)),
            Err(err) => form.child(hint(format!("Preview unavailable: {err:#}"), cx)),
        }
    }
    /// Who can work here, and who would fit. The user turns each one on.
    fn staffing(&self, p: &Project, c: &Coordinator, cx: &Ctx) -> Div {
        let ids = p.role_ids(c);
        let on = p.enabled_roles(c).len();
        let report = self.inspection.report.as_deref();
        // What is typed now counts, before the project is saved.
        let typed = Project {
            name: self.val("name", cx),
            context: self.val("context", cx),
            ..p.clone()
        };
        let fits = typed.fitting_roles(c, report);
        let note = |text: &'static str| hint(text, cx).whitespace_normal();
        let mut body = panel(cx)
            .child(heading("Workers"))
            .child(format!("{on} of {} workers are on", ids.len()))
            .when(on == 0, |d| {
                d.child(
                    note("A task needs at least one worker. Turn on the ones you need.")
                        .text_color(cx.theme().warning),
                )
            })
            .child(note(
                "Workers that the coordinator adds later stay off until you turn them on.",
            ));
        if fits.is_empty() && on == 0 {
            body = body.child(note(
                "Describe the project under Project context, or check the project, to get suggestions.",
            ));
        }
        if !fits.is_empty() {
            body = body.child("Suggested for this project");
        }
        for fit in fits {
            let role = fit.role.clone();
            body = body.child(
                row()
                    .flex_wrap()
                    .child(button(
                        format!("staff-{}", fit.role),
                        format!("Turn on {}", fit.name),
                        false,
                        cx,
                        move |ui, _| ui.edit.enable(&role, true),
                    ))
                    .child(hint(fit.reason, cx).whitespace_normal()),
            );
        }
        body
    }
    pub(super) fn project_form(&mut self, window: &mut Window, cx: &mut Ctx) -> Div {
        if let Some(role) = self.role.clone() {
            return self.role_editor(role, window, cx);
        }
        let mut p = self.edit.clone();
        let c = self.view.coordinator.clone().unwrap_or_default();
        let (used, queued) = self.view.state.usage(p.id);
        let mut form = col()
            .gap_3()
            .child(
                row()
                    .child(self.field("name", "Project name", &p.name, false, window, cx))
                    .child(self.field(
                        "max",
                        "Max Workers · blank inherits 4",
                        &p.max_workers.map(|n| n.to_string()).unwrap_or_default(),
                        false,
                        window,
                        cx,
                    )),
            )
            .child(self.field(
                "root",
                "Working directory (absolute path)",
                &p.root.display().to_string(),
                false,
                window,
                cx,
            ))
            .child(self.inspection_panel(&p,&c,cx))
            .child(
                row()
                    .child(self.field(
                        "agent",
                        "Default agent ID",
                        p.agent.as_deref().unwrap_or(MOCK),
                        false,
                        window,
                        cx,
                    ))
                    .child(self.model_field(models::Slot::Project, p.model.as_deref().unwrap_or_default(), window,cx)),
            )
            .when_some(self.account_choices(super::accounts::Target::Project,window,cx), |d,choices|d.child(choices))
            .child(self.field("context", "Project context", &p.context, true, window, cx))
            .child(self.staffing(&p, &c, cx))
            .child(self.picker(ChoiceField::SharedFiles, window, cx))
            .child(self.picker(ChoiceField::Platforms, window, cx))
            .child(policy(p.writes, false, cx))
            .child(super::autonomy::limit(p.autonomy, cx))
            .child(self.field(
                "mock-timeout",
                "Simulation reply timeout · seconds, blank waits indefinitely",
                &p.mock_reply_timeout_seconds.map(|n| n.to_string()).unwrap_or_default(),
                false,
                window,
                cx,
            ))
            .child(hint("Applies to new mock tasks. An unanswered request fails only that worker and never grants approval.", cx))
            .child(self.field(
                "default-tokens",
                "Default token budget for new tasks (optional)",
                &p.token_budget.map(|n| n.to_string()).unwrap_or_default(),
                false,
                window,
                cx,
            ))
            .child(self.field(
                "check",
                "Check after each merge (optional, such as cargo test)",
                p.check.as_deref().unwrap_or_default(),
                false,
                window,
                cx,
            ))
            .child(hint(
                "Runs in Mandoor's combined worktree with your account's access whenever work is merged, for up to 10 minutes. Work that does not pass is left out until you retry it.",
                cx,
            ))
            .child(self.field(
                "history",
                "Task history folder · blank keeps history in Mandoor only",
                &p.history.as_ref().map(|dir| dir.display().to_string()).unwrap_or_default(),
                false,
                window,
                cx,
            ))
            .child(hint(
                "Saves the project name, workers, outcomes, times and timeline for new tasks. Prompts, replies and worker messages stay local. Use a folder outside your projects and the coordinator. Mandoor never uploads it.",
                cx,
            ))
            .when(!self.val("history", cx).is_empty(), |form| {
                let on = p.history_commit;
                form.child(
                    row()
                        .child(
                            Switch::new("history-commit")
                                .checked(on)
                                .tab_stop(true)
                                .label(if on {
                                    "Commit summaries · On"
                                } else {
                                    "Commit summaries · Off"
                                })
                                .accessibility_label("Commit summaries to the folder's Git repository")
                                .on_change(cx.listener(|ui, on: &bool, _, cx| {
                                    ui.edit.history_commit = *on;
                                    cx.notify();
                                })),
                        )
                        .child(hint(
                            "Uses your Git identity in the folder's own repository. Hooks and signing are skipped. Nothing is pushed.",
                            cx,
                        )),
                )
            })
            .when_some(self.history.get(&p.id), |form, error| {
                form.child(history_error(error, cx))
            });
        let limit = self.project_inputs(cx).map_or(p.limit(), |p| p.limit());
        form = form.child(hint(
            format!(
                "{used}/{limit} slots  ·  {queued} queued{}",
                if used > limit as usize {
                    "  ·  Running workers will finish before further starts"
                } else {
                    ""
                }
            ),
            cx,
        ));
        form = form.child(
            row()
                .child(heading("Workers & Capabilities"))
                .child(pad())
                .child(button("add-local", "Add Worker", false, cx, |v, _| {
                    v.start_role(String::new(), WorkerSettings::default())
                })),
        );
        p.agent = optional(self.val("agent", cx));
        p.model = optional(self.val("model", cx));
        if c.policy.writes != Policy::Allow {
            form=form.child(hint(format!("Coordinator write policy · {}. Project and worker rules can only restrict it further.",c.policy.writes.label()),cx));
        }
        if self.view.coordinator.is_some() {
            // Include the unsaved agent field so the notice clears while editing.
            let missing = p.missing(&c);
            if !missing.is_empty() {
                form = form.child(missing_panel(&missing, cx).child(hint(
                    "Deselect missing defaults, choose another agent, or use Duplicate to keep a customized worker as a local role.",
                    cx,
                )));
            }
        }
        form = form
            .child(self.field("find-worker", "Find a worker", "", false, window, cx))
            .child(self.picker(ChoiceField::Defaults, window, cx));
        let wanted = self.val("find-worker", cx).trim().to_lowercase();
        let mut ids = p.role_ids(&c);
        ids.extend(p.overrides.keys().cloned());
        ids.extend(p.defaults.iter().cloned());
        for id in ids {
            let (role, w) = p.role(&c, &id).unwrap_or_else(|_| {
                (
                    mandoor::config::Role {
                        name: format!("Missing {id}"),
                        ..Default::default()
                    },
                    WorkerSettings::default(),
                )
            });
            if !format!("{} {id}", role.name)
                .to_lowercase()
                .contains(&wanted)
            {
                continue;
            }
            let local = id.starts_with("local:");
            let source = if local {
                "Local"
            } else if p.overrides.contains_key(&id) {
                "Customized"
            } else {
                "Inherited"
            };
            let agent = w.agent.as_deref().or(p.agent.as_deref()).unwrap_or(MOCK);
            let model = w
                .model
                .as_deref()
                .or(p.model.as_deref())
                .or_else(|| c.agents.get(agent).and_then(|a| a.model.as_deref()))
                .unwrap_or(if agent == MOCK {
                    "simulation"
                } else {
                    "default"
                });
            let broader = p.lineage(&c, &id).unwrap_or_default();
            let broader: Vec<_> = broader
                .iter()
                .filter(|other| **other != id)
                .filter_map(|id| p.role(&c, id).ok())
                .map(|(r, _)| r.name)
                .collect();
            let info = if broader.is_empty() {
                format!("{source} · {agent} / {model}")
            } else {
                format!("{} → · {source} · {agent} / {model}", broader.join(" → "))
            };
            let accessible = format!("{} · {id}", role.name);
            let mut line = row()
                .flex_wrap()
                .child(
                    col()
                        .gap_0()
                        .child(heading(role.name))
                        .child(hint(info, cx)),
                )
                .child(pad());
            let key = id.clone();
            line = line.child(
                Switch::new(SharedString::from(format!("enabled-{id}")))
                    .checked(!w.disabled)
                    .tab_stop(true)
                    .label(if w.disabled {
                        "Worker enabled · Off"
                    } else {
                        "Worker enabled · On"
                    })
                    .accessibility_label(format!("Worker enabled for {accessible}"))
                    .on_change(cx.listener(move |ui, enabled: &bool, _, cx| {
                        ui.edit.enable(&key, *enabled);
                        cx.notify();
                    })),
            );
            if w.disabled {
                line = line.child(hint("Enable to set as default", cx));
            } else if p.defaults.contains(&id) {
                line = line.child(hint("Default", cx));
            }
            let key = id.clone();
            let settings = w.clone();
            line = line.child(button(
                format!("edit-{id}"),
                "Customize",
                false,
                cx,
                move |ui, _| ui.start_role(key.clone(), settings.clone()),
            ));
            let parent = id.clone();
            line = line.child(button(
                format!("specialize-{id}"),
                "Add specialization",
                false,
                cx,
                move |ui, _| {
                    ui.start_role(String::new(), WorkerSettings::default());
                    ui.role_special.parent = Some(parent.clone());
                },
            ));
            // An independent copy keeps what the original inherited so far.
            let copy = p.flattened(&c, &id).unwrap_or(w);
            line = line.child(button(
                format!("copy-{id}"),
                "Duplicate",
                false,
                cx,
                move |ui, _| ui.start_role(String::new(), copy.clone()),
            ));
            if source != "Inherited" {
                let key = id.clone();
                line = line.child(button(
                    format!("reset-{id}"),
                    if local {
                        "Remove"
                    } else {
                        "Reset to inherited"
                    },
                    false,
                    cx,
                    move |ui, _| {
                        if local {
                            ui.remove_role = Some(key.clone());
                        } else {
                            ui.edit.overrides.remove(&key);
                        }
                    },
                ));
            }
            form = form.child(line);
            if self.remove_role.as_deref() == Some(&id)
                && let Some(local_id) = id.strip_prefix("local:")
            {
                let key = local_id.to_owned();
                let active = self
                    .view
                    .state
                    .workers
                    .values()
                    .filter(|w| w.project == p.id && w.config.role == id && !w.status().terminal())
                    .map(|w| format!("#{}", w.id))
                    .collect::<Vec<_>>();
                let default_count = p.defaults.iter().filter(|r| **r == id).count();
                let active = if active.is_empty() {
                    "None".to_owned()
                } else {
                    active.join(", ")
                };
                let children: Vec<_> = p
                    .descendants(&c, &id)
                    .iter()
                    .filter_map(|id| p.role(&c, id).ok())
                    .map(|(r, _)| r.name)
                    .collect();
                form=form.child(panel(cx)
                    .child(heading(format!("Remove {key} from this project?")))
                    .when(!children.is_empty(), |d| {
                        d.child(
                            hint(
                                format!("These workers build on it and cannot start until you give them another broader worker · {}", children.join(", ")),
                                cx,
                            )
                            .text_color(cx.theme().warning),
                        )
                    })
                    .child(format!("{default_count} default assignments will be removed. Sessions keeping their original settings · {active}"))
                    .child(row().child(button("keep-role","Keep worker",false,cx,|ui,_|ui.remove_role=None))
                        .child(button("remove-role","Remove from draft",true,cx,move |ui,_|{
                            ui.edit.local.remove(&key);
                            ui.edit.defaults.retain(|r|r!=&id);
                            ui.remove_role=None;
                        }))));
            }
        }
        let mut actions = row()
            .child(goto(
                if self.suspended.is_some() {
                    "Discard and return to task"
                } else {
                    "Discard"
                },
                Page::Projects,
                cx,
            ))
            .child(button(
                "save",
                if self.suspended.is_some() {
                    "Save and return to task"
                } else {
                    "Save project"
                },
                true,
                cx,
                |ui, cx| match ui.project_inputs(cx) {
                    Ok(p) => ui.send(Cmd::Save(p)),
                    Err(err) => ui.error = Some(format!("{err:#}")),
                },
            ));
        if p.id != 0 && self.suspended.is_none() {
            actions=actions.child(pad()).child(button("remove","Unregister project",false,cx,move|ui,_|{
            if ui.error.as_deref()==Some("Click Unregister project again to remove settings, Project Memory and private drafts. Project files stay on disk."){ui.send(Cmd::Remove(p.id))}
            else{ui.error=Some("Click Unregister project again to remove settings, Project Memory and private drafts. Project files stay on disk.".into())}
        }));
        }
        form.child(actions)
    }
}

#[cfg(test)]
mod tests {
    use super::{LocalRole, Project};

    #[test]
    fn disabling_a_worker_clears_only_its_default_and_keeps_settings() {
        let mut p = Project {
            defaults: vec!["qa".into(), "local:qa".into()],
            ..Default::default()
        };
        p.local.insert("qa".into(), LocalRole::default());
        p.overrides.entry("qa".into()).or_default().instructions = "Keep".into();
        p.enable("qa", false);
        assert_eq!(p.defaults, ["local:qa"]);
        assert!(p.overrides["qa"].disabled);
        assert!(!p.local["qa"].settings.disabled);
        p.enable("local:qa", false);
        let mut saved: Project = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
        assert!(saved.local["qa"].settings.disabled);
        saved.enable("qa", true);
        assert!(!saved.overrides["qa"].disabled);
        assert_eq!(saved.overrides["qa"].instructions, "Keep");
        assert!(saved.defaults.is_empty());
    }
}
