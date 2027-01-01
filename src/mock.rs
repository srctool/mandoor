//! Deterministic, non-writing adapter. All times are injected milliseconds.
use crate::{
    config::{MOCK, Policy},
    engine::*,
    paths::Paths,
    providers,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Capabilities {
    pub streaming: bool,
    pub structured: bool,
    pub input: bool,
    pub approvals: bool,
    pub cancel: bool,
    pub resume: bool,
    pub session_fork: bool,
    pub subagents: bool,
    pub native_worktrees: bool,
    pub models: bool,
    pub usage: bool,
    pub enforce_writes: bool,
    /// Files and images sent with the prompt.
    pub attachments: bool,
}
pub fn capabilities(adapter: &str) -> Capabilities {
    if providers::external(adapter) {
        Capabilities {
            streaming: true,
            structured: true,
            cancel: true,
            usage: true,
            enforce_writes: true,
            ..Default::default()
        }
    } else if adapter == MOCK {
        Capabilities {
            streaming: true,
            structured: true,
            input: true,
            approvals: true,
            cancel: true,
            resume: true,
            models: false,
            usage: false,
            enforce_writes: true,
            attachments: true,
            ..Default::default()
        }
    } else {
        Capabilities::default()
    }
}

impl Capabilities {
    pub fn verify_policy(self, policy: Policy) -> Result<()> {
        ensure!(
            policy == Policy::Allow || self.enforce_writes,
            "Adapter cannot enforce the required write restriction"
        );
        ensure!(
            policy != Policy::Ask || self.approvals,
            "Adapter cannot request approval for writes"
        );
        Ok(())
    }
    pub fn features(self) -> [(&'static str, bool); 12] {
        [
            ("Streaming", self.streaming),
            ("Structured events", self.structured),
            ("Input", self.input),
            ("Approvals", self.approvals),
            ("Cancel", self.cancel),
            ("Session resume", self.resume),
            ("Session fork", self.session_fork),
            ("Native subagents", self.subagents),
            ("Agent-managed worktrees", self.native_worktrees),
            ("Model discovery", self.models),
            ("Usage reporting", self.usage),
            ("Attachments", self.attachments),
        ]
    }
}
impl Engine {
    fn complete_mock(&mut self, id: Id, now: u64) -> Result<()> {
        let w = self.state.worker(id)?;
        let task = &self.state.tasks[&w.task];
        let scope: String = task.description.chars().take(220).collect();
        let message = match task.mode {
            RunMode::Task => {
                let received: Vec<_> = self
                    .state
                    .handoffs(w)
                    .iter()
                    .map(|from| format!("{} #{}", from.config.name, from.id))
                    .collect();
                if received.is_empty() {
                    "Simulation complete".to_owned()
                } else {
                    format!(
                        "Simulation complete. Received handoffs from {}",
                        received.join(", ")
                    )
                }
            }
            RunMode::Ask => format!(
                "Mock answer · {} has {} assigned worker(s). {} uses {} with read-only access. No project changes.\nQuestion · {scope}",
                task.project_name,
                task.workers.len(),
                w.config.name,
                w.config.model
            ),
            RunMode::Plan => {
                let plan = format!(
                    "Mock plan · {scope}\n1. Inspect the affected area in {} with {}.\n2. Define the smallest change and review dependencies.\n3. Check for regressions and verify the requested outcome.\nRisk · Existing behavior may change. No changes executed.",
                    task.project_name, w.config.name
                );
                let roles: Vec<_> = task
                    .workers
                    .iter()
                    .map(|id| self.state.workers[id].config.role.as_str())
                    .collect();
                // One proposal per task leaves no choice between lists.
                if task.workers.first() == Some(&id) {
                    format!("{plan}\n\n{}", crate::proposal::simulated(&roles))
                } else {
                    plan
                }
            }
        };
        self.submit_mock_result(id, now, message)
    }
    fn submit_mock_result(&mut self, id: Id, now: u64, message: String) -> Result<()> {
        if self.state.worker(id)?.review.is_some() {
            return self.record(now, Change::ReviewSubmitted(id, message));
        }
        self.transition(id, now, Status::Completed, &message, None)
    }
    /// Only a mock request can be retired locally. A real adapter must
    /// first confirm that its operation stopped before releasing a slot.
    pub(crate) fn expire_mock_requests(&mut self, now: u64) -> Result<()> {
        let expired: Vec<_> = self
            .state
            .workers
            .values()
            .filter(|w| w.config.adapter == MOCK)
            .filter_map(|w| {
                let r = w.progress.request.as_ref()?;
                r.expired(now).then_some(w.id)
            })
            .collect();
        for worker in expired {
            self.resolve_mock_request(worker, now, ReplyResult::Expired)?;
        }
        Ok(())
    }
    fn resolve_mock_request(&mut self, id: Id, now: u64, result: ReplyResult) -> Result<()> {
        let w = self.state.worker(id)?;
        let request = w
            .progress
            .request
            .as_ref()
            .context("No pending request")?
            .id;
        let (status, message, why) = match result {
            ReplyResult::Expired => {
                let text =
                    format!("Request #{request} expired without a reply. No action was approved.");
                (
                    Status::Failed,
                    text.clone(),
                    Reason::new(Author::Rule, text),
                )
            }
            ReplyResult::Rejected | ReplyResult::Declined => (
                Status::Cancelled,
                "Action rejected".into(),
                Reason::new(Author::User, "You rejected its request"),
            ),
            ReplyResult::Confirmed => (
                Status::Running,
                "Confirmation received".into(),
                Reason::new(Author::User, "You confirmed its request"),
            ),
            ReplyResult::Answered => (
                Status::Running,
                "Response received by simulated worker".into(),
                Reason::new(Author::User, "You answered its request"),
            ),
        };
        let p = Progress {
            response: Some(ReplyRecord {
                session: w.session,
                request,
                result,
            }),
            status,
            message,
            reason: Some(why),
            request: None,
            since: now,
            acknowledged: false,
            step: w.progress.step + 1,
        };
        self.record(now, Change::Progress(id, p))
    }
    pub fn tick(&mut self, now: u64) -> Result<()> {
        use Status::*;
        self.expire_mock_requests(now)?;
        self.deliver_updates(now)?;
        let ready: Vec<_> = self
            .state
            .workers
            .values()
            .filter(|w| {
                w.config.adapter == MOCK
                    // The worktree pool drives real file changes.
                    && !w.scenario.edits()
                    && w.review.as_ref().is_none_or(|r| {
                        w.status() != Starting && r.submitted.is_none()
                    })
                    && matches!(w.status(), Starting | Running | RateLimited | Retrying)
                    // Its next step must already follow the update.
                    && !self.state.awaits_update(w)
                    && w.hold.is_none()
            })
            .map(|w| w.id)
            .collect();
        for id in ready {
            let w = self.state.worker(id)?;
            let elapsed = now.saturating_sub(w.progress.since);
            match w.status() {
                Starting => self.transition(id, now, Running, "Mock session started", None)?,
                RateLimited if elapsed >= 3000 => {
                    self.transition(id, now, Running, "Rate limit cleared", None)?
                }
                Running if w.progress.step > 2 => {
                    if elapsed < 1500 {
                        continue;
                    }
                    self.complete_mock(id, now)?
                }
                Running if elapsed >= 1200 => {
                    let (status, message, kind) = match w.scenario {
                        Scenario::Complete if elapsed < 5000 => continue,
                        Scenario::Complete => {
                            self.complete_mock(id, now)?;
                            continue;
                        }
                        Scenario::Input => (
                            WaitingInput,
                            "What should this simulated worker check?",
                            Some(Kind::Text),
                        ),
                        Scenario::Clarification => (
                            WaitingInput,
                            "Which requirement should this worker clarify?",
                            Some(Kind::Clarification),
                        ),
                        Scenario::Confirmation => (
                            WaitingInput,
                            "Continue the simulation with the current scope?",
                            Some(Kind::Confirmation),
                        ),
                        Scenario::Single => (
                            WaitingInput,
                            "Choose one area to review.",
                            Some(Kind::Single),
                        ),
                        Scenario::Multiple => (
                            WaitingInput,
                            "Choose the areas to review.",
                            Some(Kind::Multiple),
                        ),
                        Scenario::Authentication => (
                            WaitingInput,
                            "Sign-in required. Never paste credentials here. Cancel this simulation and use your provider's login flow.",
                            Some(Kind::Authentication),
                        ),
                        Scenario::Approval if w.config.writes == Policy::Deny => {
                            (Failed, "Simulated write denied by policy", None)
                        }
                        Scenario::Approval => (
                            WaitingApproval,
                            "Allow a simulated file change? No files will be written.",
                            Some(Kind::Approval),
                        ),
                        Scenario::Unknown => (
                            WaitingInput,
                            "Unrecognized prompt. Manual terminal unavailable. Cancel this simulation.",
                            Some(Kind::Unknown),
                        ),
                        Scenario::Pause | Scenario::Edit | Scenario::SlowEdit | Scenario::Steps => {
                            continue;
                        }
                        Scenario::RateLimit => (RateLimited, "Retry after 3 seconds", None),
                        Scenario::Disconnect => (Interrupted, "Session disconnected", None),
                        Scenario::Crash => (Interrupted, "Mock backend crashed", None),
                        Scenario::Fail => (Failed, "Simulated check failed", None),
                        Scenario::Flood => {
                            let mut tail = std::collections::VecDeque::with_capacity(12);
                            for n in 0..10000 {
                                if tail.len() == 12 {
                                    tail.pop_front();
                                }
                                tail.push_back(format!(
                                    "{} {n}",
                                    if n % 2 == 0 { "stdout" } else { "stderr" }
                                ));
                            }
                            self.submit_mock_result(
                                id,
                                now,
                                tail.into_iter().collect::<Vec<_>>().join(" · "),
                            )?;
                            continue;
                        }
                    };
                    let request = kind.map(|kind| Request {
                        id: self.state.revision + 1,
                        kind,
                        message: message.into(),
                        options: if matches!(kind, Kind::Single | Kind::Multiple) {
                            vec![
                                "Implementation".into(),
                                "Tests".into(),
                                "Documentation".into(),
                            ]
                        } else {
                            vec![]
                        },
                        created: now,
                        expires: self.state.tasks[&w.task]
                            .mock_reply_timeout_seconds
                            .map(|seconds| now.saturating_add(u64::from(seconds.get()) * 1000)),
                    });
                    self.transition(id, now, status, message, request)?;
                }
                _ => {}
            }
        }
        // In the same save as the work of the reviewer. Nothing may run later.
        self.record_verdicts(now)?;
        self.schedule(now)
    }

    pub fn reply(&mut self, paths: &Paths, reply: Reply, now: u64) -> Result<()> {
        let w = self.state.worker(reply.worker)?;
        ensure!(
            w.config.adapter == MOCK && w.session == reply.session,
            "Session mismatch"
        );
        let request = w.progress.request.as_ref().context("No pending request")?;
        ensure!(request.id == reply.request, "Request is no longer current");
        request.validate(&reply.answer, now)?;
        if request.kind == Kind::Approval && matches!(reply.answer, Answer::Decision(true)) {
            let key = reply.key();
            self.commit(paths, |e| e.record(now, Change::ApprovalIntent(key)))?;
            // The mock accepts the action immediately. A crash or write error
            // here leaves the slot reserved, with no pending request to resend.
            return self.commit(paths, |e| e.record(now, Change::ApprovalConfirmed(key)));
        }
        let result = match reply.answer {
            Answer::Decision(false) if request.kind == Kind::Approval => ReplyResult::Rejected,
            Answer::Decision(false) => ReplyResult::Declined,
            Answer::Decision(true) => ReplyResult::Confirmed,
            _ => ReplyResult::Answered,
        };
        self.commit(paths, |e| {
            e.resolve_mock_request(reply.worker, now, result)?;
            e.schedule(now)
        })
    }
    pub fn resume_mock(&mut self, id: Id, now: u64) -> Result<()> {
        let w = self.state.worker(id)?;
        ensure!(self.state.can_resume(w), "Session cannot resume");
        if w.status() == Status::Running {
            self.transition(id, now, Status::Retrying, "Resuming", None)?;
        }
        self.transition_because(
            id,
            now,
            Status::Running,
            "Simulation resumed",
            None,
            Some(Reason::new(Author::User, "You resumed it")),
        )
    }
    fn request_stop(&mut self, id: Id, now: u64, why: &str) -> Result<()> {
        let why = Some(Reason::new(Author::User, why));
        let worker = self.state.worker(id)?;
        ensure!(
            worker.can_cancel(),
            "Worker cannot be cancelled in this state"
        );
        if providers::external(&worker.config.adapter)
            && worker.status() != Status::Queued
            && !worker.quota_blocked()
        {
            let message = format!(
                "Waiting for {} to stop",
                providers::label(&worker.config.adapter)
            );
            self.transition_because(id, now, Status::Stopping, &message, None, why)
        } else {
            self.transition_because(id, now, Status::Cancelled, "Cancelled by user", None, why)
        }
    }
    pub fn cancel_worker(&mut self, id: Id, session: Id, now: u64) -> Result<()> {
        ensure!(
            self.state.worker(id)?.session == session,
            "Session mismatch"
        );
        self.request_stop(id, now, "You cancelled this worker")?;
        self.schedule(now)
    }
    pub fn cancel(&mut self, task: Id, now: u64) -> Result<()> {
        let members = self
            .state
            .tasks
            .get(&task)
            .context("Task not found")?
            .workers
            .clone();
        for id in members {
            let w = self.state.worker(id)?;
            if w.status().terminal()
                || (providers::external(&w.config.adapter)
                    && matches!(w.status(), Status::Stopping | Status::Interrupted))
            {
                continue;
            }
            self.request_stop(id, now, "You cancelled the task")?;
        }
        self.schedule(now)
    }
}
