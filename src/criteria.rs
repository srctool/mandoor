//! What must be true at the end, who delivers it and who checks it. The
//! runtime refuses to start while an answer to one of these is missing.
use crate::{config::Coordinator, engine::*};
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
    #[serde(default = "nobody", skip_serializing_if = "Option::is_none")]
    pub output: Option<Output<T>>,
}

/// One independently checked deliverable. Only these items consume it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Output<T> {
    pub id: String,
    pub consumers: Vec<T>,
}

impl<T> Output<T> {
    pub(crate) fn map<U>(&self, f: impl Fn(&T) -> Result<U>) -> Result<Output<U>> {
        Ok(Output {
            id: self.id.clone(),
            consumers: self.consumers.iter().map(f).collect::<Result<_>>()?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Input {
    pub id: String,
    pub producer: Id,
    pub verifier: Id,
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
            if let Some(output) = &c.output {
                ensure!(
                    crate::config::valid_id(&output.id)
                        && self.criteria[..i]
                            .iter()
                            .all(|p| p.output.as_ref().is_none_or(|o| o.id != output.id)),
                    "Result {} needs a unique output ID",
                    i + 1
                );
                ensure!(
                    output.consumers.len() <= self.work.len()
                        && output
                            .consumers
                            .iter()
                            .enumerate()
                            .all(|(n, item)| *item < self.work.len()
                                && !output.consumers[..n].contains(item)),
                    "Check the recipients of {}",
                    output.id
                );
            }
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
            if let Some(output) = &c.output {
                ensure!(
                    !output.consumers.is_empty(),
                    "Choose a consumer for {}",
                    output.id
                );
                let items = output
                    .consumers
                    .iter()
                    .map(|item| item + 1)
                    .collect::<Vec<_>>();
                ensure!(
                    c.owner.is_some(),
                    "Output {} needs a producer for items {items:?}",
                    output.id
                );
                let check = c.verifier.with_context(|| {
                    format!(
                        "Output {} needs an independent check for items {items:?}",
                        output.id
                    )
                })?;
                ensure!(
                    order
                        .get(check)
                        .is_some_and(|deps| c.owner.is_some_and(|owner| deps.contains(&owner))),
                    "The checker of {} must wait directly for its producer",
                    output.id
                );
                for &item in &output.consumers {
                    ensure!(
                        order.get(item).is_some_and(|deps| deps.contains(&check)),
                        "Item {} needs {}. Make it wait for check {}.",
                        item + 1,
                        output.id,
                        check + 1
                    );
                }
            }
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
        for c in &self.criteria {
            if let Some(output) = &c.output
                && output.consumers.contains(&item)
            {
                text.push_str(&format!(
                    "\nRequired input · {}\n{}\nCheck: {}\n",
                    output.id, c.text, c.check
                ));
            }
        }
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
                output: c.output.as_ref().map(|o| Output {
                    id: o.id.clone(),
                    consumers: o.consumers.iter().map(|&i| first + i as Id).collect(),
                }),
            })
            .collect()
    }
}
impl State {
    /// The exact, independently accepted attempts at dispatch. This is
    /// reconstructed in event order, never inferred from a later verdict.
    pub(crate) fn inputs(&self, worker: &Worker) -> Result<Vec<Input>> {
        let task = self.tasks.get(&worker.task).context("Missing task")?;
        let mut inputs = vec![];
        for (n, c) in task.criteria.iter().enumerate() {
            let Some(output) = &c.output else { continue };
            if output
                .consumers
                .iter()
                .any(|id| self.latest(*id).is_some_and(|w| w.id == worker.id))
            {
                let verdict = self
                    .verdict(task, n)
                    .filter(|v| v.passed)
                    .with_context(|| {
                        format!("Waiting for the independent check of {}", output.id)
                    })?;
                inputs.push(Input {
                    id: output.id.clone(),
                    producer: verdict.owner,
                    verifier: verdict.worker,
                });
            }
        }
        Ok(inputs)
    }

    /// Another check on the same producer may refresh Git evidence.
    /// The identity recorded at dispatch must still refer to that version.
    pub(crate) fn check_inputs(&self, worker: &Worker) -> Result<()> {
        let current = self.inputs(worker)?;
        ensure!(
            current.len() == worker.inputs.len()
                && current
                    .iter()
                    .zip(&worker.inputs)
                    .all(|(now, used)| now.id == used.id && now.producer == used.producer),
            "Worker #{} used an earlier version of a shared output. Review the affected work again.",
            worker.id
        );
        Ok(())
    }

    // A check can be ordered transitively through an unrelated item.
    // That item can remain finished after a revision, so the check must
    // still wait for the current author directly.
    pub(crate) fn checked_owners(&self, worker: &Worker) -> Vec<Id> {
        self.tasks
            .get(&worker.task)
            .into_iter()
            .flat_map(|task| &task.criteria)
            .filter(|c| {
                c.verifier
                    .and_then(|id| self.latest(id))
                    .is_some_and(|v| v.id == worker.id)
            })
            .filter_map(|c| c.owner.and_then(|id| self.latest(id)).map(|w| w.id))
            .collect()
    }

    /// A declared producer or verifier can also be a scheduling barrier
    /// for unrelated work. Preserve legacy handoffs for untyped tasks.
    pub(crate) fn consumes(&self, worker: &Worker, source: Id) -> bool {
        let mut explicit = false;
        let current = |id| self.latest(id).map(|w| w.id);
        for c in &self.tasks[&worker.task].criteria {
            let verifier = c.verifier.and_then(current);
            let author = c.owner.and_then(current) == Some(source);
            if author && verifier == Some(worker.id) {
                return true;
            }
            let Some(output) = &c.output else { continue };
            if author || verifier == Some(source) {
                explicit = true;
                if output
                    .consumers
                    .iter()
                    .any(|&id| current(id) == Some(worker.id))
                {
                    return true;
                }
            }
        }
        !explicit
    }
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
                true if v.revision.as_ref() == tip
                    && v.owner != v.worker
                    && [v.owner, v.worker].into_iter().all(|id| {
                        self.workers.get(&id).is_some_and(|w| {
                            w.task == task.id && w.done() && self.check_inputs(w).is_ok()
                        })
                    }) =>
                {
                    Progress::Passed
                }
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
/// An explicit replacement of an accepted shared result. Its producer's
/// attempt is the version, independently of the Git commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Impact {
    pub candidate: String,
    pub next_owner: Id,
    pub direct: Vec<Id>,
    pub indirect: Vec<Id>,
    pub results: Vec<usize>,
    /// These private edits stay on their old branches. Consent and
    /// merge results must never follow a replacement attempt.
    #[serde(default)]
    pub retained: Vec<(Id, Workspace)>,
}

/// Work that goes back to its owner. The runtime rebuilds the review before
/// it acts. A rejection and a revision are separate user decisions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Return {
    pub task: Id,
    pub criterion: usize,
    pub correction: String,
    /// The owner first, then everything that used its result.
    pub items: Vec<crate::kill::Item>,
    pub revision: Option<Impact>,
}
impl State {
    pub fn verdict<'a>(&self, task: &'a Task, n: usize) -> Option<&'a Verdict> {
        let c = task.criteria.get(n)?;
        let (owner, verifier) = (self.latest(c.owner?)?, self.latest(c.verifier?)?);
        // A finding about an earlier attempt says nothing about this one.
        task_verdicts(task, n).rfind(|v| v.worker == verifier.id && v.owner == owner.id)
    }

    /// Only criteria assigned an independent check require one for release.
    /// Use the same one-based result numbers as the task view.
    pub fn unverified_results(&self, task: &Task) -> Vec<usize> {
        task.criteria
            .iter()
            .enumerate()
            .filter(|(n, c)| c.verifier.is_some() && self.progress(task, *n) != Progress::Passed)
            .map(|(n, _)| n + 1)
            .collect()
    }

    /// Repeat the same read-only check while the candidate is still open.
    /// A new role, an edit or a decided release must never take this path.
    pub fn can_recheck(&self, w: &Worker) -> bool {
        w.done()
            && w.config.writes == crate::config::Policy::Deny
            && w.review.is_some()
            && self.can_redo(w)
            && self.tasks.get(&w.task).is_some_and(|task| {
                task.workers.len() < 100
                    && self.awaiting_release(task)
                    && (0..task.criteria.len()).any(|n| {
                        self.verdict(task, n).is_some_and(|v| v.worker == w.id)
                            && self.progress(task, n) == Progress::Outdated
                    })
            })
    }
    /// Work that may run again because of a rejected result.
    fn can_redo(&self, w: &Worker) -> bool {
        w.config.can().retry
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
    pub(crate) fn verdict_owner(&self, task: &Task, n: usize) -> Option<Id> {
        Some(task.verdict_owner(self, n)).filter(|id| *id != 0)
    }
    pub fn can_return(&self, task: &Task, n: usize) -> bool {
        self.verdict(task, n).is_some_and(|v| !v.passed)
            && self
                .workers
                .get(&task.verdict_owner(self, n))
                .is_some_and(|w| self.can_redo(w))
    }

    fn retained_edit(&self, w: &Worker) -> bool {
        w.scenario.edits()
            && w.status() == Status::Completed
            && w.workspace.as_ref().is_some_and(|ws| {
                ws.place == Place::Open
                    && !ws.merged
                    && ws.head.is_some()
                    && (w.needs_consent() || ws.blocked.is_some())
            })
    }

    /// A declared output can also be replaced while unrelated work is active.
    /// The impact review refuses to interrupt a running consumer.
    pub fn can_revise(&self, task: &Task, n: usize) -> bool {
        (self.awaiting_release(task)
            || (task.criteria.get(n).is_some_and(|c| c.output.is_some())
                && (self.can_change_plan(task)
                    || self.members(task).any(|w| self.retained_edit(w)))))
            && self.progress(task, n) == Progress::Passed
            && self
                .workers
                .get(&task.verdict_owner(self, n))
                .is_some_and(|w| w.config.can().replan && !w.scenario.edits() && self.can_redo(w))
    }
    pub(crate) fn return_work(
        &self,
        c: &Coordinator,
        task: Id,
        n: usize,
        correction: &str,
        revise: bool,
    ) -> Result<Return> {
        let correction = correction.trim();
        ensure!(!correction.is_empty(), "Write what to do differently");
        ensure!(
            correction.len() <= MAX_TEXT,
            "Keep the correction below {MAX_TEXT} characters"
        );
        let found = self.tasks.get(&task).context("Task not found")?;
        if revise {
            ensure!(
                self.can_revise(found, n),
                "Review a current result before the release decision"
            );
        } else {
            ensure!(
                self.can_return(found, n),
                "This result is not rejected, or its work can no longer run again"
            );
        }
        let owner = found.verdict_owner(self, n);
        // Only results actually used by a worker invalidate its evidence.
        let mut redo = vec![owner];
        let live: Vec<_> = found
            .workers
            .iter()
            .map(|id| &self.workers[id])
            .filter(|w| w.replaced_by.is_none() && !w.dropped)
            .collect();
        while let Some(next) = live.iter().find(|w| {
            !redo.contains(&w.id)
                && (w
                    .after
                    .iter()
                    .any(|id| redo.contains(id) && self.consumes(w, *id))
                    || self.checked_owners(w).iter().any(|id| redo.contains(id)))
        }) {
            redo.push(next.id);
        }
        ensure!(
            found.workers.len()
                + redo
                    .iter()
                    .filter(|id| self.workers[id].status() != Status::Queued)
                    .count()
                <= 100,
            "This task has too many attempts"
        );
        let revision = if revise {
            let (direct, indirect) = redo.iter().copied().skip(1).partition(|id| {
                let w = &self.workers[id];
                self.checked_owners(w).contains(&owner)
                    || w.after.contains(&owner) && self.consumes(w, owner)
                    || found.criteria.iter().any(|c| {
                        c.owner
                            .and_then(|id| self.latest(id))
                            .is_some_and(|p| p.id == owner)
                            && c.output.as_ref().is_some_and(|o| {
                                o.consumers.iter().any(|&recipient| {
                                    self.latest(recipient).is_some_and(|a| a.id == w.id)
                                })
                            })
                    })
            });
            let results = found
                .criteria
                .iter()
                .enumerate()
                .filter(|(_, c)| {
                    c.owner
                        .iter()
                        .chain(&c.verifier)
                        .any(|id| self.latest(*id).is_some_and(|w| redo.contains(&w.id)))
                })
                .map(|(i, _)| i + 1)
                .collect();
            Some(Impact {
                candidate: self.candidate(found)?,
                next_owner: self.next_worker(found),
                direct,
                indirect,
                results,
                retained: redo
                    .iter()
                    .filter_map(|id| {
                        let w = &self.workers[id];
                        self.retained_edit(w)
                            .then(|| (*id, w.workspace.clone().unwrap()))
                    })
                    .collect(),
            })
        } else {
            None
        };
        let mut items = vec![];
        for id in redo {
            let w = &self.workers[&id];
            // It has used nothing yet, and waits for the new result by itself.
            if w.status() == Status::Queued {
                continue;
            }
            ensure!(
                !revise
                    || ((!w.scenario.edits() || self.retained_edit(w))
                        && w.config.can().replan
                        && w.stage == 0),
                "Revising this result would repeat an edit or unsupported worker #{id}. Wait for active edits. For merged changes, start a new task."
            );
            ensure!(
                self.can_redo(w),
                "{} #{id} uses this result and has not ended. Wait for it or cancel it first",
                w.config.name
            );
            let mut assignment = w.assignment.clone().context("Missing assignment")?;
            if id == owner {
                let c = &found.criteria[n];
                let action = if revise {
                    "Revised result"
                } else {
                    "Returned for correction"
                };
                let text = format!(
                    "{}\n\n{action}: {}\nCheck: {}\nCorrection: {correction}",
                    assignment.instructions, c.text, c.check
                );
                assignment.instructions = text.trim().into();
            }
            let mut config = self.project(w.project)?.resolve(c, &assignment)?;
            config.include_task(&found.memory, &w.criteria)?;
            crate::preflight::verify(&config, found.mode, w.scenario)?;
            ensure!(
                !revise || config.can().replan,
                "This agent cannot revise a running plan"
            );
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
            revision,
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
        self.check_inputs(self.worker(verdict.owner)?)?;
        self.check_inputs(self.worker(verdict.worker)?)?;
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
                if !w.config.can().checks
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
                            .or_else(|| w.started_at_revision.clone()),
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
            let why = if let Some(change) = &shown.revision {
                if i == 0 {
                    format!(
                        "You revised result {} from attempt #{} to #{}: {}",
                        shown.criterion + 1,
                        item.worker,
                        change.next_owner,
                        shown.correction
                    )
                } else {
                    format!(
                        "Result {} now comes from attempt #{}. Repeat the dependent work.",
                        shown.criterion + 1,
                        change.next_owner
                    )
                }
            } else if i == 0 {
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
