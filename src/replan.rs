//! Changes the plan of a running task. Only work that has not started can
//! change or go away, and new work follows the rules of a new task, so no worker keeps going on instructions that no longer hold.
use crate::{
    config::{Assignment, Coordinator, Policy, Resolved},
    criteria::Criterion,
    engine::*,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

/// Why a worker joined later. The timeline shows it.
pub(crate) const NEW: &str = "You added this work to the running plan";

/// One queued worker as the user wants it, or a new one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// New work takes the next free numbers of its task, in order.
    pub worker: Id,
    /// Only for new work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    pub instructions: String,
    pub scope: Vec<String>,
    pub after: Vec<Id>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub task: Id,
    pub steps: Vec<Step>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drop: Vec<Id>,
    pub criteria: Vec<Criterion<Id>>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Updated {
    pub step: Step,
    pub assignment: Assignment,
    pub config: Resolved,
    pub criteria: String,
}
/// Exactly what changes. The runtime builds it again before it acts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Review {
    pub plan: Plan,
    pub differences: Vec<String>,
    pub items: Vec<Updated>,
}

impl State {
    pub fn can_replan(&self, w: &Worker) -> bool {
        w.status() == Status::Queued
            && w.config.can().replan
            && w.killed.is_none()
            && w.replaced_by.is_none()
            && w.assignment.is_some()
            // Older journals order work in stages.
            && w.stage == 0
            && self
                .tasks
                .get(&w.task)
                .is_some_and(|t| t.mode == RunMode::Task && t.decision.is_none())
    }
    /// Work can still join or leave.
    pub fn can_change_plan(&self, task: &Task) -> bool {
        task.mode == RunMode::Task
            && task.decision.is_none()
            && self.members(task).any(|w| !w.status().terminal())
            && self.members(task).all(|w| w.config.can().replan)
    }
    /// The plan as it stands, for the editor.
    pub fn plan(&self, task: &Task) -> Plan {
        let steps = self
            .members(task)
            .filter(|w| self.can_replan(w))
            .map(|w| Step {
                worker: w.id,
                role: None,
                instructions: w
                    .assignment
                    .as_ref()
                    .map(|a| a.instructions.clone())
                    .unwrap_or_default(),
                scope: w.scope.clone(),
                after: w.after.clone(),
            })
            .collect();
        Plan {
            task: task.id,
            steps,
            drop: vec![],
            criteria: self.current_criteria(task),
        }
    }
    /// Follows every owner and reviewer to the present attempt.
    fn current_criteria(&self, task: &Task) -> Vec<Criterion<Id>> {
        let latest = |id: Option<Id>| id.and_then(|id| self.latest(id)).map(|w| w.id);
        task.criteria
            .iter()
            .map(|c| Criterion {
                owner: latest(c.owner),
                verifier: latest(c.verifier),
                output: c.output.as_ref().map(|o| crate::criteria::Output {
                    id: o.id.clone(),
                    consumers: o
                        .consumers
                        .iter()
                        .map(|&id| latest(Some(id)).unwrap_or(id))
                        .collect(),
                }),
                ..c.clone()
            })
            .collect()
    }
    /// Nobody who delivers or checks this result has started.
    pub fn can_change_result(&self, c: &Criterion<Id>, next: Id) -> bool {
        c.owner
            .iter()
            .chain(&c.verifier)
            .all(|id| *id >= next || self.latest(*id).is_some_and(|w| self.can_replan(w)))
    }
    /// The number of the next worker in this task.
    pub fn next_worker(&self, task: &Task) -> Id {
        task.id * 100 + task.workers.len() as Id
    }
    pub(crate) fn review_plan(&self, c: &Coordinator, plan: Plan) -> Result<Review> {
        let task = self.tasks.get(&plan.task).context("Task not found")?;
        let project = self.project(task.project)?;
        let started: Vec<&Worker> = self.members(task).collect();
        let next = self.next_worker(task);
        let added: Vec<&Step> = plan.steps.iter().filter(|s| s.role.is_some()).collect();
        ensure!(
            added.iter().zip(next..).all(|(step, id)| step.worker == id),
            "The task changed. Close Replan and open it again"
        );
        ensure!(
            task.workers.len() + added.len() <= 64,
            "A task can have at most 64 workers"
        );
        ensure!(self.can_change_plan(task), "This task already ended");
        let roles = project.enabled_roles(c);
        let mut names = std::collections::BTreeMap::new();
        for w in &started {
            names.insert(w.id, format!("{} #{}", w.config.name, w.id));
        }
        for step in &added {
            let role = step.role.as_ref().context("Missing role")?;
            ensure!(roles.contains(role), "The role {role} is not available");
            let name = &project.role(c, role)?.0.name;
            names.insert(step.worker, format!("{name} #{}", step.worker));
        }
        let name = |id: Id| names.get(&id).cloned().unwrap_or_else(|| format!("#{id}"));
        let mut differences = vec![];
        for id in &plan.drop {
            let w = self.worker(*id)?;
            ensure!(
                w.task == task.id && self.can_replan(w),
                "{} already started. Cancel or kill it instead",
                name(*id)
            );
            ensure!(
                plan.drop.iter().filter(|other| *other == id).count() == 1
                    && plan.steps.iter().all(|s| s.worker != *id),
                "Remove each worker once"
            );
            differences.push(format!("{} is removed", name(*id)));
        }
        // Everyone who is part of the plan afterwards, in a fixed order.
        let ids: Vec<Id> = started
            .iter()
            .map(|w| w.id)
            .filter(|id| !plan.drop.contains(id))
            .chain(added.iter().map(|s| s.worker))
            .collect();
        let position = |id: Id| {
            ids.iter().position(|other| *other == id).with_context(|| {
                let fate = match plan.drop.contains(&id) {
                    true => "is removed, but is still needed",
                    false => "is not part of this plan",
                };
                format!("{} {fate}", name(id))
            })
        };
        let mut draft = Draft {
            mode: task.mode,
            ..Default::default()
        };
        for id in &ids {
            let step = plan.steps.iter().find(|s| s.worker == *id);
            let (after, scope) = match step {
                Some(step) => (&step.after, &step.scope),
                None => {
                    let w = self.worker(*id)?;
                    (&w.after, &w.scope)
                }
            };
            draft.work.push(Work {
                after: after
                    .iter()
                    .map(|id| position(*id))
                    .collect::<Result<_>>()?,
                scope: scope.clone(),
                ..Default::default()
            });
        }
        let list = |scope: &[String]| match scope {
            [] => "the whole project".to_owned(),
            scope => scope.join(", "),
        };
        let people = |ids: &[Id]| match ids {
            [] => "nobody".to_owned(),
            ids => ids
                .iter()
                .map(|id| name(*id))
                .collect::<Vec<_>>()
                .join(", "),
        };
        let mut seen = std::collections::BTreeSet::new();
        for step in &plan.steps {
            position(step.worker)?;
            ensure!(seen.insert(step.worker), "Change each worker once");
            crate::worktree::check_scope(&step.scope)
                .with_context(|| format!("Write scope of {}", name(step.worker)))?;
            ensure!(
                step.instructions.len() <= 8000,
                "Keep the instructions of {} below 8000 bytes",
                name(step.worker)
            );
            if step.role.is_some() {
                ensure!(
                    !step.instructions.trim().is_empty(),
                    "Write what {} should do",
                    name(step.worker)
                );
                let role = step.role.clone().context("Missing role")?;
                let brief = Assignment {
                    role,
                    ..Default::default()
                };
                let may = match project.resolve(c, &brief)?.writes {
                    Policy::Deny => "changes no files".into(),
                    _ => format!("may change {}", list(&step.scope)),
                };
                differences.push(format!(
                    "New: {} waits for {} and {may}",
                    name(step.worker),
                    people(&step.after)
                ));
                continue;
            }
            let w = self.worker(step.worker)?;
            ensure!(
                self.can_replan(w),
                "{} already started. Steer it, or return its result for correction",
                name(step.worker)
            );
            let before = w.assignment.as_ref().context("Missing assignment")?;
            if before.instructions.trim() != step.instructions.trim() {
                differences.push(format!("{} gets other instructions", name(w.id)));
            }
            if w.scope != step.scope {
                differences.push(format!(
                    "{} may change {} instead of {}",
                    name(w.id),
                    list(&step.scope),
                    list(&w.scope)
                ));
            }
            let order = |ids: &[Id]| {
                let mut ids = ids.to_vec();
                ids.sort();
                ids
            };
            if order(&w.after) != order(&step.after) {
                differences.push(format!("{} waits for {}", name(w.id), people(&step.after)));
            }
        }
        let old = self.current_criteria(task);
        for n in 0..old.len().max(plan.criteria.len()) {
            let (before, after) = (old.get(n), plan.criteria.get(n));
            ensure!(
                before.and_then(|c| c.output.as_ref()) == after.and_then(|c| c.output.as_ref()),
                "A shared output and its consumers must stay together. Start a new task to change them."
            );
            if before == after {
                continue;
            }
            ensure!(
                before
                    .iter()
                    .chain(&after)
                    .all(|c| self.can_change_result(c, next)),
                "Work on result {} already started. Return it for correction instead",
                n + 1
            );
            let who = |id: Option<Id>| id.map_or("nobody".into(), name);
            let show = |c: &Criterion<Id>| {
                format!(
                    "{} · {} · {} delivers it, {} checks it",
                    c.text,
                    c.check,
                    who(c.owner),
                    who(c.verifier)
                )
            };
            differences.push(match (before, after) {
                (Some(_), Some(c)) => format!("Result {} is now: {}", n + 1, show(c)),
                (None, Some(c)) => format!("New result {}: {}", n + 1, show(c)),
                (_, None) => format!("Result {} is removed", n + 1),
            });
        }
        let place = |id: Option<Id>| id.map(position).transpose();
        draft.criteria = plan
            .criteria
            .iter()
            .map(|c| {
                Ok(Criterion {
                    text: c.text.clone(),
                    check: c.check.clone(),
                    owner: place(c.owner)?,
                    verifier: place(c.verifier)?,
                    output: c
                        .output
                        .as_ref()
                        .map(|o| o.map(|id| position(*id)))
                        .transpose()?,
                })
            })
            .collect::<Result<_>>()?;
        // The same rules as for a new task, over started and queued work.
        draft.levels()?;
        draft.check_criteria()?;
        draft.ready()?;
        ensure!(!differences.is_empty(), "Nothing changes in this plan");
        let mut items = vec![];
        let mut configs = vec![];
        for (n, id) in ids.iter().enumerate() {
            let old = self.workers.get(id);
            let Some(step) = plan.steps.iter().find(|s| s.worker == *id) else {
                let w = old.context("Worker not found")?;
                ensure!(
                    !self.can_replan(w),
                    "{} is missing from the plan",
                    name(*id)
                );
                configs.push(w.config.clone());
                continue;
            };
            let criteria = draft.criteria_for(n);
            let mut assignment = match old {
                Some(w) => w.assignment.clone().context("Missing assignment")?,
                None => Assignment {
                    role: step.role.clone().context("Missing role")?,
                    ..Default::default()
                },
            };
            let same = assignment.instructions.trim() == step.instructions.trim();
            if let Some(w) = old.filter(|w| {
                same && criteria == w.criteria && step.scope == w.scope && step.after == w.after
            }) {
                configs.push(w.config.clone());
                continue;
            }
            assignment.instructions = step.instructions.trim().into();
            let mut config = project.resolve(c, &assignment)?;
            config.include_task(&task.memory, &criteria)?;
            let scenario = old.map_or(Scenario::Complete, |w| w.scenario);
            crate::preflight::verify(&config, task.mode, scenario)?;
            ensure!(
                config.can().replan,
                "{} can only join a new task, where you review its prompt",
                config.name
            );
            ensure!(
                old.is_none_or(|w| config.writes == w.config.writes),
                "{} has a different write policy now. Start a new task to review it",
                config.name
            );
            configs.push(config.clone());
            items.push(Updated {
                step: step.clone(),
                assignment,
                config,
                criteria,
            });
        }
        if task.release {
            draft.independent_review(&configs)?;
        }
        if let Some(limit) = task.attempt_limit {
            let remaining = limit.saturating_sub(task.attempts);
            let needed = plan.steps.len();
            if needed > usize::from(remaining) {
                differences.push(format!("Only {remaining} attempts left for {needed} queued items. Work and required checks beyond this limit will wait for your approval."));
            }
        }
        Ok(Review {
            plan,
            differences,
            items,
        })
    }
    pub(crate) fn apply_plan(&mut self, review: &Review, at: u64) -> Result<()> {
        let task = self
            .tasks
            .get(&review.plan.task)
            .context("Task not found")?;
        let (id, project, mut next) = (task.id, task.project, self.next_worker(task));
        let old = review.items.iter().filter(|i| i.step.role.is_none());
        for worker in old.map(|i| i.step.worker).chain(review.plan.drop.clone()) {
            let w = self.worker(worker)?;
            ensure!(
                w.task == id && self.can_replan(w),
                "This work already started"
            );
        }
        for worker in &review.plan.drop {
            let w = self.workers.get_mut(worker).context("Worker not found")?;
            w.dropped = true;
            w.hold = None;
            w.progress.status = Status::Cancelled;
            w.progress.message = "Removed from the plan".into();
            w.progress.reason = None;
            w.progress.since = at;
            w.progress.acknowledged = true;
            self.close_updates(*worker, at);
        }
        for item in &review.items {
            let worker = item.step.worker;
            if item.step.role.is_some() {
                ensure!(worker == next, "Invalid worker number");
                next += 1;
                let new = Worker {
                    delegated: Some(Reason::new(Author::User, NEW)),
                    ..Worker::queued(
                        worker,
                        id,
                        project,
                        item.config.clone(),
                        item.assignment.clone(),
                        at,
                    )
                };
                self.workers.insert(worker, new);
                self.tasks
                    .get_mut(&id)
                    .context("Task not found")?
                    .workers
                    .push(worker);
            }
            let w = self.workers.get_mut(&worker).context("Worker not found")?;
            w.after = item.step.after.clone();
            w.scope = item.step.scope.clone();
            w.assignment = Some(item.assignment.clone());
            w.config = item.config.clone();
            w.criteria = item.criteria.clone();
        }
        let task = self
            .tasks
            .get_mut(&review.plan.task)
            .context("Task not found")?;
        task.criteria = review.plan.criteria.clone();
        Ok(())
    }
}
impl Engine {
    pub(crate) fn replan(&mut self, review: Review, now: u64) -> Result<()> {
        self.record(now, Change::Replanned(Box::new(review)))?;
        self.schedule(now)
    }
}
