//! At autonomy level 4, work that failed the project check runs again within
//! the attempt limit. After two equal failures in a row, the next attempt
//! waits for the user. A reviewer's rejection never starts a correction.
use crate::{autonomy::Level, base_check, config::Resolved, engine::*};
use anyhow::{Context, Result, ensure};

const SECTION: &str = "\n\n## Failed check of the last attempt\n";

impl State {
    /// Level 4 may repeat this attempt without the user.
    fn correctable(&self, w: &Worker) -> bool {
        self.autonomous(w)
            && w.hold.is_none()
            && self.can_retry(w)
            && !w.needs_consent()
            && w.workspace.as_ref().is_some_and(|w| w.blocked.is_some())
            // A check that did not end by itself says nothing about the work.
            && w.failed_check.as_ref().is_some_and(|f| f.run.code.is_some())
    }
    fn autonomous(&self, w: &Worker) -> bool {
        (self.tasks.get(&w.task)).is_some_and(|t| t.autonomy == Some(Level::Autonomous))
    }
    fn replaced(&self, w: &Worker) -> Option<&Worker> {
        self.workers
            .values()
            .find(|old| old.replaced_by == Some(w.id))
    }
    /// The attempt before this one, if its check failed in the same way on the
    /// same revision and inputs.
    fn same_failure(&self, w: &Worker) -> Option<&Worker> {
        let before = self.replaced(w)?;
        let (a, b) = (before.failed_check.as_ref()?, w.failed_check.as_ref()?);
        (base_check::same(&a.run, &b.run)
            && before.started_at_revision == w.started_at_revision
            && before.inputs == w.inputs)
            .then_some(before)
    }
    /// The two equal failures for which this next attempt waits.
    pub fn repeated_failure(&self, w: &Worker) -> Option<[&Worker; 2]> {
        if !self.autonomous(w) || w.hold.is_none() || w.status() != Status::Queued {
            return None;
        }
        let last = self.replaced(w)?;
        Some([self.same_failure(last)?, last])
    }
    pub(crate) fn check_corrected(&self, w: &Worker) -> Result<()> {
        ensure!(self.correctable(w), "This attempt needs your decision");
        Ok(())
    }
    /// The next attempt pauses if the last two failed in the same way.
    pub(crate) fn hold_after(&self, w: &Worker, at: u64) -> Option<crate::steer::Hold> {
        let hold = crate::steer::Hold {
            at,
            confirmed: true,
        };
        self.same_failure(w).map(|_| hold)
    }
}

/// The same brief with the latest failure, never with older ones.
fn with_failure(w: &Worker) -> Result<Resolved> {
    let failure = w.failed_check.as_ref().context("No check failed")?;
    let mut config = w.config.clone();
    if let Some(end) = config.context.find(SECTION) {
        config.context.truncate(end);
    }
    config.include_task(SECTION, &failure.run.text())?;
    Ok(config)
}

impl Engine {
    /// Start the automatic corrections that are due.
    pub(crate) fn correct(&mut self, now: u64) -> Result<()> {
        let workers = self.state.workers.values();
        let due = workers.filter(|w| self.state.correctable(w)).map(|w| w.id);
        for id in due.collect::<Vec<_>>() {
            self.isolated(id, now, |e| {
                let w = e.state.worker(id)?;
                let why = if e.state.same_failure(w).is_some() {
                    "The project check failed twice in the same way"
                } else {
                    "Automatic correction after a failed project check"
                };
                let config = Box::new(with_failure(w)?);
                let reason = Reason::new(Author::Rule, why);
                e.record(now, Change::Corrected(id, config, reason))
            })?;
        }
        Ok(())
    }
}
