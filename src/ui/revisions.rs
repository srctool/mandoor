//! Earlier versions of the role that is open in the project settings.
use super::*;
use mandoor::revisions::{Line, Revision, compare, differences};

#[derive(Default)]
pub(super) struct Revisions {
    role: Option<(Id, String)>,
    list: Vec<Revision>,
    open: Option<Id>,
    rules: bool,
}

impl Revisions {
    #[cfg(debug_assertions)]
    pub(super) fn ids(&self) -> Vec<Id> {
        self.list.iter().map(|old| old.id).collect()
    }
}

impl Ui {
    pub(super) fn receive_revisions(&mut self, cmd: &Cmd, list: Vec<Revision>, failed: bool) {
        if let Cmd::RoleHistory(project, role) = cmd
            && !failed
        {
            self.revisions = Revisions {
                role: Some((*project, role.clone())),
                list,
                open: None,
                rules: false,
            };
        }
    }
    /// The saved fields return to the form. Saving the project adds a version.
    fn restore_role(&mut self, role: String, old: &Revision) {
        self.start_role(role, old.role.settings.clone());
        self.role_special = old.role.special.clone();
        self.role_name = Some(old.role.name.clone()).filter(|name| !name.is_empty());
        self.notice = Some(format!(
            "Version #{} is in the editor. Apply it and save the project to use it.",
            old.id
        ));
    }
    pub(super) fn role_history(&self, role: &str, cx: &Ctx) -> Option<Div> {
        let project = self.edit.id;
        if project == 0 || role.is_empty() {
            return None;
        }
        let key = (project, role.to_owned());
        if self.revisions.role.as_ref() != Some(&key) {
            return Some(
                row()
                    .child(button(
                        "role-history",
                        "Show earlier versions",
                        false,
                        cx,
                        move |ui, _| ui.send(Cmd::RoleHistory(key.0, key.1.clone())),
                    ))
                    .child(hint("From the saved project settings on this computer", cx)),
            );
        }
        let mut list = col().gap_2().child(heading("Earlier versions"));
        if self.revisions.list.is_empty() {
            return Some(list.child(hint("This role has no saved changes in this project.", cx)));
        }
        for old in &self.revisions.list {
            let id = old.id;
            let open = self.revisions.open == Some(id);
            let (name, copy) = (role.to_owned(), old.clone());
            list = list.child(
                row()
                    .flex_wrap()
                    .child(
                        hint(
                            format!(
                                "#{id} · {} · {}",
                                timeline::moment(old.at),
                                if old.added {
                                    "You added it".into()
                                } else {
                                    format!("You changed: {}", old.changed.join(", "))
                                }
                            ),
                            cx,
                        )
                        .whitespace_normal(),
                    )
                    .child(
                        button(
                            format!("compare-role-{id}"),
                            "Compare with editor",
                            open,
                            cx,
                            move |ui, _| ui.revisions.open = (!open).then_some(id),
                        )
                        .aria_toggled(choice(open)),
                    )
                    .child(button(
                        format!("restore-role-{id}"),
                        "Restore as draft",
                        false,
                        cx,
                        move |ui, _| ui.restore_role(name.clone(), &copy),
                    )),
            );
            if open {
                list = list.child(self.role_difference(role, old, cx));
            }
        }
        Some(list)
    }
    fn role_difference(&self, role: &str, old: &Revision, cx: &Ctx) -> Div {
        let body = panel(cx);
        let note = |text: String| hint(text, cx).whitespace_normal();
        let warn = |text: String| note(text).text_color(cx.theme().warning);
        // The form can be incomplete while the user types.
        let (mut project, now) = match self.apply_role(cx) {
            Ok((project, id)) => {
                let now = mandoor::revisions::read(&project, &id).unwrap_or_default();
                (project, now)
            }
            Err(err) => return body.child(warn(format!("Complete the editor first: {err:#}"))),
        };
        let fields = differences(&old.role, &now);
        let mut body = body.child(note(if fields.is_empty() {
            "Same as the editor.".into()
        } else {
            format!("Different from the editor: {}.", fields.join(", "))
        }));
        if old.role.settings.instructions != now.settings.instructions {
            body = body.child(note(
                "Instructions of this project. − only in this version, + only in the editor."
                    .into(),
            ));
            for (line, text) in compare(&old.role.settings.instructions, &now.settings.instructions)
            {
                let (mark, color) = match line {
                    Line::Same => (" ", cx.theme().muted_foreground),
                    Line::Removed => ("−", cx.theme().danger),
                    Line::Added => ("+", cx.theme().success),
                };
                let text = format!("{mark} {text}");
                body = body.child(div().text_color(color).whitespace_normal().child(text));
            }
        }
        // The same sample assignment for both, with the local resolver only.
        let c = self.view.coordinator.clone().unwrap_or_default();
        let sample = |project: &Project| {
            let mut project = project.clone();
            project.validate()?;
            project.resolve(
                &c,
                &Assignment {
                    role: role.into(),
                    ..Default::default()
                },
            )
        };
        let edited = sample(&project);
        let inherited = |project: &Project| {
            mandoor::revisions::inherited(project, &c, role).unwrap_or_default()
        };
        let rules_now = inherited(&project);
        let users: Vec<_> = (project.role_ids(&c).into_iter())
            .filter(|id| id != role)
            .filter(|id| (project.lineage(&c, id)).is_ok_and(|path| path.iter().any(|p| p == role)))
            .collect();
        match role.strip_prefix("local:") {
            Some(key) => drop(project.local.insert(key.into(), old.role.clone())),
            None => drop((project.overrides).insert(role.into(), old.role.settings.clone())),
        }
        for (label, result) in [("This version", sample(&project)), ("The editor", edited)] {
            body = body.child(match result {
                Ok(r) => note(format!(
                    "{label} today · {} · Agent {} · Model {} · {}",
                    if r.parents.is_empty() {
                        "Standalone".into()
                    } else {
                        format!("Inherits from {}", r.parents.join(" → "))
                    },
                    r.agent,
                    r.model,
                    r.writes.label()
                )),
                Err(err) => warn(format!("{label} cannot be used today: {err:#}")),
            });
        }
        let rules_then = inherited(&project);
        body = body.child(
            row().child(
                button(
                    format!("inherited-{}", old.id),
                    if self.revisions.rules {
                        "Hide inherited rules"
                    } else {
                        "Show inherited rules"
                    },
                    self.revisions.rules,
                    cx,
                    |ui, _| ui.revisions.rules = !ui.revisions.rules,
                )
                .aria_toggled(choice(self.revisions.rules)),
            ),
        );
        if self.revisions.rules {
            let same = rules_then == rules_now;
            let groups = [
                (
                    if same {
                        "Inherited by both"
                    } else {
                        "Inherited by this version"
                    },
                    rules_then,
                ),
                (
                    "Inherited by the editor",
                    if same { vec![] } else { rules_now },
                ),
            ];
            for (n, (title, rules)) in groups.into_iter().enumerate() {
                if n == 1 && same {
                    continue;
                }
                let empty = rules.is_empty();
                body = body
                    .child(note(format!(
                        "{title}{}",
                        if empty { " · Nothing" } else { "" }
                    )))
                    .children(rules.into_iter().map(|(name, text)| {
                        col()
                            .child(note(format!("From {name}")))
                            .child(div().whitespace_normal().child(text))
                    }));
            }
        }
        body = match &old.shared {
            None => body.child(note(
                "This save is too old to tell whether the coordinator changed since.".into(),
            )),
            Some(changed) if changed.is_empty() => body,
            Some(changed) => body.child(warn(format!(
                "Changed in the coordinator since then: {}. The inherited rules are the current ones.",
                changed.join(", ")
            ))),
        };
        if !old.parents.is_empty() {
            body = body.child(warn(format!(
                "Changed in this project since then: {}. The inherited rules are the current ones.",
                old.parents.join(", ")
            )));
        }
        if !users.is_empty() {
            body = body.child(note(format!("Saving also affects {}.", users.join(", "))));
        }
        body
    }
}
