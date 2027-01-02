//! Opt-in, local diagnostics. A saved path does not enable dispatch.
use super::*;
use mandoor::providers::{Installation, Provider};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Default)]
pub(super) struct Checks {
    pending: HashMap<Provider, Arc<AtomicBool>>,
    reports: HashMap<Provider, (Installation, String)>,
}

impl Checks {
    #[cfg(debug_assertions)]
    pub(super) fn confirmed(&self, provider: Provider) -> bool {
        self.reports
            .get(&provider)
            .is_some_and(|(_, msg)| msg.starts_with("CLI reports signed in."))
    }
    fn cancel(&mut self, provider: Provider) {
        if let Some(flag) = self.pending.remove(&provider) {
            flag.store(true, Ordering::Relaxed);
        }
    }

    pub fn clear(&mut self) {
        for provider in Provider::ALL {
            self.cancel(provider);
        }
        self.reports.clear();
    }
}

impl Drop for Checks {
    fn drop(&mut self) {
        self.clear();
    }
}

impl Ui {
    fn installation(&self, provider: Provider, cx: &App) -> Installation {
        let id = provider.id();
        Installation {
            path: self.val(&format!("{id}-cli"), cx).into(),
            model: tasks::optional(self.val(&format!("{id}-model"), cx)),
            provider: tasks::optional(self.val(&format!("{id}-provider"), cx)),
        }
    }

    fn probe_provider(&mut self, provider: Provider, auth: bool, cx: &mut Ctx) {
        let install = self.installation(provider, cx);
        if self.provider_checks.pending.contains_key(&provider)
            || (auth && self.view.provider_clis.get(&provider) != Some(&install))
        {
            return;
        }
        let flag = Arc::new(AtomicBool::default());
        self.provider_checks.pending.insert(provider, flag.clone());
        self.provider_checks.reports.remove(&provider);
        let input = install.clone();
        cx.spawn(async move |this, cx| {
            let cancelled = flag.clone();
            let result: Result<String> = cx.background_spawn(async move {
                if auth {
                    return Ok(if provider.signed_in_until(&input, &cancelled)? {
                        "CLI reports signed in. Model access untested."
                    } else {
                        "Signed out. Sign in through the CLI and check again."
                    }.to_owned());
                }
                let version = provider.inspect_until(&input, &cancelled)?;
                Ok(format!("Version {version} · Required options found. Sign-in and model access untested."))
            }).await;
            let _ = this.update(cx, |ui, cx| {
                if !ui.provider_checks.pending.get(&provider).is_some_and(|active| Arc::ptr_eq(active, &flag)) {
                    return;
                }
                ui.provider_checks.pending.remove(&provider);
                if ui.page == Page::Settings && ui.installation(provider, cx) == install {
                    let message = match result {
                        Ok(msg) => {
                            if !auth {
                                ui.send(Cmd::ConfigureProvider(provider, Some(install.clone())));
                            }
                            msg
                        }
                        Err(error) => format!("Check failed · {error:#}"),
                    };
                    ui.provider_checks.reports.insert(provider, (install, message));
                }
                cx.notify();
            });
        }).detach();
    }

    pub(super) fn provider_settings(
        &mut self,
        provider: Provider,
        window: &mut Window,
        cx: &mut Ctx,
    ) -> Div {
        let id = provider.id();
        let name = provider.label();
        let stored = self.view.provider_clis.get(&provider).cloned();
        let mut card = panel(cx).mt_2()
            .child(row().flex_wrap().child(heading(name))
                .child(hint(if stored.is_some() { "Setup saved · Runs disabled" } else { "Setup only · Runs disabled" },cx)))
            .child(hint(provider.run_limit(), cx).whitespace_normal())
            .child(hint("Check & save runs version and help commands on a trusted executable. Sign-in is a separate CLI check. Neither sends a task.", cx).whitespace_normal());
        if self.view.coordinator.is_none() {
            return card.child(hint("Select a coordinator first.", cx));
        }
        let initial = stored.clone().unwrap_or_else(|| Installation {
            path: provider.suggestion().unwrap_or_default(),
            ..Default::default()
        });
        card = card.child(self.field(
            &format!("{id}-cli"),
            &format!("{name} executable"),
            &initial.path.display().to_string(),
            false,
            window,
            cx,
        ));
        let mut details = row();
        if provider == Provider::Hermes {
            details = details.child(self.field(
                "hermes-provider",
                "Provider ID for sign-in check",
                initial.provider.as_deref().unwrap_or_default(),
                false,
                window,
                cx,
            ));
        }
        details = details.child(self.field(
            &format!("{id}-model"),
            "Preferred model ID (optional)",
            initial.model.as_deref().unwrap_or_default(),
            false,
            window,
            cx,
        ));
        card = card.child(details);
        let value = self.installation(provider, cx);
        if let Some((input, message)) = self.provider_checks.reports.get(&provider)
            && *input == value
        {
            card = card.child(hint(message.clone(), cx).whitespace_normal());
        }
        if self.provider_checks.pending.contains_key(&provider) {
            return card.child(
                row().child(hint(format!("Checking {name}…"), cx)).child(
                    button(
                        format!("cancel-check-{id}"),
                        "Cancel check",
                        false,
                        cx,
                        move |ui, cx| {
                            ui.provider_checks.cancel(provider);
                            cx.notify();
                        },
                    )
                    .accessibility_label(format!("Cancel {name} check")),
                ),
            );
        }
        let mut actions = row().flex_wrap().child(
            button(
                format!("check-{id}"),
                "Check & save",
                false,
                cx,
                move |ui, cx| ui.probe_provider(provider, false, cx),
            )
            .accessibility_label(format!("Check and save {name} setup")),
        );
        if stored.as_ref() == Some(&value)
            && (provider != Provider::Hermes || value.provider.is_some())
        {
            actions = actions.child(
                button(
                    format!("auth-{id}"),
                    "Check sign-in",
                    false,
                    cx,
                    move |ui, cx| ui.probe_provider(provider, true, cx),
                )
                .accessibility_label(format!("Check {name} sign-in")),
            );
        }
        if stored.is_some() {
            actions = actions.child(
                button(
                    format!("forget-{id}"),
                    "Forget setup",
                    false,
                    cx,
                    move |ui, _| {
                        ui.provider_checks.reports.remove(&provider);
                        ui.send(Cmd::ConfigureProvider(provider, None));
                    },
                )
                .accessibility_label(format!("Forget {name} setup")),
            );
        }
        card.child(actions)
    }
}
