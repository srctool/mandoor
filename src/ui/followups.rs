//! Work for later that the user keeps per project.
use super::*;
use mandoor::followups::{Item, Kind, Note, Source};

#[derive(Default)]
pub(super) struct FollowUps {
    list: Vec<Item>,
    form: Note,
    done: bool,
    delete: Option<Id>,
}

impl Ui {
    /// From a worker, the form starts with that attempt as its source.
    pub(super) fn open_follow_ups(&mut self, project: Id, worker: Option<Id>) {
        self.go(Page::FollowUps(project));
        self.edit_follow_up(Note {
            source: worker.and_then(|id| self.view.state.follow_up_source(id)),
            ..Default::default()
        });
        self.follow_ups.list.clear();
        self.follow_ups.delete = None;
        self.send(Cmd::FollowUps(project));
    }
    pub(super) fn receive_follow_ups(&mut self, cmd: &Cmd, list: Vec<Item>, failed: bool) {
        let (Cmd::FollowUps(id)
        | Cmd::SaveFollowUp(id, _)
        | Cmd::SameFollowUp(id, ..)
        | Cmd::FinishFollowUp(id, ..)
        | Cmd::DeleteFollowUp(id, _)
        | Cmd::DraftFollowUp(id, _)) = cmd
        else {
            return;
        };
        if failed || self.page != Page::FollowUps(*id) {
            return;
        }
        self.follow_ups.list = list;
        self.follow_ups.delete = None;
        if matches!(cmd, Cmd::SaveFollowUp(..) | Cmd::SameFollowUp(..)) {
            self.edit_follow_up(Note::default());
        }
    }
    fn edit_follow_up(&mut self, note: Note) {
        self.fields.retain(|key, _| !key.starts_with("later"));
        self.follow_ups.form = note;
    }
    fn save_follow_up(&mut self, project: Id, cx: &App) {
        let note = Note {
            text: self.val("later", cx),
            impact: self.val("later-impact", cx),
            part: self.val("later-part", cx),
            check: self.val("later-check", cx),
            ..self.follow_ups.form.clone()
        };
        self.send(Cmd::SaveFollowUp(project, note));
    }
    /// Shows the linked draft in New Task without replacing unsaved work.
    pub(super) fn follow_up_drafted(&mut self, project: Id, version: Id, cx: &Ctx) {
        if let Some(task) = self.view.state.launched_draft(version) {
            return self.go(Page::Task(task));
        }
        let unsaved = self.task_draft(cx).is_some_and(|d| {
            !d.description.trim().is_empty() || !d.attachments.is_empty() || !d.criteria.is_empty()
        });
        self.go(Page::New);
        self.review = None;
        if unsaved && self.new_project != project {
            self.error = Some(format!(
                "Draft #{version} is saved. Save or clear the draft in the editor, select the other project and open it under Saved drafts."
            ));
            return;
        }
        self.run_mode = RunMode::Task;
        if unsaved {
            self.confirm_draft(version);
            return;
        }
        self.pick_project(project);
        self.open_saved(project, version, cx);
    }

    pub(super) fn follow_ups_page(
        &mut self,
        project: Id,
        window: &mut Window,
        cx: &mut Ctx,
    ) -> Div {
        let Some(p) = self.view.state.projects.get(&project).cloned() else {
            return col().child(goto("Projects", Page::Projects, cx));
        };
        let form = self.follow_ups.form.clone();
        let mut page = col()
            .gap_3()
            .child(row().child(goto("Back to projects", Page::Projects, cx)))
            .child(heading(p.name))
            .child(hint(
                "Keep bugs, optimizations and technical debt that are outside the task you worked on. They stay on this computer, outside the project. Report security problems privately to your coordinator instead. Nothing starts here.",
                cx,
            ).whitespace_normal());
        let mut editor = Some(self.follow_up_form(project, &form, window, cx));
        // An item in the making comes first. An empty form waits below.
        if form.id.is_some() || form.source.is_some() || self.follow_ups.list.is_empty() {
            page = page.children(editor.take());
        }
        let (open, done): (Vec<_>, Vec<_>) =
            self.follow_ups.list.iter().cloned().partition(|i| !i.done);
        page = page.child(heading(if open.is_empty() {
            "No open follow-ups".into()
        } else {
            format!("{} open", open.len())
        }));
        for item in open {
            page = page.child(self.follow_up_card(project, &item, form.source.as_ref(), cx));
        }
        if !done.is_empty() {
            let shown = self.follow_ups.done;
            page = page.child(
                row().child(
                    button(
                        "later-done",
                        format!("Done · {}", done.len()),
                        shown,
                        cx,
                        |ui, _| ui.follow_ups.done = !ui.follow_ups.done,
                    )
                    .aria_toggled(choice(shown)),
                ),
            );
            for item in done.iter().filter(|_| shown) {
                page = page.child(self.follow_up_card(project, item, None, cx));
            }
        }
        page.children(editor)
    }
    fn follow_up_form(
        &mut self,
        project: Id,
        form: &Note,
        window: &mut Window,
        cx: &mut Ctx,
    ) -> Div {
        let mut kinds = row().flex_wrap();
        for kind in Kind::ALL {
            let chosen = kind == form.kind;
            kinds = kinds.child(
                button(
                    format!("later-{kind:?}"),
                    kind.label(),
                    chosen,
                    cx,
                    move |ui, _| ui.follow_ups.form.kind = kind,
                )
                .aria_toggled(choice(chosen)),
            );
        }
        let title = match (form.id, &form.source) {
            (Some(id), _) => format!("Edit follow-up #{id}"),
            (None, Some(from)) => format!("Follow-up from {}", origin(from)),
            _ => "New follow-up".into(),
        };
        let mut body = panel(cx).child(heading(title)).child(kinds);
        for (key, label, seed, long) in [
            ("later", "What did you notice?", &form.text, true),
            ("later-impact", "Impact (optional)", &form.impact, false),
            (
                "later-part",
                "Affected module or repository (optional)",
                &form.part,
                false,
            ),
            (
                "later-check",
                "Check that would prove it is done (optional)",
                &form.check,
                false,
            ),
        ] {
            body = body.child(self.field(key, label, seed, long, window, cx));
        }
        let mut actions = row().child(button(
            "save-later",
            if form.id.is_some() {
                "Save changes"
            } else {
                "Save follow-up"
            },
            true,
            cx,
            move |ui, cx| ui.save_follow_up(project, cx),
        ));
        if form.id.is_some() || form.source.is_some() {
            actions = actions.child(button("cancel-later", "Cancel", false, cx, |ui, _| {
                ui.edit_follow_up(Note::default())
            }));
        }
        if form.source.is_some() && form.id.is_none() {
            body = body.child(hint(
                "For a mistake in this task's own result, use Return for correction. If an item below describes the same thing, add this attempt to it instead of saving a copy.",
                cx,
            ).whitespace_normal());
        }
        body.child(actions)
    }
    fn follow_up_card(&self, project: Id, item: &Item, source: Option<&Source>, cx: &Ctx) -> Div {
        let id = item.id;
        let mut body = panel(cx)
            .child(heading(format!("{} · #{id}", item.kind.label())))
            .child(div().whitespace_normal().child(item.text.clone()));
        for (label, text) in [
            ("Impact", &item.impact),
            ("Affected part", &item.part),
            ("Check", &item.check),
        ] {
            if !text.is_empty() {
                body = body.child(hint(format!("{label} · {text}"), cx).whitespace_normal());
            }
        }
        for from in &item.sources {
            let task = from.task;
            let mut line = row().flex_wrap().child(hint(origin(from), cx));
            if self.view.state.tasks.contains_key(&task) {
                line = line.child(button(
                    format!("later-source-{id}-{}", from.worker),
                    format!("Open task #{task}"),
                    false,
                    cx,
                    move |ui, _| ui.go(Page::Task(task)),
                ));
            }
            body = body.child(line);
        }
        let mut actions = row().flex_wrap();
        if !item.done {
            if let Some(source) = source.filter(|s| !item.sources.contains(s)).cloned() {
                actions = actions.child(button(
                    format!("later-same-{id}"),
                    "Add this attempt here",
                    false,
                    cx,
                    move |ui, _| ui.send(Cmd::SameFollowUp(project, id, source.clone())),
                ));
            }
            let launched = item.draft.and_then(|v| self.view.state.launched_draft(v));
            let label = match (launched, item.draft) {
                (Some(task), _) => format!("Open its task #{task}"),
                (None, Some(version)) => format!("Open draft #{version}"),
                _ => "Draft task".into(),
            };
            let note = Note {
                id: Some(id),
                kind: item.kind,
                text: item.text.clone(),
                impact: item.impact.clone(),
                part: item.part.clone(),
                check: item.check.clone(),
                source: None,
            };
            actions = actions
                .child(button(
                    format!("later-draft-{id}"),
                    label,
                    false,
                    cx,
                    move |ui, _| ui.send(Cmd::DraftFollowUp(project, id)),
                ))
                .child(button(
                    format!("later-edit-{id}"),
                    "Edit",
                    false,
                    cx,
                    move |ui, _| ui.edit_follow_up(note.clone()),
                ));
        }
        let done = item.done;
        actions = actions.child(button(
            format!("later-finish-{id}"),
            if done { "Reopen" } else { "Mark as done" },
            false,
            cx,
            move |ui, _| ui.send(Cmd::FinishFollowUp(project, id, !done)),
        ));
        if self.follow_ups.delete == Some(id) {
            body = body.child(hint(
                "This cannot be undone. Its tasks and saved drafts stay.",
                cx,
            ));
            actions = actions
                .child(button(
                    format!("later-keep-{id}"),
                    "Keep",
                    false,
                    cx,
                    |ui, _| ui.follow_ups.delete = None,
                ))
                .child(button(
                    format!("later-delete-now-{id}"),
                    "Delete permanently",
                    true,
                    cx,
                    move |ui, _| ui.send(Cmd::DeleteFollowUp(project, id)),
                ));
        } else {
            actions = actions.child(button(
                format!("later-delete-{id}"),
                "Delete",
                false,
                cx,
                move |ui, _| ui.follow_ups.delete = Some(id),
            ));
        }
        body.child(actions)
    }
}
fn origin(from: &Source) -> String {
    let commit = (from.commit.as_ref()).map_or_else(String::new, |c| {
        format!(" · commit {}", c.get(..8).unwrap_or(c))
    });
    format!("Task #{} · worker #{}{commit}", from.task, from.worker)
}
