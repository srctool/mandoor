use super::*;
use mandoor::accounts::{self, Account, DEFAULT};

#[derive(Clone, Copy, Debug)]
pub(super) enum Target {
    Project,
    Role,
    Work(usize),
}

impl Ui {
    pub(super) fn account_name(&self, id: Option<&str>) -> String {
        accounts::label(&self.view.codex_accounts, id)
    }
    pub(super) fn account_line(&self, config: &Resolved, cx: &Ctx) -> Option<Div> {
        (config.adapter == CODEX).then(|| {
            hint(
                format!(
                    "Codex account · {} · {}",
                    self.account_name(config.account.as_deref()),
                    config.sources.account.label()
                ),
                cx,
            )
        })
    }

    pub(super) fn select_account(&mut self, target: Target, key: Option<String>) {
        match target {
            Target::Project => self.edit.account = key,
            Target::Role => self.role_draft.account = key,
            Target::Work(i) => {
                if let Some(job) = self.work.get_mut(i) {
                    job.assignment.account = key
                }
            }
        }
        self.checks.clear();
    }

    pub(super) fn account_choices(
        &self,
        target: Target,
        window: &mut Window,
        cx: &mut Ctx,
    ) -> Option<Div> {
        let (selected, inherited) = match target {
            Target::Project => (self.edit.account.as_deref(), None),
            Target::Role => (
                self.role_draft.account.as_deref(),
                self.edit.account.clone(),
            ),
            Target::Work(i) => {
                let job = &self.work.get(i)?.assignment;
                let p = self.view.state.projects.get(&self.new_project)?;
                let from_role = self
                    .view
                    .coordinator
                    .as_ref()
                    .and_then(|c| p.role(c, &job.role).ok())
                    .and_then(|(_, w)| w.account);
                (
                    job.account.as_deref(),
                    from_role.or_else(|| p.account.clone()),
                )
            }
        };
        if self.view.codex_accounts.is_empty() && selected.is_none() && inherited.is_none() {
            return None;
        }
        let mut options = vec![];
        if matches!(target, Target::Project) {
            options.push((None, "CLI default".to_string()));
        } else {
            options.push((
                None,
                format!("Inherit · {}", self.account_name(inherited.as_deref())),
            ));
            if inherited.is_some() || selected == Some(DEFAULT) {
                options.push((Some(DEFAULT.into()), "CLI default".into()));
            }
        }
        options.extend(
            self.view
                .codex_accounts
                .iter()
                .map(|a| (Some(a.id()), a.label.clone())),
        );
        let focus = matches!(target,Target::Work(i) if self.focus_input.as_ref()==Some(&format!("account{i}")));
        let mut controls = row().flex_wrap();
        let mut found = false;
        for (i, (id, label)) in options.into_iter().enumerate() {
            let active = id.as_deref() == selected;
            found |= active;
            controls = controls.child(
                button(
                    format!("account-{target:?}-{i}"),
                    label,
                    active,
                    cx,
                    move |ui, _| ui.select_account(target, id.clone()),
                )
                .when(focus && i == 0, |b| review::focus_group(b, window, cx))
                .aria_toggled(choice(active)),
            );
        }
        Some(
            col()
                .gap_1()
                .child(hint("Account for Codex assignments", cx))
                .child(controls)
                .when(!found, |p| {
                    p.child(
                        hint("Selected profile is missing. Choose another account.", cx)
                            .text_color(cx.theme().warning),
                    )
                }),
        )
    }

    pub(super) fn check_profile(&mut self, account: Option<Account>, cx: &mut Ctx) {
        let Some(cli) = self.view.codex_cli.clone() else {
            return;
        };
        let key = account.as_ref().map(Account::id);
        self.account_status.insert(key.clone(), "Checking…");
        cx.spawn(async move |this, cx| {
            let exe = cli.clone();
            let ok = cx
                .background_spawn(async move {
                    mandoor::codex::inspect_account(&exe, account.as_ref()).is_ok()
                })
                .await;
            let _ = this.update(cx, |ui, cx| {
                if ui.view.codex_cli.as_ref() == Some(&cli) {
                    ui.account_status.insert(
                        key,
                        if ok {
                            "Signed in"
                        } else {
                            "Check login or profile"
                        },
                    );
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(super) fn add_profile(&mut self, cx: &mut Ctx) {
        match Account::new(
            &self.val("account-label", cx),
            std::path::Path::new(&self.val("account-home", cx)),
        ) {
            Ok(profile) => self.send(Cmd::AddAccount(profile)),
            Err(err) => self.error = Some(format!("{err:#}")),
        }
    }
    pub(super) fn accounts_panel(&mut self, window: &mut Window, cx: &mut Ctx) -> Div {
        let mut card=col().child(heading("Codex accounts"))
            .child(hint("Use a separate, signed-in CODEX_HOME folder for each profile. Sign in through the CLI. Mandoor stores only a label and folder here.",cx));
        for (i, profile) in std::iter::once(None)
            .chain(self.view.codex_accounts.iter().cloned().map(Some))
            .enumerate()
        {
            let key = profile.as_ref().map(Account::id);
            let status = self
                .account_status
                .get(&key)
                .copied()
                .unwrap_or("Not checked");
            let blocked = self
                .view
                .state
                .workers
                .values()
                .any(|w| w.quota_blocked() && w.config.account == key);
            let quota = if blocked {
                "Quota exhausted on a pending run"
            } else {
                "Quota unknown"
            };
            let mut actions = row()
                .flex_wrap()
                .child(heading(self.account_name(key.as_deref())))
                .child(hint(format!("{status} · {quota}"), cx))
                .child(pad());
            if self.view.codex_cli.is_none() && profile.is_some() && !self.probing {
                actions = actions.child(button(
                    format!("enable-account-{i}"),
                    "Check & enable CLI",
                    false,
                    cx,
                    move |ui, cx| ui.check_codex(profile.clone(), cx),
                ));
            } else if self.view.codex_cli.is_some() && status != "Checking…" {
                actions = actions.child(button(
                    format!("check-account-{i}"),
                    "Check sign-in",
                    false,
                    cx,
                    move |ui, cx| ui.check_profile(profile.clone(), cx),
                ));
            }
            if let Some(id) = key {
                actions = actions.child(button(
                    format!("remove-account-{i}"),
                    "Remove",
                    false,
                    cx,
                    move |ui, _| ui.send(Cmd::RemoveAccount(id.clone())),
                ));
            }
            card = card.child(actions);
        }
        card.child(
            row()
                .child(self.field("account-label", "Local label", "", false, window, cx))
                .child(self.field(
                    "account-home",
                    "Existing Codex home (absolute path)",
                    "",
                    false,
                    window,
                    cx,
                )),
        )
        .child(
            row()
                .child(button(
                    "add-account",
                    "Add account",
                    false,
                    cx,
                    Ui::add_profile,
                ))
                .child(hint("Remove only forgets the profile in this app.", cx)),
        )
    }
    pub(super) fn switch_options(&self, w: &Worker, cx: &Ctx) -> Option<Div> {
        if !self.view.state.can_switch(w) {
            return None;
        }
        let worker = w.id;
        let mut actions = row().flex_wrap();
        for (i, key) in std::iter::once(None)
            .chain(self.view.codex_accounts.iter().map(|a| Some(a.id())))
            .enumerate()
        {
            if key == w.config.account {
                continue;
            }
            actions = actions.child(button(
                format!("review-account-{worker}-{i}"),
                format!("Review with {}", self.account_name(key.as_deref())),
                false,
                cx,
                move |ui, _| {
                    ui.send(Cmd::ReviewAccount {
                        worker,
                        account: key.clone(),
                    })
                },
            ));
        }
        actions = actions.child(goto("Manage accounts", Page::Settings, cx));
        Some(actions)
    }
}
