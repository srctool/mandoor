//! Reports every launch prerequisite together. Launch still resolves the
//! draft again, so a passing report never replaces the final validation.
use crate::{
    codex::{self, Binary},
    config::*,
    engine::*,
    paths::Paths,
    worktree::{self, Repository},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

/// The desktop replaces this unverified result after running the local check.
pub const SIGN_IN: &str = "Codex sign-in";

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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    pub name: String,
    pub outcome: Outcome,
    pub reason: String,
}

#[derive(Default)]
pub(crate) struct Report {
    pub checks: Vec<Check>,
    pub configs: Vec<Resolved>,
    pub binary: Option<Binary>,
    pub repository: Option<Repository>,
}
impl Report {
    fn add(&mut self, name: impl Into<String>, outcome: Outcome, reason: impl Into<String>) {
        self.checks.push(Check {
            name: name.into(),
            outcome,
            reason: reason.into(),
        });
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
    cli: impl FnOnce() -> Result<Binary>,
) -> Result<Report> {
    draft.validate()?;
    let project = state.project(draft.project)?;
    let mut report = Report::default();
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
    for (i, job) in draft.work.iter().enumerate() {
        let label = format!("Worker {} · {}", i + 1, job.assignment.role);
        let Some(config) = report.check(
            label.clone(),
            project.resolve(coordinator, &job.assignment),
            |r| {
                format!(
                    "{} / {}. Instructions and references resolved",
                    r.agent, r.model
                )
            },
        ) else {
            continue;
        };
        let config = draft.mode.restrict(config);
        report.check(
            format!("{label} · Permissions"),
            verify(&config, draft.mode, job.scenario),
            |_| {
                let simulated = if job.scenario == Scenario::Edit {
                    "Writes in its own worktree"
                } else if config.adapter == MOCK {
                    "Simulated writes"
                } else {
                    "Writes"
                };
                format!("{simulated} {}", config.writes.label().to_lowercase())
            },
        );
        report.configs.push(config);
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
    let edits = draft
        .work
        .iter()
        .filter(|w| w.scenario == Scenario::Edit)
        .count();
    if edits > 0 {
        report.repository = report.check("Worktrees", worktree::survey(&project.root), |r| {
            format!(
                "{edits} separate worktree(s) start from commit {}. Results combine on a new branch named mandoor/<task>/combined. Your checkout stays unchanged",
                &r.base[..10]
            )
        });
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
        // Ordered work sees the earlier result. Only simultaneous work collides.
        let order: Vec<_> = draft.work.iter().map(|w| w.after.clone()).collect();
        let mut shared = vec![];
        for (i, a) in draft.work.iter().enumerate() {
            for (j, b) in draft.work.iter().enumerate().skip(i + 1) {
                if a.scenario == Scenario::Edit
                    && b.scenario == Scenario::Edit
                    && !upstream(&order, i).contains(&j)
                    && !upstream(&order, j).contains(&i)
                    && worktree::overlap(&a.scope, &b.scope)
                {
                    shared.push(format!("{} and {}", i + 1, j + 1));
                }
            }
        }
        let (outcome, reason) = if shared.is_empty() {
            (
                Outcome::Passed,
                "Simultaneous workers change different files".into(),
            )
        } else {
            shared.truncate(6);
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
        .filter(|r| r.adapter != MOCK && r.writes != Policy::Deny)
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
    if report.uses(CODEX) {
        report.binary = report.check("Codex CLI", cli(), |_| "Executable found".into());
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
    let (used, queued) = state.usage(project.id);
    let free = (project.limit() as usize)
        .saturating_sub(used)
        .min((GLOBAL_LIMIT as usize).saturating_sub(state.occupied()));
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
            |_| "A separate read-only worker waits for every author".into(),
        );
    }
    let start = first.min(free);
    let admission = match draft.work.len() - start {
        0 => format!("{start} worker(s) can start now"),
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
            draft.attachments.is_empty() || crate::mock::capabilities(&config.adapter).attachments,
            "{} cannot receive attachments yet. Remove them or use @ for project files",
            config.agent
        );
    }
    Ok(())
}

/// Adapter rules shared by the report and the final launch validation.
pub(crate) fn verify(config: &Resolved, mode: RunMode, scenario: Scenario) -> Result<()> {
    crate::mock::capabilities(&config.adapter).verify_policy(config.writes)?;
    match config.adapter.as_str() {
        MOCK => {
            ensure!(
                scenario != Scenario::Edit
                    || (mode == RunMode::Task && config.writes == Policy::Allow),
                "File edits need a Task worker with writes allowed"
            );
            Ok(())
        }
        CODEX => codex::validate(config, mode, scenario),
        other => anyhow::bail!("Adapter {other} is unavailable in this build"),
    }
}
