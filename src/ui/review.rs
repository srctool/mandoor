//! A filter affects the visible assignment cards only. Scheduling, checks
//! and launch always operate on the full reviewed draft.
use super::*;
use mandoor::preflight::Repair;
use std::collections::BTreeSet;

const FILTER: &str = "review-filter";

impl Ui {
    pub(super) fn review_summary(&self, cx: &Ctx) -> Option<Div> {
        if self.page != Page::New || self.run_mode != RunMode::Task {
            return None;
        }
        let editor;
        let draft = match &self.review {
            Some((_, draft, _)) => draft,
            None if self.checks.iter().any(|c| c.outcome == Outcome::Failed) => {
                editor = self.task_draft(cx)?;
                &editor
            }
            _ => return None,
        };
        let count = draft.work.len();
        let (busy, _) = self.view.state.usage(draft.project);
        let limit = self.view.state.project(draft.project).ok()?.limit() as usize;
        let free = limit
            .saturating_sub(busy)
            .min((GLOBAL_LIMIT as usize).saturating_sub(self.view.state.occupied()));
        let checks = draft
            .criteria
            .iter()
            .filter(|r| r.verifier.is_some())
            .count();
        let scopes = draft
            .work
            .iter()
            .filter(|job| job.scenario.edits() || !job.scope.is_empty())
            .flat_map(|job| {
                if job.scope.is_empty() {
                    vec!["whole project"]
                } else {
                    job.scope.iter().map(String::as_str).collect()
                }
            })
            .collect::<BTreeSet<_>>()
            .len();
        let failed = self
            .checks
            .iter()
            .filter(|c| c.outcome == Outcome::Failed)
            .count();
        let previous = if self.review.is_none() {
            " at last review"
        } else {
            ""
        };
        let label = |n, unit: &str| format!("{n} {unit}{}", if n == 1 { "" } else { "s" });
        let summary = [
            label(count, "assignment"),
            format!("{busy}/{limit} slots in use"),
            format!("{free} free"),
            label(scopes, "write scope"),
            label(checks, "check"),
            format!("{}{previous}", label(failed, "blocker")),
        ]
        .join("   ·   ");
        Some(hint(summary, cx).whitespace_normal())
    }

    pub(super) fn first_round(
        &self,
        draft: &Draft,
        resolved: &[Resolved],
        cx: &Ctx,
    ) -> Option<Div> {
        if draft.mode != RunMode::Task {
            return None;
        }
        let current = self
            .view
            .state
            .capacity(draft.project)
            .ok()?
            .first_round(
                draft,
                &mandoor::budget::needs(draft, resolved).unwrap_or_default(),
            )
            .ok()?;
        let starts = current
            .starts
            .iter()
            .map(|&i| self.item_name(i))
            .collect::<Vec<_>>();
        let now = if starts.is_empty() {
            "No available start".to_owned()
        } else {
            starts.join(", ")
        };
        let mut body = panel(cx)
            .child(heading("If started now"))
            .child(format!("First group · {now}"));
        for (i, reason) in current.waits {
            body = body
                .child(hint(format!("{} · {reason}", self.item_name(i)), cx).whitespace_normal());
        }
        Some(body.child(hint("Capacity can change. Review reserves nothing.", cx)))
    }

    pub(super) fn filter_field(&mut self, window: &mut Window, cx: &mut Ctx) -> Option<Div> {
        self.review
            .as_ref()
            .filter(|(_, d, _)| d.mode == RunMode::Task && d.work.len() > 1)?;
        Some(self.field(
            FILTER,
            "Find an assignment by role, instructions, path or resource",
            "",
            false,
            window,
            cx,
        ))
    }
    pub(super) fn filtered_items(&self, d: &Draft, cx: &App) -> Vec<usize> {
        let query = if d.mode == RunMode::Task && d.work.len() > 1 {
            self.val(FILTER, cx).to_lowercase()
        } else {
            String::new()
        };
        d.work
            .iter()
            .enumerate()
            .filter(|(i, w)| {
                let a = &w.assignment;
                let matches = |text: &str| text.to_lowercase().contains(&query);
                query.is_empty()
                    || matches(&self.item_name(*i))
                    || matches(&a.role)
                    || matches(&a.instructions)
                    || a.exclusive.iter().chain(&w.scope).any(|s| matches(s))
            })
            .map(|(i, _)| i)
            .collect()
    }
    pub(super) fn hidden_items(&self, n: usize, cx: &Ctx) -> Option<Div> {
        (n > 0).then(|| {
            row()
                .flex_wrap()
                .child(hint(
                    format!("{n} assignments hidden · Launch includes all assignments"),
                    cx,
                ))
                .child(button("review-show-all", "Show all", false, cx, |ui, _| {
                    ui.fields.remove(FILTER);
                }))
        })
    }
    pub(super) fn order_writers(&self, cx: &Ctx) -> Option<Div> {
        if self.run_mode != RunMode::Task
            || self.work.iter().filter(|w| w.scenario.edits()).count() < 2
        {
            return None;
        }
        let draft = self.task_draft(cx)?;
        let conflicts = draft.shared_writes();
        let conflict = conflicts.first()?;
        let (a, b) = (conflict.first, conflict.second);
        let mut options = row().flex_wrap();
        for (first, second) in [(a, b), (b, a)] {
            let shown = conflict.clone();
            options = options.child(button(
                format!("order-{first}-{second}"),
                format!("Item {} before {}", first + 1, second + 1),
                false,
                cx,
                move |ui, cx| {
                    if ui
                        .task_draft(cx)
                        .is_none_or(|d| d.shared_writes().first() != Some(&shown))
                    {
                        ui.error =
                            Some("The affected items changed. Review the order again.".into());
                        return;
                    }
                    let after = &mut ui.work[second].after;
                    after.push(first);
                    after.sort_unstable();
                    ui.pickers.remove(&choices::Field::Waits(second));
                    ui.checks.clear();
                    ui.workflows.close();
                },
            ));
        }
        Some(panel(cx).child(heading(format!("Shared write scopes · {} pairs",conflicts.len())))
            .child(format!("{} and {} can both change {}",self.item_name(a),self.item_name(b),conflict.targets.join(", ")))
            .child(hint("Narrow the write scopes or choose an order for this pair. Review before starting.",cx).whitespace_normal())
            .child(options))
    }
}

/// Retain only a digest of resolved worker text between reviews. The
/// previous context may include notes that the user has now excluded.
struct Recipient {
    context: [u8; 32],
    agent: String,
    model: String,
    writes: Policy,
}

struct Snapshot {
    draft: Draft,
    recipients: Vec<Recipient>,
    checks: Vec<Check>,
}

#[derive(Default)]
pub(super) struct Comparison {
    pub(super) blocked: Option<Draft>,
    pub(super) expanded: BTreeSet<usize>,
    last: Option<Snapshot>,
    pub(super) changes: Vec<String>,
    /// A proposal for a smaller team that the user declined, with its roles.
    pub(super) kept: Option<(Vec<String>, Vec<mandoor::team::Smaller>)>,
}

impl Comparison {
    pub(super) fn observe(&mut self, draft: &Draft, resolved: &[Resolved], checks: &[Check]) {
        use sha2::{Digest, Sha256};
        if draft.mode != RunMode::Task {
            return;
        }
        let next = Snapshot {
            draft: draft.clone(),
            recipients: resolved
                .iter()
                .map(|r| Recipient {
                    context: Sha256::digest(r.context.as_bytes()).into(),
                    agent: r.agent.clone(),
                    model: r.model.clone(),
                    writes: r.writes,
                })
                .collect(),
            checks: checks.to_owned(),
        };
        self.changes.clear();
        if let Some(old) = &self.last {
            let prev = &old.draft;
            if prev.description != draft.description || prev.attachments != draft.attachments {
                self.changes
                    .push("The brief or its attachments changed for all assignments.".into());
            }
            if prev.criteria != draft.criteria
                || prev.required != draft.required
                || prev.release != draft.release
            {
                self.changes.push("Results, decisions or independent checks changed. Review their owners and recipients.".into());
            }
            if prev.attempt_limit != draft.attempt_limit {
                self.changes.push("The task attempt limit changed.".into());
            }
            for i in 0..next.recipients.len().max(old.recipients.len()) {
                let n = i + 1;
                match (old.recipients.get(i), next.recipients.get(i)) {
                    (Some(a), Some(b)) => {
                        let mut changed = vec![];
                        if a.agent != b.agent || a.model != b.model {
                            changed.push("agent or model".into());
                        }
                        if a.writes != b.writes {
                            changed.push(format!(
                                "writes {} → {}",
                                a.writes.label(),
                                b.writes.label()
                            ));
                        }
                        if a.context != b.context {
                            changed.push("context".into());
                        }
                        if prev.work.get(i) != draft.work.get(i) {
                            changed.push("assignment".into());
                        }
                        if !changed.is_empty() {
                            self.changes
                                .push(format!("Item {n} · {}", changed.join(", ")));
                        }
                    }
                    (Some(_), None) => self.changes.push(format!("Item {n} removed")),
                    (None, Some(_)) => self.changes.push(format!("Item {n} added")),
                    _ => {}
                }
            }
            if old.checks != next.checks {
                self.changes
                    .push("Launch checks changed. Review the updated report below.".into());
            }
            if self.changes.is_empty() {
                self.changes
                    .push("No changes to the reviewed assignments or launch checks.".into());
            }
        }
        self.last = Some(next);
    }

    pub(super) fn panel(&self, cx: &Ctx) -> Div {
        let mut body = col().gap_2();
        if !self.changes.is_empty() {
            body = body.child(heading("Since the last review"));
            for line in &self.changes {
                body = body.child(hint(line.clone(), cx).whitespace_normal());
            }
        }
        body.child(
            row().child(button("check-again", "Check again", false, cx, |ui, _| {
                if let Some((_, draft, _)) = ui.review.take() {
                    ui.send(Cmd::Preview(draft));
                }
            })),
        )
    }
}

/// While visiting the project's settings, keep the actual input entities
/// (including unsaved edits and picker selections) separate from that form.
pub(super) struct Editor {
    fields: HashMap<String, Field>,
    pickers: HashMap<choices::Field, choices::Picker>,
    draft: Draft,
    setup: Option<Repair>,
}

impl Ui {
    pub(super) fn resume_editor(&mut self, destination: Page) -> bool {
        let Some(editor) = self.suspended.take() else {
            return false;
        };
        if !matches!(destination, Page::New | Page::Projects)
            || !self.view.state.projects.contains_key(&self.new_project)
        {
            return false;
        }
        self.provider_checks.clear();
        self.fields = editor.fields;
        // Rebuild inherited agent fields from the newly saved defaults.
        // A displayed default must not turn into a manual override.
        for (i, job) in editor.draft.work.iter().enumerate() {
            if job.assignment.agent.is_none() {
                self.fields.remove(&format!("agent{i}"));
            }
        }
        self.pickers = editor.pickers;
        self.page = Page::New;
        self.role = None;
        self.remove_role = None;
        self.mentions = Default::default();
        self.error = None;
        self.review = None;
        self.checks.clear();
        self.suggestions.clear();
        self.comparison.blocked = None;
        self.notice = Some("Draft restored. Review the current settings before starting.".into());
        true
    }

    pub(super) fn leave_for_settings(&mut self, setup: Option<Repair>, cx: &Ctx) {
        if self.pending
            || self.command.is_some()
            || self.pending_attachments != 0
            || self.page != Page::New
        {
            self.error = Some("Wait for the pending operation, then open settings again.".into());
            return;
        }
        let Some(draft) = self.task_draft(cx) else {
            return;
        };
        let Some(project) = self.view.state.projects.get(&self.new_project).cloned() else {
            return;
        };
        self.suspended = Some(Editor {
            fields: std::mem::take(&mut self.fields),
            pickers: std::mem::take(&mut self.pickers),
            draft,
            setup,
        });
        if let Some((token, _, _)) = self.review.take()
            && token != LOCAL_PREVIEW
        {
            self.send(Cmd::DiscardReview(token));
        }
        self.error = None;
        self.role = None;
        self.notice = None;
        if let Some(target) = setup {
            self.page = Page::Settings;
            self.focus_input = Some(match target {
                Repair::Provider(p) => format!("{}-cli", p.id()),
                _ => "codex-cli".into(),
            });
        } else {
            self.page = Page::Project(project.id);
            self.edit = project;
            if let Some(c) = &self.view.coordinator {
                self.edit.pin_roles(c);
            }
            self.notice =
                Some("Save or discard project changes to return to the task draft.".into());
        }
    }

    pub(super) fn setup_for_draft(&mut self, window: &mut Window, cx: &mut Ctx) -> Option<Div> {
        let target = self.suspended.as_ref()?.setup?;
        let card = match target {
            Repair::Provider(p) => self.provider_settings(p, window, cx),
            Repair::Codex => self.codex_settings(window, cx),
            _ => return None,
        };
        Some(
            col()
                .child(row().child(button(
                    "resume-draft",
                    "Return to draft",
                    false,
                    cx,
                    |ui, _| {
                        ui.go(Page::New);
                    },
                )))
                .child(hint(
                    "Only saved settings apply. Review the draft again before starting.",
                    cx,
                ))
                .child(card),
        )
    }
    pub(super) fn provider_link(target: Repair, cx: &Ctx) -> Button {
        let (key, name) = match target {
            Repair::Provider(p) => (p.id(), p.label()),
            _ => ("codex", "Codex"),
        };
        button(
            format!("fix-{key}"),
            format!("Open {name} settings"),
            false,
            cx,
            move |ui, cx| ui.leave_for_settings(Some(target), cx),
        )
    }

    pub(super) fn repairs(&self, cx: &Ctx) -> Option<Div> {
        if self.page != Page::New
            || self.review.is_some()
            || !self.checks.iter().any(|c| c.outcome == Outcome::Failed)
        {
            return None;
        }
        let mut options = row().flex_wrap();
        if let Some((i, question)) = self
            .questions
            .iter()
            .filter(|q| q.answer.is_none())
            .enumerate()
            .find(|(_, q)| self.required.contains(&q.text))
        {
            let text = question.text.clone();
            options = options.child(button(
                "fix-question",
                "Answer required question",
                false,
                cx,
                move |ui, _| {
                    if ui
                        .questions
                        .iter()
                        .filter(|q| q.answer.is_none())
                        .nth(i)
                        .is_some_and(|q| q.text == text)
                    {
                        ui.focus_input = Some(format!("ask-{i}"));
                    }
                },
            ));
        }
        if let Some((i, criterion)) = self
            .criteria
            .iter()
            .enumerate()
            .find(|(_, c)| c.check.trim().is_empty())
        {
            let before = criterion.clone();
            options = options.child(
                styled_button(
                    "fix-result",
                    format!("Add check for result {}", i + 1),
                    false,
                    cx,
                )
                .on_click(cx.listener(move |ui, _, window, cx| {
                    if ui.criteria.get(i) != Some(&before) {
                        return;
                    }
                    if ui.criterion != Some(i) {
                        if ui.criterion.is_some()
                            || ["criterion-text", "criterion-check", "criterion-output"]
                                .iter()
                                .any(|key| !ui.val(key, cx).is_empty())
                        {
                            ui.error = Some(
                                "Save the result you are editing before opening another one."
                                    .into(),
                            );
                            cx.notify();
                            return;
                        }
                        ui.edit_criterion(i, window, cx);
                    }
                    ui.focus_input = Some("criterion-check".into());
                    cx.notify();
                })),
            );
        }
        let mut folder = false;
        let mut seen = vec![];
        for target in self
            .checks
            .iter()
            .filter(|c| c.outcome == Outcome::Failed)
            .filter_map(|c| c.repair)
        {
            if seen.contains(&target) {
                continue;
            }
            seen.push(target);
            match target {
                Repair::Folder => folder = true,
                Repair::Codex | Repair::Provider(_) => {
                    options = options.child(Self::provider_link(target, cx))
                }
                Repair::Worker(index, field) => {
                    let (name, key) = match field {
                        AssignmentField::Role => ("workers", "roles".to_owned()),
                        AssignmentField::Agent => ("agent", format!("agent{index}")),
                        AssignmentField::Model => ("model", format!("model{index}")),
                        AssignmentField::Context => ("instructions", format!("extra{index}")),
                        AssignmentField::Reference => ("references", "description".to_owned()),
                        AssignmentField::Scope => ("write scope", format!("scope{index}")),
                        AssignmentField::Resources => ("resources", format!("resources{index}")),
                        AssignmentField::Planned => ("planned inputs", format!("planned{index}")),
                        AssignmentField::Scenario => ("scenario", format!("scenario{index}")),
                        AssignmentField::Account => ("account", format!("account{index}")),
                    };
                    options = options.child(button(
                        format!("fix-{key}-{index}"),
                        format!("Item {} · Edit {name}", index + 1),
                        false,
                        cx,
                        move |ui, cx| {
                            if ui
                                .comparison
                                .blocked
                                .as_ref()
                                .and_then(|d| d.work.get(index))
                                != ui.task_draft(cx).as_ref().and_then(|d| d.work.get(index))
                                || index >= ui.work.len()
                            {
                                ui.error =
                                    Some("This assignment changed. Check the draft again.".into());
                                return;
                            }
                            ui.assignments_open = true;
                            ui.focus_input = Some(key.clone());
                        },
                    ));
                }
            }
        }
        options = options.child(button(
            "fix-project",
            if folder {
                "Edit working directory"
            } else {
                "Project settings"
            },
            false,
            cx,
            move |ui, cx| {
                ui.leave_for_settings(None, cx);
                if folder && ui.suspended.is_some() {
                    ui.focus_input = Some("root".into());
                }
            },
        ));
        Some(options.child(button(
            "recheck-editor",
            "Check again",
            true,
            cx,
            |ui, cx| ui.review_again(cx),
        )))
    }
}

/// Scroll after layout, when the previously collapsed assignments have
/// real bounds. A second render must not pull the reader back.
pub(super) fn reveal(line: Div, active: bool, scroll: &ScrollHandle) -> Div {
    if !active {
        return line;
    }
    let scroll = scroll.clone();
    line.on_children_prepainted(move |bounds, window, cx| {
        if let Some(label) = bounds.first() {
            let mut offset = scroll.offset();
            offset.y += scroll.bounds().origin.y - label.origin.y + px(8.);
            let target = scroll.clone();
            window.defer(cx, move |window, _| {
                target.set_offset(offset);
                window.refresh();
            });
        }
    })
}

pub(super) fn focus_group(button: Button, window: &mut Window, cx: &mut Ctx) -> Button {
    let focus = cx.focus_handle();
    let button = button.track_focus(&focus);
    window.defer(cx, move |w, cx| focus.focus(w, cx));
    button
}

impl Ui {
    pub(super) fn context_sources(&self, index: usize, cx: &Ctx) -> Option<Div> {
        let report = self
            .checks
            .iter()
            .filter_map(|check| check.context.as_ref())
            .find(|report| report.item == index)?;
        let expanded = self.comparison.expanded.contains(&index) || self.review.is_none();
        let mut result = col().gap_1();
        if self.review.is_some() {
            result = result.child(
                row().child(
                    button(
                        format!("context-sources-{index}"),
                        format!(
                            "{} context sources · Item {}",
                            if expanded { "Hide" } else { "Show" },
                            index + 1
                        ),
                        expanded,
                        cx,
                        move |ui, _| {
                            if !ui.comparison.expanded.remove(&index) {
                                ui.comparison.expanded.insert(index);
                            }
                        },
                    )
                    .aria_toggled(choice(expanded)),
                ),
            );
        }
        if expanded {
            result = result.child(heading("Context in assembly order"));
            for source in &report.sources {
                let amount = if source.bytes == 0 {
                    "Already included".into()
                } else {
                    format!("{} bytes", source.bytes)
                };
                result = result
                    .child(hint(format!("{} · {amount}", source.label), cx).whitespace_normal());
            }
            for skill in &report.skills {
                result = result.child(
                    hint(format!("Skill text in assignment · {skill}"), cx).whitespace_normal(),
                );
            }
        }
        Some(result)
    }
}
