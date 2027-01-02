//! Turns the journal into an account of one task that reads without the raw
//! log. It only reports what was recorded and never fills in a missing reason.
use crate::{base_check::BaseChange, engine::*};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Delegation,
    Decision,
    Problem,
    Progress,
}
impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Delegation => "Delegation",
            Self::Decision => "Decision",
            Self::Problem => "Problem",
            Self::Progress => "Progress",
        }
    }
}
/// Historical targets are read from the original event. Neither a newer
/// request nor the current tip of the combined branch can stand in for it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    Request(Request),
    Revision(String),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// The journal event. Several entries can share one launch event.
    pub event: Id,
    pub at: u64,
    pub worker: Option<Id>,
    /// A replacement points back to its immediate predecessor. It does not
    /// imply that the failed attempt supplied any usable results.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
    pub kind: Kind,
    pub text: String,
    pub reason: Option<Reason>,
    /// Identifiers that only matter after expanding the entry.
    pub detail: Option<String>,
    /// Housekeeping that can still happen after the task has its outcome.
    #[serde(default)]
    pub housekeeping: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    Waiting,
    Working,
    NeedsYou,
}
impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Waiting => "Waiting",
            Self::Working => "Working",
            Self::NeedsYou => "Waiting for you",
        }
    }
    fn of(status: Status) -> Option<Self> {
        use Status::*;
        match status {
            Queued | RateLimited | Retrying => Some(Self::Waiting),
            Starting | Running | Stopping => Some(Self::Working),
            WaitingInput | WaitingApproval | Interrupted => Some(Self::NeedsYou),
            Completed | Failed | Cancelled => None,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub phase: Phase,
    pub from: u64,
    /// Missing while this phase continues.
    pub to: Option<u64>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bar {
    pub worker: Id,
    pub name: String,
    pub spans: Vec<Span>,
}
impl Bar {
    /// Sum in milliseconds before rounding, including work after a pause.
    pub fn phase_times(&self, end: u64) -> [u64; 3] {
        let mut times = [0; 3];
        for span in &self.spans {
            times[span.phase as usize] += span.to.unwrap_or(end).saturating_sub(span.from);
        }
        times
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timeline {
    pub task: Id,
    pub revision: Id,
    pub entries: Vec<Entry>,
    pub bars: Vec<Bar>,
    /// Latest recorded outcome of each request. The request and every
    /// intermediate decision stay intact in the event list.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub receipts: BTreeMap<Id, Receipt>,
}
impl Timeline {
    /// Actions the user allowed, by worker and in the worker's own words. They
    /// may have run, so stopping the worker cannot take them back.
    pub fn approved(&self) -> Vec<(Id, &str)> {
        let allowed = |outcome| {
            matches!(
                outcome,
                Outcome::ApprovalRecorded
                    | Outcome::ApprovalConfirmed
                    | Outcome::Reply(ReplyResult::Confirmed)
            )
        };
        let receipts = self.receipts.iter().filter(|(_, r)| allowed(r.outcome));
        receipts
            .filter_map(|(id, _)| self.entries.iter().find(|e| e.event == *id))
            .filter_map(|e| Some((e.worker?, e.reason.as_ref()?.text.as_str())))
            .collect()
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub event: Id,
    pub at: u64,
    pub outcome: Outcome,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    Reply(ReplyResult),
    ApprovalRecorded,
    ApprovalConfirmed,
    AccountSwitched,
    ReviewInvalidated,
    Cancelled,
    Closed,
}
impl Outcome {
    pub fn label(self) -> &'static str {
        match self {
            Self::Reply(ReplyResult::Answered) => "Answer received by the simulated worker",
            Self::Reply(ReplyResult::Confirmed) => "Confirmation received by the simulated worker",
            Self::Reply(ReplyResult::Declined) => "Confirmation declined",
            Self::Reply(ReplyResult::Rejected) => "Approval rejected",
            Self::Reply(ReplyResult::Expired) => "Expired without a reply",
            Self::ApprovalRecorded => {
                "Approval recorded. Delivery unconfirmed. Automatic replay is blocked."
            }
            Self::ApprovalConfirmed => "Approval received by the simulated worker",
            Self::AccountSwitched => "Replaced after an account change",
            Self::ReviewInvalidated => {
                "Check closed because the combined revision could not be verified"
            }
            Self::Cancelled => "Worker cancelled",
            Self::Closed => "Closed without a recorded reply outcome",
        }
    }
}

/// Long provider output belongs in the worker's result, not in one row.
fn short(text: &str) -> String {
    let mut text = text.trim().replace('\n', " ");
    if text.chars().count() > 240 {
        text = text.chars().take(240).collect();
        text.push('…');
    }
    text
}
fn assignment(config: &crate::config::Resolved) -> String {
    format!(
        "Role {} · Agent {} · Model {}",
        config.role, config.agent, config.model
    )
}

struct Member {
    name: String,
    /// The program behind it, for display.
    provider: String,
    assignment: String,
    status: Status,
    blocked: bool,
    committed: bool,
    reviewing: bool,
    unexpected: bool,
    accepted: bool,
    place: Place,
    killed: bool,
}

/// One journal event in the timeline of a task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub event: Id,
    pub task: Id,
    pub at: u64,
    pub text: String,
}
/// Usually one task. An event can be missing from every timeline, for example
/// when it only saved a project.
pub fn find<'a>(events: &[Event], tasks: impl Iterator<Item = &'a Task>, event: Id) -> Vec<Found> {
    let Some(last) = events.iter().position(|e| e.id == event) else {
        return vec![];
    };
    let (events, at) = (&events[..=last], events[last].at);
    tasks
        .filter(|task| task.created <= at)
        .filter_map(|task| {
            let timeline = build(events, task.id);
            let entry = timeline.entries.iter().find(|e| e.event == event)?;
            Some(Found {
                event,
                task: task.id,
                at,
                text: entry.text.clone(),
            })
        })
        .collect()
}

pub fn build(events: &[Event], task: Id) -> Timeline {
    let mut entries = vec![];
    let mut bars: Vec<Bar> = vec![];
    let mut members: BTreeMap<Id, Member> = BTreeMap::new();
    let mut pending = BTreeMap::new();
    let mut receipts = BTreeMap::new();
    let mut count = 0;
    let member = |w: &Worker| Member {
        name: format!("{} #{}", w.config.name, w.id),
        provider: crate::providers::label(&w.config.adapter).into(),
        assignment: assignment(&w.config),
        status: w.status(),
        blocked: false,
        committed: false,
        reviewing: false,
        unexpected: false,
        accepted: false,
        place: Place::Open,
        killed: false,
    };
    for event in events {
        let at = event.at;
        let mut record = |id, outcome| {
            receipts.insert(
                id,
                Receipt {
                    event: event.id,
                    at,
                    outcome,
                },
            );
        };
        let housekeeping = match &event.change {
            Change::Progress(_, p) => p.acknowledged,
            Change::HistorySaved(_) | Change::CombinedPlace(..) => true,
            Change::Workspace(_, next) => next.place != Place::Open,
            _ => false,
        };
        let mut add = |worker, kind, text: String, reason, detail| {
            entries.push(Entry {
                event: event.id,
                replaces: match &event.change {
                    change if kind == Kind::Delegation => change.replacement().map(|(old, _)| *old),
                    _ => None,
                },
                target: match &event.change {
                    Change::Progress(_, p) => p.request.clone().map(Target::Request),
                    Change::Combined(id, tip) if worker == Some(*id) => {
                        Some(Target::Revision(tip.clone()))
                    }
                    _ => None,
                },
                at,
                worker,
                kind,
                text,
                reason,
                detail,
                housekeeping,
            });
        };
        let rule = |text: &str| Some(Reason::new(Author::Rule, text));
        let waiting = |worker, name: &str| Bar {
            worker,
            name: name.into(),
            spans: vec![Span {
                phase: Phase::Waiting,
                from: at,
                to: None,
            }],
        };
        match &event.change {
            Change::Created(created, workers) if created.id == task => {
                for w in workers {
                    let m = member(w);
                    add(
                        Some(w.id),
                        Kind::Delegation,
                        format!("{} delegated by you", m.name),
                        w.delegated.clone(),
                        Some(m.assignment.clone()),
                    );
                    bars.push(waiting(w.id, &m.name));
                    members.insert(w.id, m);
                }
                count = workers.len() as Id;
            }
            change
                if change
                    .replacement()
                    .is_some_and(|(old, _)| members.contains_key(old)) =>
            {
                let Some((old, reason)) = change.replacement() else {
                    continue;
                };
                let id = task * 100 + count;
                count += 1;
                let from = &members[old].name;
                // A retry can also replace an attempt waiting for scope consent.
                let continuation = matches!(change, Change::Continued(..));
                if !continuation {
                    mark(&mut bars, *old, Status::Cancelled, at);
                }
                if matches!(event.change, Change::AccountSwitched(..)) {
                    if let Some(request) = pending.remove(old) {
                        record(request, Outcome::AccountSwitched);
                    }
                    add(
                        Some(*old),
                        Kind::Decision,
                        format!("You changed the account for {from}"),
                        Some(reason.clone()),
                        None,
                    );
                }
                let role = match &event.change {
                    Change::Reassigned(_, _, config, _)
                    | Change::Restarted(_, _, config, _)
                    | Change::Returned(_, _, config, _) => config.name.as_str(),
                    _ => from
                        .rsplit_once(" #")
                        .map_or(from.as_str(), |(role, _)| role),
                };
                let m = Member {
                    name: format!("{role} #{id}"),
                    provider: members[old].provider.clone(),
                    assignment: match &event.change {
                        Change::Reassigned(_, _, config, _)
                        | Change::Restarted(_, _, config, _)
                        | Change::Returned(_, _, config, _) => assignment(config),
                        Change::HandedOff(offer, _) => assignment(&offer.config),
                        _ => members[old].assignment.clone(),
                    },
                    status: Status::Queued,
                    blocked: false,
                    committed: false,
                    reviewing: false,
                    unexpected: false,
                    accepted: false,
                    place: Place::Open,
                    killed: false,
                };
                add(
                    Some(id),
                    Kind::Delegation,
                    if continuation {
                        format!(
                            "{} continues from the completed answer of {from} in a fresh session",
                            m.name
                        )
                    } else {
                        let by = match change {
                            Change::Corrected(..) => "autonomy level 4",
                            _ => "you",
                        };
                        format!("{} delegated by {by} to replace {from}", m.name)
                    },
                    Some(reason.clone()),
                    Some(m.assignment.clone()),
                );
                bars.push(waiting(id, &m.name));
                members.insert(id, m);
            }
            Change::Waiting(id, reason) if members.contains_key(id) => add(
                Some(*id),
                Kind::Progress,
                format!("{} is waiting", members[id].name),
                Some(reason.clone()),
                None,
            ),
            Change::OffTrack(id, files) if members.contains_key(id) => add(
                Some(*id),
                Kind::Problem,
                format!("{} may be off track", members[id].name),
                rule(&format!(
                    "It changed files outside its write scope: {}",
                    files.join(", ")
                )),
                None,
            ),
            // The new text stays in the task. This list can be exported.
            Change::Replanned(review) if review.plan.task == task => {
                add(
                    None,
                    Kind::Decision,
                    format!(
                        "You changed the plan of the waiting work in {} place(s)",
                        review.differences.len()
                    ),
                    None,
                    None,
                );
                for id in &review.plan.drop {
                    mark(&mut bars, *id, Status::Cancelled, at);
                    if let Some(m) = members.get_mut(id) {
                        m.status = Status::Cancelled;
                        let text = format!("You removed {} from the plan", m.name);
                        add(Some(*id), Kind::Decision, text, None, None);
                    }
                }
                for item in review.items.iter().filter(|i| i.step.role.is_some()) {
                    let id = item.step.worker;
                    let (config, job) = (item.config.clone(), item.assignment.clone());
                    let m = member(&Worker::queued(id, task, 0, config, job, at));
                    add(
                        Some(id),
                        Kind::Delegation,
                        format!("{} delegated by you", m.name),
                        Some(Reason::new(Author::User, crate::replan::NEW)),
                        Some(m.assignment.clone()),
                    );
                    bars.push(waiting(id, &m.name));
                    members.insert(id, m);
                    count += 1;
                }
            }
            Change::Verdict(id, v) if *id == task => {
                let name = &members[&v.worker].name;
                let (kind, verb) = if v.passed {
                    (Kind::Progress, "found")
                } else {
                    (Kind::Problem, "rejected")
                };
                let text = format!("{name} {verb} result {}", v.criterion + 1)
                    + if v.passed { " to be met" } else { "" };
                let revision = v.revision.as_ref().map(|r| format!("Revision {:.12}", r));
                add(Some(v.worker), kind, text, None, revision);
            }
            Change::Pause(ids) | Change::Continue(ids) => {
                let verb = if matches!(event.change, Change::Pause(_)) {
                    "paused"
                } else {
                    "resumed"
                };
                for id in ids {
                    if let Some(m) = members.get(id) {
                        let text = format!("You {verb} {}", m.name);
                        add(Some(*id), Kind::Decision, text, None, None);
                    }
                }
            }
            Change::Paused(id) => {
                if let Some(m) = members.get(id) {
                    let text = format!("{} paused between two steps", m.name);
                    add(Some(*id), Kind::Progress, text, None, None);
                }
            }
            // The text stays in the task. This list can be exported.
            Change::Steered(id, update) if *id == task => {
                let names: Vec<_> = update
                    .deliveries
                    .iter()
                    .map(|d| format!("{} #{}", d.to.name, d.to.worker))
                    .collect();
                let what = if update.correction {
                    "a correction"
                } else {
                    "more context"
                };
                add(
                    None,
                    Kind::Decision,
                    format!("You sent {what} to {}", names.join(", ")),
                    None,
                    Some(format!("Update #{}", update.id)),
                );
            }
            Change::Delivered {
                task: id,
                update,
                worker,
                receipt,
            } if *id == task && *receipt != crate::steer::Receipt::Sent => {
                let name = &members[worker].name;
                let (kind, text) = match receipt {
                    crate::steer::Receipt::Acknowledged => {
                        (Kind::Progress, format!("{name} received update #{update}"))
                    }
                    crate::steer::Receipt::AttachmentUnavailable => (
                        Kind::Problem,
                        format!(
                            "Update #{update} did not reach {name}. An attachment was missing or changed."
                        ),
                    ),
                    crate::steer::Receipt::Failed => (
                        Kind::Problem,
                        format!("{name} ended before update #{update} arrived."),
                    ),
                    _ => (
                        Kind::Problem,
                        format!(
                            "Nobody knows whether {name} received update #{update}. It was not sent again"
                        ),
                    ),
                };
                add(Some(*worker), kind, text, None, None);
            }
            Change::KillReason(id, text) if *id == task => add(
                None,
                Kind::Decision,
                "You gave a reason for the kill".into(),
                Some(Reason::new(Author::User, text.clone())),
                None,
            ),
            Change::Kill(ids, reason) => {
                for id in ids {
                    let Some(m) = members.get_mut(id) else {
                        continue;
                    };
                    m.killed = true;
                    m.status = if m.status == Status::Queued {
                        Status::Cancelled
                    } else {
                        Status::Stopping
                    };
                    if let Some(request) = pending.remove(id) {
                        record(request, Outcome::Cancelled);
                    }
                    add(
                        Some(*id),
                        Kind::Decision,
                        format!("You killed {}", m.name),
                        Some(reason.clone()),
                        None,
                    );
                    mark(&mut bars, *id, m.status, at);
                }
            }
            Change::Progress(id, p) => {
                let Some(m) = members.get_mut(id) else {
                    continue;
                };
                let name = &m.name;
                let before = std::mem::replace(&mut m.status, p.status);
                if p.acknowledged {
                    add(
                        Some(*id),
                        Kind::Decision,
                        format!("You acknowledged the failure of {name}"),
                        None,
                        None,
                    );
                    continue;
                }
                if p.status == Status::Starting {
                    m.reviewing = p.reason.as_ref().is_some_and(|r| r.review_commit.is_some());
                }
                if let Some(id) = pending.remove(id) {
                    let outcome = match p.response {
                        Some(response) => Outcome::Reply(response.result),
                        None if p.status == Status::Cancelled => Outcome::Cancelled,
                        None if m.reviewing && p.status == Status::Failed => {
                            Outcome::ReviewInvalidated
                        }
                        None => Outcome::Closed,
                    };
                    record(id, outcome);
                }
                if let Some(request) = &p.request {
                    pending.insert(*id, request.id);
                }
                let reported = || Some(Reason::new(Author::Worker, short(&p.message)));
                let (kind, text, fallback) = match p.status {
                    Status::Starting => (Kind::Progress, format!("{name} started"), None),
                    // Already covered by the start.
                    Status::Running if before == Status::Starting => continue,
                    Status::Running
                        if matches!(before, Status::WaitingInput | Status::WaitingApproval) =>
                    {
                        (Kind::Decision, format!("{name} continued"), None)
                    }
                    Status::Running => (Kind::Progress, format!("{name} continued"), reported()),
                    Status::WaitingInput
                        if p.request
                            .as_ref()
                            .is_some_and(|r| r.kind == crate::engine::Kind::Quota) =>
                    {
                        (
                            Kind::Problem,
                            format!("{name} needs an account with available quota"),
                            None,
                        )
                    }
                    Status::WaitingInput => (
                        Kind::Decision,
                        format!("{name} needs your answer"),
                        reported(),
                    ),
                    Status::WaitingApproval => (
                        Kind::Decision,
                        format!("{name} asks for your approval"),
                        reported(),
                    ),
                    Status::RateLimited => (
                        Kind::Problem,
                        format!("{name} reached a rate limit"),
                        reported(),
                    ),
                    Status::Interrupted if m.killed => (
                        Kind::Problem,
                        format!("The kill of {name} is not confirmed"),
                        reported(),
                    ),
                    Status::Interrupted => {
                        (Kind::Problem, format!("{name} was interrupted"), reported())
                    }
                    Status::Completed if m.committed => (
                        Kind::Progress,
                        format!("{name} finished its own changes"),
                        if m.unexpected && !m.accepted {
                            rule("Waiting for your decision on changes outside the write scope")
                        } else {
                            rule("Waiting for the combined result")
                        },
                    ),
                    Status::Completed => (Kind::Progress, format!("{name} finished"), reported()),
                    Status::Failed => (Kind::Problem, format!("{name} failed"), reported()),
                    Status::Cancelled if m.killed => {
                        (Kind::Decision, format!("{name} has stopped"), reported())
                    }
                    Status::Cancelled => (Kind::Decision, format!("{name} was cancelled"), None),
                    Status::Stopping => (Kind::Decision, format!("{name} is stopping"), None),
                    Status::Queued | Status::Retrying => continue,
                };
                let detail = p
                    .reason
                    .as_ref()
                    .and_then(|r| r.review_commit.as_ref())
                    .map(|tip| {
                        let action = if p.status == Status::Starting {
                            "Assigned"
                        } else {
                            "Verified"
                        };
                        format!("{action} combined commit {tip}")
                    })
                    .or_else(|| {
                        p.response.map(|r| {
                            format!(
                                "Request #{} · {}",
                                r.request,
                                Outcome::Reply(r.result).label()
                            )
                        })
                    });
                add(Some(*id), kind, text, p.reason.clone().or(fallback), detail);
                let phase = if p.status == Status::Completed && m.committed {
                    if m.unexpected && !m.accepted {
                        Status::WaitingApproval
                    } else {
                        Status::Queued
                    }
                } else {
                    p.status
                };
                mark(&mut bars, *id, phase, at);
            }
            Change::ReviewSubmitted(id, _) if members.contains_key(id) => add(
                Some(*id),
                Kind::Progress,
                format!("{} submitted a check result", members[id].name),
                rule("Waiting for Git to verify the combined revision"),
                None,
            ),
            Change::CodexDispatch(id, pid, _) if members.contains_key(id) => add(
                Some(*id),
                Kind::Progress,
                format!(
                    "The prompt of {} was sent to {}",
                    members[id].name, members[id].provider
                ),
                None,
                Some(format!("Process {pid}")),
            ),
            Change::ApprovalIntent(key) if members.contains_key(&key.worker) => {
                pending.remove(&key.worker);
                record(key.request, Outcome::ApprovalRecorded);
                members.get_mut(&key.worker).unwrap().status = Status::Interrupted;
                add(
                    Some(key.worker),
                    Kind::Decision,
                    format!("You approved the request of {}", members[&key.worker].name),
                    None,
                    Some(format!(
                        "Request #{} · Approval recorded before delivery",
                        key.request
                    )),
                );
                mark(&mut bars, key.worker, Status::Interrupted, at);
            }
            Change::ApprovalConfirmed(key) if members.contains_key(&key.worker) => {
                record(key.request, Outcome::ApprovalConfirmed);
                let m = members.get_mut(&key.worker).unwrap();
                m.status = Status::Running;
                add(
                    Some(key.worker),
                    Kind::Decision,
                    format!("{} received approval for request #{}", m.name, key.request),
                    rule("The simulated worker confirmed receipt of this approval"),
                    None,
                );
                mark(&mut bars, key.worker, Status::Running, at);
            }
            Change::HistorySaved(id) if *id == task => add(
                None,
                Kind::Progress,
                "Summary saved to the history folder".into(),
                None,
                None,
            ),
            Change::AttemptApproved(id, limit) if *id == task => add(
                None,
                Kind::Decision,
                format!(
                    "You raised the task attempt limit from {limit} to {}",
                    limit + 1
                ),
                None,
                None,
            ),
            Change::BaseCheck(id, change) if *id == task => {
                let (kind, title, detail) = match change {
                    BaseChange::Requested => (
                        Kind::Decision,
                        "You asked to run the failed check on the base",
                        None,
                    ),
                    BaseChange::Stopped => {
                        (Kind::Decision, "The check on the base must stop", None)
                    }
                    BaseChange::Finished(run) => (
                        Kind::Progress,
                        "The check on the base ended",
                        Some(run.text()),
                    ),
                };
                add(None, kind, title.into(), None, detail)
            }
            Change::StartApproved(id) if members.contains_key(id) => add(
                Some(*id),
                Kind::Decision,
                format!("You approved the start of {}", members[id].name),
                None,
                None,
            ),
            Change::BudgetRaised(id, from, to) if *id == task => add(
                None,
                Kind::Decision,
                format!("You raised the token budget from {from} to {to}"),
                None,
                None,
            ),
            Change::Release(id, decision) if *id == task => add(
                None,
                Kind::Decision,
                format!(
                    "You {} the final result",
                    if decision.approved {
                        "approved"
                    } else {
                        "rejected"
                    }
                ),
                None,
                Some(match &decision.combined_commit {
                    Some(tip) => {
                        format!("Candidate {} · Combined commit {tip}", decision.candidate)
                    }
                    None => format!("Candidate {}", decision.candidate),
                }),
            ),
            Change::Workspace(id, next) => {
                let Some(m) = members.get_mut(id) else {
                    continue;
                };
                let name = &m.name;
                m.committed = next.head.is_some();
                if !next.unexpected.is_empty() && !m.unexpected {
                    m.unexpected = true;
                    add(
                        Some(*id),
                        Kind::Problem,
                        format!("{name} changed files outside its write scope"),
                        rule(&short(&next.unexpected.join(", "))),
                        None,
                    );
                }
                if next.accepted && !m.accepted {
                    m.accepted = true;
                    mark(&mut bars, *id, Status::Queued, at);
                    add(
                        Some(*id),
                        Kind::Decision,
                        format!("You accepted the extra changes of {name}"),
                        None,
                        None,
                    );
                }
                if let Some(blocked) = next.blocked.as_ref().filter(|_| !m.blocked) {
                    m.blocked = true;
                    mark(&mut bars, *id, Status::Failed, at);
                    add(
                        Some(*id),
                        Kind::Problem,
                        format!("The work of {name} could not be combined"),
                        rule(blocked),
                        next.head.as_ref().map(|head| format!("Commit {head}")),
                    );
                }
                if m.place != next.place {
                    m.place = next.place.clone();
                    match &next.place {
                        Place::Removing => add(
                            Some(*id),
                            Kind::Decision,
                            format!("You asked to remove the worktree of {name}"),
                            None,
                            None,
                        ),
                        Place::Discarding { .. } => add(
                            Some(*id),
                            Kind::Decision,
                            format!("You discarded the changes of {name}"),
                            None,
                            None,
                        ),
                        Place::Kept(reason) => add(
                            Some(*id),
                            Kind::Problem,
                            format!("The worktree of {name} was kept"),
                            rule(reason),
                            None,
                        ),
                        Place::Open | Place::Removed => {}
                    }
                }
            }
            Change::Combined(id, tip) if members.contains_key(id) => {
                mark(&mut bars, *id, Status::Completed, at);
                add(
                    Some(*id),
                    Kind::Progress,
                    format!(
                        "The work of {} joined the combined result",
                        members[id].name
                    ),
                    None,
                    Some(format!("Combined commit {tip}")),
                );
            }
            Change::CombinedPlace(id, Place::Kept(reason)) if *id == task => add(
                None,
                Kind::Problem,
                "The combined worktree was kept".into(),
                rule(reason),
                None,
            ),
            _ => {}
        }
        if let Some(note) = &event.integration
            && let Some(worker) = members.get(&note.worker)
            && let Some(owner) = members.get(&note.owner)
        {
            let text = if note.worker == note.owner {
                format!("Mandoor selected {} for integration", worker.name)
            } else {
                format!(
                    "{} queued for integration behind {}",
                    worker.name, owner.name
                )
            };
            add(
                Some(note.worker),
                Kind::Progress,
                text,
                Some(note.reason.clone()),
                None,
            );
        }
    }
    Timeline {
        task,
        revision: events.last().map_or(0, |e| e.id),
        entries,
        bars,
        receipts,
    }
}
fn mark(bars: &mut [Bar], worker: Id, status: Status, at: u64) {
    let Some(bar) = bars.iter_mut().find(|b| b.worker == worker) else {
        return;
    };
    let phase = Phase::of(status);
    if let Some(last) = bar.spans.last_mut().filter(|s| s.to.is_none()) {
        if Some(last.phase) == phase {
            return;
        }
        last.to = Some(at);
    }
    if let Some(phase) = phase {
        bar.spans.push(Span {
            phase,
            from: at,
            to: None,
        });
    }
}

pub fn duration(ms: u64) -> String {
    let seconds = ms / 1000;
    let (minutes, hours, days) = (seconds / 60, seconds / 3600, seconds / 86400);
    match seconds {
        0 if ms > 0 => "<1 s".into(),
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{minutes} min"),
        3600..86400 => format!("{hours} h {} min", minutes % 60),
        _ => format!("{days} d {} h", hours % 24),
    }
}
impl Timeline {
    /// Label only phases recorded throughout an unfiltered gap. Silence
    /// alone does not indicate a stopped session or a missing answer.
    pub fn quiet_period(&self, from: u64, to: u64) -> Option<String> {
        let elapsed = to.saturating_sub(from);
        if elapsed < 5 * 60_000 {
            return None;
        }
        let mut counts = [0; 3];
        for bar in &self.bars {
            if let Some(span) = bar
                .spans
                .iter()
                .find(|span| span.from <= from && span.to.is_none_or(|end| end >= to))
            {
                counts[span.phase as usize] += 1;
            }
        }
        let mut text = format!("{} without events", duration(elapsed));
        if counts == [0; 3] {
            text.push_str(" · No worker activity recorded");
        } else {
            for phase in [Phase::Working, Phase::Waiting, Phase::NeedsYou] {
                let count = counts[phase as usize];
                if count > 0 {
                    text.push_str(&format!(" · {count} {}", phase.label().to_lowercase()));
                }
            }
        }
        Some(text)
    }

    /// Include integration and the release decision, excluding subsequent
    /// notification acknowledgements, summary exports and worktree cleanup.
    pub fn last_activity(&self) -> Option<u64> {
        self.entries
            .iter()
            .filter(|entry| !entry.housekeeping)
            .map(|entry| entry.at)
            .max()
    }

    pub fn end_at(&self, state: &State, task: &Task, now: u64) -> u64 {
        if state.settled(task) {
            self.last_activity().unwrap_or(task.created)
        } else {
            now
        }
    }
}

pub fn summary(state: &State, task: &Task, timeline: &Timeline, now: u64) -> String {
    let end = timeline.end_at(state, task, now);
    let time = duration(end.saturating_sub(task.created));
    let problems = timeline
        .entries
        .iter()
        .filter(|e| e.kind == Kind::Problem)
        .count();
    let problems = match problems {
        0 => String::new(),
        1 => " One problem was recorded.".into(),
        n => format!(" {n} problems were recorded."),
    };
    let asking: Vec<_> = timeline
        .bars
        .iter()
        .filter(|b| {
            b.spans
                .last()
                .is_some_and(|s| s.to.is_none() && s.phase == Phase::NeedsYou)
        })
        .map(|b| b.name.as_str())
        .collect();
    let held = task
        .workers
        .iter()
        .filter(|id| state.held(&state.workers[id]))
        .count();
    let repeated =
        (task.workers.iter()).any(|id| state.repeated_failure(&state.workers[id]).is_some());
    let text = if repeated {
        format!("The project check failed twice in the same way. Waiting for you after {time}.")
    } else if state.waiting_starts(task).next().is_some() {
        format!("Waiting for your approval of the next start after {time}.")
    } else if state.awaiting_attempt(task) {
        format!(
            "{} attempts used. Waiting for approval of another attempt after {time}.",
            task.attempts
        )
    } else if let (Some(to), Some(budget)) = (state.awaiting_tokens(task), task.token_budget) {
        format!(
            "The next worker needs a token budget of {to} instead of {budget}. Waiting for you after {time}."
        )
    } else if state.awaiting_release(task) {
        format!("All work finished. Waiting for your release decision after {time}.")
    } else if let Some(w) = task
        .workers
        .iter()
        .map(|id| &state.workers[id])
        .find(|w| w.needs_consent())
    {
        format!(
            "Waiting for you after {}. {} #{} changed files outside its write scope.",
            duration(now.saturating_sub(task.created)),
            w.config.name,
            w.id
        )
    } else if !asking.is_empty() {
        format!("Waiting for you after {time}. See {}.", asking.join(", "))
    } else if task.decision.as_ref().is_some_and(|d| !d.approved) {
        format!("You rejected the release after {time}.")
    } else if state.matches(task, Status::Completed) {
        format!("Finished in {time}.")
    } else if state.matches(task, Status::Failed) {
        let held = match held {
            0 => String::new(),
            n => format!(" {n} worker(s) are held until you retry or cancel."),
        };
        format!("Stopped after {time} because work failed.{held}")
    } else if state.matches(task, Status::Cancelled) {
        format!("Cancelled after {time}.")
    } else if let Some(w) = task
        .combined
        .as_ref()
        .and_then(|c| c.merging)
        .and_then(|id| state.workers.get(&id))
    {
        format!(
            "Combining the changes from {} #{} after {time}.",
            w.config.name, w.id
        )
    } else {
        format!("In progress for {time}.")
    };
    text + &problems
}
/// Adds up every worker, so parallel and sequential runs can be compared.
pub fn totals(state: &State, task: &Task, timeline: &Timeline, now: u64) -> String {
    let mut spent = [0; 3];
    for bar in &timeline.bars {
        for (sum, time) in spent.iter_mut().zip(bar.phase_times(now)) {
            *sum += time;
        }
    }
    let [waiting, working, you] = spent.map(duration);
    let mut text =
        format!("All workers together · {working} working · {waiting} waiting · {you} on you");
    if let Some(notes) = task_notes(state, task) {
        text.push_str(" · ");
        text.push_str(&notes);
    }
    text
}

pub fn task_notes(state: &State, task: &Task) -> Option<String> {
    let mut notes = Vec::new();
    // Earlier attempts took time and tokens too.
    let workers: Vec<_> = task
        .workers
        .iter()
        .filter_map(|id| state.workers.get(id))
        .collect();
    let left_out = workers
        .iter()
        .filter(|w| w.workspace.as_ref().is_some_and(|w| w.blocked.is_some()))
        .count();
    if left_out > 0 {
        notes.push(format!("{left_out} result(s) could not be combined"));
    }
    let usage: Vec<_> = workers
        .iter()
        .filter_map(|w| w.token_usage.as_ref())
        .collect();
    if !usage.is_empty() {
        let tokens: u64 = usage.iter().map(|u| u.input_tokens + u.output_tokens).sum();
        let mut text = format!("{tokens} tokens");
        // A missing report is not zero usage.
        if usage.len() < workers.len() {
            text.push_str(&format!(
                " reported by {} of {} workers",
                usage.len(),
                workers.len()
            ));
        }
        notes.push(text);
    }
    (!notes.is_empty()).then(|| notes.join(" · "))
}
