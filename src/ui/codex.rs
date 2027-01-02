use super::*;
use std::path::PathBuf;

fn suggestion() -> Option<PathBuf> {
    let home = std::env::home_dir()?;
    [
        home.join(".local/bin")
            .join(format!("codex{}", std::env::consts::EXE_SUFFIX)),
        PathBuf::from("/opt/homebrew/bin/codex"),
        PathBuf::from("/usr/local/bin/codex"),
        PathBuf::from("/usr/bin/codex"),
    ]
    .into_iter()
    .find(|path| path.is_absolute() && path.is_file())
}

impl Ui {
    pub(super) fn check_codex(
        &mut self,
        profile: Option<mandoor::accounts::Account>,
        cx: &mut Ctx,
    ) {
        if self.probing {
            return;
        }
        let path = PathBuf::from(self.val("codex-cli", cx));
        self.probing = true;
        self.error = None;
        cx.spawn(async move |this, cx| {
            let exe = path.clone();
            let result = cx
                .background_spawn(
                    async move { mandoor::codex::inspect_account(&exe, profile.as_ref()) },
                )
                .await;
            let _ = this.update(cx, |ui, cx| {
                ui.probing = false;
                if ui.page == Page::Settings
                    && std::path::Path::new(&ui.val("codex-cli", cx)) == path
                {
                    match result {
                        Ok(()) => ui.send(Cmd::ConfigureCodex(Some(path))),
                        Err(err) => ui.error = Some(format!("Codex check failed. {err:#}")),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn codex_settings(&mut self, window: &mut Window, cx: &mut Ctx) -> Div {
        let configured = self.view.codex_cli.clone();
        let mut card=panel(cx).mt_2()
            .child(row().child(heading("Codex CLI")).child(hint(if configured.is_some() {"Enabled · Ask and Plan only"} else {"Off"},cx)))
            .child(hint("Use a trusted executable. Checking runs its version and login commands. Credentials stay in the CLI.",cx));
        if self.view.coordinator.is_none() {
            return card.child(hint("Select a coordinator first.", cx));
        }
        let initial = configured.clone().or_else(suggestion).unwrap_or_default();
        card = card.child(self.field(
            "codex-cli",
            "Machine-local executable",
            &initial.display().to_string(),
            false,
            window,
            cx,
        ));
        let mut actions = row();
        if self.probing {
            actions = actions.child(hint("Checking CLI and login…", cx));
        } else {
            actions = actions.child(button(
                "enable-codex",
                "Check & enable",
                false,
                cx,
                |ui, cx| ui.check_codex(None, cx),
            ));
            if configured.is_some() {
                actions = actions.child(button("disable-codex", "Disable", false, cx, |ui, _| {
                    ui.send(Cmd::ConfigureCodex(None))
                }));
            }
        }
        card.child(actions).child(hint("Use agent ID codex. The prompt and resolved instructions, including reference text, are sent only after review. Model access is checked by the provider at execution.",cx)).child(self.accounts_panel(window,cx))
    }
}

#[derive(Default)]
pub(super) enum Preflight {
    #[default]
    None,
    Checking,
    Ready(Id),
    Blocked,
}

impl Ui {
    pub(super) fn verify_review(&mut self, cx: &mut Ctx) {
        self.preflight = Preflight::None;
        let Some((id, _, resolved)) = &self.review else {
            return;
        };
        if !resolved.iter().any(|r| r.adapter == CODEX) {
            return;
        }
        let id = *id;
        let Some(cli) = self.view.codex_cli.clone() else {
            self.signed_in(id, Err(anyhow::anyhow!("Enable Codex CLI in Settings.")));
            return;
        };
        self.preflight = Preflight::Checking;
        let keys: std::collections::BTreeSet<_> = resolved
            .iter()
            .filter(|r| r.adapter == CODEX)
            .map(|r| r.account.clone())
            .collect();
        let accounts = self.view.codex_accounts.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    for key in keys {
                        let account = mandoor::accounts::find(&accounts, key.as_deref())?;
                        mandoor::codex::inspect_account(&cli, account).with_context(|| {
                            format!(
                                "Check sign-in for {}",
                                mandoor::accounts::label(&accounts, key.as_deref())
                            )
                        })?;
                    }
                    Ok(())
                })
                .await;
            let _ = this.update(cx, |ui, cx| {
                if ui.review.as_ref().is_some_and(|review| review.0 == id) {
                    ui.signed_in(id, result);
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn signed_in(&mut self, id: Id, result: Result<()>) {
        let (outcome, reason) = match result {
            Ok(()) => {
                self.preflight = Preflight::Ready(id);
                (
                    Outcome::Passed,
                    "Local CLI options and login verified".into(),
                )
            }
            Err(err) => {
                self.preflight = Preflight::Blocked;
                (Outcome::Failed, format!("{err:#}"))
            }
        };
        if let Some(check) = self.checks.iter_mut().find(|c| c.name == SIGN_IN) {
            check.outcome = outcome;
            check.reason = reason;
        }
    }
    pub(super) fn review_ready(&self) -> bool {
        self.review.as_ref().is_some_and(|(id, _, resolved)| {
            *id != LOCAL_PREVIEW
                && (!resolved.iter().any(|r| r.adapter == CODEX)
                    || matches!(self.preflight,Preflight::Ready(token) if *id==token))
        })
    }
    pub(super) fn codex_review(&self, cx: &Ctx) -> Div {
        let card=panel(cx).child(heading("Read-only · external model"))
            .child("Codex receives the prompt, project name and resolved context below for each Codex worker. A plan also receives the project's role IDs. Review references for sensitive text. This can consume model quota.")
            .child(hint("Runs in a temporary read-only workspace. No interactive replies or automatic retries.",cx));
        match &self.preflight {
            Preflight::None | Preflight::Checking => {
                card.child(hint("Checking executable and sign-in…", cx))
            }
            Preflight::Ready(_) => card,
            Preflight::Blocked => card.child(
                row()
                    .flex_wrap()
                    .when(self.page == Page::New, |d| {
                        d.child(Self::provider_link(mandoor::preflight::Repair::Codex, cx))
                    })
                    .child(button(
                        "verify-codex",
                        "Check sign-in again",
                        false,
                        cx,
                        Ui::verify_review,
                    )),
            ),
        }
    }
}
