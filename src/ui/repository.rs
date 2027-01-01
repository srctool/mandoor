use super::*;
use mandoor::checkout;

impl Ui {
    pub(super) fn fetch_coordinator(&mut self, cx: &mut Ctx) {
        if self.fetching {
            return;
        }
        let url = self.val("repository", cx);
        self.notice = None;
        self.error = checkout::check_url(&url).err().map(|e| e.to_string());
        if self.error.is_some() {
            return;
        }
        self.fetching = true;
        let paths = self.paths.clone();
        cx.spawn(async move |this, cx| {
            let address = url.clone();
            // The runtime keeps serving workers while Git uses the network.
            let result = cx
                .background_spawn(async move { checkout::fetch(&paths, &address) })
                .await;
            let _ = this.update(cx, |ui, cx| {
                ui.fetching = false;
                // Leaving Settings or editing the address withdraws the request.
                if ui.page == Page::Settings && ui.val("repository", cx) == url {
                    match result {
                        Ok(path) if ui.view.selection.as_ref() == Some(&path) => {
                            ui.notice = Some("Already using the latest commit.".into())
                        }
                        Ok(path) => ui.send(Cmd::SelectGit { url, path }),
                        Err(err) => ui.error = Some(format!("{err:#}")),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn repository_settings(&mut self, window: &mut Window, cx: &mut Ctx) -> Div {
        let current = self.view.repository.clone();
        let card = panel(cx)
            .child(heading("Git repository"))
            .child(hint(
                "Mandoor copies the default branch to this computer and uses it only after validation. It never commits or pushes. Updates happen only when you fetch.",
                cx,
            ))
            .child(self.field(
                "repository",
                "Address (https, ssh or file)",
                current.as_deref().unwrap_or(STARTER),
                false,
                window,
                cx,
            ));
        let action = if self.fetching {
            row().child(hint("Fetching and validating…", cx))
        } else {
            row().child(button(
                "fetch-coordinator",
                if current.is_some() {
                    "Fetch latest"
                } else {
                    "Fetch & use"
                },
                false,
                cx,
                Ui::fetch_coordinator,
            ))
        };
        card.child(action.when_some(self.notice.clone(), |line, text| line.child(hint(text, cx))))
    }
}
