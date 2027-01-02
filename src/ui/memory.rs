//! Notes the user saves per project, and the ones a prompt is about to use.
use super::*;
use mandoor::memory::{self, Entry, Kind, Note, Recalled};

#[derive(Default)]
pub(super) struct Notes {
    /// For the prompt under review.
    pub recalled: Vec<Recalled>,
    pub without: Vec<Id>,
    pub off: bool,
    /// Every note of the open project.
    pub list: Vec<Recalled>,
    pub keep_days: Option<u32>,
    form: Note,
    forget: Option<Id>,
    forget_expired: bool,
}

impl Ui {
    pub(super) fn open_memory(&mut self, project: Id, task: Option<Id>) {
        self.go(Page::Memory(project));
        self.memory = Notes::default();
        self.memory.form.task = task;
        if let Some(task) = task.and_then(|id| self.view.state.tasks.get(&id)) {
            let mut files: Vec<_> = task
                .workers
                .iter()
                .filter_map(|id| self.view.state.workers[id].assignment.as_ref())
                .flat_map(|a| a.references.iter().cloned())
                .collect();
            files.sort();
            files.dedup();
            self.memory.form.files = files;
        }
        self.send(Cmd::Memory(project));
    }
    /// Mandoor words the recorded result. The user edits and saves it.
    pub(super) fn draft_note(&mut self, task: Id) {
        let state = &self.view.state;
        let Some(task) = state.tasks.get(&task) else {
            return;
        };
        if let Some(note) = memory::draft(state, task) {
            self.open_memory(task.project, note.task);
            let files = std::mem::take(&mut self.memory.form.files);
            self.edit_note(Note { files, ..note });
        }
    }
    /// Keep the newest answer for the page or prompt it belongs to.
    pub(super) fn receive_memory(
        &mut self,
        cmd: &Cmd,
        notes: Vec<Recalled>,
        keep_days: Option<u32>,
        failed: bool,
    ) {
        match cmd {
            Cmd::Preview(_) | Cmd::ReadOnly(_) => self.memory.recalled = notes,
            Cmd::Memory(id)
            | Cmd::Remember(id, _)
            | Cmd::KeepNotes(id, _)
            | Cmd::ForgetExpired(id, _)
            | Cmd::Forget { project: id, .. }
                if self.page == Page::Memory(*id) && !failed =>
            {
                self.memory.list = notes;
                self.memory.keep_days = keep_days;
                self.memory.forget_expired = false;
                self.memory.forget = None;
                if matches!(cmd, Cmd::Remember(..)) {
                    self.edit_note(Note::default());
                }
            }
            _ => {}
        }
    }
    fn edit_note(&mut self, note: Note) {
        for key in ["note", "note-why", "note-files"] {
            self.fields.remove(key);
        }
        self.memory.form = note;
    }
    fn save_note(&mut self, project: Id, cx: &App) {
        let note = Note {
            text: self.val("note", cx),
            why: self.val("note-why", cx),
            files: self
                .val("note-files", cx)
                .split([',', '\n'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(Into::into)
                .collect(),
            ..self.memory.form.clone()
        };
        self.send(Cmd::Remember(project, note));
    }

    pub(super) fn memory_page(&mut self, project: Id, window: &mut Window, cx: &mut Ctx) -> Div {
        let Some(p) = self.view.state.projects.get(&project).cloned() else {
            return col().child(goto("Projects", Page::Projects, cx));
        };
        let form = self.memory.form.clone();
        let mut kinds = row().flex_wrap();
        for kind in Kind::ALL {
            kinds = kinds.child(
                button(
                    format!("note-{kind:?}"),
                    kind.label(),
                    kind == form.kind,
                    cx,
                    move |ui, _| ui.memory.form.kind = kind,
                )
                .aria_toggled(choice(kind == form.kind)),
            );
        }
        let files: Vec<_> = form.files.iter().map(|f| f.display().to_string()).collect();
        let title = match (form.id, form.task) {
            (Some(id), _) => format!("Correct note #{id}"),
            (None, Some(task)) => format!("Remember from task #{task}"),
            _ => "Remember something".into(),
        };
        let mut editor = panel(cx)
            .child(heading(title))
            .child(kinds)
            .child(self.field(
                "note",
                "What should the next task know?",
                &form.text,
                true,
                window,
                cx,
            ))
            .child(self.field(
                "note-why",
                "Reason (optional)",
                &form.why,
                false,
                window,
                cx,
            ))
            .child(self.field(
                "note-files",
                "Related files (optional, such as src/api.rs, docs/plan.md)",
                &files.join(", "),
                false,
                window,
                cx,
            ));
        let known: Vec<_> = (self.memory.list.iter())
            .filter(|n| form.id.is_none() && form.task.is_some() && n.entry.task == form.task)
            .map(|n| format!("#{}", n.entry.id))
            .collect();
        if !known.is_empty() {
            editor = editor.child(hint(
                format!("Already saved from this task: {}", known.join(", ")),
                cx,
            ));
        }
        let mut actions = row().child(button(
            "save-note",
            if form.id.is_some() {
                "Save correction"
            } else {
                "Remember"
            },
            true,
            cx,
            move |ui, cx| ui.save_note(project, cx),
        ));
        if form.id.is_some() || form.task.is_some() {
            actions = actions.child(button("cancel-note", "Cancel", false, cx, |ui, _| {
                ui.edit_note(Note::default())
            }));
        }
        editor = editor.child(actions);
        let mut page = col()
            .gap_3()
            .child(row().child(goto("Back to projects", Page::Projects, cx)))
            .child(heading(p.name))
            .child(hint(
                "Notes stay on this computer, outside the project and the coordinator. Mandoor adds the closest matches to a new prompt and shows them in the review. Do not save passwords or keys.",
                cx,
            ))
            .child(editor)
            .child(self.keep_notes(project, cx));
        let total = self.memory.list.len();
        if total == 0 {
            return page.child(heading("No notes yet"));
        }
        page = page.child(self.field(
            "note-search",
            "Search notes, reasons and files",
            "",
            false,
            window,
            cx,
        ));
        let wanted = self.val("note-search", cx).to_lowercase();
        let found: Vec<_> = self
            .memory
            .list
            .iter()
            .filter(|n| matches(&n.entry, &wanted))
            .cloned()
            .collect();
        page = page.child(heading(if found.len() == total {
            format!("{total} note(s)")
        } else {
            format!("{} of {total} note(s)", found.len())
        }));
        for note in found {
            page = page.child(self.note_card(project, note, cx));
        }
        page
    }
    /// How long new prompts use a note, and the notes that are past it.
    fn keep_notes(&self, project: Id, cx: &Ctx) -> Div {
        let mut choices = row().flex_wrap();
        for days in memory::KEEP {
            let chosen = days == self.memory.keep_days;
            let label = days.map_or_else(|| "Always".into(), |d| format!("{d} days"));
            choices = choices.child(
                button(
                    format!("keep-days-{}", days.unwrap_or_default()),
                    label,
                    chosen,
                    cx,
                    move |ui, _| ui.send(Cmd::KeepNotes(project, days)),
                )
                .aria_toggled(choice(chosen)),
            );
        }
        let old: Vec<_> = self
            .memory
            .list
            .iter()
            .filter(|n| n.expired)
            .map(|n| n.entry.id)
            .collect();
        let body = panel(cx)
            .child(heading("Use notes in new prompts for"))
            .child(choices)
            .child(hint(
                "Older notes stay here but are left out of new prompts. Correct a note to keep using it.",
                cx,
            ));
        if old.is_empty() {
            return body;
        }
        let count = old.len();
        if !self.memory.forget_expired {
            return body.child(row().child(button(
                "forget-expired",
                format!("Forget {count} older note(s)"),
                false,
                cx,
                |ui, _| ui.memory.forget_expired = true,
            )));
        }
        body.child(hint(
            "This cannot be undone. Tasks that already used the notes keep their copy.",
            cx,
        ))
        .child(
            row()
                .child(button("keep-expired", "Keep", false, cx, |ui, _| {
                    ui.memory.forget_expired = false
                }))
                .child(button(
                    "forget-expired-now",
                    format!("Forget {count} permanently"),
                    true,
                    cx,
                    move |ui, _| ui.send(Cmd::ForgetExpired(project, old.clone())),
                )),
        )
    }
    fn note_card(&self, project: Id, note: Recalled, cx: &Ctx) -> Div {
        let Recalled {
            entry,
            stale,
            expired,
            ..
        } = note;
        let id = entry.id;
        let edit = Note {
            id: Some(id),
            kind: entry.kind,
            text: entry.text.clone(),
            why: entry.why.clone(),
            task: entry.task,
            files: entry.files.iter().map(|f| f.path.clone()).collect(),
        };
        let mut actions = row().child(button(
            format!("correct-{id}"),
            "Correct",
            false,
            cx,
            move |ui, _| ui.edit_note(edit.clone()),
        ));
        if let Some(task) = entry
            .task
            .filter(|task| self.view.state.tasks.contains_key(task))
        {
            actions = actions.child(goto("Open task", Page::Task(task), cx));
        }
        actions = if self.memory.forget == Some(id) {
            actions
                .child(button(format!("keep-{id}"), "Keep", false, cx, |ui, _| {
                    ui.memory.forget = None
                }))
                .child(button(
                    format!("forget-now-{id}"),
                    "Forget permanently",
                    true,
                    cx,
                    move |ui, _| ui.send(Cmd::Forget { project, note: id }),
                ))
        } else {
            actions.child(button(
                format!("forget-{id}"),
                "Forget",
                false,
                cx,
                move |ui, _| ui.memory.forget = Some(id),
            ))
        };
        let confirm = (self.memory.forget == Some(id)).then(|| {
            hint(
                "This cannot be undone. Tasks that already used the note keep their copy.",
                cx,
            )
        });
        let old = expired.then(|| hint("Left out of new prompts because of its age", cx));
        note_text(&entry, &stale, cx)
            .children(old)
            .children(confirm)
            .child(actions)
    }

    /// What the workers will receive, next to the rest of their context.
    pub(super) fn recalled_notes(&self, cx: &Ctx) -> Option<Div> {
        if self.memory.off {
            return Some(
                row()
                    .child(hint("Continuing without Project Memory", cx))
                    .child(button(
                        "memory-on",
                        "Use Project Memory",
                        false,
                        cx,
                        |ui, cx| {
                            ui.memory.off = false;
                            ui.review_again(cx);
                        },
                    )),
            );
        }
        if self.memory.recalled.is_empty() {
            return None;
        }
        let mut list = col().child(
            row()
                .child(heading("Project Memory in this prompt"))
                .child(pad())
                .child(button(
                    "memory-off",
                    "Continue without memory",
                    false,
                    cx,
                    |ui, cx| {
                        ui.memory.off = true;
                        ui.review_again(cx);
                    },
                )),
        );
        for note in &self.memory.recalled {
            let id = note.entry.id;
            let used = note.used;
            list = list.child(
                note_text(&note.entry, &note.stale, cx)
                    .when(!used, |d| d.opacity(0.6))
                    .child(row().child(button(
                        format!("use-note-{id}"),
                        if used { "Leave out" } else { "Include" },
                        false,
                        cx,
                        move |ui, cx| {
                            if used {
                                ui.memory.without.push(id);
                            } else {
                                ui.memory.without.retain(|other| *other != id);
                            }
                            ui.review_again(cx);
                        },
                    ))),
            );
        }
        Some(list)
    }
}

/// Every word must appear somewhere in the note, in any order.
fn matches(entry: &Entry, wanted: &str) -> bool {
    let mut text = format!(
        "{} {} {} #{} {}",
        entry.kind.label(),
        entry.text,
        entry.why,
        entry.id,
        entry.revision.as_deref().unwrap_or_default()
    );
    for file in &entry.files {
        text.push(' ');
        text.push_str(&file.path.to_string_lossy());
    }
    let text = text.to_lowercase();
    wanted.split_whitespace().all(|word| text.contains(word))
}

fn note_text(entry: &Entry, stale: &[std::path::PathBuf], cx: &Ctx) -> Div {
    let mut source = match entry.task {
        Some(task) => format!("Task #{task}"),
        None => "Added by you".into(),
    };
    if let Some(commit) = &entry.revision {
        source.push_str(&format!(" · Commit {commit:.12}"));
    }
    let files: Vec<_> = entry
        .files
        .iter()
        .map(|f| f.path.display().to_string())
        .collect();
    let mut body = panel(cx)
        .child(heading(format!("{} · #{}", entry.kind.label(), entry.id)))
        .child(entry.text.clone())
        .when(!entry.why.is_empty(), |d| {
            d.child(hint(format!("Reason · {}", entry.why), cx))
        })
        .child(hint(
            if files.is_empty() {
                source
            } else {
                format!("{source} · {}", files.join(", "))
            },
            cx,
        ));
    if !stale.is_empty() {
        let names: Vec<_> = stale.iter().map(|f| f.display().to_string()).collect();
        body = body.child(
            div()
                .text_size(px(12.))
                .text_color(cx.theme().warning)
                .child(format!("Changed since this note · {}", names.join(", "))),
        );
    }
    body
}

#[cfg(test)]
mod tests {
    use super::{Entry, Kind, matches, memory};

    #[test]
    fn search_finds_every_word_in_any_part_of_a_note() {
        let entry = Entry {
            id: 7,
            kind: Kind::Decision,
            text: "Invoices keep their original currency".into(),
            why: "Finance confirmed it".into(),
            task: None,
            revision: None,
            saved: 0,
            files: vec![memory::File {
                path: "docs/billing.md".into(),
                sha256: String::new(),
            }],
        };
        for wanted in ["", "  ", "finance invoices", "billing", "#7", "decision"] {
            assert!(matches(&entry, wanted), "{wanted}");
        }
        assert!(!matches(&entry, "finance euro"));
    }
}
