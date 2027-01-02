//! Runs the Git work that the journal asks for. Jobs are derived from saved
//! state only. A separate supervisor owns each checked merge across restarts.
mod checks;
mod drift;
mod reviews;
use crate::{
    base_check::{self, BaseChange},
    engine::*,
    paths::Paths,
    worktree::{self, Merge, Tree},
};
use anyhow::{Context, Result, anyhow};
pub use checks::{check_base, check_merge};
use std::{collections::BTreeMap, path::PathBuf, thread, time::Duration};

const CHECK_LIMIT: Duration = Duration::from_secs(600);

/// One worker, or the combined worktree of a task.
type Key = (Id, Option<Id>);
enum Step {
    /// From the last commit of the agent it replaced, if any.
    Create {
        from: Option<String>,
    },
    Edit {
        role: String,
        pause: Duration,
    },
    Blocked(String),
    /// Return a killed worker's merge to the last good revision.
    Undo,
    Steps {
        role: String,
        continues: bool,
    },
    Merge {
        head: String,
        check: Option<String>,
    },
    /// The failed check again, on the base of the task.
    CheckBase {
        command: String,
        runs: usize,
    },
    Remove,
    Discard {
        head: String,
        mark: u32,
    },
}
pub(crate) struct Job {
    key: Key,
    step: Step,
    root: PathBuf,
    base: String,
    tip: String,
}
enum Done {
    Created,
    Edited { head: String, files: Vec<String> },
    Merged(Merge),
    BaseChecked(worktree::Run),
    Undone,
    NotUndone(String),
    Removed,
}
pub fn tree(paths: &Paths, task: Id, worker: Option<Id>) -> Tree {
    let name = worker.map_or_else(|| "combined".into(), |id| id.to_string());
    Tree {
        path: paths.0.join("worktrees").join(task.to_string()).join(&name),
        branch: format!("mandoor/{task}/{name}"),
    }
}
pub(crate) fn jobs(state: &State) -> Vec<Job> {
    let mut found = vec![];
    for task in state.tasks.values() {
        let Some(combined) = &task.combined else {
            continue;
        };
        let mut add = |worker, step, base: &String| {
            found.push(Job {
                key: (task.id, worker),
                step,
                root: combined.repository.root.clone(),
                base: base.clone(),
                tip: combined.tip.clone(),
            });
        };
        let finished = state.settled(task) && state.matches(task, Status::Completed);
        for w in task.workers.iter().filter_map(|id| state.workers.get(id)) {
            let Some(workspace) = &w.workspace else {
                continue;
            };
            let step = match (w.status(), &workspace.head) {
                _ if state.undoing(w) => Step::Undo,
                _ if w.hold.is_some() => continue,
                // The first change must already follow every update.
                (Status::Running, None) if state.awaits_update(w) => continue,
                _ if let Place::Discarding { head, mark } = &workspace.place => Step::Discard {
                    head: head.clone(),
                    mark: *mark,
                },
                (Status::Starting, _) => Step::Create {
                    from: w.checkpoint.as_ref().map(|c| c.commit.clone()),
                },
                (Status::Running, None) if w.scenario == Scenario::Steps => Step::Steps {
                    role: w.config.role.clone(),
                    continues: w.checkpoint.is_some(),
                },
                (Status::Running, None) => Step::Edit {
                    role: w.config.role.clone(),
                    pause: if w.scenario == Scenario::SlowEdit {
                        Duration::from_secs(4)
                    } else {
                        Duration::ZERO
                    },
                },
                // One merge at a time keeps the last good revision known.
                (_, Some(head)) if combined.merging == Some(w.id) => match state.check_inputs(w) {
                    Ok(()) => Step::Merge {
                        head: head.clone(),
                        check: combined.check.clone(),
                    },
                    Err(error) => Step::Blocked(error.to_string()),
                },
                _ if workspace.place == Place::Removing
                    || (finished && workspace.merged && workspace.place == Place::Open) =>
                {
                    Step::Remove
                }
                _ => continue,
            };
            add(Some(w.id), step, &workspace.base);
        }
        if combined.base_check.step != base_check::Step::Idle
            && let Some(command) = combined.check.clone()
        {
            let runs = combined.base_check.runs.len();
            let step = Step::CheckBase { command, runs };
            add(None, step, &combined.repository.base);
        } else if finished && combined.place == Place::Open {
            add(None, Step::Remove, &combined.repository.base);
        }
    }
    found
}
/// Before paused work goes on. Somebody else's change must not become part of
/// the worker's result. An edit that is still running is checked at its end.
pub(crate) fn check_paused(
    state: &State,
    paths: &Paths,
    task: Id,
    worker: Option<Id>,
) -> Result<()> {
    let Some((found, combined)) = state
        .tasks
        .get(&task)
        .and_then(|t| Some((t, t.combined.as_ref()?)))
    else {
        return Ok(());
    };
    for w in found.workers.iter().filter_map(|id| state.workers.get(id)) {
        let Some(workspace) = &w.workspace else {
            continue;
        };
        if worker.is_some_and(|id| id != w.id)
            || w.status() != Status::Running
            || workspace.head.is_some()
            || !w.hold.is_some_and(|h| h.confirmed)
        {
            continue;
        }
        let base = w.checkpoint.as_ref().map_or(&workspace.base, |c| &c.commit);
        let tree = tree(paths, task, Some(w.id));
        worktree::untouched(&combined.repository.root, &tree, base)
            .with_context(|| format!("{} #{} cannot resume", w.config.name, w.id))?;
    }
    Ok(())
}
impl Job {
    /// Worktrees are added and removed one at a time. A merge only touches its
    /// own task, and its check may take minutes.
    fn changes_repository(&self) -> bool {
        matches!(
            self.step,
            Step::Create { .. } | Step::Remove | Step::Discard { .. }
        )
    }
    fn run(self, paths: &Paths) -> Result<Done> {
        let (task, worker) = self.key;
        let tree = tree(paths, task, worker);
        match self.step {
            Step::Blocked(reason) => Err(anyhow!(reason)),
            Step::Create { from } => {
                let from = from.as_ref().unwrap_or(&self.base);
                worktree::create(&self.root, &tree, from).map(|()| Done::Created)
            }
            Step::Steps { role, continues } => {
                worktree::simulate_steps(&self.root, &tree, &self.base, &role, continues)?;
                let (head, files) = worktree::finished(&self.root, &tree, &self.base)?;
                Ok(Done::Edited { head, files })
            }
            Step::Edit { role, pause } => {
                let line = format!("- Task {task}, worker {}", worker.unwrap_or_default());
                worktree::simulate_edit(&self.root, &tree, &role, &line, pause)?;
                let (head, files) = worktree::finished(&self.root, &tree, &self.base)?;
                Ok(Done::Edited { head, files })
            }
            Step::Undo => checks::undo(&self, paths).map_or_else(
                |err| Ok(Done::NotUndone(format!("{err:#}"))),
                |()| Ok(Done::Undone),
            ),
            Step::Merge { check: Some(_), .. } => checks::supervise(&self, paths).map(Done::Merged),
            Step::CheckBase { .. } => Ok(Done::BaseChecked(checks::supervise_base(&self, paths))),
            Step::Merge { head, check: None } => {
                let combined = self::tree(paths, task, None);
                let title = format!("Combine {}", tree.branch);
                worktree::combine(&self.root, &combined, &self.tip, &head, &title).map(Done::Merged)
            }
            Step::Discard { head, mark } => {
                worktree::discard(&self.root, &tree, &self.base, &head, mark)
                    .map(|()| Done::Removed)
            }
            // The combined branch is the result, so it stays.
            Step::Remove => {
                worktree::remove(&self.root, &tree, &self.base, &self.tip, worker.is_some())
                    .map(|()| Done::Removed)
            }
        }
    }
}

struct Running {
    root: PathBuf,
    changes_repository: bool,
    thread: thread::JoinHandle<Result<Done>>,
}
#[derive(Default)]
pub(crate) struct Pool {
    jobs: BTreeMap<Key, Running>,
    reviews: reviews::Reviews,
    drift: drift::Drift,
}
impl Pool {
    /// Git work for this worker has not returned yet.
    pub fn working(&self, task: Id, worker: Id) -> bool {
        self.jobs.contains_key(&(task, Some(worker)))
    }
    /// Call only with saved state. Checked merges must be visible to the supervisor.
    pub fn start(&mut self, state: &State, paths: &Paths) {
        self.reviews.start(state, paths);
        self.drift.start(state, paths);
        for job in jobs(state) {
            let changes_repository = job.changes_repository();
            if matches!(job.step, Step::Undo)
                && let (task, Some(worker)) = job.key
                && let Err(err) = checks::ask_to_stop(paths, task, worker)
            {
                crate::logs::note(format_args!(
                    "Cannot stop the check of worker {worker}: {err:#}"
                ));
            }
            if let Step::CheckBase { .. } = job.step
                && let Some(combined) = &state.tasks[&job.key.0].combined
                && combined.base_check.step == base_check::Step::Stopping
                && let Err(err) = checks::ask_to_stop_base(paths, job.key.0)
            {
                crate::logs::note(format_args!("Cannot stop the base check: {err:#}"));
            }
            let busy = self
                .jobs
                .values()
                .any(|r| changes_repository && r.changes_repository && r.root == job.root);
            if busy || self.jobs.contains_key(&job.key) {
                continue;
            }
            let (key, root, paths) = (job.key, job.root.clone(), paths.clone());
            self.jobs.insert(
                key,
                Running {
                    root,
                    changes_repository,
                    thread: thread::spawn(move || job.run(&paths)),
                },
            );
        }
    }
    pub fn collect(&mut self, engine: &mut Engine, now: u64) -> Result<()> {
        self.reviews.collect(engine, now)?;
        self.drift.collect(engine, now)?;
        let ready: Vec<_> = self
            .jobs
            .iter()
            .filter(|(_, r)| r.thread.is_finished())
            .map(|(key, _)| *key)
            .collect();
        for key in ready {
            let Some(running) = self.jobs.remove(&key) else {
                continue;
            };
            let result = running
                .thread
                .join()
                .unwrap_or_else(|_| Err(anyhow!("Git work stopped unexpectedly")));
            match key.1 {
                Some(id) => {
                    engine.isolated(id, now, |e| e.git_finished(key, result, now))?;
                }
                None => engine.git_finished(key, result, now)?,
            }
        }
        Ok(())
    }
}
impl Engine {
    fn git_finished(&mut self, key: Key, result: Result<Done>, now: u64) -> Result<()> {
        let Some(id) = key.1 else {
            let place = match result {
                Ok(Done::BaseChecked(run)) => {
                    let change = BaseChange::Finished(run);
                    return self.record(now, Change::BaseCheck(key.0, change));
                }
                Ok(_) => Place::Removed,
                Err(err) => Place::Kept(format!("{err:#}")),
            };
            return self.record(now, Change::CombinedPlace(key.0, place));
        };
        let w = self.state.worker(id)?;
        let status = w.status();
        let merging = w.merging();
        let undoing = self.state.undoing(w);
        let Some(mut workspace) = w.workspace.clone() else {
            return Ok(());
        };
        match result {
            Ok(Done::Created) if status == Status::Starting => self.transition(
                id,
                now,
                Status::Running,
                "Working in its own worktree",
                None,
            ),
            Ok(Done::Edited { head, files }) if status == Status::Running => {
                let message = format!("Committed {} file(s) on its own branch", files.len());
                if self.state.missed_correction(w) {
                    workspace.blocked = Some(crate::steer::UNCORRECTED.into());
                } else {
                    workspace.unexpected = worktree::outside(&w.scope, &files);
                }
                workspace.head = Some(head);
                workspace.files = files;
                self.record(now, Change::Workspace(id, workspace))?;
                self.transition(id, now, Status::Completed, &message, None)
            }
            Ok(Done::Merged(Merge::Done(tip))) if merging => {
                self.record(now, Change::Combined(id, tip))?;
                self.schedule(now)
            }
            Ok(Done::Merged(Merge::Conflict(files))) if merging => {
                workspace.blocked = Some(format!("Conflicts in {}", files.join(", ")));
                self.record(now, Change::Workspace(id, workspace))
            }
            Ok(Done::Merged(Merge::Failed(failure))) if merging => {
                workspace.blocked = Some(failure.run.text());
                self.record(now, Change::CheckFailed(id, *failure))?;
                self.record(now, Change::Workspace(id, workspace))?;
                self.schedule(now)
            }
            Ok(Done::Merged(Merge::Rejected(reason))) if merging => {
                workspace.blocked = Some(reason);
                self.record(now, Change::Workspace(id, workspace))
            }
            Ok(Done::Undone) if status == Status::Stopping => {
                self.transition(id, now, Status::Cancelled, crate::kill::STOPPED, None)?;
                self.schedule(now)
            }
            Ok(Done::NotUndone(why)) if status == Status::Stopping => {
                let why = format!("Kill not confirmed. {why}");
                self.transition(id, now, Status::Interrupted, &why, None)
            }
            // The killed merge itself. Its undo follows.
            Err(_) if undoing => Ok(()),
            Ok(Done::Removed) => {
                workspace.place = Place::Removed;
                self.record(now, Change::Workspace(id, workspace))
            }
            Err(err) if matches!(status, Status::Starting | Status::Running) => {
                let why = format!("{err:#}");
                let reason = Some(Reason::new(Author::Rule, why.clone()));
                self.transition_because(id, now, Status::Failed, &why, None, reason)?;
                self.schedule(now)
            }
            Err(err) if merging => {
                workspace.blocked = Some(format!("{err:#}"));
                self.record(now, Change::Workspace(id, workspace))
            }
            Err(err)
                if matches!(
                    workspace.place,
                    Place::Open | Place::Removing | Place::Discarding { .. }
                ) =>
            {
                // A cancelled worker's late error also lands here. Its folder
                // stays listed with the reason.
                workspace.place = Place::Kept(format!("{err:#}"));
                self.record(now, Change::Workspace(id, workspace))
            }
            // The worker was cancelled meanwhile. Its worktree is kept.
            _ => Ok(()),
        }
    }
    /// Let a finished item join the combined branch with its extra changes.
    pub fn accept_changes(&mut self, id: Id, now: u64) -> Result<()> {
        let w = self.state.worker(id)?;
        anyhow::ensure!(w.needs_consent(), "These changes need no decision");
        let mut workspace = w
            .workspace
            .clone()
            .ok_or_else(|| anyhow!("This worker has no worktree"))?;
        workspace.accepted = true;
        self.record(now, Change::Workspace(id, workspace))
    }
    /// Queue the removal of one ended attempt's worktree.
    pub fn remove_worktree(&mut self, id: Id, now: u64) -> Result<()> {
        let mut workspace = self
            .state
            .worker(id)?
            .workspace
            .clone()
            .ok_or_else(|| anyhow!("This worker has no worktree"))?;
        workspace.place = Place::Removing;
        self.record(now, Change::Workspace(id, workspace))
    }
}
