//! What moves an expected result forward now. Activity is reported apart
//! from verification, so a busy worker never looks like a finished result.
use crate::{
    criteria::Progress,
    engine::{Id, RunMode, State, Status, Task, Worker},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Now {
    pub worker: Id,
    pub status: Status,
    pub reason: Option<String>,
    /// Nothing moves on before the user decides.
    pub decide: bool,
}

/// What an ended task leaves behind, in the order a user asks for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub lines: Vec<(&'static str, String)>,
    /// What the user can run, by the line it belongs to. Mandoor never does.
    pub commands: Vec<(&'static str, String)>,
}

const LISTED: usize = 3;

impl State {
    /// `None` while work is open and for answers, which speak for themselves.
    pub fn outcome(&self, task: &Task, branch: &str) -> Option<Outcome> {
        let summary = self.session_summary(task);
        let ended = self.settled(task) || self.awaiting_release(task);
        if task.mode != RunMode::Task || !ended {
            return None;
        }
        let mut lines = vec![];
        if !summary.remaining.is_empty() {
            let (left, all) = (summary.remaining.len(), summary.total);
            lines.push((
                "Unfinished",
                format!("{left} of {all} work items did not finish"),
            ));
        }
        if task.criteria.is_empty() {
            lines.push((
                "Outcome",
                "No expected result was defined, so nothing was verified".into(),
            ));
        } else {
            lines.push((
                "Outcome",
                format!(
                    "{} of {} results verified by another worker",
                    summary.passed,
                    task.criteria.len()
                ),
            ));
            let open = (summary.results.iter()).filter(|(_, p)| *p != Progress::Passed);
            let open: Vec<_> = open
                .map(|(n, p)| format!("{} ({})", task.criteria[*n].text, p.label()))
                .collect();
            if !open.is_empty() {
                let more = open.len().saturating_sub(LISTED);
                let mut text = open[..open.len().min(LISTED)].join("; ");
                if more > 0 {
                    text.push_str(&format!(" and {more} more"));
                }
                lines.push(("Not verified", text));
            }
        }
        let changed = (task.combined.as_ref()).filter(|c| c.tip != c.repository.base);
        let mut commands = vec![];
        if let Some(combined) = changed {
            let files: std::collections::BTreeSet<_> = (self.members(task))
                .filter_map(|w| w.workspace.as_ref().filter(|w| w.merged))
                .flat_map(|w| &w.files)
                .collect();
            lines.push((
                "Where it is",
                format!(
                    "Branch {branch} at {:.12} with {} changed file(s)",
                    combined.tip,
                    files.len()
                ),
            ));
            lines.push((
                "Your project",
                "Your own files are unchanged. Only branches were added to its repository".into(),
            ));
            if let Some(check) = &combined.check {
                lines.push(("Project check", format!("{check} passed on this revision")));
            }
            lines.push((
                "Try it",
                "Mandoor cannot start a preview yet. Run this in the project folder to open the result next to it".into(),
            ));
            commands.push((
                "Try it",
                format!(
                    "git worktree add --detach ../mandoor-{} {:.12}",
                    task.id, combined.tip
                ),
            ));
            let keep = if self.awaiting_release(task) {
                "Decide on the release first"
            } else if task.decision.as_ref().is_some_and(|d| !d.approved) {
                "You rejected this release. Its branch stays for another look"
            } else {
                commands.push(("Keep it", format!("git merge {branch}")));
                commands.push(("Undo the merge", "git reset --merge ORIG_HEAD".into()));
                "Merge the branch into the one you have open. Commit or stash your own changes first. You can undo the merge directly afterwards, before you commit or push"
            };
            lines.push(("Keep it", keep.into()));
            lines.push((
                "Share it",
                "Mandoor never pushes, packages or publishes a result. That stays your own step"
                    .into(),
            ));
        } else {
            lines.push(("Where it is", "In the worker results below".into()));
            lines.push((
                "Your project",
                "Unchanged. No worker change was combined".into(),
            ));
        }
        if self.members(task).all(|w| w.config.can().simulated) {
            lines.push((
                "Simulated",
                "No model did this work, and no reviewer read it".into(),
            ));
        }
        Some(Outcome { lines, commands })
    }
    fn decides(&self, w: &Worker) -> bool {
        use Status::*;
        w.needs_consent()
            || (w.hold.is_some() && !w.status().terminal())
            || matches!(
                self.display_status(w),
                WaitingApproval | WaitingInput | Interrupted | Failed | Cancelled
            )
    }
    /// The worker at the front of the work for result `n`. `None` once it
    /// passed, or while the release or the whole task waits for the user.
    pub fn now_for(&self, task: &Task, n: usize) -> Option<Now> {
        let criterion = task.criteria.get(n)?;
        let progress = self.progress(task, n);
        if progress == Progress::Passed {
            return None;
        }
        let latest = |id: Option<Id>| id.and_then(|id| self.latest(id));
        let mut at = [latest(criterion.owner), latest(criterion.verifier)]
            .into_iter()
            .flatten()
            .find(|w| !w.done())
            .or_else(|| {
                // Both ended, and only a correction or a new check helps.
                let open = [Progress::Rejected, Progress::Outdated].contains(&progress);
                open.then(|| latest(criterion.verifier)).flatten()
            })?;
        let mut seen = vec![at.id];
        while at.status() == Status::Queued && !self.decides(at) {
            let before = self.waits_for(at);
            let fresh = || before.iter().filter(|w| !seen.contains(&w.id));
            let Some(next) = fresh()
                .find(|w| self.decides(w))
                .or_else(|| fresh().find(|w| w.status() != Status::Queued))
                .or_else(|| fresh().next())
            else {
                break;
            };
            at = next;
            seen.push(at.id);
        }
        Some(Now {
            worker: at.id,
            status: self.display_status(at),
            reason: self.session_reason(at),
            decide: at.done() || self.decides(at),
        })
    }
}
