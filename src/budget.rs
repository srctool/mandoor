//! An optional token budget that all workers of a task share. It decides who
//! may start next. Usage can arrive late, so it never stops running work and
//! is no guarantee about the bill of a provider.
use crate::{adapter::capabilities, engine::*};
use anyhow::{Context, Result, ensure};

/// Reserved for the answer of each start, next to its request.
pub const OUTPUT_ALLOWANCE: u64 = 400;
pub const MAX: u64 = 1_000_000_000;

/// Only an adapter with its own counter gets a number. Bytes say too little
/// about the tokens of another model.
pub fn estimate(adapter: &str, bytes: usize) -> Option<u64> {
    (capabilities(adapter).counts_tokens).then(|| (bytes as u64).div_ceil(4))
}
/// What one start takes from the budget.
pub fn need(adapter: &str, bytes: usize) -> Option<u64> {
    Some(estimate(adapter, bytes)? + OUTPUT_ALLOWANCE)
}
pub fn check(tokens: Option<u64>) -> Result<()> {
    ensure!(
        tokens.is_none_or(|n| (1..=MAX).contains(&n)),
        "Set the token budget from 1 to {MAX} or leave it blank"
    );
    Ok(())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spent {
    pub reported: u64,
    /// Starts whose report is still expected.
    pub running: u64,
    /// Work that ended without a report. Its reservation stays.
    pub missing: u64,
    pub without_report: usize,
    /// The reported part that retries and handoffs replaced.
    pub replaced: u64,
}
impl Spent {
    pub fn total(&self) -> u64 {
        self.reported + self.running + self.missing
    }
}
impl TokenUsage {
    /// Cached input is part of the input.
    pub fn total(&self) -> u64 {
        self.input_tokens.saturating_add(self.output_tokens)
    }
}

/// Why a queued worker cannot start within the budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Short {
    Unknown,
    /// Running work may still report less than it reserved.
    Later {
        need: u64,
        left: u64,
    },
    /// Only a higher budget helps. Holds the lowest one that is enough.
    Raise {
        need: u64,
        left: u64,
        to: u64,
    },
}
impl Short {
    pub(crate) fn reason(self) -> String {
        match self {
            Self::Unknown => {
                "The size of this request is unknown, so it cannot use the token budget".into()
            }
            Self::Later { need, left } => format!(
                "Needs {need} tokens and {left} are free. Waiting for running work to report its use"
            ),
            Self::Raise { need, left, .. } => format!(
                "Needs {need} tokens and {left} are left. Raise the token budget in the task to continue"
            ),
        }
    }
}

impl State {
    /// Everything this worker receives at its start.
    fn request_bytes(&self, w: &Worker) -> usize {
        let brief = self.tasks.get(&w.task).map_or(0, |t| t.description.len());
        let results: usize = (self.handoffs(w).iter())
            .map(|from| from.progress.message.len())
            .sum();
        w.config.context.len() + brief + results
    }
    /// Reported tokens of every attempt in the order they were added. Empty if
    /// nobody reported any.
    pub fn attempt_tokens(&self, task: &Task) -> Vec<(&Worker, Option<&TokenUsage>)> {
        let all: Vec<_> = (task.workers.iter())
            .filter_map(|id| self.workers.get(id))
            .filter(|w| !w.dropped && w.status() != Status::Queued)
            .map(|w| (w, w.token_usage.as_ref()))
            .collect();
        if all.iter().all(|(_, usage)| usage.is_none()) {
            return vec![];
        }
        all
    }
    /// Every attempt counts, also a replaced one.
    pub fn spent(&self, task: &Task) -> Spent {
        let mut spent = Spent::default();
        for w in task.workers.iter().filter_map(|id| self.workers.get(id)) {
            match (&w.token_usage, w.reserved) {
                (Some(usage), _) => {
                    spent.reported += usage.total();
                    if w.replaced_by.is_some() {
                        spent.replaced += usage.total();
                    }
                }
                (None, Some(tokens)) if w.status().terminal() => {
                    spent.missing += tokens;
                    spent.without_report += 1;
                }
                (None, Some(tokens)) => spent.running += tokens,
                (None, None) => {}
            }
        }
        spent
    }
    /// The reservation for a start, or what stands in its way.
    pub(crate) fn reservation(&self, w: &Worker) -> std::result::Result<Option<u64>, Short> {
        let Some(budget) = self.tasks.get(&w.task).and_then(|t| t.token_budget) else {
            return Ok(None);
        };
        let need = need(&w.config.adapter, self.request_bytes(w)).ok_or(Short::Unknown)?;
        let spent = self.spent(&self.tasks[&w.task]);
        let left = budget.saturating_sub(spent.total());
        let fixed = spent.reported + spent.missing;
        if need <= left {
            Ok(Some(need))
        } else if fixed + need <= budget {
            Err(Short::Later { need, left })
        } else {
            Err(Short::Raise {
                need,
                left,
                to: spent.total() + need,
            })
        }
    }
    /// The budget that lets this waiting worker start.
    pub fn needs_tokens(&self, w: &Worker) -> Option<u64> {
        if !self.only_allowance_missing(w) {
            return None;
        }
        match self.reservation(w) {
            Err(Short::Raise { to, .. }) => Some(to),
            _ => None,
        }
    }
    /// The smallest raise that lets one more worker start.
    pub fn awaiting_tokens(&self, task: &Task) -> Option<u64> {
        task.token_budget?;
        self.members(task)
            .filter_map(|w| self.needs_tokens(w))
            .min()
    }
    pub(crate) fn apply_reserved(&mut self, id: Id, tokens: u64) -> Result<()> {
        let w = self.worker(id)?;
        ensure!(
            w.status() == Status::Queued
                && w.reserved.is_none()
                && self.reservation(w) == Ok(Some(tokens)),
            "This start does not fit the token budget"
        );
        self.workers
            .get_mut(&id)
            .context("Missing worker")?
            .reserved = Some(tokens);
        Ok(())
    }
    pub(crate) fn apply_reported(&mut self, id: Id, usage: &TokenUsage) -> Result<()> {
        let w = self.workers.get_mut(&id).context("Missing worker")?;
        ensure!(
            w.reserved.is_some() && w.status() != Status::Queued && w.token_usage.is_none(),
            "Invalid or repeated token report"
        );
        w.token_usage = Some(usage.clone());
        Ok(())
    }
    pub(crate) fn apply_raise(&mut self, id: Id, from: u64, to: u64) -> Result<()> {
        let task = self.tasks.get(&id).context("Task not found")?;
        ensure!(
            task.token_budget == Some(from) && self.awaiting_tokens(task).is_some(),
            "The token budget or waiting work changed. Review the task again."
        );
        check(Some(to))?;
        ensure!(to > from, "Raise the token budget above {from}");
        self.tasks
            .get_mut(&id)
            .context("Task not found")?
            .token_budget = Some(to);
        Ok(())
    }
}

impl Engine {
    /// A second copy of a report changes nothing.
    pub fn report_tokens(&mut self, id: Id, usage: TokenUsage, now: u64) -> Result<()> {
        if self.state.worker(id)?.token_usage.is_some() {
            return Ok(());
        }
        self.record(now, Change::TokensReported(id, usage))
    }
    /// The mock reports what it counted once its work ended by itself. Work
    /// that was stopped or lost never reports, like a real session.
    pub(crate) fn report_simulated(&mut self, now: u64) -> Result<()> {
        let ended: Vec<_> = (self.state.workers.values())
            .filter(|w| w.token_usage.is_none() && w.config.can().simulated)
            .filter(|w| matches!(w.status(), Status::Completed | Status::Failed))
            .filter_map(|w| {
                let usage = TokenUsage {
                    input_tokens: w.reserved?.saturating_sub(OUTPUT_ALLOWANCE),
                    output_tokens: estimate(&w.config.adapter, w.progress.message.len())?,
                    cached_input_tokens: None,
                };
                Some((w.id, usage))
            })
            .collect();
        for (id, usage) in ended {
            self.report_tokens(id, usage, now)?;
        }
        Ok(())
    }
}

/// What each worker of a draft would receive, in bytes. Results of earlier
/// work and attachments are not known yet.
pub fn requests(draft: &Draft, configs: &[crate::config::Resolved]) -> Vec<usize> {
    (configs.iter())
        .map(|c| c.context.len() + draft.description.len())
        .collect()
}
/// The reservations for a draft with a budget, if every size is known.
pub fn needs(draft: &Draft, configs: &[crate::config::Resolved]) -> Option<Vec<u64>> {
    draft.token_budget?;
    (requests(draft, configs).iter().zip(configs))
        .map(|(bytes, c)| need(&c.adapter, *bytes))
        .collect()
}
/// Whether the budget covers every item, in words for the launch checks.
pub(crate) fn review(draft: &Draft, configs: &[crate::config::Resolved]) -> Result<(bool, String)> {
    let budget = draft.token_budget.context("No token budget")?;
    let needs = needs(draft, configs).context(
        "The token count of a selected agent is unknown. Remove the budget or choose another agent",
    )?;
    for (i, need) in needs.iter().enumerate() {
        ensure!(
            *need <= budget,
            "Item {} needs {need} of {budget} tokens. Shorten its context or raise the budget",
            i + 1
        );
    }
    let total: u64 = needs.iter().sum();
    let starts = format!(
        "All starts reserve about {total} of {budget} tokens, with {OUTPUT_ALLOWANCE} each for the answer"
    );
    Ok(if total <= budget {
        (
            true,
            format!("{starts}. Results of earlier work and retries come on top"),
        )
    } else {
        (
            false,
            format!("{starts}. Later work waits for reports or for a higher budget"),
        )
    })
}
