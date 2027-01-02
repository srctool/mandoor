//! Reports every launch prerequisite together. Launch still resolves the
//! draft again, so a passing report never replaces the final validation.
use crate::{
    codex::{self, Binary},
    config::*,
    engine::*,
    paths::Paths,
    providers::{self, Installations, Pins, Provider},
    worktree::{self, Repository},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

/// The desktop replaces this unverified result after running the local check.
pub const SIGN_IN: &str = "Codex sign-in";
/// A decision that the user marked as required is still open.
pub const NEED_INPUT: &str = "Need input";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    Passed,
    Failed,
    Unverified,
    /// Launch is allowed, but the user should know.
    Warning,
}
impl Outcome {
    pub fn label(self) -> &'static str {
        match self {
            Self::Passed => "Passed",
            Self::Failed => "Failed",
            Self::Unverified => "Unverified",
            Self::Warning => "Warning",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Repair {
    Worker(usize, AssignmentField),
    Codex,
    Provider(Provider),
    Folder,
}

/// Display metadata for one reviewed assignment. Not part of the
/// worker prompt, capability, saved draft or persistent journal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextReport {
    pub item: usize,
    pub sources: Vec<ContextSource>,
    pub skills: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    pub name: String,
    pub outcome: Outcome,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repair: Option<Repair>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<ContextReport>,
}

#[derive(Default)]
pub(crate) struct Report {
    pub checks: Vec<Check>,
    pub configs: Vec<Resolved>,
    pub pins: Pins,
    pub repository: Option<Repository>,
    pub memory: Vec<crate::memory::Recalled>,
    pub questions: Vec<crate::interview::Question>,
    pub suggestions: Vec<crate::suggest::Suggestion>,
}
impl Report {
    fn add(&mut self, name: impl Into<String>, outcome: Outcome, reason: impl Into<String>) {
        self.checks.push(Check {
            name: name.into(),
            outcome,
            reason: reason.into(),
            repair: None,
            context: None,
        });
    }
    fn target(&mut self, repair: Repair) {
        if let Some(last) = self.checks.last_mut()
            && last.outcome == Outcome::Failed
        {
            last.repair = Some(repair);
        }
    }
    fn check<T>(
        &mut self,
        name: impl Into<String>,
        result: Result<T>,
        reason: impl FnOnce(&T) -> String,
    ) -> Option<T> {
        match result {
            Ok(value) => {
                self.add(name, Outcome::Passed, reason(&value));
                Some(value)
            }
            Err(err) => {
                self.add(name, Outcome::Failed, format!("{err:#}"));
                None
            }
        }
    }
    pub fn preview_only(&self) -> bool {
        self.configs
            .iter()
            .any(|c| Provider::from_adapter(&c.adapter).is_some() && !providers::runs(&c.adapter))
    }
    /// A prompt would leave Mandoor.
    pub fn external(&self) -> bool {
        self.configs.iter().any(|c| !c.can().simulated)
    }
    pub fn uses(&self, adapter: &str) -> bool {
        self.configs.iter().any(|r| r.adapter == adapter)
    }
    /// One line for clients that only display an error.
    pub fn failure(&self) -> Option<String> {
        let mut failed = self.checks.iter().filter(|c| c.outcome == Outcome::Failed);
        let first = failed.next()?;
        let more = match failed.count() {
            0 => String::new(),
            n => format!(" ({n} more failed)"),
        };
        Some(format!("{} · {}{more}", first.name, first.reason))
    }
}

pub(crate) fn run(
    paths: &Paths,
    state: &State,
    coordinator: &Coordinator,
    draft: &Draft,
    on_disk: Result<Option<Coordinator>>,
    installations: &Installations,
    cli: impl FnOnce() -> Result<Binary>,
) -> Result<Report> {
    let project = state.project(draft.project)?;
    let mut report = Report::default();
    if let Err(error) = draft.validate() {
        for (i, job) in draft.work.iter().take(64).enumerate() {
            // Without a valid order nobody knows what comes earlier.
            let levels = draft.levels();
            for (label, field, validation) in [
                (
                    "Resources of item",
                    AssignmentField::Resources,
                    job.assignment.check_resources(draft.mode),
                ),
                (
                    "Write scope of worker",
                    AssignmentField::Scope,
                    worktree::check_scope(&job.scope),
                ),
                (
                    "Planned inputs of item",
                    AssignmentField::Planned,
                    levels.and_then(|_| draft.check_planned(i)),
                ),
            ] {
                if let Err(err) = validation {
                    report.add(
                        format!("{label} {}", i + 1),
                        Outcome::Failed,
                        format!("{err:#}"),
                    );
                    report.target(Repair::Worker(i, field));
                }
            }
        }
        if !report.checks.is_empty() {
            return Ok(report);
        }
        return Err(error);
    }
    report.check(
        "Autonomy",
        crate::autonomy::effective(project.autonomy, draft),
        |level| format!("{}. {}", level.label(), level.effect()),
    );
    if let Some(limit) = draft.attempt_limit {
        let count = draft.work.len();
        if usize::from(limit) < count {
            report.add("Attempt limit", Outcome::Warning, format!("{limit} attempts for {count} items. Some work or checks will need approval for another attempt."));
        } else {
            report.add(
                "Attempt limit",
                Outcome::Passed,
                format!("{limit} attempts including retries and replacement sessions."),
            );
        }
    }
    if let Some(source) = draft.work.iter().find_map(|w| w.proposed) {
        report.check(format!("Plan #{}", source.plan), crate::proposal::sources(state, draft), |items| {
            let count = items.iter().flatten().count();
            format!("{count} of {} assignments match the plan. Added or edited work is attributed to you.", items.len())
        });
    }
    report.check(
        "Project folder",
        std::fs::read_dir(&project.root).with_context(|| {
            format!(
                "Cannot read {}. Restore it or edit the project",
                project.root.display()
            )
        }),
        |_| project.root.display().to_string(),
    );
    report.target(Repair::Folder);
    report.check(
        "Coordinator",
        on_disk.and_then(|disk| {
            ensure!(
                disk.as_ref() == Some(coordinator),
                "Coordinator changed. Reload and review the task."
            );
            Ok(())
        }),
        |_| coordinator.name.clone(),
    );
    if let Some(stamp) = &draft.workflow {
        report.check("Workflow", stamp.check(project, coordinator), |_| {
            "Preset and module evidence verified".into()
        });
    }
    report.suggestions = crate::suggest::suggest(project, coordinator, &draft.work);
    let recalled = match &draft.memory {
        Some(_) => Ok(vec![]),
        None => crate::memory::recall(paths, project, draft, crate::runtime::now()),
    };
    match recalled {
        Ok(notes) => {
            let used: Vec<_> = notes.iter().filter(|n| n.used).collect();
            let stale = used.iter().filter(|n| !n.stale.is_empty()).count();
            if !used.is_empty() {
                let (outcome, warning) = match stale {
                    0 => (Outcome::Passed, String::new()),
                    n => (
                        Outcome::Warning,
                        format!(". {n} of them link to files that changed since then"),
                    ),
                };
                let reason = format!("{} saved note(s) join the prompt{warning}", used.len());
                report.add("Project memory", outcome, reason);
            }
            report.memory = notes;
        }
        Err(err) => report.add("Project memory", Outcome::Failed, format!("{err:#}")),
    }
    let memory = match &draft.memory {
        Some(text) => text.clone(),
        None => crate::memory::section(&report.memory),
    };
    // A running task keeps its brief. Ask needs no decisions.
    if draft.mode != RunMode::Ask && draft.memory.is_none() {
        report.questions = crate::interview::for_draft(draft, &report.memory);
        let open: Vec<_> = report
            .questions
            .iter()
            .filter(|q| q.answer.is_none())
            .collect();
        // A plan may still weigh the options.
        let needed = open
            .iter()
            .find(|q| draft.mode == RunMode::Task && draft.required.contains(&q.text));
        match open.len() {
            _ if report.questions.is_empty() => {}
            _ if let Some(q) = needed => report.add(
                NEED_INPUT,
                Outcome::Failed,
                format!("{} Answer it, or mark it as optional", q.text),
            ),
            0 => report.add(
                "Open questions",
                Outcome::Passed,
                "Every question has an answer",
            ),
            n => report.add(
                "Open questions",
                Outcome::Warning,
                format!("{n} still open in this brief. Answer them or start anyway"),
            ),
        }
        for (item, line) in crate::interview::overruled(draft, &report.questions) {
            report.add(
                "Instructions",
                Outcome::Warning,
                format!(
                    "Item {} still says “{line}”. Your answer says something else",
                    item + 1
                ),
            );
        }
        if draft.remember {
            let notes = crate::interview::decisions(&report.questions, &report.memory);
            report.check(
                "Save answers",
                notes
                    .iter()
                    .try_for_each(|n| crate::memory::check(&n.text, &n.why)),
                |_| format!("{} answer(s) become project notes at launch", notes.len()),
            );
        }
    }
    if !draft.criteria.is_empty() {
        report.check("Results", draft.ready(), |_| {
            format!(
                "{} result(s) with an owner and a check",
                draft.criteria.len()
            )
        });
    }
    let mut accounts = vec![];
    for (i, job) in draft.work.iter().enumerate() {
        let mut field = AssignmentField::Agent;
        let mut trace = Trace::default();
        let trace_report = |trace: Trace| ContextReport {
            item: i,
            sources: trace.sources,
            skills: if draft.workflow.is_some() {
                coordinator
                    .catalog
                    .matching_skills(&job.assignment.instructions)
            } else {
                vec![]
            },
        };
        let label = format!("Worker {} · {}", i + 1, job.assignment.role);
        planned_inputs(&mut report, draft, project, i);
        let resolved = project
            .resolve_at(coordinator, &job.assignment, &mut field, Some(&mut trace))
            .map(|r| r.with_local_model(installations));
        // A file that is not there yet can still be somebody's result.
        let missing = (job.assignment.references.iter()).find(|f| !project.root.join(f).exists());
        let resolved = match (resolved, missing) {
            (Err(err), Some(file))
                if field == AssignmentField::Reference && !job.after.is_empty() =>
            {
                Err(err.context(format!(
                    "If earlier work creates {}, name it as a planned input instead of a reference",
                    file.display()
                )))
            }
            (resolved, _) => resolved,
        };
        let Some(config) = report.check(label.clone(), resolved, |r| {
            format!(
                "{} / {}. Instructions and references resolved",
                r.agent, r.model
            )
        }) else {
            if !trace.sources.is_empty()
                && let Some(check) = report.checks.last_mut()
            {
                check.context = Some(trace_report(trace));
            }
            report.target(Repair::Worker(i, field));
            continue;
        };
        let mut config = draft.mode.restrict(config);
        let criteria = draft.criteria_for(i);
        let base = config.context.len();
        let memory_sources = report
            .memory
            .iter()
            .filter(|n| n.used)
            .map(|n| {
                format!(
                    "#{}{}",
                    n.entry.id,
                    if n.stale.is_empty() { "" } else { " (stale)" }
                )
            })
            .collect::<Vec<_>>();
        let source = if memory_sources.is_empty() {
            "Saved task memory".to_owned()
        } else {
            format!("Project memory · {}", memory_sources.join(", "))
        };
        trace.add(source, memory.len());
        trace.add("Results and checks", criteria.len());
        let budget = report.check(
            format!("{label} · Context budget"),
            config.include_task(&memory, &criteria),
            |_| {
                format!(
                    "{} · Instructions and references {base} · Memory {} · Results {}",
                    config.context_usage(),
                    memory.len(),
                    criteria.len()
                )
            },
        );
        if let Some(check) = report.checks.last_mut() {
            check.context = Some(trace_report(trace));
        }
        if budget.is_none() {
            report.target(Repair::Worker(i, AssignmentField::Context));
            continue;
        }
        if config.adapter == CODEX {
            accounts.push((i, config.account.clone()));
        }
        if let Some(provider) = Provider::from_adapter(&config.adapter)
            && !providers::runs(&config.adapter)
        {
            let result = if !draft.mode.read_only()
                || config.writes != Policy::Deny
                || job.scenario != Scenario::Complete
            {
                Err(anyhow::anyhow!(
                    "{} supports local Ask and Plan previews only. Execution is disabled.",
                    provider.label()
                ))
            } else {
                provider.preview(installations.get(&provider), &config.model)
            };
            match result {
                Ok(message) => report.add(
                    format!("{label} · Local preview"),
                    Outcome::Unverified,
                    message,
                ),
                Err(err) => report.add(
                    format!("{label} · Local preview"),
                    Outcome::Failed,
                    err.to_string(),
                ),
            }
            report.target(Repair::Worker(
                i,
                if draft.mode.read_only() {
                    AssignmentField::Model
                } else {
                    AssignmentField::Agent
                },
            ));
            report.configs.push(config);
            continue;
        }
        report.check(
            format!("{label} · Permissions"),
            verify(&config, draft.mode, job.scenario),
            |_| {
                let simulated = if job.scenario.edits() {
                    "Writes in its own worktree"
                } else if config.adapter == MOCK {
                    "Simulated writes"
                } else {
                    "Writes"
                };
                format!("{simulated} {}", config.writes.label().to_lowercase())
            },
        );
        let target = if config.adapter == MOCK && job.scenario.edits() {
            AssignmentField::Scenario
        } else if draft.mode.read_only() && job.scenario == Scenario::Complete {
            AssignmentField::Model
        } else {
            AssignmentField::Agent
        };
        report.target(Repair::Worker(i, target));
        report.configs.push(config);
    }
    if let Some(seconds) = project.mock_reply_timeout_seconds
        && report.configs.iter().any(|config| config.adapter == MOCK)
    {
        report.add(
            "Simulation reply timeout", Outcome::Warning,
            format!("After {seconds} seconds without a reply, the waiting simulation fails. No action is approved."),
        );
    }
    if !draft.attachments.is_empty() {
        report.check(
            "Attachments",
            check_attachments(paths, draft, &report.configs.clone()),
            |_| {
                let names: Vec<_> = draft.attachments.iter().map(|a| a.label()).collect();
                names.join(", ")
            },
        );
    }
    let edits = draft.work.iter().filter(|w| w.scenario.edits()).count();
    if edits > 0 {
        report.repository = report.check("Worktrees", worktree::survey(&project.root), |r| {
            format!(
                "{edits} separate worktree(s) start from commit {}. Results combine on a new branch named mandoor/<task>/combined. Your checkout stays unchanged",
                &r.base[..10]
            )
        });
        report.target(Repair::Folder);
        if let Some(repository) = report.repository.clone() {
            match worktree::uncommitted(&project.root) {
                Ok(0) => {}
                Ok(n) => report.add(
                    "Uncommitted changes",
                    Outcome::Warning,
                    format!("{n} uncommitted file(s) will be missing from the worktrees. Commit them first if the work needs them"),
                ),
                Err(err) => report.add("Uncommitted changes", Outcome::Unverified, format!("{err:#}")),
            }
            match worktree::ignored(&repository.root) {
                Ok(names) if names.is_empty() => {}
                Ok(names) => {
                    let more = match names.len().saturating_sub(5) {
                        0 => String::new(),
                        n => format!(" and {n} more"),
                    };
                    let names: Vec<_> = names
                        .iter()
                        .take(5)
                        .map(|name| name.chars().take(80).collect::<String>())
                        .collect();
                    report.add(
                        "Ignored files",
                        Outcome::Warning,
                        format!(
                            "The worktrees will not contain {}{more}. Mandoor never copies them. Make sure the work and its check can run without them",
                            names.join(", ")
                        ),
                    );
                }
                Err(err) => report.add("Ignored files", Outcome::Unverified, format!("{err:#}")),
            }
        }
    }
    if let Some(command) = project.check.as_ref().filter(|_| edits > 0) {
        report.add(
            "Check after each merge",
            Outcome::Passed,
            format!("Runs in the combined worktree with your account's access: {command}"),
        );
    }
    if edits > 1 {
        let shared = draft
            .shared_writes()
            .into_iter()
            .take(6)
            .map(|pair| {
                format!(
                    "{} and {} · {}",
                    pair.first + 1,
                    pair.second + 1,
                    pair.targets.join(", ")
                )
            })
            .collect::<Vec<_>>();
        let (outcome, reason) = if shared.is_empty() {
            (
                Outcome::Passed,
                "Simultaneous workers change different files".into(),
            )
        } else {
            (
                Outcome::Warning,
                format!(
                    "These workers can change the same files at the same time: {}. Separate their scopes or let one wait",
                    shared.join("; ")
                ),
            )
        };
        report.add("Write scopes", outcome, reason);
    }
    // No supported adapter edits files yet. Refuse instead of assuming that
    // simultaneous writers would have separate workspaces.
    let writers = report
        .configs
        .iter()
        .filter(|r| !r.can().edits && r.writes != Policy::Deny)
        .count();
    if writers == 0 && edits == 0 {
        report.add(
            "Workspace",
            Outcome::Passed,
            "No worker can change project files",
        );
    } else if writers > 0 {
        report.add(
            "Workspace",
            Outcome::Failed,
            format!("{writers} worker(s) could edit the same folder. Isolation is unavailable."),
        );
    }
    if report.preview_only() && report.uses(CODEX) {
        report.add(
            "Mixed providers",
            Outcome::Failed,
            "Keep preview-only agents separate from live Codex requests",
        );
    }
    if report.uses(CODEX) {
        report.pins.codex = report.check("Codex CLI", cli(), |_| "Executable found".into());
        report.target(Repair::Codex);
        if let Some((_, settings)) = Settings::load(paths)? {
            for (index, account) in accounts {
                report.check(
                    format!("Worker {} · Codex account", index + 1),
                    crate::accounts::find(&settings.codex_accounts, account.as_deref()),
                    |a| a.map_or_else(|| "CLI default".into(), |a| a.label.clone()),
                );
                report.target(if draft.mode.read_only() {
                    Repair::Worker(index, AssignmentField::Account)
                } else {
                    Repair::Codex
                });
            }
        }
        report.add(
            SIGN_IN,
            Outcome::Unverified,
            "Checked again before the prompt is sent",
        );
        report.add(
            "Codex model and quota",
            Outcome::Unverified,
            "The provider checks these on submission",
        );
    }
    for provider in Provider::ALL {
        if !providers::runs(provider.id()) || !report.uses(provider.id()) {
            continue;
        }
        let pinned = installations
            .get(&provider)
            .with_context(|| format!("Set up {} in Settings", provider.label()))
            .and_then(|install| provider.pin(install));
        if let Some(pinned) = report.check(format!("{} CLI", provider.label()), pinned, |_| {
            "Executable found. Options and sign-in are checked again before the prompt is sent"
                .into()
        }) {
            report.pins.providers.insert(provider, pinned);
        } else {
            report.target(Repair::Provider(provider));
        }
    }
    let (used, queued) = state.usage(project.id);
    if draft.token_budget.is_some() && report.configs.len() == draft.work.len() {
        match crate::budget::review(draft, &report.configs) {
            Ok((enough, text)) => report.add(
                "Token budget",
                if enough {
                    Outcome::Passed
                } else {
                    Outcome::Warning
                },
                text,
            ),
            Err(error) => report.add("Token budget", Outcome::Failed, format!("{error:#}")),
        }
    }
    let tokens = crate::budget::needs(draft, &report.configs).unwrap_or_default();
    let first_round = state.capacity(project.id)?.first_round(draft, &tokens)?;
    let levels = draft.levels()?;
    let first = levels.iter().filter(|level| **level == 0).count();
    let waiting = levels.len() - first;
    if waiting > 0 {
        let widest = levels
            .iter()
            .map(|level| levels.iter().filter(|other| *other == level).count())
            .max();
        report.add(
            "Order",
            Outcome::Passed,
            if widest == Some(1) {
                "Every item waits for the one before, so nothing runs in parallel".into()
            } else {
                format!("{first} start together. {waiting} wait for earlier work")
            },
        );
    }
    if draft.release && report.configs.len() == draft.work.len() {
        report.check(
            "Independent review",
            draft.independent_review(&report.configs),
            |_| if draft.edits() {
                "A separate read-only worker waits for every author. Git will verify the combined commit at the start and end of each final check.".into()
            } else {
                "A separate read-only worker waits for every author".into()
            },
        );
    }
    let start = first_round.starts.len();
    let admission = match draft.work.len() - start {
        0 => format!("{start} worker(s) can start now"),
        wait if draft.attempt_limit.is_some()
            || draft.token_budget.is_some()
            || draft
                .work
                .iter()
                .any(|w| !w.assignment.exclusive.is_empty()) =>
        {
            format!(
                "{start} can start now. {wait} will wait for dependencies, resources, capacity or an approved allowance"
            )
        }
        wait if waiting > 0 => {
            format!("{start} can start now. {wait} will wait for a slot or earlier work")
        }
        wait => format!("{start} can start now. {wait} will wait for a slot"),
    };
    report.add(
        "Capacity",
        Outcome::Passed,
        format!(
            "{used}/{} slots in use, {queued} queued. {admission}",
            project.limit()
        ),
    );
    Ok(report)
}

/// Shared with the launch itself, which may happen long after the review.
pub(crate) fn check_attachments(paths: &Paths, draft: &Draft, configs: &[Resolved]) -> Result<()> {
    crate::attachments::verify(paths, &draft.attachments)?;
    for config in configs {
        ensure!(
            draft.attachments.is_empty() || config.can().attachments,
            "{} cannot receive attachments yet. Remove them or use @ for project files",
            config.agent
        );
    }
    Ok(())
}

/// Adapter rules shared by the report and the final launch validation.
pub(crate) fn verify(config: &Resolved, mode: RunMode, scenario: Scenario) -> Result<()> {
    if let Some(provider) = Provider::from_adapter(&config.adapter) {
        if providers::runs(&config.adapter) {
            return provider.validate_run(config, mode, scenario);
        }
        anyhow::bail!(
            "{} can only preview Ask and Plan locally. Execution is disabled.",
            provider.label()
        );
    }
    config.can().verify_policy(config.writes)?;
    match config.adapter.as_str() {
        MOCK => {
            ensure!(
                !scenario.edits() || (mode == RunMode::Task && config.writes == Policy::Allow),
                "File edits need a Task worker with writes allowed"
            );
            Ok(())
        }
        CODEX => codex::validate(config, mode, scenario),
        other => anyhow::bail!("Adapter {other} is unavailable in this build"),
    }
}

/// Who creates each planned input of an item, and who checks it.
fn planned_inputs(report: &mut Report, draft: &Draft, project: &Project, item: usize) {
    for file in &draft.work[item].assignment.planned {
        let name = format!("Worker {} · Planned input", item + 1);
        let from = draft.producers(item, file);
        let items: Vec<_> = from.iter().map(|n| (n + 1).to_string()).collect();
        let by = format!("{file} · Created by item {}", items.join(" or "));
        let checked = (draft.criteria.iter())
            .any(|c| c.verifier.is_some() && c.owner.is_some_and(|owner| from.contains(&owner)));
        if project.root.join(file).exists() {
            report.add(
                name,
                Outcome::Warning,
                format!("{by}. The project already has this file. The item waits until earlier work changes it"),
            );
        } else if !checked {
            report.add(
                name,
                Outcome::Warning,
                format!("{by}. Nobody checks a result of that work before it is used"),
            );
        } else {
            report.add(name, Outcome::Passed, by);
        }
    }
}
