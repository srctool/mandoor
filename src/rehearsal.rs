//! A read-only rehearsal of an edited Task. The projection has no Engine,
//! runtime paths, session or approval token and never executes a check.
use crate::{
    config::{Coordinator, GLOBAL_LIMIT, Project},
    engine::{Draft, Id, RunMode, State},
};
use anyhow::{Result, ensure};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capacity {
    project: Id,
    limit: usize,
    busy: usize,
    project_free: usize,
    global_free: usize,
    queued: usize,
    held: std::collections::BTreeMap<String, Id>,
}

impl State {
    pub fn capacity(&self, project: Id) -> Result<Capacity> {
        let limit = self.project(project)?.limit() as usize;
        let (busy, queued) = self.usage(project);
        Ok(Capacity {
            project,
            limit,
            queued,
            held: self
                .workers
                .values()
                .filter(|w| w.reserves_resources())
                .flat_map(|w| w.exclusive().iter().map(|id| (id.clone(), w.id)))
                .collect(),
            busy,
            project_free: limit.saturating_sub(busy),
            global_free: (GLOBAL_LIMIT as usize).saturating_sub(self.occupied()),
        })
    }
}

impl Capacity {
    pub(crate) fn wait_reason(&self) -> Option<String> {
        if self.global_free == 0 {
            Some(format!(
                "All {GLOBAL_LIMIT} Mandoor worker slots are in use"
            ))
        } else if self.project_free == 0 {
            Some(format!(
                "No free slot in this project (Max Workers · {})",
                self.limit
            ))
        } else {
            None
        }
    }
}

#[derive(Default, Clone, Copy)]
pub struct Trial {
    pub one_slot: bool,
    /// Remove this attempt from the projection only.
    pub unavailable: Option<usize>,
    /// This worker starts and consumes an attempt, then fails.
    pub failed: Option<usize>,
}

pub struct Rehearsal {
    draft: Draft,
    capacity: Capacity,
    blocked: Vec<Option<String>>,
    problems: Vec<String>,
}

pub struct Projection {
    /// Zero-based draft positions grouped by the earliest simulated round.
    pub groups: Vec<Vec<usize>>,
    pub holds: Vec<(usize, String)>,
    pub issues: Vec<String>,
    pub capacity: String,
    pub verification: Vec<String>,
}

impl Rehearsal {
    pub fn draft(&self) -> &Draft {
        &self.draft
    }

    /// Resolve the edited assignments once on the background thread. Reuse
    /// preflight's capability checks, without starting Git, CLIs or adapters.
    pub fn prepare(draft: Draft, c: &Coordinator, p: &Project, capacity: Capacity) -> Result<Self> {
        ensure!(
            draft.mode == RunMode::Task
                && draft.project == p.id
                && capacity.project == p.id
                && capacity.limit == p.limit() as usize
                && capacity.limit > 0,
            "Select a current project and task"
        );
        draft.validate()?;
        if let Some(stamp) = &draft.workflow {
            stamp.check(p, c)?;
        }
        let mut problems = Vec::new();
        if let Err(error) = draft.ready() {
            problems.push(error.to_string());
        }
        if !draft.required.is_empty() {
            for question in crate::interview::for_draft(&draft, &[]) {
                if question.answer.is_none() && draft.required.contains(&question.text) {
                    problems.push(format!("Need input · {}", question.text));
                }
            }
        }
        let mut configs = vec![];
        let mut blocked = vec![];
        for (i, job) in draft.work.iter().enumerate() {
            let result = p.resolve(c, &job.assignment).and_then(|mut config| {
                config.include_task("", &draft.criteria_for(i))?;
                crate::preflight::verify(&config, draft.mode, job.scenario)?;
                configs.push(config);
                Ok(())
            });
            blocked.push(result.err().map(|e| format!("{e:#}")).or_else(|| {
                job.assignment.exclusive.iter().find_map(|r| {
                    capacity
                        .held
                        .get(r)
                        .map(|owner| format!("Waiting for {r} · held by worker #{owner}"))
                })
            }));
        }
        for (n, criterion) in draft.criteria.iter().enumerate() {
            if let Some(output) = &criterion.output {
                for &item in &output.consumers {
                    if criterion.owner.is_none()
                        || criterion
                            .verifier
                            .is_none_or(|v| !draft.work[item].after.contains(&v))
                        || criterion.check.trim().is_empty()
                    {
                        blocked[item].get_or_insert_with(|| {
                            format!("Needs a checked version of {}", output.id)
                        });
                    }
                }
            }
            if criterion.owner.is_none()
                && let Some(check) = criterion.verifier
            {
                blocked[check].get_or_insert_with(|| {
                    format!("Assign an owner to result {} before this check", n + 1)
                });
            }
        }
        if draft.release
            && configs.len() == draft.work.len()
            && let Err(error) = draft.independent_review(&configs)
        {
            problems.push(error.to_string());
        }
        Ok(Self {
            draft,
            capacity,
            blocked,
            problems,
        })
    }

    /// All admitted items in a round are assumed to finish before the next
    /// round. No duration, success or real resource reservation is inferred.
    pub fn project(&self, trial: Trial) -> Projection {
        let limit = if trial.one_slot {
            1
        } else {
            self.capacity.limit.min(GLOBAL_LIMIT as usize)
        };
        let free = if trial.one_slot {
            usize::from(
                self.capacity.project_free == self.capacity.limit && self.capacity.global_free > 0,
            )
        } else {
            self.capacity.project_free.min(self.capacity.global_free)
        };
        let mut capacity = format!(
            "{free} free now · {limit} simulated limit · {} already queued in this project.",
            self.capacity.queued
        );
        if free == 0 {
            capacity.push_str(" First group waits for capacity.");
        }
        let mut remaining = self.draft.attempt_limit.map_or(usize::MAX, usize::from);
        if let Some(limit) = self.draft.attempt_limit {
            capacity.push_str(&format!(" Up to {limit} attempts including failed work."));
        }
        if self.draft.token_budget.is_some() {
            capacity.push_str(" This trial ignores the token budget.");
        }
        if self.draft.autonomy == Some(crate::autonomy::Level::Assisted) {
            capacity.push_str(" This trial assumes that you approve every start.");
        }
        let mut groups = vec![];
        let mut finished = vec![false; self.draft.work.len()];
        let mut blocked = self.blocked.clone();
        if let Some(i) = trial.unavailable
            && let Some(item) = blocked.get_mut(i)
        {
            *item = Some("Unavailable in this trial".into());
        }
        loop {
            let width = if groups.is_empty() && free > 0 {
                free
            } else {
                limit
            };
            let mut reserved = std::collections::BTreeSet::new();
            let batch = self
                .draft
                .work
                .iter()
                .enumerate()
                .filter(|(i, w)| {
                    !finished[*i] && blocked[*i].is_none() && w.after.iter().all(|&n| finished[n])
                })
                .filter(|(_, w)| {
                    let needs = &w.assignment.exclusive;
                    if needs.iter().any(|r| reserved.contains(r)) {
                        return false;
                    }
                    reserved.extend(needs.iter().cloned());
                    true
                })
                .map(|(i, _)| i)
                .take(width.min(remaining))
                .collect::<Vec<_>>();
            if batch.is_empty() {
                break;
            }
            remaining -= batch.len();
            for &i in &batch {
                if trial.failed == Some(i) {
                    blocked[i]=Some("Failed in this trial. Review and retry this item to unblock its dependents.".into());
                } else {
                    finished[i] = true;
                }
            }
            groups.push(batch);
        }
        let holds = blocked
            .into_iter()
            .enumerate()
            .filter(|(i, _)| !finished[*i])
            .map(|(i, problem)| {
                let reason = problem.unwrap_or_else(|| {
                    let missing: Vec<_> = self.draft.work[i]
                        .after
                        .iter()
                        .filter(|&&n| !finished[n])
                        .map(|n| n + 1)
                        .collect();
                    if missing.is_empty() && remaining == 0 {
                        "Attempt limit reached. Approve another attempt to continue.".into()
                    } else {
                        format!("Needs items {missing:?}")
                    }
                });
                (i, reason)
            })
            .collect();
        let mut issues = self.problems.clone();
        if remaining == 0 && finished.iter().any(|done| !*done) {
            issues.push(
                "No attempts remain for unfinished work. Review the task limit before launch."
                    .into(),
            );
        }
        let mut verification = vec![];
        let order: Vec<_> = self
            .draft
            .work
            .iter()
            .map(|job| job.after.clone())
            .collect();
        for (n, result) in self.draft.criteria.iter().enumerate() {
            let number = n + 1;
            match (result.owner, result.verifier) {
                (None, _) => issues.push(format!("Result {number} needs an owner.")),
                (_, None) => issues.push(format!("Result {number} has no independent verifier. Assign a different worker after its owner.")),
                (Some(owner), Some(check)) if !finished[check] || !finished[owner] =>
                    issues.push(format!("Result {number} cannot reach verification. Restore item {} or reassign its work.", if finished[owner] {check+1} else {owner+1})),
                (Some(owner), Some(check)) if owner != check && !result.check.trim().is_empty()
                    && crate::engine::upstream(&order, check).contains(&owner) =>
                    verification.push(format!("Result {number} can reach independent check {} after item {}.", check+1, owner+1)),
                _ => {}
            }
        }
        Projection {
            groups,
            holds,
            capacity,
            issues,
            verification,
        }
    }
}

/// Current availability only. No future release of a slot or resource is
/// assumed. The runtime checks the same requirements again at dispatch.
#[derive(Debug, PartialEq, Eq)]
pub struct FirstRound {
    pub occupied: usize,
    pub free: usize,
    pub starts: Vec<usize>,
    pub waits: Vec<(usize, String)>,
}

impl Capacity {
    /// `tokens` holds the reservation of each item, or nothing if unknown.
    pub fn first_round(&self, draft: &Draft, tokens: &[u64]) -> Result<FirstRound> {
        ensure!(draft.project == self.project, "Select the current project");
        draft.validate()?;
        let free = self.project_free.min(self.global_free);
        let mut starts = vec![];
        let mut waits = vec![];
        let mut reserved = std::collections::BTreeMap::new();
        let mut left = draft.token_budget.unwrap_or(u64::MAX);
        let need = |index: usize| tokens.get(index).copied().unwrap_or_default();
        for (index, job) in draft.work.iter().enumerate() {
            let resources = &job.assignment.exclusive;
            let why = if !job.after.is_empty() {
                Some(format!(
                    "Needs {} {}",
                    if job.after.len() == 1 {
                        "item"
                    } else {
                        "items"
                    },
                    job.after
                        .iter()
                        .map(|n| (n + 1).to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
            } else if let Some(reason) = resources.iter().find_map(|r| {
                self.held
                    .get(r)
                    .map(|owner| format!("{r} is held by worker #{owner}"))
            }) {
                Some(reason)
            } else if let Some(reason) = resources.iter().find_map(|r| {
                reserved
                    .get(r)
                    .map(|owner| format!("Shares {r} with item {owner}"))
            }) {
                Some(reason)
            } else if draft
                .attempt_limit
                .is_some_and(|limit| starts.len() >= usize::from(limit))
            {
                Some("Needs another approved attempt".into())
            } else if need(index) > left {
                Some(format!("Needs {} tokens and {left} remain", need(index)))
            } else if starts.len() >= free {
                Some(
                    self.wait_reason()
                        .unwrap_or_else(|| "Waits for a free slot".into()),
                )
            } else {
                None
            };
            if let Some(why) = why {
                waits.push((index, why));
            } else {
                starts.push(index);
                left -= need(index);
                for resource in resources {
                    reserved.insert(resource, index + 1);
                }
            }
        }
        Ok(FirstRound {
            occupied: self.busy,
            free,
            starts,
            waits,
        })
    }
}
