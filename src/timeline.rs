//! Turns the journal into an account of one task that reads without the raw
//! log. It only reports what was recorded and never fills in a missing reason.
use crate::engine::*;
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// The journal event. Several entries can share one launch event.
    pub event: Id,
    pub at: u64,
    pub worker: Option<Id>,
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timeline {
    pub task: Id,
    pub revision: Id,
    pub entries: Vec<Entry>,
    pub bars: Vec<Bar>,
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
struct Member {
    name: String,
    status: Status,
    blocked: bool,
    unexpected: bool,
    accepted: bool,
    place: Place,
}

pub fn build(events: &[Event], task: Id) -> Timeline {
    let mut entries = vec![];
    let mut bars: Vec<Bar> = vec![];
    let mut members: BTreeMap<Id, Member> = BTreeMap::new();
    let mut count = 0;
    let member = |w: &Worker| Member {
        name: format!("{} #{}", w.config.name, w.id),
        status: w.status(),
        blocked: false,
        unexpected: false,
        accepted: false,
        place: Place::Open,
    };
    for event in events {
        let at = event.at;
        let housekeeping = match &event.change {
            Change::Progress(_, p) => p.acknowledged,
            Change::HistorySaved(_) | Change::CombinedPlace(..) => true,
            Change::Workspace(_, next) => next.place != Place::Open,
            _ => false,
        };
        let mut add = |worker, kind, text: String, reason, detail| {
            entries.push(Entry {
                event: event.id,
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
                        Some(format!(
                            "Role {} · Agent {} · Model {}",
                            w.config.role, w.config.agent, w.config.model
                        )),
                    );
                    bars.push(waiting(w.id, &m.name));
                    members.insert(w.id, m);
                }
                count = workers.len() as Id;
            }
            Change::Retried(old, reason) | Change::Reassigned(old, _, _, reason)
                if members.contains_key(old) =>
            {
                let id = task * 100 + count;
                count += 1;
                let from = &members[old].name;
                let role = match &event.change {
                    Change::Reassigned(_, _, config, _) => config.name.as_str(),
                    _ => from
                        .rsplit_once(" #")
                        .map_or(from.as_str(), |(role, _)| role),
                };
                let m = Member {
                    name: format!("{role} #{id}"),
                    status: Status::Queued,
                    blocked: false,
                    unexpected: false,
                    accepted: false,
                    place: Place::Open,
                };
                add(
                    Some(id),
                    Kind::Delegation,
                    format!("{} delegated by you to replace {from}", m.name),
                    Some(reason.clone()),
                    None,
                );
                bars.push(waiting(id, &m.name));
                members.insert(id, m);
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
                    Status::Interrupted => {
                        (Kind::Problem, format!("{name} was interrupted"), reported())
                    }
                    Status::Completed => (Kind::Progress, format!("{name} finished"), reported()),
                    Status::Failed => (Kind::Problem, format!("{name} failed"), reported()),
                    Status::Cancelled => (Kind::Decision, format!("{name} was cancelled"), None),
                    Status::Stopping => (Kind::Decision, format!("{name} is stopping"), None),
                    Status::Queued | Status::Retrying => continue,
                };
                add(Some(*id), kind, text, p.reason.clone().or(fallback), None);
                mark(&mut bars, *id, p.status, at);
            }
            Change::CodexDispatch(id, pid) if members.contains_key(id) => add(
                Some(*id),
                Kind::Progress,
                format!("The prompt of {} was sent to Codex", members[id].name),
                None,
                Some(format!("Process {pid}")),
            ),
            Change::ApprovalIntent(key) if members.contains_key(&key.worker) => {
                add(
                    Some(key.worker),
                    Kind::Decision,
                    format!("You approved the request of {}", members[&key.worker].name),
                    None,
                    Some(format!("Request {}", key.request)),
                );
                mark(&mut bars, key.worker, Status::Interrupted, at);
            }
            Change::ApprovalConfirmed(key) if members.contains_key(&key.worker) => {
                mark(&mut bars, key.worker, Status::Running, at);
            }
            Change::HistorySaved(id) if *id == task => add(
                None,
                Kind::Progress,
                "Summary saved to the history folder".into(),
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
                Some(format!("Candidate {}", decision.candidate)),
            ),
            Change::Workspace(id, next) => {
                let Some(m) = members.get_mut(id) else {
                    continue;
                };
                let name = &m.name;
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
            Change::Combined(id, tip) if members.contains_key(id) => add(
                Some(*id),
                Kind::Progress,
                format!(
                    "The work of {} joined the combined result",
                    members[id].name
                ),
                None,
                Some(format!("Combined commit {tip}")),
            ),
            Change::CombinedPlace(id, Place::Kept(reason)) if *id == task => add(
                None,
                Kind::Problem,
                "The combined worktree was kept".into(),
                rule(reason),
                None,
            ),
            _ => {}
        }
    }
    Timeline {
        task,
        revision: events.last().map_or(0, |e| e.id),
        entries,
        bars,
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
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{minutes} min"),
        3600..86400 => format!("{hours} h {} min", minutes % 60),
        _ => format!("{days} d {} h", hours % 24),
    }
}
/// The outcome or current state, the total time and what waits for the user.
pub fn summary(state: &State, task: &Task, timeline: &Timeline, now: u64) -> String {
    let spans = || timeline.bars.iter().flat_map(|b| &b.spans);
    let ended = spans().map(|s| s.to).collect::<Option<Vec<_>>>();
    let decided = task.decision.as_ref().map(|d| d.at);
    let end = ended
        .and_then(|ends| ends.into_iter().chain(decided).max())
        .filter(|_| !state.awaiting_release(task))
        .unwrap_or(now);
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
    let text = if state.awaiting_release(task) {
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
    } else {
        format!("In progress for {time}.")
    };
    text + &problems
}
/// Adds up every worker, so parallel and sequential runs can be compared.
pub fn totals(state: &State, task: &Task, timeline: &Timeline, now: u64) -> String {
    let mut spent = [0; 3];
    for span in timeline.bars.iter().flat_map(|b| &b.spans) {
        spent[span.phase as usize] += span.to.unwrap_or(now).saturating_sub(span.from);
    }
    let [waiting, working, you] = spent.map(duration);
    let mut text =
        format!("All workers together · {working} working · {waiting} waiting · {you} on you");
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
        text.push_str(&format!(" · {left_out} result(s) could not be combined"));
    }
    let usage: Vec<_> = workers
        .iter()
        .filter_map(|w| w.token_usage.as_ref())
        .collect();
    if !usage.is_empty() {
        let tokens: u64 = usage.iter().map(|u| u.input_tokens + u.output_tokens).sum();
        text.push_str(&format!(" · {tokens} tokens"));
        // A missing report is not zero usage.
        if usage.len() < workers.len() {
            text.push_str(&format!(
                " reported by {} of {} workers",
                usage.len(),
                workers.len()
            ));
        }
    }
    text
}
