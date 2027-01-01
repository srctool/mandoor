//! Check the shared Git input once per task, outside the scheduling thread.
//! A runtime restart discards all observations. A saved submission is checked
//! again without repeating the worker or replaying its outstanding request.
use super::{Paths, tree, worktree};
use crate::engine::*;
use anyhow::{Result, anyhow};
use std::{
    collections::BTreeMap,
    thread,
    time::{Duration, Instant},
};

const INTERVAL: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Admission,
    Active,
    Submitted,
}

fn stage(w: &Worker) -> Option<Stage> {
    let review = w.review.as_ref()?;
    if w.status().terminal() {
        return None;
    }
    Some(if w.status() == Status::Starting {
        Stage::Admission
    } else if review.submitted.is_some() {
        Stage::Submitted
    } else {
        Stage::Active
    })
}

struct Probe {
    checks: Vec<(Id, Stage)>,
    result: thread::JoinHandle<Result<()>>,
}

#[derive(Default)]
pub(super) struct Reviews {
    running: BTreeMap<Id, Probe>,
    last: BTreeMap<Id, Instant>,
}

impl Reviews {
    pub fn start(&mut self, state: &State, paths: &Paths) {
        let mut tasks = BTreeMap::<Id, Vec<_>>::new();
        for w in state.workers.values() {
            if let Some(phase) = stage(w) {
                tasks.entry(w.task).or_default().push((w.id, phase));
            }
        }
        self.last.retain(|id, _| tasks.contains_key(id));
        for (id, checks) in tasks {
            if self.running.contains_key(&id)
                || (checks.iter().all(|(_, phase)| *phase == Stage::Active)
                    && self.last.get(&id).is_some_and(|t| t.elapsed() < INTERVAL))
            {
                continue;
            }
            let combined = state.tasks[&id]
                .combined
                .as_ref()
                .expect("review without Git");
            let root = combined.repository.root.clone();
            let tip = combined.tip.clone();
            let checkout = tree(paths, id, None);
            let result = thread::spawn(move || worktree::verify_combined(&root, &checkout, &tip));
            self.running.insert(id, Probe { checks, result });
        }
    }

    pub fn collect(&mut self, engine: &mut Engine, now: u64) -> Result<()> {
        let ready: Vec<_> = self
            .running
            .iter()
            .filter_map(|(&task, probe)| probe.result.is_finished().then_some(task))
            .collect();
        for task in ready {
            let probe = self.running.remove(&task).unwrap();
            let result = probe
                .result
                .join()
                .unwrap_or_else(|_| Err(anyhow!("Git check stopped unexpectedly")));
            self.last.insert(task, Instant::now());
            for (id, phase) in probe.checks {
                let w = engine.state.worker(id)?;
                let Some(current) = stage(w) else {
                    // Cancelled or expired while Git was reading the worktree.
                    continue;
                };
                let review = w.review.as_ref().unwrap();
                let tip = &review.commit;
                let failure = if engine.state.tasks[&task]
                    .combined
                    .as_ref()
                    .is_none_or(|c| &c.tip != tip)
                {
                    Some("A different revision is now selected".to_owned())
                } else {
                    result.as_ref().err().map(|err| format!("{err:#}"))
                };
                if let Some(error) = failure {
                    let message = format!(
                        "Check #{id} needs to run again. Inspect the combined worktree and retry at {tip}. {error}"
                    );
                    let reason = Reason::new(
                        Author::Rule,
                        "The combined revision could not be verified. Run this check again.",
                    );
                    engine.transition_because(
                        id,
                        now,
                        Status::Failed,
                        &message,
                        None,
                        Some(reason),
                    )?;
                    continue;
                }
                // A probe started before the result arrived cannot verify it.
                if current != phase {
                    continue;
                }
                match phase {
                    Stage::Active => {}
                    Stage::Admission => engine.transition(
                        id,
                        now,
                        Status::Running,
                        "Checking the combined revision",
                        None,
                    )?,
                    Stage::Submitted => {
                        let message = review.submitted.clone().unwrap();
                        let mut reason = Reason::new(
                            Author::Rule,
                            "Git confirmed the assigned combined revision before accepting the simulated result",
                        );
                        reason.review_commit = Some(tip.clone());
                        engine.transition_because(
                            id,
                            now,
                            Status::Completed,
                            &message,
                            None,
                            Some(reason),
                        )?;
                    }
                }
            }
        }
        Ok(())
    }
}
