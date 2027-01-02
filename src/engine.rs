//! The runtime is the single writer. A transaction publishes events only after durable storage.
use crate::{
    attachments::{Attachment, MAX_COUNT},
    base_check::{BaseChange, BaseCheck},
    config::*,
    worktree::{Failure, Repository},
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub type Id = u64;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    Queued,
    Starting,
    Running,
    WaitingInput,
    WaitingApproval,
    RateLimited,
    Retrying,
    Stopping,
    Interrupted,
    Completed,
    Failed,
    Cancelled,
}
impl Status {
    pub fn terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }
    pub fn occupied(self) -> bool {
        !self.terminal() && self != Self::Queued
    }
    pub fn accepts(self, next: Self) -> bool {
        use Status::*;
        if self.terminal() {
            return false;
        }
        match next {
            Queued => false,
            Starting => self == Queued,
            Running => matches!(
                self,
                Starting | WaitingInput | WaitingApproval | RateLimited | Retrying | Interrupted
            ),
            WaitingInput | WaitingApproval | RateLimited | Retrying | Completed => self == Running,
            Failed | Cancelled | Interrupted => true,
            Stopping => self.occupied() && self != Stopping,
        }
    }
    pub fn label(self) -> &'static str {
        use Status::*;
        match self {
            Queued => "Queued",
            Starting => "Starting",
            Running => "Running",
            WaitingInput => "Need Input",
            WaitingApproval => "Need Approval",
            RateLimited => "Rate limited",
            Retrying => "Retrying",
            Stopping => "Stopping",
            Interrupted => "Interrupted",
            Completed => "Finished",
            Failed => "Failed",
            Cancelled => "Cancelled",
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Scenario {
    #[default]
    Complete,
    Input,
    Approval,
    Fail,
    Confirmation,
    Single,
    Multiple,
    Clarification,
    Authentication,
    Pause,
    RateLimit,
    Disconnect,
    Crash,
    Flood,
    Unknown,
    /// Commits one small file in the worker's own Git worktree.
    Edit,
    /// Three commits. The first agent stops during the second step, and an
    /// agent that takes over its checkpoint finishes the rest.
    Steps,
    /// The same change as `Edit`, left uncommitted for a few seconds.
    SlowEdit,
}
impl Scenario {
    pub fn edits(self) -> bool {
        matches!(self, Self::Edit | Self::SlowEdit | Self::Steps)
    }
}
#[derive(PartialEq, Eq, Clone, Debug, Serialize, Deserialize, Default)]
pub struct Work {
    /// A hint from the editor. The runtime verifies it against the completed
    /// Plan before recording the source of the delegation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposed: Option<crate::proposal::Source>,
    pub assignment: Assignment,
    pub scenario: Scenario,
    /// Positions in the draft that must complete first. Empty starts at once.
    #[serde(default)]
    pub after: Vec<usize>,
    /// Files and folders this item may change. Empty means the whole project.
    #[serde(default)]
    pub scope: Vec<String>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RunMode {
    Ask,
    Plan,
    #[default]
    Task,
}
impl RunMode {
    pub fn read_only(self) -> bool {
        self != Self::Task
    }
    pub fn action(self) -> &'static str {
        match self {
            Self::Ask => "Ask",
            Self::Plan => "Create plan",
            Self::Task => "Review task",
        }
    }
    pub(crate) fn restrict(self, mut config: Resolved) -> Resolved {
        if self.read_only() {
            config.writes = Policy::Deny;
            config.sources.writes = Origin::ReadOnlyMode;
        }
        config
    }
}
#[derive(PartialEq, Eq, Clone, Debug, Default, Serialize, Deserialize)]
pub struct Draft {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_version: Option<Id>,
    /// Optional task-wide allowance. A queued worker has spent nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempt_limit: Option<u16>,
    /// Optional tokens that all workers share. A planning limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_budget: Option<u64>,
    /// The user's choice. None follows the limit of the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub autonomy: Option<crate::autonomy::Level>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<crate::workflow::Stamp>,
    #[serde(default)]
    pub mode: RunMode,
    pub project: Id,
    pub description: String,
    pub work: Vec<Work>,
    /// Ends with a decision by the user about the exact candidate.
    #[serde(default)]
    pub release: bool,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    /// Recalled notes that stay out of this prompt.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub without: Vec<Id>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_memory: bool,
    /// Save the answers in the brief as project notes once it starts.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub remember: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub criteria: Vec<crate::criteria::Criterion>,
    /// Open questions that the user wants answered before the start.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required: Vec<String>,
    /// Set by the runtime only. Recalled again at launch unless it is fixed.
    #[serde(skip)]
    pub memory: Option<String>,
    /// Set by the runtime only, from the project on disk.
    #[serde(skip)]
    pub repository: Option<Repository>,
}
/// The length of the longest chain before each item. Items on the same level
/// can run together. Rejects unknown items and cycles.
pub fn levels(after: &[Vec<usize>]) -> Result<Vec<usize>> {
    let mut levels = vec![None; after.len()];
    for (i, items) in after.iter().enumerate() {
        ensure!(
            items
                .iter()
                .enumerate()
                .all(|(n, item)| *item < after.len() && !items[..n].contains(item)),
            "Item {} waits for an unknown or repeated item",
            i + 1
        );
    }
    for _ in 0..after.len() {
        for (i, items) in after.iter().enumerate() {
            let before: Option<Vec<usize>> = items.iter().map(|item| levels[*item]).collect();
            levels[i] = before.map(|found| found.iter().max().map_or(0, |last| last + 1));
        }
    }
    levels
        .into_iter()
        .collect::<Option<_>>()
        .context("Work items wait for each other in a circle")
}
/// Everything that must complete before one item, directly or not.
pub fn upstream(after: &[Vec<usize>], item: usize) -> std::collections::BTreeSet<usize> {
    let mut found = std::collections::BTreeSet::new();
    let mut open = after[item].clone();
    while let Some(next) = open.pop() {
        if found.insert(next) {
            open.extend(&after[next]);
        }
    }
    found
}
/// A separate worker that cannot change files must wait for all that can. Its
/// own session then sees the final candidate.
fn independent_review(after: &[Vec<usize>], writes: &[Policy]) -> Result<()> {
    let authors: Vec<_> = (0..writes.len())
        .filter(|i| writes[*i] != Policy::Deny)
        .collect();
    ensure!(
        !authors.is_empty()
            && (0..writes.len()).any(|i| {
                let before = upstream(after, i);
                writes[i] == Policy::Deny && authors.iter().all(|a| before.contains(a))
            }),
        "A release decision needs a worker with writes denied that waits for every worker that can change files"
    );
    Ok(())
}
impl Draft {
    /// Some worker changes files in its own worktree.
    pub fn edits(&self) -> bool {
        self.work.iter().any(|w| w.scenario.edits())
    }
    pub fn levels(&self) -> Result<Vec<usize>> {
        levels(&self.order())
    }
    fn order(&self) -> Vec<Vec<usize>> {
        self.work.iter().map(|w| w.after.clone()).collect()
    }
    pub(crate) fn independent_review(&self, configs: &[Resolved]) -> Result<()> {
        let writes: Vec<_> = configs.iter().map(|r| r.writes).collect();
        independent_review(&self.order(), &writes)
    }
    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(!self.description.trim().is_empty(), "Describe the task");
        ensure!(
            (1..=64).contains(&self.work.len()),
            "Select 1 to 64 worker instances"
        );
        self.validate_editor()?;
        (0..self.work.len()).try_for_each(|item| self.check_planned(item))
    }
    /// Every planned input needs an earlier item that may create it.
    pub(crate) fn check_planned(&self, item: usize) -> Result<()> {
        let planned = &self.work[item].assignment.planned;
        crate::worktree::check_scope(planned)
            .with_context(|| format!("Planned inputs of item {}", item + 1))?;
        if let Some(file) = planned.iter().find(|f| self.producers(item, f).is_empty()) {
            bail!(
                "Item {} needs {file}, but it waits for no item that may create it. Let an earlier item write this path, or use an existing file as a reference",
                item + 1
            );
        }
        Ok(())
    }
    /// Every item that ends before this one starts.
    pub(crate) fn earlier(&self, item: usize) -> Vec<usize> {
        upstream(&self.order(), item).into_iter().collect()
    }
    /// Earlier items that may write this planned input.
    pub(crate) fn producers(&self, item: usize, file: &str) -> Vec<usize> {
        let file = [file.to_owned()];
        (upstream(&self.order(), item).into_iter())
            .filter(|n| self.work[*n].scenario.edits())
            .filter(|n| crate::worktree::outside(&self.work[*n].scope, &file).is_empty())
            .collect()
    }
    pub(crate) fn validate_editor(&self) -> Result<()> {
        ensure!(self.work.len() <= 64, "Select at most 64 worker instances");
        for (i, job) in self.work.iter().enumerate() {
            job.assignment
                .check_resources(self.mode)
                .with_context(|| format!("Resources of item {}", i + 1))?;
            crate::worktree::check_scope(&job.scope)
                .with_context(|| format!("Write scope of worker {}", i + 1))?;
            crate::worktree::check_scope(&job.assignment.planned)
                .with_context(|| format!("Planned inputs of item {}", i + 1))?;
        }
        ensure!(
            self.attempt_limit
                .is_none_or(|limit| self.mode == RunMode::Task && (1..=100).contains(&limit)),
            "Set the Task attempt limit from 1 to 100 or leave it blank"
        );
        ensure!(
            self.token_budget.is_none() || self.mode == RunMode::Task,
            "Token budgets are available for Task only"
        );
        crate::budget::check(self.token_budget)?;
        let levels = self.levels()?;
        ensure!(
            self.mode == RunMode::Task || levels.iter().all(|level| *level == 0),
            "Work items can wait for each other in Task only"
        );
        ensure!(
            self.attachments.len() <= MAX_COUNT,
            "Attach up to {MAX_COUNT} files"
        );
        self.attachments.iter().try_for_each(Attachment::validate)?;
        self.check_criteria()?;
        ensure!(
            !self.release || self.mode == RunMode::Task,
            "Release decisions are available for Task only"
        );
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Approval,
    Confirmation,
    Single,
    Multiple,
    Text,
    Clarification,
    Authentication,
    Quota,
    Unknown,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub id: Id,
    pub kind: Kind,
    pub message: String,
    pub options: Vec<String>,
    pub created: u64,
    pub expires: Option<u64>,
    /// What the agent stated about an action that needs approval.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effects: Option<crate::disclosure::Effects>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Answer {
    Decision(bool),
    Text(String),
    Choice(Vec<String>),
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Reply {
    pub worker: Id,
    pub session: Id,
    pub request: Id,
    pub answer: Answer,
}
/// Store the outcome with the transition, without retaining the answer.
/// Granting approval always uses the separate intent and confirmation events.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReplyResult {
    Answered,
    Confirmed,
    Declined,
    Rejected,
    Expired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplyRecord {
    pub request: Id,
    pub session: Id,
    pub result: ReplyResult,
}
impl ReplyRecord {
    fn validate(self, w: &Worker, status: Status, at: u64) -> Result<()> {
        let r = w
            .progress
            .request
            .as_ref()
            .context("Missing pending request")?;
        ensure!(
            match r.kind {
                Kind::Approval => w.config.can().approvals,
                _ => w.config.can().input,
            } && self.session == w.session
                && self.request == r.id,
            "Reply belongs to a different request or session"
        );
        ensure!(
            match self.result {
                ReplyResult::Expired => r.expired(at) && status == Status::Failed,
                _ if r.expired(at) => false,
                ReplyResult::Answered =>
                    matches!(
                        r.kind,
                        Kind::Text | Kind::Clarification | Kind::Single | Kind::Multiple
                    ) && status == Status::Running,
                ReplyResult::Confirmed => r.kind == Kind::Confirmation && status == Status::Running,
                ReplyResult::Declined =>
                    r.kind == Kind::Confirmation && status == Status::Cancelled,
                ReplyResult::Rejected => r.kind == Kind::Approval && status == Status::Cancelled,
            },
            "Invalid request outcome"
        );
        Ok(())
    }
}
impl Request {
    pub fn expired(&self, now: u64) -> bool {
        self.expires.is_some_and(|at| now >= at)
    }

    pub fn validate(&self, answer: &Answer, now: u64) -> Result<()> {
        ensure!(!self.expired(now), "Request expired");
        match (self.kind, answer) {
            (Kind::Approval | Kind::Confirmation, Answer::Decision(_)) => Ok(()),
            (Kind::Text | Kind::Clarification, Answer::Text(s))
                if !s.trim().is_empty() && s.len() <= 16384 =>
            {
                Ok(())
            }
            (Kind::Single | Kind::Multiple, Answer::Choice(values))
                if !values.is_empty()
                    && (self.kind == Kind::Multiple || values.len() == 1)
                    && values
                        .iter()
                        .enumerate()
                        .all(|(i, v)| self.options.contains(v) && !values[..i].contains(v)) =>
            {
                Ok(())
            }
            _ => bail!("Response does not match the request"),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Author {
    User,
    Plan,
    Worker,
    Rule,
}
impl Author {
    pub fn label(self) -> &'static str {
        match self {
            Self::User => "Your action",
            Self::Plan => "From the plan",
            Self::Worker => "Reported by the worker, not verified",
            Self::Rule => "Mandoor rule",
        }
    }
}
/// Why something happened. It is saved with its event, because nobody can
/// reconstruct it later.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reason {
    /// Combined revision assigned on admission or verified on completion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_commit: Option<String>,
    /// Actual source attempts at admission, including any replacements.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub received_from: Vec<Id>,
    pub source: Author,
    pub text: String,
}
impl Reason {
    pub fn new(source: Author, text: impl Into<String>) -> Self {
        Self {
            review_commit: None,
            received_from: Vec::new(),
            source,
            text: text.into(),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Progress {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response: Option<ReplyRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<Reason>,
    pub status: Status,
    pub request: Option<Request>,
    pub message: String,
    pub since: u64,
    pub acknowledged: bool,
    pub step: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TokenUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    #[serde(default)]
    pub cached_input_tokens: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Place {
    #[default]
    Open,
    Removing,
    /// The user gave up exactly this content of a killed worker.
    Discarding {
        head: String,
        mark: u32,
    },
    /// Still on disk, with the reason.
    Kept(String),
    Removed,
}
/// A writing worker's own worktree and branch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    pub base: String,
    #[serde(default)]
    pub head: Option<String>,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub merged: bool,
    /// Changed files outside the write scope. They need the user's consent.
    #[serde(default)]
    pub unexpected: Vec<String>,
    #[serde(default)]
    pub accepted: bool,
    /// Why this finished work could not join the combined branch.
    #[serde(default)]
    pub blocked: Option<String>,
    #[serde(default)]
    pub place: Place,
}
/// The branch where finished work is combined.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Combined {
    pub repository: Repository,
    /// Rebuilt from the order of completion and consent events on replay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merging: Option<Id>,
    /// The last good revision.
    pub tip: String,
    /// The reviewed command that must pass after each merge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<String>,
    /// The same command on the base, after it failed on combined work.
    #[serde(default, skip_serializing_if = "BaseCheck::unused")]
    pub base_check: BaseCheck,
    #[serde(default)]
    pub place: Place,
}
impl Workspace {
    fn needs_consent(&self) -> bool {
        !self.unexpected.is_empty() && !self.accepted && !self.merged
    }
}
pub(crate) fn commit_id(id: &str) -> bool {
    id.len() >= 40 && id.bytes().all(|b| b.is_ascii_hexdigit())
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GitReview {
    pub commit: String,
    /// A simulated result cannot unblock dependants until Git confirms it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submitted: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Worker {
    /// Resolved once, at dispatch. Replaying the same events restores the same versions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<crate::criteria::Input>,
    /// Rebuilt from the event order. A simulated finding cannot inherit a
    /// newer commit just because another branch merged during the check.
    #[serde(skip)]
    pub(crate) started_at_revision: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<GitReview>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<Workspace>,
    /// When the user killed it. The status shows whether the stop is confirmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub killed: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<crate::steer::Hold>,
    /// What it delivers and checks, for a new attempt with another role.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub criteria: String,
    /// The finished steps of the agent it replaced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoint: Option<crate::handoff::Checkpoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_usage: Option<TokenUsage>,
    /// Taken from the token budget at its start, until the report arrives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserved: Option<u64>,
    /// The user allowed this start. Only an assisted task asks.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub start_approved: bool,
    /// The check that kept this work out of the combined branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_check: Option<Box<Failure>>,
    #[serde(default)]
    pub backend_session: Option<String>,
    #[serde(default)]
    pub backend_pid: Option<u32>,
    /// Tells this process from a later one with the same ID.
    #[serde(default)]
    pub backend_birth: Option<String>,
    pub id: Id,
    pub session: Id,
    pub task: Id,
    pub project: Id,
    pub config: Resolved,
    /// What the user assigned, so that another role can take over the work.
    /// Older journals have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assignment: Option<Assignment>,
    pub scenario: Scenario,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scope: Vec<String>,
    /// Files outside the scope that this worker changed while it was running.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub off_track: Vec<String>,
    /// Workers that must complete first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<Id>,
    /// Journals from before named dependencies. A stage waits for all earlier
    /// ones. New records leave it at zero.
    #[serde(default, skip_serializing_if = "first_stage")]
    pub stage: u8,
    /// Why this work was given to this worker. Older journals have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delegated: Option<Reason>,
    /// The next attempt at the same work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaced_by: Option<Id>,
    /// The user removed this work from the plan before it started.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dropped: bool,
    pub progress: Progress,
}
fn first_stage(stage: &u8) -> bool {
    *stage == 0
}
impl Assignment {
    pub(crate) fn check_resources(&self, mode: RunMode) -> Result<()> {
        ensure!(
            self.exclusive.is_empty() || mode == RunMode::Task,
            "Exclusive resources are available in Task only"
        );
        for (index, resource) in self.exclusive.iter().enumerate() {
            ensure!(
                valid_id(resource),
                "Use a resource ID with up to 96 lowercase letters, digits, hyphens or underscores"
            );
            ensure!(
                !self.exclusive[..index].contains(resource),
                "Duplicate resource {resource}"
            );
        }
        Ok(())
    }
}

impl Worker {
    pub fn exclusive(&self) -> &[String] {
        self.assignment
            .as_ref()
            .map_or(&[], |a| a.exclusive.as_slice())
    }

    /// An interrupted owner still owns its reservations. A merge check
    /// can outlive the session that submitted it.
    pub fn reserves_resources(&self) -> bool {
        self.occupies_slot() || self.merging() || self.needs_consent()
    }
    pub(crate) fn queued(
        id: Id,
        task: Id,
        project: Id,
        config: Resolved,
        assignment: Assignment,
        at: u64,
    ) -> Self {
        Self {
            started_at_revision: None,
            inputs: vec![],
            hold: None,
            criteria: String::new(),
            checkpoint: None,
            killed: None,
            off_track: vec![],
            review: None,
            workspace: None,
            delegated: None,
            token_usage: None,
            reserved: None,
            start_approved: false,
            failed_check: None,
            backend_session: None,
            backend_pid: None,
            backend_birth: None,
            id,
            project,
            task,
            session: id,
            config,
            assignment: Some(assignment),
            scenario: Scenario::Complete,
            scope: vec![],
            after: vec![],
            stage: 0,
            replaced_by: None,
            dropped: false,
            progress: Progress {
                response: None,
                reason: None,
                status: Status::Queued,
                request: None,
                message: "Waiting for capacity".into(),
                since: at,
                acknowledged: false,
                step: 0,
            },
        }
    }
    /// A provider has confirmed it cannot do this work. The CLI has stopped.
    pub fn quota_blocked(&self) -> bool {
        self.config.can().quota
            && self.status() == Status::WaitingInput
            && self
                .progress
                .request
                .as_ref()
                .is_some_and(|r| r.kind == Kind::Quota)
    }
    pub fn occupies_slot(&self) -> bool {
        self.status().occupied() && !self.quota_blocked()
    }
    /// Finished work that still has to join the combined branch.
    pub fn merging(&self) -> bool {
        self.status() == Status::Completed
            && self.replaced_by.is_none()
            && self
                .workspace
                .as_ref()
                .is_some_and(|w| !w.merged && w.blocked.is_none() && !w.needs_consent())
    }
    /// Finished with changes outside its write scope.
    pub fn needs_consent(&self) -> bool {
        self.status() == Status::Completed
            && self.replaced_by.is_none()
            && self
                .workspace
                .as_ref()
                .is_some_and(Workspace::needs_consent)
    }
    /// Finished, and available to the work that waits for it.
    pub fn done(&self) -> bool {
        self.status() == Status::Completed && self.workspace.as_ref().is_none_or(|w| w.merged)
    }
    /// Ended in a way that only a new attempt can repair.
    fn stuck(&self) -> bool {
        self.status().terminal() && !self.done() && !self.merging() && !self.needs_consent()
    }
    pub fn can_cancel(&self) -> bool {
        match self.config.can() {
            can if can.simulated => !self.status().terminal(),
            can if can.cancel => {
                self.quota_blocked()
                    || matches!(
                        self.status(),
                        Status::Queued | Status::Starting | Status::Running
                    )
            }
            _ => false,
        }
    }
    pub fn status(&self) -> Status {
        self.progress.status
    }
    /// A completed session has released its slot, but its result can still
    /// need attention. Keep the session state for scheduling and recovery.
    fn result_status(&self) -> Status {
        if self.needs_consent() {
            Status::WaitingApproval
        } else if self.merging() {
            Status::Running
        } else if self.workspace.as_ref().is_some_and(|w| w.blocked.is_some()) {
            Status::Failed
        } else {
            self.status()
        }
    }
    pub fn visible(&self) -> bool {
        let status = self.result_status();
        self.replaced_by.is_none()
            && (!status.terminal() || (status == Status::Failed && !self.progress.acknowledged))
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Task {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_version: Option<Id>,
    /// Optional task-wide allowance. A queued worker has spent nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempt_limit: Option<u16>,
    /// Optional tokens that all workers share. A planning limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_budget: Option<u64>,
    /// The level when the task started. Later settings do not change it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub autonomy: Option<crate::autonomy::Level>,
    /// The preset that its first plan came from. Older tasks do not know it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<String>,
    /// Rebuilt from Queued → Starting transitions on replay.
    #[serde(default, skip_serializing_if = "zero")]
    pub attempts: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mock_reply_timeout_seconds: Option<std::num::NonZeroU32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_replacement: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_cli: Option<crate::codex::Binary>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub provider_clis: crate::providers::Launches,
    /// Saved notes that every worker of this task received.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub memory: String,
    /// The project's choice when this task started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<std::path::PathBuf>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub history_commit: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub history_saved: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub release: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<Decision>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    /// Only for tasks that change files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub combined: Option<Combined>,
    /// Roles that a plan may give to its work items.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roles: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub criteria: Vec<crate::criteria::Criterion<Id>>,
    /// What the reviewers found, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verdicts: Vec<crate::criteria::Verdict>,
    /// What the user told its workers after they started, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub updates: Vec<crate::steer::Update>,
    #[serde(default)]
    pub mode: RunMode,
    pub id: Id,
    pub project: Id,
    pub project_name: String,
    pub description: String,
    pub workers: Vec<Id>,
    pub created: u64,
}
fn zero(n: &u16) -> bool {
    *n == 0
}

impl Task {
    pub fn at_limit(&self) -> bool {
        self.attempt_limit
            .is_some_and(|limit| self.attempts >= limit)
    }
    pub fn proposer(&self) -> Option<Id> {
        self.plan_replacement
            .or_else(|| self.workers.first().copied())
    }
}
/// The user's answer for one exact candidate. It publishes nothing.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Decision {
    pub candidate: String,
    /// Commit covered by the candidate. Older decisions only saved the digest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub combined_commit: Option<String>,
    pub approved: bool,
    pub at: u64,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RequestKey {
    pub worker: Id,
    pub session: Id,
    pub request: Id,
}
pub type ApprovalKey = RequestKey;
impl Reply {
    pub fn key(&self) -> RequestKey {
        RequestKey {
            worker: self.worker,
            session: self.session,
            request: self.request,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Change {
    Project(Project),
    Remove(Id),
    Created(Task, Vec<Worker>),
    Progress(Id, Progress),
    ReviewSubmitted(Id, String),
    /// A queued worker still has no session step or occupied slot.
    Waiting(Id, Reason),
    // Shared by every external CLI. The names stay for existing journals.
    /// The process and when it started, for the runtime after this one.
    CodexDispatch(Id, u32, #[serde(default)] Option<String>),
    CodexThread(Id, String),
    CodexMessage(Id, String),
    CodexUsage(Id, TokenUsage),
    ApprovalIntent(ApprovalKey),
    ApprovalConfirmed(ApprovalKey),
    HistorySaved(Id),
    Release(Id, Decision),
    /// Start a new attempt with the same reviewed settings.
    Retried(Id, Reason),
    /// A retry by another role, with its settings at that moment.
    Reassigned(Id, Assignment, Resolved, Reason),
    /// Saved before anything stops.
    Kill(Vec<Id>, Reason),
    /// A running worker changed these files outside its write scope.
    OffTrack(Id, Vec<String>),
    Pause(Vec<Id>),
    Paused(Id),
    Continue(Vec<Id>),
    /// Saved before anything is sent.
    Steered(Id, Box<crate::steer::Update>),
    Delivered {
        task: Id,
        update: Id,
        worker: Id,
        receipt: crate::steer::Receipt,
    },
    /// Why the user killed work in this task.
    KillReason(Id, String),
    /// Killed work starts again with the user's correction.
    Restarted(Id, Assignment, Resolved, Reason),
    /// Finished work that runs again because a reviewer rejected a result.
    Returned(Id, Assignment, Resolved, Reason),
    Verdict(Id, crate::criteria::Verdict),
    Replanned(Box<crate::replan::Review>),
    /// Another agent continues from the checkpoint.
    HandedOff(Box<crate::handoff::Offer>, Reason),
    /// One reviewed replacement. The old and new identities change atomically.
    AccountSwitched(Id, Option<String>, Reason),
    /// A new read-only session, explicitly linked to the completed answer.
    Continued(Id, Box<crate::continuation::FollowUp>, Reason),
    Workspace(Id, Workspace),
    /// This worker's commits are part of the combined branch's new tip.
    Combined(Id, String),
    CombinedPlace(Id, Place),
    AttemptApproved(Id, u16),
    /// Together with the start that it pays for.
    TokensReserved(Id, u64),
    TokensReported(Id, TokenUsage),
    /// The budget before and after.
    BudgetRaised(Id, u64, u64),
    /// The user allowed the start of one waiting item.
    StartApproved(Id),
    /// Level 4 repeats work whose project check failed.
    Corrected(Id, Box<Resolved>, Reason),
    /// Saved together with the blocked merge.
    CheckFailed(Id, Failure),
    BaseCheck(Id, BaseChange),
    DraftSaved(crate::drafts::Revision),
}
/// A merge selection or wait belongs to the journal write that caused it.
/// Earlier journals have no such note and keep their original timeline.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Integration {
    pub worker: Id,
    pub owner: Id,
    pub reason: Reason,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integration: Option<Integration>,
    pub id: Id,
    pub at: u64,
    pub change: Change,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct State {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub drafts: BTreeMap<Id, crate::drafts::Revision>,
    pub revision: Id,
    pub projects: BTreeMap<Id, Project>,
    pub tasks: BTreeMap<Id, Task>,
    pub workers: BTreeMap<Id, Worker>,
    #[serde(default)]
    pub unconfirmed: BTreeMap<Id, ApprovalKey>,
}
impl Change {
    /// The worker that a new attempt replaces, and why.
    pub(crate) fn replacement(&self) -> Option<(&Id, &Reason)> {
        match self {
            Self::Retried(id, reason)
            | Self::Reassigned(id, _, _, reason)
            | Self::Restarted(id, _, _, reason)
            | Self::Returned(id, _, _, reason)
            | Self::Corrected(id, _, reason)
            | Self::Continued(id, _, reason)
            | Self::AccountSwitched(id, _, reason) => Some((id, reason)),
            Self::HandedOff(offer, reason) => Some((&offer.worker, reason)),
            _ => None,
        }
    }
}
impl State {
    fn merge_owner(&self, w: &Worker) -> Option<Id> {
        self.tasks.get(&w.task)?.combined.as_ref()?.merging
    }
    pub fn waiting_for_merge(&self, w: &Worker) -> Option<Id> {
        if !w.merging() {
            return None;
        }
        self.merge_owner(w).filter(|owner| *owner != w.id)
    }
    pub fn resource_wait(&self, resources: &[String]) -> Option<String> {
        if resources.is_empty() {
            return None;
        }
        self.workers
            .values()
            .filter(|w| w.reserves_resources())
            .find_map(|w| {
                resources
                    .iter()
                    .find(|r| w.exclusive().contains(r))
                    .map(|resource| {
                        format!(
                            "Waiting for {resource} · held by {} #{} in task #{} ({})",
                            w.config.name,
                            w.id,
                            w.task,
                            self.display_status(w).label()
                        )
                    })
            })
    }
    pub fn needs_attempt(&self, w: &Worker) -> bool {
        self.tasks.get(&w.task).is_some_and(Task::at_limit) && self.only_allowance_missing(w)
    }
    /// Waits for the user to allow its start, another attempt or more tokens.
    pub fn needs_allowance(&self, w: &Worker) -> bool {
        self.needs_attempt(w) || self.needs_tokens(w).is_some() || self.needs_start(w)
    }
    /// Nothing but a limit of the task holds this worker.
    pub(crate) fn only_allowance_missing(&self, w: &Worker) -> bool {
        w.status() == Status::Queued
            && w.hold.is_none()
            && w.replaced_by.is_none()
            && !w.dropped
            && self.resource_wait(w.exclusive()).is_none()
            && self.waits_for(w).is_empty()
            && self.inputs(w).is_ok()
            && self.missing_input(w).is_none()
    }
    pub fn awaiting_attempt(&self, task: &Task) -> bool {
        task.at_limit() && self.members(task).any(|w| self.needs_attempt(w))
    }
    pub fn display_status(&self, w: &Worker) -> Status {
        if self.repeated_failure(w).is_some() {
            Status::WaitingInput
        } else if self.needs_allowance(w) {
            Status::WaitingApproval
        } else if self.waiting_for_merge(w).is_some() {
            Status::Queued
        } else {
            w.result_status()
        }
    }
    /// A killed worker still owns the combined branch until its merge is undone.
    pub(crate) fn undoing(&self, w: &Worker) -> bool {
        w.killed.is_some() && w.status() == Status::Stopping && self.merge_owner(w) == Some(w.id)
    }
    pub fn idle(&self) -> bool {
        self.tasks.values().all(|t| self.settled(t)) && crate::workspace::jobs(self).is_empty()
    }
    pub fn can_resume(&self, worker: &Worker) -> bool {
        worker.config.can().resume
            && worker.hold.is_none()
            && !self.unconfirmed.contains_key(&worker.id)
            && (worker.status() == Status::Interrupted
                || (worker.scenario == Scenario::Pause && worker.status() == Status::Running))
    }
    pub fn project(&self, id: Id) -> Result<&Project> {
        self.projects.get(&id).context("Project not found")
    }
    pub fn worker(&self, id: Id) -> Result<&Worker> {
        self.workers.get(&id).context("Worker not found")
    }
    /// The current attempt of every work item.
    pub(crate) fn members<'a>(&'a self, task: &'a Task) -> impl Iterator<Item = &'a Worker> {
        task.workers
            .iter()
            .filter_map(|id| self.workers.get(id))
            .filter(|w| w.replaced_by.is_none() && !w.dropped)
    }
    /// The first planned input that no combined result of this task contains.
    pub fn missing_input<'a>(&self, worker: &'a Worker) -> Option<&'a str> {
        let planned = &worker.assignment.as_ref()?.planned;
        let task = self.tasks.get(&worker.task)?;
        let created = |file: &String| {
            (self.members(task))
                .filter_map(|w| w.workspace.as_ref())
                .any(|w| w.merged && w.files.contains(file))
        };
        planned
            .iter()
            .find(|file| !created(file))
            .map(String::as_str)
    }
    /// The workers this one waits for, in assignment order.
    pub fn after(&self, worker: &Worker) -> Vec<&Worker> {
        self.tasks
            .get(&worker.task)
            .into_iter()
            .flat_map(|task| self.members(task))
            .filter(|w| worker.after.contains(&w.id) || w.stage < worker.stage)
            .collect()
    }
    /// Final read-only checks depend on every edit. A named verifier can
    /// also check an intermediate result once its upstream branch exists.
    pub fn review_tip(&self, w: &Worker) -> Option<&str> {
        let task = self.tasks.get(&w.task)?;
        let combined = task.combined.as_ref()?;
        if !w.config.can().checks || w.config.writes != Policy::Deny {
            return None;
        }
        let mut sources = std::collections::BTreeSet::new();
        let mut stack = self.after(w);
        while let Some(source) = stack.pop() {
            if sources.insert(source.id) {
                stack.extend(self.after(source));
            }
        }
        let verifies = task.criteria.iter().any(|c| {
            c.verifier
                .and_then(|id| self.latest(id))
                .is_some_and(|v| v.id == w.id)
        });
        if verifies && sources.iter().any(|id| self.workers[id].scenario.edits()) {
            return Some(&combined.tip);
        }
        let mut edits = self.members(task).filter(|m| m.scenario.edits()).peekable();
        (edits.peek().is_some() && edits.all(|m| sources.contains(&m.id)))
            .then_some(combined.tip.as_str())
    }

    /// An older journal can show a completed check without evidence of its
    /// input. Do not infer the commit from the final branch when approving.
    pub fn missing_reviews(&self, task: &Task) -> Vec<Id> {
        self.members(task)
            .filter(|w| {
                w.done()
                    && self
                        .review_tip(w)
                        .is_some_and(|tip| w.review.as_ref().is_none_or(|r| r.commit != tip))
            })
            .map(|w| w.id)
            .collect()
    }

    /// Results that a worker builds on.
    pub fn handoffs(&self, worker: &Worker) -> Vec<&Worker> {
        let mut found = self.after(worker);
        found.retain(|w| w.done() && self.consumes(worker, w.id));
        found
    }
    /// Unfinished work that keeps this worker from starting.
    pub fn waits_for(&self, worker: &Worker) -> Vec<&Worker> {
        let mut found = self.after(worker);
        // A previous intermediate may remain valid after a correction.
        // Preserve the historical handoff list while waiting on any
        // replacement authors that the verifier must still check.
        for id in self.checked_owners(worker) {
            if !found.iter().any(|w| w.id == id) {
                found.push(&self.workers[&id]);
            }
        }
        found.retain(|w| !w.done());
        found
    }
    /// Queued behind work that ended without completing. Only a new attempt
    /// can release it.
    pub fn held(&self, worker: &Worker) -> bool {
        self.blocker(worker).is_some()
    }
    /// Identify a stopped ancestor, even when the immediate dependencies
    /// are themselves queued. Shared ancestors are visited only once.
    pub fn blocker(&self, worker: &Worker) -> Option<&Worker> {
        if worker.status() != Status::Queued {
            return None;
        }
        let mut open = self.waits_for(worker);
        let mut visited = std::collections::BTreeSet::new();
        while let Some(item) = open.pop() {
            if item.stuck() {
                return Some(item);
            }
            if item.status() == Status::Queued && visited.insert(item.id) {
                open.extend(self.waits_for(item));
            }
        }
        None
    }
    pub fn can_retry(&self, worker: &Worker) -> bool {
        (worker.stuck() || worker.needs_consent())
            && worker.replaced_by.is_none()
            && !worker.dropped
            && worker.killed.is_none()
            && worker.config.can().retry
            && self.projects.contains_key(&worker.project)
            && self.tasks.get(&worker.task).is_some_and(|task| {
                task.mode == RunMode::Task && task.decision.is_none() && task.workers.len() < 100
            })
    }
    /// Only a worktree can prove what the earlier agent finished.
    pub fn can_hand_off(&self, w: &Worker) -> bool {
        self.can_retry(w)
            && w.stuck()
            && w.assignment.is_some()
            && w.workspace
                .as_ref()
                .is_some_and(|w| w.head.is_none() && w.place == Place::Open)
    }
    pub fn can_switch(&self, w: &Worker) -> bool {
        w.replaced_by.is_none()
            && w.config.can().quota
            && (w.quota_blocked() || w.status() == Status::Queued)
            && w.assignment.is_some()
            && self
                .tasks
                .get(&w.task)
                .is_some_and(|task| task.mode.read_only() && task.workers.len() < 100)
    }
    pub fn busy(&self, project: Id) -> bool {
        self.tasks
            .values()
            .any(|t| t.project == project && !self.settled(t))
    }
    pub fn switch_draft(&self, id: Id, account: Option<String>) -> Result<Draft> {
        let old = self.worker(id)?;
        ensure!(
            self.can_switch(old),
            "Only an undispatched or quota-blocked Codex worker can change accounts"
        );
        ensure!(
            account != old.config.account && account.as_deref() != Some(crate::accounts::DEFAULT),
            "Choose another account"
        );
        let task = &self.tasks[&old.task];
        let mut assignment = old
            .assignment
            .clone()
            .context("Original assignment unavailable")?;
        assignment.account = Some(account.unwrap_or_else(|| crate::accounts::DEFAULT.into()));
        Ok(Draft {
            mode: task.mode,
            project: task.project,
            description: task.description.clone(),
            work: vec![Work {
                assignment,
                ..Default::default()
            }],
            // The replacement gets the context that was already reviewed.
            memory: Some(task.memory.clone()),
            ..Default::default()
        })
    }
    pub(crate) fn check_switch(
        &self,
        id: Id,
        configs: &[Resolved],
        binary: Option<&crate::codex::Binary>,
    ) -> Result<()> {
        let old = self.worker(id)?;
        let task = &self.tasks[&old.task];
        ensure!(
            self.can_switch(old) && configs.len() == 1,
            "Account review expired"
        );
        let mut expected = old.config.clone();
        expected.account = configs[0].account.clone();
        expected.sources.account = Origin::Assignment;
        ensure!(
            expected.account != old.config.account
                && configs[0] == expected
                && self.project(old.project)?.name == task.project_name
                && binary.is_some()
                && binary == task.codex_cli.as_ref(),
            "The CLI, worker or project context changed. Review a new task."
        );
        Ok(())
    }
    /// Identifies the prompt, attachments, resolved settings and every result together.
    pub fn candidate(&self, task: &Task) -> Result<String> {
        let evidence: Vec<_> = self
            .members(task)
            .map(|w| {
                (
                    w.id,
                    &w.after,
                    &w.scope,
                    &w.config,
                    w.status(),
                    &w.progress.message,
                )
            })
            .collect();
        let mut bytes = serde_json::to_vec(&(
            task.id,
            task.project,
            &task.description,
            &task.attachments,
            &task.combined.as_ref().map(|c| &c.tip),
            evidence,
        ))?;
        if task.criteria.iter().any(|c| c.output.is_some()) {
            let inputs = self
                .members(task)
                .map(|w| (w.id, &w.inputs))
                .collect::<Vec<_>>();
            serde_json::to_writer(&mut bytes, &(&task.criteria, inputs))?;
        }
        Ok(Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect())
    }
    pub fn awaiting_release(&self, task: &Task) -> bool {
        task.release && task.decision.is_none() && self.members(task).all(Worker::done)
    }
    /// No worker can continue and no decision is pending.
    pub(crate) fn settled(&self, task: &Task) -> bool {
        self.members(task)
            .all(|w| w.status().terminal() && !w.merging() && !w.needs_consent())
            && !self.awaiting_release(task)
    }
    pub fn usage(&self, project: Id) -> (usize, usize) {
        let mut slots = 0;
        let mut queued = 0;
        for w in self.workers.values().filter(|w| w.project == project) {
            slots += usize::from(w.occupies_slot());
            queued += usize::from(w.status() == Status::Queued);
        }
        (slots, queued)
    }
    /// Finished tasks whose project still saves summaries to the same folder.
    pub fn unsaved_history(&self) -> Vec<&Task> {
        self.tasks
            .values()
            .filter(|t| {
                t.history.is_some()
                    && !t.history_saved
                    && self
                        .projects
                        .get(&t.project)
                        .is_some_and(|p| p.history == t.history)
                    && self.settled(t)
            })
            .collect()
    }
    pub fn occupied(&self) -> usize {
        self.workers.values().filter(|w| w.occupies_slot()).count()
    }
    pub fn matches(&self, task: &Task, filter: Status) -> bool {
        let members = || self.members(task).map(|w| self.display_status(w));
        let has = |s| members().any(|v| s == v);
        use Status::*;
        // Held work cannot continue without the user, like the failure itself.
        let ended = || {
            self.members(task).all(|w| {
                (w.status().terminal() && !w.merging() && !w.needs_consent()) || self.held(w)
            })
        };
        let failed = || {
            self.members(task)
                .any(|w| w.stuck() && w.status() != Cancelled)
        };
        match filter {
            Running => {
                (has(Running) || has(Starting)) && !has(WaitingApproval) && !has(WaitingInput)
            }
            Failed => ended() && failed(),
            WaitingApproval => has(WaitingApproval) || self.awaiting_release(task),
            Completed => self.members(task).all(Worker::done) && !self.awaiting_release(task),
            Cancelled => ended() && has(Cancelled) && !failed(),
            other => has(other),
        }
    }
    pub fn apply(&mut self, event: &Event) -> Result<()> {
        if event.id <= self.revision {
            return Ok(());
        }
        ensure!(
            event.id == self.revision + 1,
            "Event gap after {}",
            self.revision
        );
        match &event.change {
            Change::Project(p) => {
                ensure!(
                    p.limit() > 0 && (p.id == event.id || self.projects.contains_key(&p.id)),
                    "Invalid project record"
                );
                self.projects.insert(p.id, p.clone());
            }
            Change::Remove(id) => {
                ensure!(
                    // Older runtimes permitted removal after the sessions
                    // ended. The stricter live check is in remove_project.
                    self.projects.contains_key(id)
                        && self
                            .workers
                            .values()
                            .all(|w| w.project != *id || w.status().terminal()),
                    "Invalid project removal"
                );
                self.projects.remove(id);
                self.drafts.retain(|_, d| d.project != *id);
            }
            Change::DraftSaved(info) => {
                self.project(info.project)?;
                self.drafts.insert(event.id, info.clone());
            }
            Change::Created(task, workers) => {
                if let Some(version) = task.saved_version {
                    self.check_version_owner(task.project, version)?;
                    ensure!(
                        task.mode == RunMode::Task && self.launched_draft(version).is_none(),
                        "A saved draft can only be launched once"
                    );
                }
                ensure!(
                    task.id == event.id
                        && task.attempts == 0
                        && task
                            .attempt_limit
                            .is_none_or(|n| task.mode == RunMode::Task && (1..=100).contains(&n))
                        && task
                            .token_budget
                            .is_none_or(|n| task.mode == RunMode::Task
                                && (1..=crate::budget::MAX).contains(&n))
                        && task.plan_replacement.is_none()
                        && !task.history_saved
                        && task.decision.is_none()
                        && task.attachments.len() <= MAX_COUNT
                        && task.combined.as_ref().is_none_or(|c| {
                            commit_id(&c.tip)
                                && c.merging.is_none()
                                && c.tip == c.repository.base
                                && c.place == Place::Open
                                && c.base_check.unused()
                        })
                        && (!task.release || task.mode == RunMode::Task)
                        && self.projects.contains_key(&task.project)
                        && !self.tasks.contains_key(&task.id),
                    "Invalid task record"
                );
                ensure!(
                    (1..=64).contains(&workers.len())
                        && task
                            .workers
                            .iter()
                            .copied()
                            .eq(workers.iter().map(|w| w.id)),
                    "Invalid assignments"
                );
                task.attachments.iter().try_for_each(Attachment::validate)?;
                // Dependencies must name members of this task without a circle.
                let order = workers
                    .iter()
                    .map(|w| {
                        workers
                            .iter()
                            .enumerate()
                            .filter(|(_, o)| w.after.contains(&o.id) || o.stage < w.stage)
                            .map(|(i, _)| i)
                            .collect()
                    })
                    .collect::<Vec<Vec<usize>>>();
                let levels = levels(&order)?;
                if task.release {
                    let writes: Vec<_> = workers.iter().map(|w| w.config.writes).collect();
                    independent_review(&order, &writes)?;
                }
                for (index, w) in workers.iter().enumerate() {
                    if let Some(a) = &w.assignment {
                        a.check_resources(task.mode)?;
                    }
                    let external = crate::providers::external(&w.config.adapter);
                    if external {
                        crate::preflight::verify(&w.config, task.mode, w.scenario)?;
                    }
                    ensure!(
                        w.task == task.id
                            && w.project == task.project
                            && w.replaced_by.is_none()
                            && w.workspace.is_none()
                            && w.inputs.is_empty()
                            && w.checkpoint.is_none()
                            && w.killed.is_none()
                            && w.review.is_none()
                            && (!w.scenario.edits()
                                || (task.combined.is_some()
                                    && task.mode == RunMode::Task
                                    && w.config.can().edits
                                    && w.config.writes == Policy::Allow))
                            && (levels[index] == 0 || task.mode == RunMode::Task)
                            && (w.stage > 0 || w.after.len() == order[index].len())
                            && (!task.mode.read_only()
                                || (w.config.writes == Policy::Deny && w.config.can().runs))
                            && w.id == task.id * 100 + index as Id
                            && w.session == w.id
                            && w.backend_session.is_none()
                            && w.backend_pid.is_none()
                            && w.token_usage.is_none()
                            && w.reserved.is_none()
                            && w.failed_check.is_none()
                            && w.status() == Status::Queued
                            && w.progress.step == 0
                            && w.progress.request.is_none()
                            && !self.workers.contains_key(&w.id),
                        "Invalid worker record"
                    );
                }
                for w in workers {
                    self.workers.insert(w.id, w.clone());
                }
                self.tasks.insert(task.id, task.clone());
            }
            Change::Waiting(id, reason) => {
                let w = self.workers.get_mut(id).context("Orphan wait event")?;
                ensure!(
                    w.status() == Status::Queued
                        && w.replaced_by.is_none()
                        && reason.source == Author::Rule
                        && reason.received_from.is_empty(),
                    "Invalid wait event"
                );
                w.progress.message.clone_from(&reason.text);
                w.progress.reason = Some(reason.clone());
            }
            Change::ReviewSubmitted(id, message) => {
                let w = self.workers.get_mut(id).context("Orphan check result")?;
                let check = w.review.as_mut().context("Missing review assignment")?;
                ensure!(
                    w.progress.status == Status::Running
                        && check.submitted.is_none()
                        && !message.is_empty(),
                    "Unexpected review result"
                );
                check.submitted = Some(message.clone());
            }
            Change::Progress(id, p) => {
                let w = self.workers.get(id).context("Orphan worker event")?;
                let commit = p.reason.as_ref().and_then(|r| r.review_commit.as_deref());
                if let Some(tip) = commit {
                    ensure!(
                        matches!(p.status, Status::Starting | Status::Completed)
                            && p.reason.as_ref().is_some_and(|r| r.source == Author::Rule)
                            && self.review_tip(w) == Some(tip),
                        "Unexpected combined revision for check #{id}"
                    );
                }
                if let Some(review) = &w.review {
                    if p.status == Status::Completed {
                        ensure!(
                            commit == Some(review.commit.as_str())
                                && review.submitted.as_ref() == Some(&p.message),
                            "Check #{id} needs a verified result"
                        );
                    } else {
                        ensure!(
                            review.submitted.is_none() || p.status.terminal(),
                            "Check result pending"
                        );
                    }
                } else {
                    ensure!(
                        commit.is_none() || p.status == Status::Starting,
                        "Check was never assigned"
                    );
                }
                ensure!(w.replaced_by.is_none(), "A newer attempt exists");
                ensure!(
                    p.status != Status::Starting || self.waits_for(w).is_empty(),
                    "Earlier work has not completed"
                );
                if let Some(reason) = &p.reason
                    && !reason.received_from.is_empty()
                {
                    ensure!(
                        p.status == Status::Starting
                            && self
                                .handoffs(w)
                                .iter()
                                .map(|source| source.id)
                                .eq(reason.received_from.iter().copied()),
                        "Unexpected handoff sources"
                    );
                }
                let inputs = if p.status == Status::Starting {
                    if !w.exclusive().is_empty() {
                        if let Some(reason) = self.resource_wait(w.exclusive()) {
                            bail!("{reason}");
                        }
                        if let Some(reason) = self.capacity(w.project)?.wait_reason() {
                            bail!("{reason}");
                        }
                    }
                    self.inputs(w)?
                } else {
                    vec![]
                };
                let unapproved = self.workers.get(id).is_some_and(|w| self.unapproved(w));
                let w = self.workers.get_mut(id).context("Orphan worker event")?;
                if let Some(record) = p.response {
                    record.validate(w, p.status, event.at)?;
                }
                ensure!(
                    !self.unconfirmed.contains_key(id) || p.status == Status::Cancelled,
                    "Approval outcome unknown. Cannot retry."
                );
                let ack = w.result_status() == Status::Failed
                    && !w.progress.acknowledged
                    && p.status == w.status()
                    && p.since == w.progress.since
                    && p.message == w.progress.message
                    && p.acknowledged;
                ensure!(
                    ((w.status().accepts(p.status)
                        || (w.config.can().quota
                            && matches!(w.status(), Status::Starting | Status::Queued)
                            && p.request.as_ref().is_some_and(|r| r.kind == Kind::Quota)))
                        && !p.acknowledged
                        && w.progress.step.checked_add(1) == Some(p.step))
                        || (ack && p.step == w.progress.step),
                    "Invalid transition {:?} → {:?}",
                    w.status(),
                    p.status
                );
                ensure!(
                    match &p.request {
                        Some(r) =>
                            r.id == event.id
                                && r.created == event.at
                                && match r.kind {
                                    Kind::Approval => p.status == Status::WaitingApproval,
                                    Kind::Quota =>
                                        p.status == Status::WaitingInput
                                            && w.config.can().quota
                                            && matches!(
                                                w.status(),
                                                Status::Running | Status::Starting | Status::Queued
                                            ),
                                    _ => p.status == Status::WaitingInput,
                                },
                        None => !matches!(p.status, Status::WaitingApproval | Status::WaitingInput),
                    },
                    "Invalid pending request"
                );
                if p.status == Status::Starting {
                    ensure!(!unapproved, "Nobody approved the start of this item");
                    let task = self.tasks.get_mut(&w.task).context("Missing task")?;
                    ensure!(
                        !task.at_limit(),
                        "This task needs approval for another attempt"
                    );
                    ensure!(
                        task.token_budget.is_none() || w.reserved.is_some(),
                        "This start has no token reservation"
                    );
                    task.attempts += 1;
                    w.inputs = inputs;
                    w.started_at_revision =
                        self.tasks[&w.task].combined.as_ref().map(|c| c.tip.clone());
                    w.review = commit.map(|tip| GitReview {
                        commit: tip.into(),
                        submitted: None,
                    });
                }
                if p.status.terminal()
                    && let Some(r) = &mut w.review
                {
                    r.submitted = None;
                }
                self.unconfirmed.remove(id);
                w.progress = p.clone();
            }
            Change::CodexDispatch(id, pid, birth) => {
                let w = self.workers.get_mut(id).context("Missing worker")?;
                ensure!(
                    crate::providers::external(&w.config.adapter)
                        && w.status() == Status::Starting
                        && w.backend_pid.is_none()
                        && *pid > 1,
                    "Invalid dispatch"
                );
                w.backend_pid = Some(*pid);
                w.backend_birth = birth.clone();
                w.progress.message = format!(
                    "Prompt delivery authorized. Waiting for {}.",
                    crate::providers::label(&w.config.adapter)
                );
            }
            Change::CodexThread(id, session) => {
                ensure!(
                    valid_id(session)
                        && !self
                            .workers
                            .values()
                            .any(|w| w.backend_session.as_ref() == Some(session)),
                    "Invalid or duplicate backend session"
                );
                let w = self.workers.get_mut(id).context("Missing worker")?;
                ensure!(
                    crate::providers::external(&w.config.adapter)
                        && w.status() == Status::Running
                        && w.backend_session.is_none(),
                    "Invalid backend session"
                );
                w.backend_session = Some(session.clone());
            }
            Change::CodexMessage(id, text) => {
                let w = self.workers.get_mut(id).context("Missing worker")?;
                ensure!(
                    w.status() == Status::Running
                        && w.backend_session.is_some()
                        && text.len() <= 65536,
                    "Invalid Codex output"
                );
                w.progress.message = text.clone();
            }
            Change::CodexUsage(id, usage) => {
                let w = self.workers.get_mut(id).context("Missing worker")?;
                ensure!(
                    w.status() == Status::Running
                        && w.backend_session.is_some()
                        && w.token_usage.is_none(),
                    "Invalid or duplicate Codex usage report"
                );
                w.token_usage = Some(usage.clone());
            }
            Change::ApprovalIntent(key) => {
                let w = self
                    .workers
                    .get_mut(&key.worker)
                    .context("Missing worker")?;
                ensure!(
                    w.session == key.session
                        && w.status() == Status::WaitingApproval
                        && w.config.can().approvals
                        && w.config.writes != Policy::Deny,
                    "Approval does not match an eligible session"
                );
                let request = w.progress.request.as_ref().context("Missing approval")?;
                ensure!(
                    request.id == key.request && request.kind == Kind::Approval,
                    "Stale approval"
                );
                request.validate(&Answer::Decision(true), event.at)?;
                self.unconfirmed.insert(w.id, *key);
                w.progress.request = None;
                w.progress.status = Status::Interrupted;
                w.progress.since = event.at;
                w.progress.message = format!(
                    "Approval #{} has no confirmed outcome. Slot held. Review before cancelling. Automatic replay is blocked.",
                    key.request
                );
            }
            Change::ApprovalConfirmed(key) => {
                ensure!(
                    self.unconfirmed.get(&key.worker) == Some(key),
                    "No matching approval intent"
                );
                let w = self
                    .workers
                    .get_mut(&key.worker)
                    .context("Missing worker")?;
                w.progress.step += 1;
                w.progress.since = event.at;
                w.progress.status = Status::Running;
                w.progress.message =
                    format!("Simulated action approved (request #{})", key.request);
                self.unconfirmed.remove(&key.worker);
            }
            Change::HistorySaved(id) => {
                let task = self.tasks.get(id).context("Missing task")?;
                ensure!(
                    task.history.is_some() && !task.history_saved && self.settled(task),
                    "Invalid history record"
                );
                self.tasks
                    .get_mut(id)
                    .context("Missing task")?
                    .history_saved = true;
            }
            Change::Retried(..)
            | Change::Reassigned(..)
            | Change::Restarted(..)
            | Change::Returned(..)
            | Change::Corrected(..)
            | Change::Continued(..)
            | Change::AccountSwitched(..)
            | Change::HandedOff(..) => {
                let (id, reason) = event.change.replacement().context("Missing worker")?;
                let old = self.workers.get(id).context("Missing worker")?;
                let offer = match &event.change {
                    Change::HandedOff(offer, _) => Some(offer),
                    _ => None,
                };
                if let Some(offer) = offer {
                    let point = &offer.checkpoint;
                    ensure!(
                        self.can_hand_off(old)
                            && point.source == *id
                            && commit_id(&point.commit)
                            && old.workspace.as_ref().is_some_and(|w| w.base == point.base)
                            && offer.config.agent != old.config.agent
                            && offer.config.writes == old.config.writes,
                        "This handoff is no longer available"
                    );
                }
                let switch = if let Change::AccountSwitched(_, account, _) = &event.change {
                    ensure!(
                        self.can_switch(old) && old.config.account != *account,
                        "Account switch is no longer available"
                    );
                    Some(account)
                } else if let Change::Continued(_, next, _) = &event.change {
                    self.check_follow_up(old, next)?;
                    None
                } else if matches!(&event.change, Change::Returned(..)) {
                    self.check_returned(old)?;
                    None
                } else if matches!(&event.change, Change::Corrected(..)) {
                    self.check_corrected(old)?;
                    None
                } else {
                    let again = matches!(&event.change, Change::Restarted(..));
                    ensure!(
                        if again {
                            self.can_restart(old)
                        } else {
                            self.can_retry(old)
                                || (matches!(&event.change, Change::Retried(..))
                                    && self.can_recheck(old))
                        },
                        "This attempt cannot be retried"
                    );
                    None
                };
                let hold = match &event.change {
                    Change::Corrected(..) => self.hold_after(old, event.at),
                    _ => old.hold,
                };
                let task = old.task;
                let next = task * 100 + self.tasks[&task].workers.len() as Id;
                let mut worker = Worker {
                    hold,
                    started_at_revision: None,
                    inputs: vec![],
                    review: None,
                    id: next,
                    session: next,
                    backend_session: None,
                    backend_pid: None,
                    backend_birth: None,
                    token_usage: None,
                    reserved: None,
                    // Only level 4 replaces work without the user.
                    start_approved: true,
                    failed_check: None,
                    // Retry simulated failures as transient. Never turn a
                    // declined or expired request into an implicit success.
                    scenario: match old.scenario {
                        Scenario::Edit
                        | Scenario::SlowEdit
                        | Scenario::Steps
                        | Scenario::Approval
                        | Scenario::Input
                        | Scenario::Single
                        | Scenario::Multiple
                        | Scenario::Confirmation
                        | Scenario::Clarification
                        | Scenario::Authentication
                        | Scenario::Unknown => old.scenario,
                        _ => Scenario::Complete,
                    },
                    // Starts again from the newest combined revision.
                    workspace: None,
                    checkpoint: offer.map(|o| o.checkpoint.clone()),
                    killed: None,
                    off_track: vec![],
                    delegated: Some(reason.clone()),
                    config: match &event.change {
                        Change::Reassigned(_, _, config, _)
                        | Change::Restarted(_, _, config, _)
                        | Change::Returned(_, _, config, _) => config.clone(),
                        Change::Continued(_, next, _) => next.config.clone(),
                        Change::HandedOff(offer, _) => offer.config.clone(),
                        Change::Corrected(_, config, _) => (**config).clone(),
                        _ => old.config.clone(),
                    },
                    assignment: match &event.change {
                        Change::Reassigned(_, assignment, ..)
                        | Change::Restarted(_, assignment, ..)
                        | Change::Returned(_, assignment, ..) => Some(assignment.clone()),
                        Change::Continued(_, next, _) => Some(next.assignment.clone()),
                        Change::HandedOff(offer, _) => Some(offer.assignment.clone()),
                        _ => old.assignment.clone(),
                    },
                    progress: Progress {
                        response: None,
                        reason: None,
                        status: Status::Queued,
                        request: None,
                        message: "Waiting for capacity".into(),
                        since: event.at,
                        acknowledged: false,
                        step: 0,
                    },
                    ..old.clone()
                };
                for w in self.workers.values_mut().filter(|w| w.task == task) {
                    for item in w.after.iter_mut().filter(|item| *item == id) {
                        *item = next;
                    }
                }
                let old = self.workers.get_mut(id).context("Missing worker")?;
                if let Some(account) = switch {
                    old.progress.status = Status::Cancelled;
                    old.progress.since = event.at;
                    old.progress.step += 1;
                    old.progress.request = None;
                    old.progress.message = "Replaced after account review".into();
                    old.progress.reason = Some(reason.clone());
                    worker.config.account = account.clone();
                    worker.config.sources.account = Origin::Assignment;
                    worker
                        .assignment
                        .as_mut()
                        .context("Missing original assignment")?
                        .account = Some(
                        account
                            .clone()
                            .unwrap_or_else(|| crate::accounts::DEFAULT.into()),
                    );
                }
                old.replaced_by = Some(next);
                old.progress.acknowledged = true;
                self.workers.insert(next, worker);
                let task = self.tasks.get_mut(&task).context("Missing task")?;
                if (switch.is_some() || matches!(&event.change, Change::Continued(..)))
                    && task.mode == RunMode::Plan
                    && task.proposer() == Some(*id)
                {
                    task.plan_replacement = Some(next);
                }
                task.workers.push(next);
                // The next result gets its own summary.
                task.history_saved = false;
            }
            Change::Workspace(id, next) => {
                let w = self.workers.get_mut(id).context("Missing worker")?;
                let task = self.tasks.get(&w.task).context("Missing task")?;
                ensure!(
                    w.scenario.edits()
                        && task.combined.is_some()
                        && commit_id(&next.base)
                        && next.head.as_deref().is_none_or(commit_id),
                    "Invalid worktree record"
                );
                let valid = match &w.workspace {
                    None => {
                        w.status() == Status::Queued
                            && next.head.is_none()
                            && next.place == Place::Open
                            && !next.merged
                            && next.unexpected.is_empty()
                            && !next.accepted
                            && next.blocked.is_none()
                    }
                    Some(now) => {
                        let same_work = now.head == next.head
                            && now.files == next.files
                            && now.unexpected == next.unexpected;
                        now.base == next.base
                            && now.merged == next.merged
                            && (same_work
                                || (w.status() == Status::Running
                                    && now.head.is_none()
                                    && next.place == now.place))
                            && (now.accepted == next.accepted
                                || (next.accepted && w.needs_consent()))
                            && (now.blocked == next.blocked
                                || w.merging()
                                || (w.status() == Status::Running
                                    && now.head.is_none()
                                    && next.head.is_some()))
                            && (now.place == next.place
                                || (w.status().terminal()
                                    && !w.merging()
                                    && !w.needs_consent()
                                    && now.place != Place::Removed
                                    && (!matches!(next.place, Place::Discarding { .. })
                                        || w.can_discard())))
                    }
                };
                ensure!(valid, "This worktree cannot change now");
                w.workspace = Some(next.clone());
            }
            Change::Combined(id, tip) => {
                self.check_inputs(self.worker(*id)?)?;
                let w = self.workers.get_mut(id).context("Missing worker")?;
                let combined = self
                    .tasks
                    .get_mut(&w.task)
                    .and_then(|task| task.combined.as_mut())
                    .context("Missing combined branch")?;
                ensure!(w.merging() && commit_id(tip), "Invalid combined revision");
                w.workspace.as_mut().context("Missing worktree")?.merged = true;
                combined.tip = tip.clone();
            }
            Change::CombinedPlace(id, place) => {
                let combined = self
                    .tasks
                    .get_mut(id)
                    .and_then(|task| task.combined.as_mut())
                    .context("Missing combined branch")?;
                ensure!(combined.place == Place::Open, "Already closed");
                combined.place = place.clone();
            }
            Change::OffTrack(id, files) => {
                let w = self.workers.get_mut(id).context("Missing worker")?;
                ensure!(
                    w.status() == Status::Running && w.scenario.edits() && !files.is_empty(),
                    "Only a running writer can go off track"
                );
                w.off_track.extend(files.iter().cloned());
            }
            Change::Replanned(review) => self.apply_plan(review, event.at)?,
            Change::Verdict(task, verdict) => self.apply_verdict(*task, verdict)?,
            Change::Pause(ids) => self.apply_hold(ids, event.at)?,
            Change::Paused(id) => self.apply_held(*id)?,
            Change::Continue(ids) => self.apply_continue(ids, event.at)?,
            Change::Steered(task, update) => {
                ensure!(update.id == event.id, "Update ID mismatch");
                self.apply_update(*task, update)?;
            }
            Change::Delivered {
                task,
                update,
                worker,
                receipt,
            } => self.apply_receipt(*task, *update, *worker, *receipt, event.at)?,
            Change::KillReason(id, _) => {
                let task = self.tasks.get(id).context("Task not found")?;
                ensure!(
                    task.workers
                        .iter()
                        .any(|id| self.workers[id].killed.is_some()),
                    "Nothing in this task was killed"
                );
            }
            Change::Kill(ids, reason) => {
                self.apply_kill(ids, reason, event.at)?;
                for id in ids {
                    self.unconfirmed.remove(id);
                }
            }
            Change::AttemptApproved(id, expected) => {
                let task = self.tasks.get(id).context("Task not found")?;
                ensure!(
                    self.awaiting_attempt(task)
                        && task.attempt_limit == Some(*expected)
                        && *expected < 100,
                    "The attempt limit or waiting work changed. Review the task again."
                );
                self.tasks
                    .get_mut(id)
                    .context("Task not found")?
                    .attempt_limit = Some(expected + 1);
            }
            Change::TokensReserved(id, tokens) => self.apply_reserved(*id, *tokens)?,
            Change::TokensReported(id, usage) => self.apply_reported(*id, usage)?,
            Change::BudgetRaised(id, from, to) => self.apply_raise(*id, *from, *to)?,
            Change::StartApproved(id) => self.apply_start(*id)?,
            Change::CheckFailed(id, failure) => self.apply_failed_check(*id, failure)?,
            Change::BaseCheck(task, change) => self.apply_base_check(*task, change)?,
            Change::Release(id, decision) => {
                let task = self.tasks.get(id).context("Task not found")?;
                ensure!(
                    self.awaiting_release(task),
                    "This task is not waiting for a release decision"
                );
                // The engine compares the candidate before recording it. Replay
                // keeps the recorded ID so later formats can still load it.
                ensure!(
                    decision.at == event.at
                        && decision.candidate.len() == 64
                        && decision.combined_commit.as_ref().is_none_or(|tip| {
                            task.combined.as_ref().is_some_and(|c| &c.tip == tip)
                        }),
                    "Invalid release record"
                );
                self.tasks.get_mut(id).context("Task not found")?.decision = Some(decision.clone());
            }
        }
        // Once a merge starts, a newly finished or approved worker must not
        // take its place, even if that worker was listed earlier in the task.
        if let Change::Progress(id, _) | Change::Workspace(id, _) | Change::Combined(id, _) =
            &event.change
            && let Some(w) = self.workers.get(id)
            && let Some(task) = self.tasks.get_mut(&w.task)
            && let Some(combined) = &mut task.combined
            && (combined.merging.is_none() || combined.merging == Some(*id))
            // A kill that is not confirmed keeps the combined worktree locked.
            && !(combined.merging.is_some() && w.killed.is_some() && !w.status().terminal())
        {
            combined.merging = task
                .workers
                .iter()
                .copied()
                .find(|id| self.workers.get(id).is_some_and(Worker::merging));
        }
        match &event.change {
            Change::Progress(id, _) => {
                self.close_updates(*id, event.at);
                if let Some(w) = self.workers.get_mut(id)
                    && (w.status().terminal() || w.status() == Status::Stopping)
                {
                    w.hold = None;
                }
            }
            Change::Kill(ids, _) => {
                for id in ids {
                    if let Some(w) = self.workers.get_mut(id) {
                        w.hold = None;
                    }
                    self.close_updates(*id, event.at);
                }
            }
            _ => {}
        }
        self.revision = event.id;
        Ok(())
    }
}

#[derive(Default)]
pub struct Journal {
    pub events: Vec<Event>,
}
#[derive(Default)]
pub struct Engine {
    pub state: State,
    pub journal: Journal,
    pub(crate) held: Option<crate::journal::Held>,
    /// The saved state and event count before the results being absorbed.
    pub(crate) base: Option<(State, usize)>,
    pub(crate) problems: BTreeMap<Id, String>,
}
impl Engine {
    pub fn record(&mut self, at: u64, change: Change) -> Result<()> {
        // Earlier journals recorded ordinary replies as a bare transition.
        // They still replay, but new transitions must include a receipt.
        if let Change::Progress(id, p) = &change
            && p.status == Status::Running
            && self.state.worker(*id)?.progress.request.is_some()
        {
            ensure!(
                p.response.is_some(),
                "A pending request requires a validated reply"
            );
        }
        let before = match &change {
            Change::Progress(id, _) | Change::Workspace(id, _) | Change::Combined(id, _) => {
                let w = self.state.worker(*id)?;
                let owner = self.state.merge_owner(w);
                if matches!(change, Change::Combined(..)) {
                    ensure!(
                        owner == Some(*id),
                        "Another worker owns the combined branch"
                    );
                }
                w.workspace.is_some().then_some((*id, owner, w.merging()))
            }
            _ => None,
        };
        let mut e = Event {
            id: self.state.revision + 1,
            at,
            change,
            integration: None,
        };
        self.state.apply(&e)?;
        if let Some((id, previous, ready)) = before {
            let w = &self.state.workers[&id];
            if let Some(owner) = self.state.merge_owner(w) {
                let selection = if Some(owner) != previous {
                    Some((owner, "The combined branch is available for this result"))
                } else if !ready && w.merging() && id != owner {
                    Some((id, "Mandoor combines one result at a time"))
                } else {
                    None
                };
                e.integration = selection.map(|(worker, why)| Integration {
                    worker,
                    owner,
                    reason: Reason::new(Author::Rule, why),
                });
            }
        }
        self.journal.events.push(e);
        Ok(())
    }
    pub fn save_project(&mut self, mut p: Project, now: u64) -> Result<Id> {
        p.validate()?;
        if p.id == 0 {
            p.id = self.state.revision + 1
        } else if self.state.project(p.id)?.root != p.root {
            ensure!(
                !self.state.busy(p.id),
                "Cannot move a project with active tasks"
            );
        }
        ensure!(
            !self
                .state
                .projects
                .values()
                .any(|other| other.id != p.id && other.root == p.root),
            "Project already registered"
        );
        let id = p.id;
        self.record(now, Change::Project(p))?;
        Ok(id)
    }
    pub fn remove_project(&mut self, id: Id, now: u64) -> Result<()> {
        self.state.project(id)?;
        ensure!(
            !self.state.busy(id),
            "Finish or cancel active tasks before removal"
        );
        self.record(now, Change::Remove(id))
    }
    pub fn preview(&self, c: &Coordinator, draft: &Draft) -> Result<Vec<Resolved>> {
        self.resolve(c, draft, &Default::default())
    }
    /// Also applies the default models of the reviewed CLI settings.
    pub(crate) fn resolve(
        &self,
        c: &Coordinator,
        draft: &Draft,
        installations: &crate::providers::Installations,
    ) -> Result<Vec<Resolved>> {
        let p = self.state.project(draft.project)?;
        draft.validate()?;
        crate::autonomy::effective(p.autonomy, draft)?;
        if let Some(stamp) = &draft.workflow {
            stamp.check(p, c)?;
        }
        draft.ready()?;
        let configs = draft
            .work
            .iter()
            .enumerate()
            .map(|(item, job)| {
                let config = p
                    .resolve(c, &job.assignment)?
                    .with_local_model(installations);
                let mut config = draft.mode.restrict(config);
                config.include_task(
                    draft.memory.as_deref().unwrap_or_default(),
                    &draft.criteria_for(item),
                )?;
                crate::preflight::verify(&config, draft.mode, job.scenario)?;
                Ok(config)
            })
            .collect::<Result<Vec<_>>>()?;
        if draft.release {
            draft.independent_review(&configs)?;
        }
        Ok(configs)
    }
    pub fn decide_release(
        &mut self,
        paths: &crate::paths::Paths,
        task: Id,
        candidate: String,
        approved: bool,
        at: u64,
    ) -> Result<()> {
        let record = self.state.tasks.get(&task).context("Task not found")?;
        ensure!(
            self.state.awaiting_release(record),
            "This task is not waiting for a release decision"
        );
        ensure!(
            candidate == self.state.candidate(record)?,
            "The candidate changed. Review it again."
        );
        if approved {
            for w in self.state.members(record) {
                self.state.check_inputs(w)?;
            }
            let pending = self.state.unverified_results(record);
            ensure!(
                pending.is_empty(),
                "Results {pending:?} need a current independent check before approval."
            );
        }
        if approved && let Some(combined) = &record.combined {
            let missing = self.state.missing_reviews(record);
            ensure!(
                missing.is_empty(),
                "No recorded combined revision for checks {missing:?}. Reject this result and run a new task."
            );
            let tree = crate::workspace::tree(paths, task, None);
            crate::worktree::verify_combined(&combined.repository.root, &tree, &combined.tip)?;
        }
        let decision = Decision {
            candidate,
            combined_commit: record.combined.as_ref().map(|c| c.tip.clone()),
            approved,
            at,
        };
        self.record(at, Change::Release(task, decision))
    }
    pub fn submit(&mut self, c: &Coordinator, draft: Draft, now: u64) -> Result<Id> {
        self.submit_checked(c, draft, now, None, Default::default())
    }
    pub(crate) fn submit_checked(
        &mut self,
        c: &Coordinator,
        draft: Draft,
        now: u64,
        expected: Option<&[Resolved]>,
        pins: crate::providers::Pins,
    ) -> Result<Id> {
        ensure!(
            draft.saved_version.is_none() || expected.is_some(),
            "Saved drafts require a fresh review"
        );
        let configs = self.resolve(c, &draft, &pins.installations())?;
        if let Some(external) = configs
            .iter()
            .find(|r| !r.can().simulated && !(expected.is_some() && pins.covers(&r.adapter)))
        {
            bail!(
                "Review the prompt and resolved context before sending to {}",
                crate::providers::label(&external.adapter)
            );
        }
        ensure!(
            expected.is_none_or(|previous| previous == configs),
            "Worker settings or reference files changed. Review the task again."
        );
        ensure!(
            expected.is_some()
                || !draft.edits()
                || self.state.project(draft.project)?.check.is_none(),
            "Review the merge command before starting this task"
        );
        ensure!(
            draft.repository.is_some() || !draft.edits(),
            "File edits need a Git repository with a commit"
        );
        let sources = crate::proposal::sources(&self.state, &draft)?;
        let id = self.state.revision + 1;
        let limit = self.state.project(draft.project)?.autonomy;
        let autonomy = crate::autonomy::effective(limit, &draft).map(Some)?;
        let mut members = vec![];
        let names: Vec<_> = configs.iter().map(|r| r.name.clone()).collect();
        let criteria = draft.assigned(id * 100);
        let sections: Vec<_> = (0..draft.work.len())
            .map(|item| draft.criteria_for(item))
            .collect();
        for (i, (config, job)) in configs.into_iter().zip(draft.work).enumerate() {
            // Each launch event owns a disjoint range of instance identifiers.
            let worker = id * 100 + i as u64;
            let delegated = if job.after.is_empty() {
                "It waits for no other work".to_owned()
            } else {
                let names: Vec<_> = job
                    .after
                    .iter()
                    .map(|item| format!("{} #{}", names[*item], id * 100 + *item as Id))
                    .collect();
                format!("It needs the results of {}", names.join(", "))
            };
            let reason = match sources[i] {
                Some(source) => Reason::new(
                    Author::Plan,
                    format!(
                        "Plan #{} · Item {} proposed by worker #{}. {delegated}",
                        source.plan, source.item, source.worker
                    ),
                ),
                None => Reason::new(Author::User, delegated),
            };
            members.push(Worker {
                criteria: sections[i].clone(),
                delegated: Some(reason),
                scenario: job.scenario,
                scope: job.scope,
                after: job
                    .after
                    .iter()
                    .map(|item| id * 100 + *item as Id)
                    .collect(),
                ..Worker::queued(worker, id, draft.project, config, job.assignment, now)
            });
        }
        let project = self.state.project(draft.project)?;
        let task = Task {
            saved_version: draft.saved_version,
            attempt_limit: draft.attempt_limit,
            token_budget: draft.token_budget,
            autonomy,
            workflow: draft.workflow.as_ref().map(|stamp| stamp.id().into()),
            attempts: 0,
            updates: vec![],
            criteria,
            verdicts: vec![],
            mock_reply_timeout_seconds: project.mock_reply_timeout_seconds,
            plan_replacement: None,
            codex_cli: pins.codex,
            provider_clis: pins.providers,
            memory: draft.memory.unwrap_or_default(),
            history: project.history.clone(),
            history_commit: project.history_commit,
            history_saved: false,
            release: draft.release,
            decision: None,
            attachments: draft.attachments,
            combined: draft.repository.map(|repository| Combined {
                merging: None,
                tip: repository.base.clone(),
                repository,
                check: project.check.clone(),
                base_check: BaseCheck::default(),
                place: Place::Open,
            }),
            roles: if draft.mode == RunMode::Plan {
                project.enabled_roles(c)
            } else {
                vec![]
            },
            mode: draft.mode,
            id,
            project: draft.project,
            project_name: project.name.clone(),
            description: draft.description,
            workers: members.iter().map(|w| w.id).collect(),
            created: now,
        };
        self.record(now, Change::Created(task, members))?;
        self.schedule(now)?;
        Ok(id)
    }
    pub fn transition(
        &mut self,
        id: Id,
        now: u64,
        status: Status,
        message: &str,
        request: Option<Request>,
    ) -> Result<()> {
        self.transition_because(id, now, status, message, request, None)
    }
    pub(crate) fn transition_because(
        &mut self,
        id: Id,
        now: u64,
        status: Status,
        message: &str,
        request: Option<Request>,
        reason: Option<Reason>,
    ) -> Result<()> {
        let previous = self.state.worker(id)?;
        ensure!(
            matches!(status, Status::WaitingApproval | Status::WaitingInput) == request.is_some(),
            "Missing or unexpected request"
        );
        let progress = Progress {
            response: None,
            reason,
            status,
            message: message.into(),
            since: now,
            step: previous.progress.step + 1,
            request,
            acknowledged: false,
        };
        self.record(now, Change::Progress(id, progress))
    }
    pub fn acknowledge(&mut self, id: Id, now: u64) -> Result<()> {
        let worker = self.state.worker(id)?;
        let mut progress = worker.progress.clone();
        ensure!(
            worker.result_status() == Status::Failed
                && !progress.acknowledged
                && worker.replaced_by.is_none(),
            "No outstanding failure"
        );
        progress.acknowledged = true;
        progress.response = None;
        progress.reason = None;
        self.record(now, Change::Progress(id, progress))
    }
    /// Gives failed work to another role. Its instructions, references, scope
    /// and place in the order stay the same.
    pub fn reassign(&mut self, c: &Coordinator, id: Id, role: &str, now: u64) -> Result<()> {
        let w = self.state.worker(id)?;
        ensure!(self.state.can_retry(w), "This attempt cannot be retried");
        ensure!(w.config.role != role, "This role already had the work");
        let mut assignment = w
            .assignment
            .clone()
            .context("This older task does not allow another role")?;
        assignment.role = role.into();
        // The new role brings its own agent and model.
        assignment.agent = None;
        assignment.model = None;
        let task = &self.state.tasks[&w.task];
        let mut config = self.state.project(w.project)?.resolve(c, &assignment)?;
        config.include_task(&task.memory, &w.criteria)?;
        let mode = task.mode;
        crate::preflight::verify(&config, mode, w.scenario)?;
        // The user reviewed these permissions, and release rules rely on them.
        ensure!(
            config.writes == w.config.writes,
            "{} has a different write policy. Start a new task to review it",
            config.name
        );
        let why = format!(
            "You chose {} after the earlier attempt ended as {}",
            config.name,
            w.status().label().to_lowercase()
        );
        let reason = Reason::new(Author::User, why);
        self.record(now, Change::Reassigned(id, assignment, config, reason))?;
        self.schedule(now)
    }
    pub fn retry(&mut self, id: Id, now: u64) -> Result<()> {
        let w = self.state.worker(id)?;
        let blocked = w.workspace.as_ref().and_then(|w| w.blocked.as_ref());
        let why = match blocked {
            _ if self.state.can_recheck(w) => {
                "The earlier check covered a different combined revision".into()
            }
            _ if w.needs_consent() => {
                "The earlier work changed files outside its write scope".into()
            }
            Some(blocked) => format!("The earlier work could not be combined. {blocked}"),
            None => format!(
                "The earlier attempt ended as {}",
                w.status().label().to_lowercase()
            ),
        };
        self.record(now, Change::Retried(id, Reason::new(Author::User, why)))?;
        self.schedule(now)
    }
    /// Called only after the CLI has confirmed an exhausted quota and exited.
    /// Leave unrelated profiles eligible, even at a project limit of one.
    pub(crate) fn block_quota(&mut self, id: Id, now: u64) -> Result<()> {
        let account = &self.state.worker(id)?.config.account;
        let queued: Vec<_> = self
            .state
            .workers
            .values()
            .filter(|w| {
                w.config.can().quota && w.status() == Status::Queued && &w.config.account == account
            })
            .map(|w| w.id)
            .collect();
        for target in std::iter::once(id).chain(queued) {
            let text = if id == target {
                "Codex reported no remaining credit or quota. The process stopped. Review another account or cancel."
            } else {
                "This account ran out of quota before dispatch. No prompt was sent. Review another account or cancel."
            };
            let request = Request {
                id: self.state.revision + 1,
                kind: Kind::Quota,
                message: text.into(),
                options: Vec::new(),
                created: now,
                expires: None,
                effects: None,
            };
            self.transition_because(
                target,
                now,
                Status::WaitingInput,
                text,
                Some(request),
                Some(Reason::new(
                    Author::Rule,
                    "The selected account has no available quota",
                )),
            )?;
        }
        Ok(())
    }
    pub fn schedule(&mut self, now: u64) -> Result<()> {
        self.report_simulated(now)?;
        self.correct(now)?;
        let waiting: Vec<_> = self
            .state
            .workers
            .values()
            .filter(|w| w.status() == Status::Queued && w.config.can().runs)
            .map(|w| (w.id, w.project))
            .collect();
        for (id, project) in waiting {
            self.isolated(id, now, |e| e.admit(id, project, now))?;
        }
        Ok(())
    }
    /// Start one queued worker, or record why it still waits.
    fn admit(&mut self, id: Id, project: Id, now: u64) -> Result<()> {
        let w = &self.state.workers[&id];
        let dependencies = self.state.waits_for(w);
        let why = if self.state.repeated_failure(w).is_some() {
            Some("The project check failed twice in the same way. Change the instructions, resume or cancel".into())
        } else if w.hold.is_some() {
            Some("You paused it".into())
        } else if let Some(blocker) = self.state.blocker(w) {
            Some(format!(
                "{} #{} stopped before its result was ready. Retry it or cancel this item",
                blocker.config.name, blocker.id
            ))
        } else if !dependencies.is_empty() {
            let names = dependencies
                .iter()
                .map(|w| format!("{} #{}", w.config.name, w.id))
                .collect::<Vec<_>>()
                .join(", ");
            Some(format!("Waiting for the results of {names}"))
        } else if let Err(error) = self.state.inputs(w) {
            Some(error.to_string())
        } else if let Some(file) = self.state.missing_input(w) {
            Some(format!(
                "Earlier work finished without creating {file}. Retry the item that should create it or cancel this one"
            ))
        } else if let Some(wait) = self.state.resource_wait(w.exclusive()) {
            Some(wait)
        } else if self.state.unapproved(w) {
            Some("Approve the start of this item to continue".into())
        } else if self.state.tasks[&w.task].at_limit() {
            Some("Attempt limit reached. Approve another attempt in the task to continue".into())
        } else if let Err(short) = self.state.reservation(w) {
            Some(short.reason())
        } else {
            self.state.capacity(project)?.wait_reason()
        };
        if let Some(why) = why {
            if w.progress.reason.as_ref().is_none_or(|r| r.text != why) {
                self.record(now, Change::Waiting(id, Reason::new(Author::Rule, why)))?;
            }
            return Ok(());
        }
        if let Ok(Some(tokens)) = self.state.reservation(w) {
            self.record(now, Change::TokensReserved(id, tokens))?;
        }
        let w = &self.state.workers[&id];
        if w.scenario.edits() {
            // Save where the worktree starts before anything is created.
            let combined = self.state.tasks[&w.task].combined.as_ref();
            let workspace = Workspace {
                base: match &w.checkpoint {
                    Some(point) => point.base.clone(),
                    None => combined.context("Missing repository")?.tip.clone(),
                },
                head: None,
                files: vec![],
                merged: false,
                unexpected: vec![],
                accepted: false,
                blocked: None,
                place: Place::Open,
            };
            self.record(now, Change::Workspace(id, workspace))?;
        }
        let w = &self.state.workers[&id];
        let message = if w.scenario.edits() {
            "Creating its worktree".to_owned()
        } else if w.config.can().simulated {
            "Starting simulation".to_owned()
        } else {
            let name = crate::providers::label(&w.config.adapter);
            format!("Checking {name} CLI and login")
        };
        let received = self.state.handoffs(w);
        let why = if !received.is_empty() {
            let names: Vec<_> = received
                .iter()
                .map(|w| format!("{} #{}", w.config.name, w.id))
                .collect();
            format!("The results of {} are available", names.join(", "))
        } else if w.progress.reason.is_some() {
            "A slot became free".into()
        } else {
            "It waits for no other work and a slot is free".into()
        };
        let why = if w.exclusive().is_empty() {
            why
        } else {
            format!("{why}. Reserved {}", w.exclusive().join(", "))
        };
        let mut reason = Reason::new(Author::Rule, why);
        reason.received_from = received.iter().map(|source| source.id).collect();
        reason.review_commit = self.state.review_tip(w).map(str::to_owned);
        self.transition_because(id, now, Status::Starting, &message, None, Some(reason))?;
        Ok(())
    }
}
