//! Optional, background-only project checks. Baselines are local to this
//! window and never part of the project configuration or an agent prompt.
use super::*;
use mandoor::project_check::{Change, Report};
use std::path::Path;

#[derive(Default)]
pub(super) struct Inspection {
    last: HashMap<Id, Arc<Report>>,
    pub(super) report: Option<Arc<Report>>,
    ticket: u64,
    checking: bool,
    selected: Option<usize>,
    copied: bool,
    review: bool,
    #[cfg(debug_assertions)]
    pub(super) test_copy: Option<String>,
}

impl Inspection {
    pub(super) fn close(&mut self) {
        self.ticket += 1;
        self.checking = false;
        self.report = None;
        self.selected = None;
        self.copied = false;
        self.review = false;
    }
}
impl Ui {
    pub(super) fn inspect_project(&mut self, cx: &mut Ctx) {
        let id = self.edit.id;
        let root = self.edit.root.clone();
        if self.page != Page::Project(id)
            || id == 0
            || self.inspection.checking
            || self
                .view
                .state
                .projects
                .get(&id)
                .is_none_or(|p| p.root != root)
        {
            return;
        }
        self.inspection.close();
        self.inspection.checking = true;
        self.inspection
            .last
            .retain(|k, _| self.view.state.projects.contains_key(k));
        let ticket = self.inspection.ticket;
        let prior = self.inspection.last.get(&id).cloned();
        cx.spawn(async move |this, cx| {
            let report = cx
                .background_spawn(async move { Arc::new(Report::scan(&root, prior.as_deref())) })
                .await;
            let _ = this.update(cx, |ui, cx| {
                if ui.inspection.ticket != ticket || ui.page != Page::Project(id) {
                    return;
                }
                ui.inspection.checking = false;
                if report.complete() {
                    ui.inspection.last.insert(id, report.clone());
                }
                ui.inspection.report = Some(report);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn inspection_panel(&self, project: &Project, c: &Coordinator, cx: &Ctx) -> Div {
        if project.id == 0 {
            return hint(
                "After registration, choose Check project to review modules and suggested workers.",
                cx,
            );
        }
        if Path::new(&self.val("root", cx)) != project.root
            || self
                .view
                .state
                .projects
                .get(&project.id)
                .is_none_or(|p| p.root != project.root)
        {
            return hint(
                "Save the new project folder before checking its modules.",
                cx,
            );
        }
        let inspection = &self.inspection;
        let mut controls = row().flex_wrap();
        if inspection.checking {
            controls = controls.child("Checking local manifests…");
        } else {
            controls = controls.child(button(
                "inspect-project",
                if inspection.report.is_some() {
                    "Check again"
                } else {
                    "Check project"
                },
                false,
                cx,
                |ui, cx| ui.inspect_project(cx),
            ));
        }
        if inspection.checking || inspection.report.is_some() {
            controls = controls.child(button("inspect-skip", "Skip", false, cx, |ui, _| {
                ui.inspection.close()
            }));
        } else {
            controls = controls.child(hint(
                "Local manifests only. No scripts, workers or network calls.",
                cx,
            ));
        }
        let Some(report) = &inspection.report else {
            return controls;
        };
        let mut body=panel(cx).child(controls).child(format!(
            "Confirmed modules · {}    Other manifests · {}    Issues · {}",
            report.findings.len(),report.unconfirmed.len(),report.issues.len()
        )).child(hint("Visible project folders only. Hidden files, ignored paths, links, node_modules, build, target and vendor are excluded.",cx).whitespace_normal());
        if !report.complete() {
            body = body.child(
                hint(
                    "Partial check. The last complete check and your choices are unchanged.",
                    cx,
                )
                .text_color(cx.theme().warning),
            );
            for issue in &report.issues {
                body = body.child(hint(issue.clone(), cx).whitespace_normal());
            }
        } else if report.compared {
            body = body.child(hint(
                format!(
                    "{} changes since the previous complete check in this window",
                    report.changes.len()
                ),
                cx,
            ));
            for (path, kind) in &report.changes {
                let label = match kind {
                    Change::Added => "Added",
                    Change::Modified => "Changed",
                    Change::Missing => "No longer confirmed",
                };
                body = body
                    .child(hint(format!("{label} · {}", path.display()), cx).whitespace_normal());
            }
        }
        for other in &report.unconfirmed {
            body = body.child(
                hint(
                    format!("No qualifying declaration · {}", other.display()),
                    cx,
                )
                .whitespace_normal(),
            );
        }
        if report.findings.is_empty() {
            return body.child(hint(
                "No confirmed Flutter, Go, Rust or Node.js modules.",
                cx,
            ));
        }
        if report.findings.len() > 1 {
            body = body.child(
                hint(
                    "Choose the module to inspect. Each command uses its own working directory.",
                    cx,
                )
                .whitespace_normal(),
            );
        }
        for (i, module) in report.findings.iter().enumerate() {
            let match_roles = module.roles(project, c);
            let selected = inspection.selected == Some(i);
            let roles = if match_roles.is_empty() {
                "No matching enabled workers".to_string()
            } else {
                match_roles.join(", ")
            };
            body = body.child(
                row()
                    .flex_wrap()
                    .child(
                        button(
                            format!("inspect-module-{i}"),
                            format!("{:?} · {}", module.technology, module.file.display()),
                            selected,
                            cx,
                            move |ui, _| {
                                ui.inspection.selected = (!selected).then_some(i);
                                ui.inspection.copied = false;
                                ui.inspection.review = false;
                            },
                        )
                        .aria_toggled(choice(selected)),
                    )
                    .child(hint(roles, cx).whitespace_normal()),
            );
            if !selected {
                continue;
            }
            body = body.child(format!(
                "Working directory · {}",
                module.directory().display()
            ));
            let others = report.other_manifests(module);
            if !others.is_empty() {
                body=body.child(hint(format!("This folder also contains {}. Review each manifest separately. These suggestions cover only {}.",others.join(", "),module.technology.manifest()),cx).text_color(cx.theme().warning).whitespace_normal());
            }
            if let Some(command) = module.command() {
                body = body
                    .child(row().flex_wrap().child(command).child(button(
                        "inspect-copy",
                        if inspection.copied {
                            "Copied"
                        } else {
                            "Copy command"
                        },
                        false,
                        cx,
                        move |ui, cx| {
                            #[cfg(debug_assertions)]
                            if let Some(copy) = &mut ui.inspection.test_copy {
                                *copy = command.to_string();
                                ui.inspection.copied = true;
                                return;
                            }
                            cx.write_to_clipboard(ClipboardItem::new_string(command.to_owned()));
                            ui.inspection.copied = true;
                        },
                    )))
                    .child(
                        hint(
                            "Suggested command only. Tool availability and results are unknown.",
                            cx,
                        )
                        .whitespace_normal(),
                    );
            } else {
                body = body.child(hint(
                    "Review the package scripts and choose the test runner yourself.",
                    cx,
                ));
            }
            if !match_roles.is_empty() && report.complete() {
                body = body.child(button(
                    "inspect-review",
                    "Review suggestions",
                    inspection.review,
                    cx,
                    |ui, _| ui.inspection.review = !ui.inspection.review,
                ));
                if inspection.review {
                    body=body.child(hint("Adding a project default affects new drafts in every module. Review Default workers before saving.",cx).whitespace_normal());
                    for (n, id) in match_roles.into_iter().enumerate() {
                        if project.defaults.contains(&id) {
                            body = body.child(hint(format!("{id} · Already a default"), cx));
                        } else {
                            body = body.child(button(
                                format!("inspect-add-{n}"),
                                format!("Add {id} to project defaults"),
                                false,
                                cx,
                                move |ui, _| {
                                    if !ui.edit.defaults.contains(&id) {
                                        ui.edit.defaults.push(id.clone());
                                    }
                                },
                            ));
                        }
                    }
                }
            }
        }
        body
    }
}
