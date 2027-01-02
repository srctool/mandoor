//! Saved versions belong to one project and never contain an active review.
use super::*;
use mandoor::{autonomy::Level, drafts::Opened};

#[derive(Default)]
pub(super) struct Versions {
    pub(super) version: Option<Id>,
    pub(super) limit: String,
    /// Seeds the token budget field, from a version or the project.
    pub(super) budget: String,
    /// The chosen autonomy level. None follows the project.
    pub(super) autonomy: Option<Level>,
    pub(super) warnings: Vec<String>,
    expanded: bool,
    confirming: Option<Id>,
    opening: Option<(Id, Draft)>,
}

impl Ui {
    fn save_draft(&mut self, cx: &mut Ctx) {
        if self.pending_attachments != 0 {
            self.error = Some("Wait for the file copies before saving this version.".into());
            return;
        }
        if let Err(err) = self.references(cx) {
            self.error = Some(format!("{err:#}"));
            return;
        }
        if let Some(draft) = self.task_draft(cx) {
            self.send(Cmd::SaveDraft(draft));
        }
    }
    pub(super) fn draft_saved(&mut self, sent: &Draft, version: Id, cx: &Ctx) {
        if self.page != Page::New || sent.project != self.new_project {
            return;
        }
        if self.task_draft(cx).as_ref() != Some(sent) {
            self.notice = Some(format!(
                "Version #{version} saved. Later edits are still unsaved."
            ));
            return;
        }
        self.review = None;
        self.versions.version = Some(version);
        self.versions.warnings.clear();
        self.versions.confirming = None;
        self.error = None;
        self.notice = Some(format!(
            "Saved draft #{version}. Review it before starting."
        ));
    }

    /// Asks in the list of saved drafts before the editor is replaced.
    pub(super) fn confirm_draft(&mut self, version: Id) {
        self.versions.expanded = true;
        self.versions.confirming = Some(version);
        self.notice = Some(format!(
            "The editor has an unsaved draft. Save it, or replace it with draft #{version} below."
        ));
    }
    pub(super) fn open_saved(&mut self, project: Id, version: Id, cx: &Ctx) {
        if let Some(before) = self.task_draft(cx) {
            self.versions.opening = Some((version, before));
            self.send(Cmd::OpenDraft { project, version });
        }
    }

    pub(super) fn draft_opened(&mut self, version: Id, saved: Opened, cx: &Ctx) {
        if self.page != Page::New || saved.draft.project != self.new_project {
            return;
        }
        let Some((expected, before)) = self.versions.opening.take() else {
            return;
        };
        if version != expected
            || self.task_draft(cx).as_ref() != Some(&before)
            || self.pending_attachments != 0
        {
            self.error =
                Some("The editor changed while opening this draft. Open the version again.".into());
            return;
        }
        let d = saved.draft;
        self.go(Page::New);
        self.pick_project(d.project);
        self.versions.warnings = saved.warnings;
        if self.view.state.launched_draft(version).is_some() {
            self.versions.warnings.push(
                "This version already ran. Save a new version, then review that copy.".into(),
            );
        }
        self.versions.version = Some(version);
        self.versions.budget = d.token_budget.map(|n| n.to_string()).unwrap_or_default();
        self.versions.autonomy = d.autonomy;
        self.versions.limit = d.attempt_limit.map(|n| n.to_string()).unwrap_or_default();
        self.workflows.applied = d.workflow;
        self.prompt_seed = d.description;
        self.required = d.required;
        self.work = d.work;
        self.release = d.release;
        self.attachments = d.attachments;
        self.memory.off = d.no_memory;
        self.memory.without = d.without;
        self.remember = d.remember;
        self.criteria = d.criteria;
        self.assignments_open = true;
        self.notice = Some(format!(
            "Opened draft #{version}. Review it to check required answers and current settings."
        ));
    }

    pub(super) fn draft_controls(&self, cx: &Ctx) -> Option<Div> {
        if self.run_mode != RunMode::Task {
            return None;
        }
        let state = &self.view.state;
        let project = self.new_project;
        let versions = state
            .drafts
            .iter()
            .rev()
            .filter(|(_, info)| info.project == project)
            .collect::<Vec<_>>();
        let expanded = self.versions.expanded;
        let active = self.versions.version;
        let mut controls = row().flex_wrap().child(button(
            "save-draft",
            if active.is_some() {
                "Save new version"
            } else {
                "Save draft"
            },
            false,
            cx,
            Ui::save_draft,
        ));
        if !versions.is_empty() {
            controls = controls.child(
                button(
                    "saved-drafts",
                    format!("Saved drafts · {}", versions.len()),
                    expanded,
                    cx,
                    |ui, _| {
                        ui.versions.expanded = !ui.versions.expanded;
                        ui.versions.confirming = None;
                    },
                )
                .aria_toggled(choice(expanded)),
            );
        }
        if let Some(id) = active {
            controls = controls.child(hint(format!("Based on #{id}"), cx));
        }
        let mut body = col().gap_2().child(controls);
        for message in &self.versions.warnings {
            body = body.child(
                hint(message.clone(), cx)
                    .text_color(cx.theme().warning)
                    .whitespace_normal(),
            );
        }
        if !self.required.is_empty() {
            body = body.child(
                hint(
                    format!("Required decisions · {}", self.required.join(" · ")),
                    cx,
                )
                .whitespace_normal(),
            );
        }
        if expanded {
            for (&version, info) in versions {
                let task = state.launched_draft(version);
                let mut line = row()
                    .flex_wrap()
                    .child(hint(format!("#{version} · {}", info.title), cx).whitespace_normal());
                if let Some(task) = task {
                    line = line.child(button(
                        format!("saved-task-{version}"),
                        format!("Open task #{task}"),
                        false,
                        cx,
                        move |ui, _| ui.go(Page::Task(task)),
                    ));
                }
                let confirm = self.versions.confirming == Some(version);
                let label = if confirm {
                    "Replace editor contents"
                } else if task.is_some() {
                    "Run again"
                } else {
                    "Open draft"
                };
                line = line.child(button(
                    format!("open-draft-{version}"),
                    label,
                    confirm,
                    cx,
                    move |ui, cx| {
                        if let Some(before) = ui.task_draft(cx) {
                            if !confirm
                                && (!before.description.is_empty()
                                    || !before.attachments.is_empty()
                                    || !before.work.is_empty())
                            {
                                ui.versions.confirming = Some(version);
                                return;
                            }
                            ui.open_saved(project, version, cx);
                        }
                    },
                ));
                body = body.child(line);
            }
            body=body.child(hint("Opening replaces unsaved edits. Run again opens a copy for a new save and review. Nothing starts here.",cx).whitespace_normal());
        }
        Some(body)
    }
}
