use super::*;
use mandoor::updates::{self as releases, Update};

#[derive(Default)]
pub(super) struct Updates {
    checking: bool,
    checked: bool,
    offer: Option<Update>,
    later: bool,
    error: Option<String>,
    pub(super) installing: Option<&'static str>,
}

impl Updates {
    pub(super) fn highlight(&self) -> bool {
        self.offer.is_some() && !self.later
    }

    fn finish(&mut self, result: Result<Option<Update>>) {
        self.checking = false;
        match result {
            Ok(offer) => {
                self.checked = true;
                self.offer = offer;
                self.error = None;
                self.later = false;
            }
            Err(err) => self.error = Some(format!("Could not check GitHub Releases. {err}")),
        }
    }
}

impl Ui {
    pub(super) fn check_updates(&mut self, cx: &mut Ctx) {
        self.start_check(cx, releases::check);
    }

    pub(super) fn smoke_check(&mut self, cx: &mut Ctx) {
        self.start_check(cx, || {
            Ok(Some(Update {
                tag: "v99.0.0".to_string(),
                notes: "Local smoke fixture. No download.".to_string(),
                asset: releases::package_name().replace(releases::INSTALLED, "99.0.0"),
                size: 1,
                digest: None,
            }))
        });
    }

    fn start_check(&mut self, cx: &mut Ctx, check: fn() -> Result<Option<Update>>) {
        if self.updates.checking || self.updates.installing.is_some() {
            return;
        }
        self.updates.checking = true;
        self.updates.error = None;
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { check() }).await;
            let _ = this.update(cx, |ui, cx| {
                ui.updates.finish(result);
                cx.notify();
            });
        })
        .detach();
    }

    #[cfg(target_os = "macos")]
    fn update_now(&mut self, cx: &mut Ctx) {
        if self.updates.checking
            || self.updates.installing.is_some()
            || !self.connected
            || self.pending
            || self.command.is_some()
            || !self.view.state.idle()
        {
            return;
        }
        let Some(offer) = self.updates.offer.clone() else {
            return;
        };
        self.updates.error = None;
        self.updates.installing = Some("Verifying installed app…");
        let (tx, rx) = async_channel::unbounded();
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move {
                releases::install(&Paths::for_user()?, &offer, |message| {
                    let _ = tx.try_send(message);
                })
            });
            while let Ok(stage) = rx.recv().await {
                let _ = this.update(cx, |ui, cx| {
                    ui.updates.installing = Some(stage);
                    cx.notify();
                });
            }
            match result.await {
                Ok(()) => cx.update(|cx| cx.quit()),
                Err(err) => {
                    let _ = this.update(cx, |ui, cx| {
                        ui.updates.installing = None;
                        ui.updates.error = Some(format!("Update stopped. {err:#}"));
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    pub(super) fn update_panel(&self, cx: &Ctx) -> Div {
        let state = &self.updates;
        let title = row()
            .child(heading("Updates"))
            .child(hint(format!("Installed v{}", releases::INSTALLED), cx))
            .child(pad());
        let panel = panel(cx).mt_3();
        if let Some(stage) = state.installing {
            return panel.child(title).child(stage);
        }
        if state.checking {
            return panel
                .child(title)
                .child(hint("Checking GitHub Releases…", cx));
        }
        let mut panel = panel.child(title.child(button(
            "check-release",
            if state.error.is_some() {
                "Retry"
            } else {
                "Check for Updates"
            },
            false,
            cx,
            |ui, cx| ui.check_updates(cx),
        )));
        if let Some(message) = &state.error {
            panel = panel.child(div().text_color(cx.theme().danger).child(message.clone()));
        }
        let Some(offer) = &state.offer else {
            if state.checked && state.error.is_none() {
                panel = panel.child(hint(
                    "Up to date. No newer compatible release was found.",
                    cx,
                ));
            }
            return panel;
        };
        panel = panel
            .child(heading(format!("{} {} available", NAME, offer.tag)))
            .child(hint(offer.asset.clone(), cx));
        let idle =
            self.connected && !self.pending && self.command.is_none() && self.view.state.idle();
        let mut actions = row();
        if !idle {
            panel = panel.child(hint(if self.connected {
                "Installation deferred. Finish or cancel all outstanding work, including pending requests."
            } else {"Connect to the runtime before installing."},cx));
        }
        #[cfg(target_os = "macos")]
        match releases::install_support(offer) {
            Ok(()) if idle => {
                actions = actions.child(button(
                    "install-release",
                    "Update Now",
                    true,
                    cx,
                    |ui, cx| ui.update_now(cx),
                ))
            }
            Ok(()) => {}
            Err(err) => panel = panel.child(hint(err.to_string(), cx)),
        }
        #[cfg(not(target_os = "macos"))]
        {
            panel = panel.child(hint(
                "In-app installation is unavailable on this platform.",
                cx,
            ));
        }
        let url = format!(
            "https://github.com/srctool/mandoor/releases/tag/{}",
            offer.tag
        );
        actions = actions.child(button(
            "release-page",
            "View release",
            false,
            cx,
            move |_, cx| cx.open_url(&url),
        ));
        if state.later {
            actions = actions.child(hint("Deferred", cx));
        } else {
            actions = actions.child(button("release-later", "Later", false, cx, |ui, _| {
                ui.updates.later = true
            }));
        }
        panel.child(actions).child(hint(
            if offer.notes.is_empty() {
                "No release notes.".into()
            } else {
                offer.notes.clone()
            },
            cx,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{Update, Updates};
    #[test]
    fn later_keeps_the_offer_and_retry_clears_offline_errors() {
        let mut state = Updates::default();
        state.finish(Err(anyhow::anyhow!("offline")));
        assert!(state.error.is_some() && !state.checked);
        let offer = Update {
            tag: "v1.10.0".into(),
            notes: "Notes".into(),
            asset: "fixture.zip".into(),
            size: 1,
            digest: None,
        };
        state.finish(Ok(Some(offer.clone())));
        assert!(state.highlight() && state.error.is_none());
        state.later = true;
        assert!(!state.highlight());
        assert_eq!(state.offer, Some(offer));
        assert!(state.installing.is_none());
        state.finish(Ok(None));
        assert!(state.checked && state.offer.is_none());
    }
}
