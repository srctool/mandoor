//! What must be true at the end, who delivers it and who checks it. The
//! runtime refuses to start while an answer to one of these is missing.
use crate::{
    config::{Coordinator, MOCK},
    engine::*,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

pub(crate) const MAX: usize = 50;
pub(crate) const MAX_TEXT: usize = 2000;

/// One result that the user can judge. Owners are positions in a draft and
/// worker IDs in a task.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Criterion<T = usize> {
    pub text: String,
    /// What to run or look at, and what it must show.
    pub check: String,
    pub owner: Option<T>,
    /// Somebody other than the owner, who starts after the owner.
    #[serde(default = "nobody", skip_serializing_if = "Option::is_none")]
    pub verifier: Option<T>,
}
fn nobody<T>() -> Option<T> {
    None
}
/// How far a criterion is. A report of a worker is not proof by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Open,
    /// The owner reported a result, and nobody else looked at it.
    Reported,
    /// The reviewer found it met, on the work as it is now.
    Passed,
    /// The reviewer found it met, but the work changed since then.
    Outdated,
    Rejected,
    Stopped,
}
impl Progress {
    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "Not ready yet",
            Self::Reported => "Reported by its owner, not checked by anybody else",
            Self::Passed => "Passed",
            Self::Outdated => "Passed on an earlier revision. Check it again",
            Self::Rejected => "Rejected",
            Self::Stopped => "Stopped before it was ready",
        }
    }
}

impl Draft {
    /// The shape only. What is still missing is reported by `ready`.
    pub(crate) fn check_criteria(&self) -> Result<()> {
        ensure!(
            self.criteria.is_empty() || self.mode == RunMode::Task,
            "Criteria with owners are available for Task only"
        );
        ensure!(
            self.criteria.len() <= MAX,
            "Keep a task below {MAX} criteria"
        );
        for (i, c) in self.criteria.iter().enumerate() {
            ensure!(
                !c.text.trim().is_empty() && c.text.len() + c.check.len() <= MAX_TEXT,
                "Describe criterion {} in up to {MAX_TEXT} characters",
                i + 1
            );
            ensure!(
                c.owner
                    .iter()
                    .chain(&c.verifier)
                    .all(|item| *item < self.work.len()),
                "Criterion {} names a missing worker",
                i + 1
            );
        }
        Ok(())
    }
    /// The same rules for a direct Task and for work proposed by a Plan.
    pub fn ready(&self) -> Result<()> {
        let order: Vec<_> = self.work.iter().map(|w| w.after.clone()).collect();
        for (i, c) in self.criteria.iter().enumerate() {
            let n = i + 1;
            let owner = c
                .owner
                .with_context(|| format!("Criterion {n} has no owner. Assign a worker"))?;
            ensure!(
                !c.check.trim().is_empty(),
                "Criterion {n} has no check. Write how to tell that it is met"
            );
            let Some(verifier) = c.verifier else {
                continue;
            };
            ensure!(
                verifier != owner,
                "Criterion {n} is checked by its own author. Choose another worker"
            );
            ensure!(
                upstream(&order, verifier).contains(&owner),
                "The reviewer of criterion {n} must wait for worker {}",
                owner + 1
            );
        }
        Ok(())
    }
    /// What one worker has to deliver and to check, and nothing else.
    pub(crate) fn criteria_for(&self, item: usize) -> String {
        let mut text = String::new();
        let mut list = |title: &str, mine: &dyn Fn(&Criterion) -> bool| {
            let found: Vec<_> = self.criteria.iter().filter(|c| mine(c)).collect();
            if !found.is_empty() {
                text.push_str(&format!("\n## {title}\n"));
            }
            for c in found {
                text.push_str(&format!(
                    "- {}\n  Check: {}\n",
                    c.text.trim(),
                    c.check.trim()
                ));
            }
        };
        list("You deliver", &|c| c.owner == Some(item));
        list("You check independently", &|c| c.verifier == Some(item));
        text
    }
    pub(crate) fn assigned(&self, first: Id) -> Vec<Criterion<Id>> {
        let id = |item: Option<usize>| item.map(|i| first + i as Id);
        self.criteria
            .iter()
            .map(|c| Criterion {
                text: c.text.trim().into(),
                check: c.check.trim().into(),
                owner: id(c.owner),
                verifier: id(c.verifier),
            })
            .collect()
    }
}
impl State {
    /// The attempt that does this work now.
    pub fn latest(&self, mut id: Id) -> Option<&Worker> {
        loop {
            let w = self.workers.get(&id)?;
            match w.replaced_by {
                Some(next) => id = next,
                None => return Some(w),
            }
        }
    }
    pub fn progress(&self, task: &Task, n: usize) -> Progress {
        let Some(c) = task.criteria.get(n) else {
            return Progress::Open;
        };
        if let Some(v) = self.verdict(task, n) {
            let tip = task.combined.as_ref().map(|c| &c.tip);
            return match v.passed {
                false => Progress::Rejected,
                true if v.revision.as_ref() == tip => Progress::Passed,
                true => Progress::Outdated,
            };
        }
        let latest = |id: Option<Id>| id.and_then(|id| self.latest(id));
        let stopped = |w: &Worker| w.status().terminal() && w.status() != Status::Completed;
        let (owner, verifier) = (latest(c.owner), latest(c.verifier));
        if owner.is_none_or(stopped) || verifier.is_some_and(stopped) {
            Progress::Stopped
        } else if !owner.is_some_and(Worker::done) {
            Progress::Open
        } else if c.verifier.is_none() {
            Progress::Reported
        } else {
            Progress::Open
        }
    }
}

/// What the reviewer found, on exactly which work.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    /// The position in the list of the task.
    pub criterion: usize,
    /// The attempts that checked it and that delivered it.
    pub worker: Id,
    pub owner: Id,
    /// The combined commit, when the task has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    pub passed: bool,
    pub observed: String,
    pub at: u64,
}
/// Rejected work that goes back to its owner, as the user reviews it. The
/// runtime builds it again before it acts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Return {
    pub task: Id,
    pub criterion: usize,
    pub correction: String,
    /// The owner first, then everything that used its result.
    pub items: Vec<crate::kill::Item>,
}
impl State {
    pub fn verdict<'a>(&self, task: &'a Task, n: usize) -> Option<&'a Verdict> {
        let c = task.criteria.get(n)?;
        let (owner, verifier) = (self.latest(c.owner?)?, self.latest(c.verifier?)?);
        // A finding about an earlier attempt says nothing about this one.
        task_verdicts(task, n).rfind(|v| v.worker == verifier.id && v.owner == owner.id)
    }
    /// Work that may run again because of a rejected result.
    fn can_redo(&self, w: &Worker) -> bool {
        w.config.adapter == MOCK
            && w.replaced_by.is_none()
            && w.killed.is_none()
            && w.assignment.is_some()
            && w.status().terminal()
            && !w.merging()
            && self.projects.contains_key(&w.project)
            && self.tasks.get(&w.task).is_some_and(|task| {
                task.mode == RunMode::Task
                    && task.decision.is_none()
                    && task
                        .combined
                        .as_ref()
                        .is_none_or(|c| c.place == Place::Open && c.merging.is_none())
            })
    }
    pub fn can_return(&self, task: &Task, n: usize) -> bool {
        self.verdict(task, n).is_some_and(|v| !v.passed)
            && self
                .workers
                .get(&task.verdict_owner(self, n))
                .is_some_and(|w| self.can_redo(w))
    }
    pub(crate) fn return_work(
        &self,
        c: &Coordinator,
        task: Id,
        n: usize,
        correction: &str,
    ) -> Result<Return> {
        let correction = correction.trim();
        ensure!(!correction.is_empty(), "Write what to do differently");
        ensure!(
            correction.len() <= MAX_TEXT,
            "Keep the correction below {MAX_TEXT} characters"
        );
        let found = self.tasks.get(&task).context("Task not found")?;
        ensure!(
            self.can_return(found, n),
            "This result is not rejected, or its work can no longer run again"
        );
        let owner = found.verdict_owner(self, n);
        // Everything that used the rejected result, in the order of the task.
        let mut redo = vec![owner];
        let live: Vec<_> = found
            .workers
            .iter()
            .map(|id| &self.workers[id])
            .filter(|w| w.replaced_by.is_none())
            .collect();
        while let Some(next) = live
            .iter()
            .find(|w| !redo.contains(&w.id) && w.after.iter().any(|id| redo.contains(id)))
        {
            redo.push(next.id);
        }
        ensure!(
            found.workers.len() + redo.len() <= 100,
            "This task has too many attempts"
        );
        let mut items = vec![];
        for id in redo {
            let w = &self.workers[&id];
            // It has used nothing yet, and waits for the new result by itself.
            if w.status() == Status::Queued {
                continue;
            }
            ensure!(
                self.can_redo(w),
                "{} #{id} uses this result and has not ended. Wait for it or cancel it first",
                w.config.name
            );
            let mut assignment = w.assignment.clone().context("Missing assignment")?;
            if id == owner {
                let c = &found.criteria[n];
                let text = format!(
                    "{}\n\nReturned for correction: {}\nCheck: {}\nCorrection: {correction}",
                    assignment.instructions, c.text, c.check
                );
                assignment.instructions = text.trim().into();
            }
            let mut config = self.project(w.project)?.resolve(c, &assignment)?;
            config.context.push_str(&found.memory);
            config.context.push_str(&w.criteria);
            crate::preflight::verify(&config, found.mode, w.scenario)?;
            ensure!(
                config.writes == w.config.writes,
                "{} has a different write policy now. Start a new task to review it",
                config.name
            );
            items.push(crate::kill::Item {
                worker: id,
                assignment,
                config,
            });
        }
        Ok(Return {
            task,
            criterion: n,
            correction: correction.into(),
            items,
        })
    }
    pub(crate) fn check_returned(&self, w: &Worker) -> Result<()> {
        ensure!(self.can_redo(w), "This work cannot run again");
        Ok(())
    }
    pub(crate) fn apply_verdict(&mut self, task: Id, verdict: &Verdict) -> Result<()> {
        let found = self.tasks.get(&task).context("Task not found")?;
        let c = found
            .criteria
            .get(verdict.criterion)
            .context("Unknown criterion")?;
        let is = |id: Option<Id>, attempt: Id| {
            id.and_then(|id| self.latest(id))
                .is_some_and(|w| w.id == attempt)
        };
        ensure!(
            is(c.owner, verdict.owner) && is(c.verifier, verdict.worker),
            "This finding is about an earlier attempt"
        );
        let task = self.tasks.get_mut(&task).context("Task not found")?;
        task.verdicts.push(verdict.clone());
        Ok(())
    }
}
fn task_verdicts(task: &Task, n: usize) -> impl DoubleEndedIterator<Item = &Verdict> {
    task.verdicts.iter().filter(move |v| v.criterion == n)
}
impl Task {
    fn verdict_owner(&self, state: &State, n: usize) -> Id {
        self.criteria
            .get(n)
            .and_then(|c| c.owner)
            .and_then(|id| state.latest(id))
            .map_or(0, |w| w.id)
    }
}
impl Engine {
    /// The mock runs no check. Its reviewer passes, or fails when the scenario
    /// says so.
    pub(crate) fn record_verdicts(&mut self, now: u64) -> Result<()> {
        let mut found = vec![];
        for task in self.state.tasks.values() {
            for (n, c) in task.criteria.iter().enumerate() {
                let attempt = |id: Option<Id>| id.and_then(|id| self.state.latest(id));
                let (Some(owner), Some(w)) = (attempt(c.owner), attempt(c.verifier)) else {
                    continue;
                };
                let failed = w.status() == Status::Failed && w.scenario == Scenario::Fail;
                if w.config.adapter != MOCK
                    || !(w.done() || failed)
                    || !owner.done()
                    || self.state.verdict(task, n).is_some()
                {
                    continue;
                }
                let verdict = Change::Verdict(
                    task.id,
                    Verdict {
                        criterion: n,
                        worker: w.id,
                        owner: owner.id,
                        // A reviewer with a commit looked at that one.
                        revision: w
                            .review
                            .as_ref()
                            .map(|r| r.commit.clone())
                            .or_else(|| task.combined.as_ref().map(|c| c.tip.clone())),
                        passed: !failed,
                        observed: if failed {
                            "The simulated check did not show this".into()
                        } else {
                            "The simulated check passed".into()
                        },
                        at: now,
                    },
                );
                found.push((w.id, verdict));
            }
        }
        for (worker, verdict) in found {
            self.isolated(worker, now, |e| e.record(now, verdict))?;
        }
        Ok(())
    }
    pub(crate) fn return_for_correction(&mut self, shown: Return, now: u64) -> Result<()> {
        for (i, item) in shown.items.into_iter().enumerate() {
            let why = if i == 0 {
                format!("You returned it for correction: {}", shown.correction)
            } else {
                "It used a result that you returned for correction".into()
            };
            let reason = Reason::new(Author::User, why);
            let change = Change::Returned(item.worker, item.assignment, item.config, reason);
            self.record(now, change)?;
        }
        self.schedule(now)
    }
}
