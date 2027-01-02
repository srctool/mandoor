//! Ends work the user no longer trusts. The kill is saved before anything
//! stops, so a restart continues it. A worker counts as killed only after its
//! process, Git work and merge have ended.
use crate::{
    config::{Assignment, Coordinator, Resolved},
    engine::*,
    providers,
};
use crate::{
    paths::Paths,
    workspace,
    worktree::{self, Contents},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

const MAX_TEXT: usize = 2000;

/// Killed work that starts again, as the user reviews it. The runtime builds
/// it again before it acts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Restart {
    pub task: Id,
    pub worker: Option<Id>,
    pub correction: String,
    pub items: Vec<Item>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub worker: Id,
    pub assignment: Assignment,
    pub config: Resolved,
}

/// What killed workers left in their own worktrees.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changes {
    pub task: Id,
    pub items: Vec<Changed>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changed {
    pub worker: Id,
    pub branch: String,
    pub found: Contents,
}
/// Reads only.
pub(crate) fn changes(paths: &Paths, state: &State, task: Id) -> Result<Changes> {
    let found = state.tasks.get(&task).context("Task not found")?;
    let root = &found
        .combined
        .as_ref()
        .context("This task has no worktrees")?;
    let root = &root.repository.root;
    let mut items = vec![];
    for w in found.workers.iter().map(|id| &state.workers[id]) {
        let Some(workspace) = w.workspace.as_ref().filter(|_| w.can_discard()) else {
            continue;
        };
        let tree = workspace::tree(paths, task, Some(w.id));
        if let Some(found) = worktree::contents(root, &tree, &workspace.base)? {
            items.push(Changed {
                worker: w.id,
                branch: tree.branch,
                found,
            });
        }
    }
    ensure!(!items.is_empty(), "Killed work left no files behind");
    Ok(Changes { task, items })
}

impl Worker {
    /// Only a confirmed kill, whose files are in its own worktree.
    pub fn can_discard(&self) -> bool {
        self.killed.is_some()
            && self.status() == Status::Cancelled
            && self
                .workspace
                .as_ref()
                .is_some_and(|w| !w.merged && matches!(w.place, Place::Open | Place::Kept(_)))
    }
    pub fn can_kill(&self) -> bool {
        self.replaced_by.is_none()
            && (!self.status().terminal() || self.merging() || self.needs_consent())
            && match self.killed {
                None => true,
                // Try again. An external attempt is verified through its process.
                Some(_) => self.status() == Status::Interrupted && self.config.can().simulated,
            }
    }
    /// Replaces the status label once the user killed this worker.
    pub fn kill_label(&self) -> Option<&'static str> {
        self.killed?;
        Some(match self.status() {
            Status::Cancelled => "Killed",
            Status::Interrupted => "Kill not confirmed",
            _ => "Stopping",
        })
    }
}

impl State {
    /// A confirmed kill only. Otherwise two attempts could run at once.
    pub fn can_restart(&self, w: &Worker) -> bool {
        w.killed.is_some()
            && w.status() == Status::Cancelled
            && w.replaced_by.is_none()
            && w.config.can().retry
            && w.assignment.is_some()
            && self.projects.contains_key(&w.project)
            && self.tasks.get(&w.task).is_some_and(|task| {
                task.mode == RunMode::Task && task.decision.is_none() && task.workers.len() < 100
            })
    }
    /// The original brief and the correction. Nothing the killed worker said
    /// or was allowed to do is included.
    pub(crate) fn restart(
        &self,
        c: &Coordinator,
        task: Id,
        worker: Option<Id>,
        correction: &str,
    ) -> Result<Restart> {
        let correction = correction.trim();
        ensure!(!correction.is_empty(), "Write what to do differently");
        ensure!(
            correction.len() <= MAX_TEXT,
            "Keep the correction below {MAX_TEXT} characters"
        );
        let found = self.tasks.get(&task).context("Task not found")?;
        let items: Vec<_> = found
            .workers
            .iter()
            .filter(|id| worker.is_none_or(|w| w == **id))
            .map(|id| &self.workers[id])
            .filter(|w| self.can_restart(w))
            .map(|w| {
                let mut assignment = w.assignment.clone().context("Missing assignment")?;
                let text = format!("{}\n\nCorrection: {correction}", assignment.instructions);
                assignment.instructions = text.trim().into();
                let mut config = self.project(w.project)?.resolve(c, &assignment)?;
                config.include_task(&found.memory, &w.criteria)?;
                crate::preflight::verify(&config, found.mode, w.scenario)?;
                ensure!(
                    config.writes == w.config.writes,
                    "{} has a different write policy now. Start a new task to review it",
                    config.name
                );
                Ok(Item {
                    worker: w.id,
                    assignment,
                    config,
                })
            })
            .collect::<Result<_>>()?;
        ensure!(
            !items.is_empty(),
            "Only killed work with a confirmed stop can start again"
        );
        Ok(Restart {
            task,
            worker,
            correction: correction.into(),
            items,
        })
    }
    pub(crate) fn apply_kill(&mut self, ids: &[Id], reason: &Reason, now: u64) -> Result<()> {
        ensure!(!ids.is_empty(), "Nothing is left to kill");
        for id in ids {
            let w = self.workers.get_mut(id).context("Missing worker")?;
            ensure!(w.can_kill(), "Worker #{id} already ended");
            let idle = w.status() == Status::Queued || w.quota_blocked();
            let external = providers::external(&w.config.adapter);
            let (status, message) = match w.status() {
                _ if idle => (Status::Cancelled, "Killed before it started"),
                // Its process is unknown, so nothing can be confirmed here.
                Status::Interrupted if external => (
                    Status::Interrupted,
                    "Kill not confirmed. The earlier process may still run",
                ),
                _ => (
                    Status::Stopping,
                    "Killed by you. Waiting for everything to stop",
                ),
            };
            w.killed = Some(now);
            w.progress = Progress {
                response: None,
                reason: Some(reason.clone()),
                status,
                request: None,
                message: message.into(),
                since: now,
                acknowledged: false,
                step: w.progress.step + 1,
            };
        }
        Ok(())
    }
}

impl Engine {
    /// One worker, or everything in the task that has not ended.
    pub fn kill(&mut self, task: Id, worker: Option<Id>, now: u64) -> Result<()> {
        let found = self.state.tasks.get(&task).context("Task not found")?;
        let ids: Vec<_> = match worker {
            Some(id) => {
                ensure!(found.workers.contains(&id), "Worker not found");
                vec![id]
            }
            None => found
                .workers
                .iter()
                .copied()
                .filter(|id| self.state.workers[id].can_kill())
                .collect(),
        };
        let why = match worker {
            Some(_) => "You killed this worker",
            None => "You killed the task",
        };
        let checking = (found.combined.as_ref())
            .is_some_and(|c| c.base_check.step == crate::base_check::Step::Running);
        self.record(now, Change::Kill(ids, Reason::new(Author::User, why)))?;
        if checking {
            // It holds the lock that the undo of a merge needs.
            let change = crate::base_check::BaseChange::Stopped;
            self.record(now, Change::BaseCheck(task, change))?;
        }
        self.schedule(now)
    }
    /// Each attempt starts from the newest combined revision.
    pub(crate) fn restart_killed(&mut self, restart: Restart, now: u64) -> Result<()> {
        for item in restart.items {
            let why = format!("You restarted it with a correction: {}", restart.correction);
            let reason = Reason::new(Author::User, why);
            let change = Change::Restarted(item.worker, item.assignment, item.config, reason);
            self.record(now, change)?;
        }
        self.schedule(now)
    }
    pub(crate) fn discard(&mut self, changes: Changes, now: u64) -> Result<()> {
        for item in changes.items {
            let w = self.state.worker(item.worker)?;
            let mut workspace = w.workspace.clone().context("Missing worktree")?;
            workspace.place = Place::Discarding {
                head: item.found.head,
                mark: item.found.mark,
            };
            self.record(now, Change::Workspace(item.worker, workspace))?;
        }
        Ok(())
    }
    /// Optional, and only after the kill, because the agent would keep working.
    pub fn explain_kill(&mut self, task: Id, text: &str, now: u64) -> Result<()> {
        let text = text.trim();
        ensure!(
            !text.is_empty() && text.len() <= MAX_TEXT,
            "Write a reason of up to {MAX_TEXT} characters"
        );
        self.record(now, Change::KillReason(task, text.into()))
    }
    /// Simulated workers have no process. Only their Git work must return.
    pub(crate) fn confirm_kills(
        &mut self,
        now: u64,
        working: impl Fn(Id, Id) -> bool,
    ) -> Result<()> {
        let ready: Vec<_> = self
            .state
            .workers
            .values()
            .filter(|w| {
                w.killed.is_some()
                    && w.status() == Status::Stopping
                    && w.config.can().simulated
                    && !self.state.undoing(w)
                    && !working(w.task, w.id)
            })
            .map(|w| w.id)
            .collect();
        for id in &ready {
            self.isolated(*id, now, |e| {
                e.transition(*id, now, Status::Cancelled, STOPPED, None)
            })?;
        }
        if !ready.is_empty() {
            self.schedule(now)?;
        }
        Ok(())
    }
}
pub(crate) const STOPPED: &str =
    "Killed. Everything it ran has stopped. Its output and files are not used";
