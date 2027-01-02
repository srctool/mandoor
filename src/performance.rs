//! How each role did with one agent and model, from ended tasks only.
use crate::{
    criteria::Progress,
    engine::{Event, Id, RunMode, State, Status, Worker},
    timeline::{self, Phase},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Newest ended tasks. Older work says little about today's setup.
pub const TASKS: usize = 100;
const RECENT: usize = 3;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Setup {
    pub role: String,
    pub agent: String,
    pub model: String,
    /// Ask, Plan or Task. They are different kinds of work.
    pub mode: String,
    /// The preset that the plan started from, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<String>,
    pub simulated: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub name: String,
    pub tasks: usize,
    /// Attempts that started, including replaced ones.
    pub attempts: usize,
    pub failed: usize,
    /// Attempts that a retry, correction, handoff or another role replaced.
    pub replaced: usize,
    /// Milliseconds of all attempts together.
    pub working: u64,
    pub waiting: u64,
    pub asking: u64,
    /// Results whose very first independent check passed, and all checked ones.
    pub first_checks: (usize, usize),
    /// Results that stayed verified until the end, and all that needed it.
    pub verified: (usize, usize),
    pub tokens: u64,
    /// Attempts that reported their tokens.
    pub reports: usize,
    /// Task and attempt, newest first.
    pub recent: Vec<(Id, Id)>,
}

/// Most attempts first. `project` limits it to one project.
pub fn measure(state: &State, events: &[Event], project: Option<Id>) -> Vec<(Setup, Record)> {
    let mut found: BTreeMap<Setup, Record> = BTreeMap::new();
    let tasks = (state.tasks.values().rev())
        .filter(|t| project.is_none_or(|id| t.project == id) && state.settled(t))
        .take(TASKS);
    for task in tasks {
        let setup = |w: &Worker| Setup {
            role: w.config.role.clone(),
            agent: w.config.agent.clone(),
            model: w.config.model.clone(),
            mode: match task.mode {
                RunMode::Ask => "Ask",
                RunMode::Plan => "Plan",
                RunMode::Task => "Task",
            }
            .into(),
            workflow: task.workflow.clone(),
            simulated: w.config.can().simulated,
        };
        let timeline = timeline::build(events, task.id);
        let end = timeline.last_activity().unwrap_or(task.created);
        let mut seen = BTreeSet::new();
        for bar in &timeline.bars {
            // Work that never started says nothing about its worker.
            if bar.spans.iter().all(|s| s.phase == Phase::Waiting) {
                continue;
            }
            let Some(w) = state.workers.get(&bar.worker) else {
                continue;
            };
            let key = setup(w);
            let record = found.entry(key.clone()).or_default();
            if record.name.is_empty() {
                record.name.clone_from(&w.config.name);
            }
            record.tasks += usize::from(seen.insert(key));
            record.attempts += 1;
            record.failed += usize::from(w.status() == Status::Failed);
            record.replaced += usize::from(w.replaced_by.is_some());
            let [waiting, working, asking] = bar.phase_times(end);
            record.waiting += waiting;
            record.working += working;
            record.asking += asking;
            if let Some(usage) = &w.token_usage {
                record.tokens += usage.total();
                record.reports += 1;
            }
            if record.recent.len() < RECENT {
                record.recent.push((task.id, w.id));
            }
        }
        for (index, criterion) in task.criteria.iter().enumerate() {
            if criterion.verifier.is_none() {
                continue;
            }
            // The first finding belongs to the attempt that it judged.
            let first = task.verdicts.iter().find(|v| v.criterion == index);
            if let Some(v) = first
                && let Some(owner) = state.workers.get(&v.owner)
            {
                let record = found.entry(setup(owner)).or_default();
                record.first_checks.0 += usize::from(v.passed);
                record.first_checks.1 += 1;
            }
            if let Some(owner) = criterion.owner.and_then(|id| state.latest(id)) {
                let record = found.entry(setup(owner)).or_default();
                let passed = state.progress(task, index) == Progress::Passed;
                record.verified.0 += usize::from(passed);
                record.verified.1 += 1;
            }
        }
    }
    let mut found: Vec<_> = (found.into_iter())
        .filter(|(_, record)| record.attempts > 0)
        .collect();
    found.sort_by_key(|(_, record)| std::cmp::Reverse(record.attempts));
    found
}
