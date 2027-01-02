//! Local, read-only projection of a task. No checkout, model, command or
//! memory write is needed to revisit a session, even after a restart.
use crate::{
    criteria::Progress,
    engine::{Id, State, Status, Task, Worker},
    timeline::{Receipt, Timeline},
};

#[derive(Debug, PartialEq, Eq)]
pub struct Remaining {
    pub worker: Id,
    pub status: Status,
    pub blocked_by: Option<Id>,
    pub reason: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Summary {
    pub complete: usize,
    pub total: usize,
    pub remaining: Vec<Remaining>,
    pub required: usize,
    pub passed: usize,
    pub unchecked: usize,
    /// Original zero-based result numbers, most urgent first.
    pub results: Vec<(usize, Progress)>,
    pub missing_reviews: Vec<Id>,
    pub revisions: Vec<(Id, String)>,
}

impl State {
    /// A worker's execution state is distinct from the evidence needed
    /// for acceptance and from the user's release decision.
    pub fn session_summary(&self, task: &Task) -> Summary {
        let mut remaining = Vec::new();
        let mut complete = 0;
        let mut revisions = Vec::new();
        for w in self.members(task) {
            if let Some(checkpoint) = &w.checkpoint {
                revisions.push((w.id, checkpoint.commit.clone()));
            }
            if w.done() {
                complete += 1;
                continue;
            }
            let status = self.display_status(w);
            remaining.push(Remaining {
                worker: w.id,
                status,
                blocked_by: self.blocker(w).map(|owner| owner.id),
                reason: self.session_reason(w),
            });
        }
        remaining.sort_by_key(|w| match w.status {
            Status::WaitingApproval | Status::WaitingInput | Status::Interrupted => 0,
            Status::Failed | Status::Cancelled => 1,
            _ if w.blocked_by.is_some() => 2,
            _ => 3,
        });
        let mut results = Vec::new();
        let mut required = 0;
        let mut passed = 0;
        for (i, criterion) in task.criteria.iter().enumerate() {
            let progress = self.progress(task, i);
            if criterion.verifier.is_some() {
                required += 1;
                passed += usize::from(progress == Progress::Passed);
            }
            results.push((i, progress));
        }
        results.sort_by_key(|(_, progress)| match progress {
            Progress::Rejected | Progress::Outdated | Progress::Stopped => 0,
            Progress::Open => 1,
            Progress::Reported => 2,
            Progress::Passed => 3,
        });
        Summary {
            total: complete + remaining.len(),
            complete,
            remaining,
            required,
            passed,
            unchecked: task.criteria.len() - required,
            results,
            missing_reviews: self.missing_reviews(task),
            revisions,
        }
    }
    pub(crate) fn session_reason(&self, w: &Worker) -> Option<String> {
        let reason = if self.repeated_failure(w).is_some() {
            "Two equal failures wait for you"
        } else if let Some(hold) = w.hold {
            if hold.confirmed {
                "Paused"
            } else {
                "Waiting for pause confirmation"
            }
        } else if w.needs_consent() {
            "Review files outside the write scope"
        } else if w.merging() {
            "Waiting for integration"
        } else if self.needs_start(w) {
            "Its start needs your approval"
        } else if self.needs_attempt(w) {
            "Another attempt needs approval"
        } else if self.needs_tokens(w).is_some() {
            "A higher token budget needs approval"
        } else if let Some(request) = &w.progress.request {
            return Some(format!("Request #{}", request.id));
        } else if w.quota_blocked() {
            "Account quota reached"
        } else if w.status() == Status::Queued {
            return w
                .progress
                .reason
                .as_ref()
                .filter(|r| r.source == crate::engine::Author::Rule)
                .map(|r| r.text.clone());
        } else {
            return None;
        };
        Some(reason.into())
    }
}

/// Read the latest recorded decision per request. Never show the content
/// of answers or label another task's receipts as this task's evidence.
pub fn recent_decisions(task: Id, revision: Id, timeline: &Timeline) -> Option<Vec<(Id, Receipt)>> {
    if timeline.task != task || timeline.revision != revision {
        return None;
    }
    let mut receipts = timeline
        .receipts
        .iter()
        .map(|(&request, &receipt)| (request, receipt))
        .collect::<Vec<_>>();
    receipts.sort_unstable_by_key(|(_, r)| std::cmp::Reverse(r.event));
    receipts.truncate(5);
    Some(receipts)
}
