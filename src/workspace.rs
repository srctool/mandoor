//! Runs the Git work that the journal asks for. Jobs are derived from saved
//! state only and can repeat safely, so a restart continues where it stopped.
use crate::{
    engine::*,
    paths::Paths,
    worktree::{self, Merge, Tree},
};
use anyhow::{Result, anyhow};
use std::{collections::BTreeMap, path::PathBuf, thread, time::Duration};

const CHECK_LIMIT: Duration = Duration::from_secs(600);

/// One worker, or the combined worktree of a task.
type Key = (Id, Option<Id>);
enum Step {
    Create,
    Edit { role: String },
    Merge { head: String, check: Option<String> },
    Remove,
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
        let mut merging = false;
        for w in task.workers.iter().filter_map(|id| state.workers.get(id)) {
            let Some(workspace) = &w.workspace else {
                continue;
            };
            let step = match (w.status(), &workspace.head) {
                (Status::Starting, _) => Step::Create,
                (Status::Running, None) => Step::Edit {
                    role: w.config.role.clone(),
                },
                // One merge at a time keeps the last good revision known.
                (_, Some(head)) if w.merging() => {
                    if merging {
                        continue;
                    }
                    merging = true;
                    Step::Merge {
                        head: head.clone(),
                        check: combined.check.clone(),
                    }
                }
                _ if workspace.place == Place::Removing
                    || (finished && workspace.merged && workspace.place == Place::Open) =>
                {
                    Step::Remove
                }
                _ => continue,
            };
            add(Some(w.id), step, &workspace.base);
        }
        if finished && combined.place == Place::Open {
            add(None, Step::Remove, &combined.repository.base);
        }
    }
    found
}
impl Job {
    /// Worktrees are added and removed one at a time. A merge only touches its
    /// own task, and its check may take minutes.
    fn changes_repository(&self) -> bool {
        matches!(self.step, Step::Create | Step::Remove)
    }
    fn run(self, paths: &Paths) -> Result<Done> {
        let (task, worker) = self.key;
        let tree = tree(paths, task, worker);
        match self.step {
            Step::Create => worktree::create(&self.root, &tree, &self.base).map(|()| Done::Created),
            Step::Edit { role } => {
                let line = format!("- Task {task}, worker {}", worker.unwrap_or_default());
                worktree::simulate_edit(&self.root, &tree, &role, &line)?;
                let (head, files) = worktree::finished(&self.root, &tree, &self.base)?;
                Ok(Done::Edited { head, files })
            }
            Step::Merge { head, check } => {
                let combined = self::tree(paths, task, None);
                let title = format!("Combine {}", tree.branch);
                let merge = worktree::combine(&self.root, &combined, &self.tip, &head, &title)?;
                let merge = match (merge, check) {
                    (Merge::Done(tip), Some(command)) => worktree::check(
                        &self.root,
                        &combined,
                        &self.tip,
                        tip,
                        &command,
                        CHECK_LIMIT,
                    )?,
                    (merge, _) => merge,
                };
                Ok(Done::Merged(merge))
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
pub(crate) struct Pool(BTreeMap<Key, Running>);
impl Pool {
    /// Call only with saved state. A lost result simply runs again.
    pub fn start(&mut self, state: &State, paths: &Paths) {
        for job in jobs(state) {
            let changes_repository = job.changes_repository();
            let busy = self
                .0
                .values()
                .any(|r| changes_repository && r.changes_repository && r.root == job.root);
            if busy || self.0.contains_key(&job.key) {
                continue;
            }
            let (key, root, paths) = (job.key, job.root.clone(), paths.clone());
            self.0.insert(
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
        let ready: Vec<_> = self
            .0
            .iter()
            .filter(|(_, r)| r.thread.is_finished())
            .map(|(key, _)| *key)
            .collect();
        for key in ready {
            let Some(running) = self.0.remove(&key) else {
                continue;
            };
            let result = running
                .thread
                .join()
                .unwrap_or_else(|_| Err(anyhow!("Git work stopped unexpectedly")));
            engine.git_finished(key, result, now)?;
        }
        Ok(())
    }
}
impl Engine {
    fn git_finished(&mut self, key: Key, result: Result<Done>, now: u64) -> Result<()> {
        let Some(id) = key.1 else {
            let place = match result {
                Ok(_) => Place::Removed,
                Err(err) => Place::Kept(format!("{err:#}")),
            };
            return self.record(now, Change::CombinedPlace(key.0, place));
        };
        let w = self.state.worker(id)?;
        let status = w.status();
        let merging = w.merging();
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
                workspace.unexpected = worktree::outside(&w.scope, &files);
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
            Ok(Done::Merged(Merge::Rejected(reason))) if merging => {
                workspace.blocked = Some(reason);
                self.record(now, Change::Workspace(id, workspace))
            }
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
            Err(err) if matches!(workspace.place, Place::Open | Place::Removing) => {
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
