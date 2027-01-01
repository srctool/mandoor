//! The runtime is the single writer. A transaction publishes events only after durable storage.
use crate::{
    attachments::{Attachment, MAX_COUNT},
    config::*,
    worktree::Repository,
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
}
#[derive(PartialEq, Eq, Clone, Debug, Serialize, Deserialize, Default)]
pub struct Work {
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
        self.work.iter().any(|w| w.scenario == Scenario::Edit)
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
        for (i, job) in self.work.iter().enumerate() {
            crate::worktree::check_scope(&job.scope)
                .with_context(|| format!("Write scope of worker {}", i + 1))?;
        }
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
    Unknown,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Request {
    pub id: Id,
    pub kind: Kind,
    pub message: String,
    pub options: Vec<String>,
    pub created: u64,
    pub expires: Option<u64>,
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
impl Request {
    pub fn validate(&self, answer: &Answer, now: u64) -> Result<()> {
        ensure!(self.expires.is_none_or(|at| now < at), "Request expired");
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
    pub source: Author,
    pub text: String,
}
impl Reason {
    pub fn new(source: Author, text: impl Into<String>) -> Self {
        Self {
            source,
            text: text.into(),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Progress {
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
    /// The last good revision.
    pub tip: String,
    /// The reviewed command that must pass after each merge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<String>,
    #[serde(default)]
    pub place: Place,
}
impl Workspace {
    fn needs_consent(&self) -> bool {
        !self.unexpected.is_empty() && !self.accepted && !self.merged
    }
}
fn commit_id(id: &str) -> bool {
    id.len() >= 40 && id.bytes().all(|b| b.is_ascii_hexdigit())
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Worker {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<Workspace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_usage: Option<TokenUsage>,
    #[serde(default)]
    pub backend_session: Option<String>,
    #[serde(default)]
    pub backend_pid: Option<u32>,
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
    pub progress: Progress,
}
fn first_stage(stage: &u8) -> bool {
    *stage == 0
}
impl Worker {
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
        match self.config.adapter.as_str() {
            MOCK => !self.status().terminal(),
            CODEX => matches!(
                self.status(),
                Status::Queued | Status::Starting | Status::Running
            ),
            _ => false,
        }
    }
    pub fn status(&self) -> Status {
        self.progress.status
    }
    pub fn visible(&self) -> bool {
        !self.status().terminal()
            || (self.status() == Status::Failed && !self.progress.acknowledged)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Task {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_cli: Option<crate::codex::Binary>,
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
    #[serde(default)]
    pub mode: RunMode,
    pub id: Id,
    pub project: Id,
    pub project_name: String,
    pub description: String,
    pub workers: Vec<Id>,
    pub created: u64,
}
/// The user's answer for one exact candidate. It publishes nothing.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Decision {
    pub candidate: String,
    pub approved: bool,
    pub at: u64,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ApprovalKey {
    pub worker: Id,
    pub session: Id,
    pub request: Id,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Change {
    Project(Project),
    Remove(Id),
    Created(Task, Vec<Worker>),
    Progress(Id, Progress),
    CodexDispatch(Id, u32),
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
    Workspace(Id, Workspace),
    /// This worker's commits are part of the combined branch's new tip.
    Combined(Id, String),
    CombinedPlace(Id, Place),
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    pub id: Id,
    pub at: u64,
    pub change: Change,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct State {
    pub revision: Id,
    pub projects: BTreeMap<Id, Project>,
    pub tasks: BTreeMap<Id, Task>,
    pub workers: BTreeMap<Id, Worker>,
    #[serde(default)]
    pub unconfirmed: BTreeMap<Id, ApprovalKey>,
}
impl State {
    pub fn idle(&self) -> bool {
        self.workers.values().all(|w| w.status().terminal())
            && crate::workspace::jobs(self).is_empty()
    }
    pub fn can_resume(&self, worker: &Worker) -> bool {
        worker.config.adapter == MOCK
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
    fn members<'a>(&'a self, task: &'a Task) -> impl Iterator<Item = &'a Worker> {
        task.workers
            .iter()
            .filter_map(|id| self.workers.get(id))
            .filter(|w| w.replaced_by.is_none())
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
    /// Results that a worker builds on.
    pub fn handoffs(&self, worker: &Worker) -> Vec<&Worker> {
        let mut found = self.after(worker);
        found.retain(|w| w.done());
        found
    }
    /// Unfinished work that keeps this worker from starting.
    pub fn waits_for(&self, worker: &Worker) -> Vec<&Worker> {
        let mut found = self.after(worker);
        found.retain(|w| !w.done());
        found
    }
    /// Queued behind work that ended without completing. Only a new attempt
    /// can release it.
    pub fn held(&self, worker: &Worker) -> bool {
        worker.status() == Status::Queued
            && self
                .waits_for(worker)
                .iter()
                .any(|w| w.stuck() || self.held(w))
    }
    pub fn can_retry(&self, worker: &Worker) -> bool {
        (worker.stuck() || worker.needs_consent())
            && worker.replaced_by.is_none()
            && worker.config.adapter == MOCK
            && self.projects.contains_key(&worker.project)
            && self.tasks.get(&worker.task).is_some_and(|task| {
                task.mode == RunMode::Task && task.decision.is_none() && task.workers.len() < 100
            })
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
        let bytes = serde_json::to_vec(&(
            task.id,
            task.project,
            &task.description,
            &task.attachments,
            &task.combined.as_ref().map(|c| &c.tip),
            evidence,
        ))?;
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
            slots += usize::from(w.status().occupied());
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
        self.workers
            .values()
            .filter(|w| w.status().occupied())
            .count()
    }
    pub fn matches(&self, task: &Task, filter: Status) -> bool {
        let members = || self.members(task).map(Worker::status);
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
            Running => has(Running) && !has(WaitingApproval) && !has(WaitingInput),
            Failed => ended() && failed(),
            WaitingApproval => {
                has(WaitingApproval)
                    || self.awaiting_release(task)
                    || self.members(task).any(Worker::needs_consent)
            }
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
                    self.projects.contains_key(id) && self.usage(*id) == (0, 0),
                    "Invalid project removal"
                );
                self.projects.remove(id);
            }
            Change::Created(task, workers) => {
                ensure!(
                    task.id == event.id
                        && !task.history_saved
                        && task.decision.is_none()
                        && task.attachments.len() <= MAX_COUNT
                        && task.combined.as_ref().is_none_or(|c| {
                            commit_id(&c.tip)
                                && c.tip == c.repository.base
                                && c.place == Place::Open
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
                    if w.config.adapter == CODEX {
                        crate::codex::validate(&w.config, task.mode, w.scenario)?;
                    }
                    ensure!(
                        w.task == task.id
                            && w.project == task.project
                            && w.replaced_by.is_none()
                            && w.workspace.is_none()
                            && (w.scenario != Scenario::Edit
                                || (task.combined.is_some()
                                    && task.mode == RunMode::Task
                                    && w.config.adapter == MOCK
                                    && w.config.writes == Policy::Allow))
                            && (levels[index] == 0 || task.mode == RunMode::Task)
                            && (w.stage > 0 || w.after.len() == order[index].len())
                            && (!task.mode.read_only()
                                || (w.config.writes == Policy::Deny
                                    && matches!(w.config.adapter.as_str(), MOCK | CODEX)))
                            && w.id == task.id * 100 + index as Id
                            && w.session == w.id
                            && w.backend_session.is_none()
                            && w.backend_pid.is_none()
                            && w.token_usage.is_none()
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
            Change::Progress(id, p) => {
                let w = self.workers.get(id).context("Orphan worker event")?;
                ensure!(w.replaced_by.is_none(), "A newer attempt exists");
                ensure!(
                    p.status != Status::Starting || self.waits_for(w).is_empty(),
                    "Earlier work has not completed"
                );
                let w = self.workers.get_mut(id).context("Orphan worker event")?;
                ensure!(
                    !self.unconfirmed.contains_key(id) || p.status == Status::Cancelled,
                    "Approval outcome unknown. Cannot retry."
                );
                let ack = w.status() == Status::Failed
                    && !w.progress.acknowledged
                    && p.status == Status::Failed
                    && p.acknowledged;
                ensure!(
                    (w.status().accepts(p.status)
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
                                    _ => p.status == Status::WaitingInput,
                                },
                        None => !matches!(p.status, Status::WaitingApproval | Status::WaitingInput),
                    },
                    "Invalid pending request"
                );
                self.unconfirmed.remove(id);
                w.progress = p.clone();
            }
            Change::CodexDispatch(id, pid) => {
                let w = self.workers.get_mut(id).context("Missing worker")?;
                ensure!(
                    w.config.adapter == CODEX
                        && w.status() == Status::Starting
                        && w.backend_pid.is_none()
                        && *pid > 1,
                    "Invalid Codex dispatch"
                );
                w.backend_pid = Some(*pid);
                w.progress.message = "Prompt delivery authorized. Waiting for Codex.".into();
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
                    w.config.adapter == CODEX
                        && w.status() == Status::Running
                        && w.backend_session.is_none(),
                    "Invalid Codex session"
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
                        && w.config.adapter == MOCK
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
            Change::Retried(id, reason) | Change::Reassigned(id, _, _, reason) => {
                let old = self.workers.get(id).context("Missing worker")?;
                ensure!(self.can_retry(old), "This attempt cannot be retried");
                let task = old.task;
                let next = task * 100 + self.tasks[&task].workers.len() as Id;
                let worker = Worker {
                    id: next,
                    session: next,
                    backend_session: None,
                    backend_pid: None,
                    token_usage: None,
                    // The mock always repeats a scenario, so a retry would fail
                    // again. Simulate a temporary problem that has passed.
                    scenario: if old.scenario == Scenario::Edit {
                        Scenario::Edit
                    } else {
                        Scenario::Complete
                    },
                    // Starts again from the newest combined revision.
                    workspace: None,
                    delegated: Some(reason.clone()),
                    config: match &event.change {
                        Change::Reassigned(_, _, config, _) => config.clone(),
                        _ => old.config.clone(),
                    },
                    assignment: match &event.change {
                        Change::Reassigned(_, assignment, ..) => Some(assignment.clone()),
                        _ => old.assignment.clone(),
                    },
                    progress: Progress {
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
                old.replaced_by = Some(next);
                old.progress.acknowledged = true;
                self.workers.insert(next, worker);
                let task = self.tasks.get_mut(&task).context("Missing task")?;
                task.workers.push(next);
                // The next result gets its own summary.
                task.history_saved = false;
            }
            Change::Workspace(id, next) => {
                let w = self.workers.get_mut(id).context("Missing worker")?;
                let task = self.tasks.get(&w.task).context("Missing task")?;
                ensure!(
                    w.scenario == Scenario::Edit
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
                            && (now.blocked == next.blocked || w.merging())
                            && (now.place == next.place
                                || (w.status().terminal()
                                    && !w.merging()
                                    && !w.needs_consent()
                                    && now.place != Place::Removed))
                    }
                };
                ensure!(valid, "This worktree cannot change now");
                w.workspace = Some(next.clone());
            }
            Change::Combined(id, tip) => {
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
            Change::Release(id, decision) => {
                let task = self.tasks.get(id).context("Task not found")?;
                ensure!(
                    self.awaiting_release(task),
                    "This task is not waiting for a release decision"
                );
                // The engine compares the candidate before recording it. Replay
                // keeps the recorded ID so later formats can still load it.
                ensure!(
                    decision.at == event.at && decision.candidate.len() == 64,
                    "Invalid release record"
                );
                self.tasks.get_mut(id).context("Task not found")?.decision = Some(decision.clone());
            }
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
    pub(crate) storage_failed: bool,
}
impl Engine {
    pub fn record(&mut self, at: u64, change: Change) -> Result<()> {
        let e = Event {
            id: self.state.revision + 1,
            at,
            change,
        };
        self.state.apply(&e)?;
        self.journal.events.push(e);
        Ok(())
    }
    pub fn save_project(&mut self, mut p: Project, now: u64) -> Result<Id> {
        p.validate()?;
        if p.id == 0 {
            p.id = self.state.revision + 1
        } else if self.state.project(p.id)?.root != p.root {
            ensure!(
                self.state.usage(p.id) == (0, 0),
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
            self.state.usage(id) == (0, 0),
            "Finish or cancel active tasks before removal"
        );
        self.record(now, Change::Remove(id))
    }
    pub fn preview(&self, c: &Coordinator, draft: &Draft) -> Result<Vec<Resolved>> {
        let p = self.state.project(draft.project)?;
        draft.validate()?;
        let configs = draft
            .work
            .iter()
            .map(|job| {
                let config = draft.mode.restrict(p.resolve(c, &job.assignment)?);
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
        let decision = Decision {
            candidate,
            approved,
            at,
        };
        self.record(at, Change::Release(task, decision))
    }
    pub fn submit(&mut self, c: &Coordinator, draft: Draft, now: u64) -> Result<Id> {
        self.submit_checked(c, draft, now, None, None)
    }
    pub(crate) fn submit_checked(
        &mut self,
        c: &Coordinator,
        draft: Draft,
        now: u64,
        expected: Option<&[Resolved]>,
        codex_cli: Option<crate::codex::Binary>,
    ) -> Result<Id> {
        let configs = self.preview(c, &draft)?;
        ensure!(
            (expected.is_some() && codex_cli.is_some())
                || !configs.iter().any(|r| r.adapter == CODEX),
            "Review the prompt and resolved context before sending to Codex"
        );
        ensure!(
            expected.is_none_or(|previous| previous == configs),
            "Worker settings or reference files changed. Review the task again."
        );
        ensure!(
            draft.repository.is_some() || !draft.edits(),
            "File edits need a Git repository with a commit"
        );
        let id = self.state.revision + 1;
        let mut members = vec![];
        let names: Vec<_> = configs.iter().map(|r| r.name.clone()).collect();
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
            members.push(Worker {
                workspace: None,
                delegated: Some(Reason::new(Author::User, delegated)),
                token_usage: None,
                backend_session: None,
                backend_pid: None,
                id: worker,
                project: draft.project,
                task: id,
                session: worker,
                config,
                assignment: Some(job.assignment),
                scenario: job.scenario,
                scope: job.scope,
                after: job
                    .after
                    .iter()
                    .map(|item| id * 100 + *item as Id)
                    .collect(),
                stage: 0,
                replaced_by: None,
                progress: Progress {
                    reason: None,
                    status: Status::Queued,
                    request: None,
                    message: "Waiting for capacity".into(),
                    since: now,
                    acknowledged: false,
                    step: 0,
                },
            });
        }
        let project = self.state.project(draft.project)?;
        let task = Task {
            codex_cli,
            history: project.history.clone(),
            history_commit: project.history_commit,
            history_saved: false,
            release: draft.release,
            decision: None,
            attachments: draft.attachments,
            combined: draft.repository.map(|repository| Combined {
                tip: repository.base.clone(),
                repository,
                check: project.check.clone(),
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
        let mut progress = self.state.worker(id)?.progress.clone();
        ensure!(
            progress.status == Status::Failed && !progress.acknowledged,
            "No outstanding failure"
        );
        progress.acknowledged = true;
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
        let config = self.state.project(w.project)?.resolve(c, &assignment)?;
        let mode = self.state.tasks[&w.task].mode;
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
    pub fn schedule(&mut self, now: u64) -> Result<()> {
        let waiting: Vec<_> = self
            .state
            .workers
            .values()
            .filter(|w| {
                w.status() == Status::Queued
                    && matches!(w.config.adapter.as_str(), MOCK | CODEX)
                    && self.state.waits_for(w).is_empty()
            })
            .map(|w| (w.id, w.project))
            .collect();
        let mut occupied = self.state.occupied();
        for (id, project) in waiting {
            if occupied >= GLOBAL_LIMIT as usize {
                break;
            }
            if self.state.usage(project).0 >= self.state.project(project)?.limit() as usize {
                continue;
            }
            let w = &self.state.workers[&id];
            if w.scenario == Scenario::Edit {
                // Save where the worktree starts before anything is created.
                let combined = self.state.tasks[&w.task].combined.as_ref();
                let workspace = Workspace {
                    base: combined.context("Missing repository")?.tip.clone(),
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
            let message = if w.scenario == Scenario::Edit {
                "Creating its worktree"
            } else if w.config.adapter == CODEX {
                "Checking Codex CLI and login"
            } else {
                "Starting simulation"
            };
            let received: Vec<_> = self
                .state
                .handoffs(w)
                .iter()
                .map(|w| format!("{} #{}", w.config.name, w.id))
                .collect();
            let why = if !received.is_empty() {
                format!("The results of {} are available", received.join(", "))
            } else if now.saturating_sub(w.progress.since) < 1000 {
                "It waits for no other work and a slot is free".into()
            } else {
                "A slot became free".into()
            };
            self.transition_because(
                id,
                now,
                Status::Starting,
                message,
                None,
                Some(Reason::new(Author::Rule, why)),
            )?;
            occupied += 1;
        }
        Ok(())
    }
}
