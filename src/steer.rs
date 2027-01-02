//! Context and corrections for workers that are already running. An update is
//! saved before it is sent, goes only to the sessions the user reviewed, and
//! is never sent twice. It approves nothing and answers no request.
use crate::{
    attachments::{self, Attachment},
    config,
    engine::*,
    paths::Paths,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const MAX_TEXT: usize = 8000;
const MAX_FILES: usize = 20;
/// Updates per task, to bound the journal.
const MAX_UPDATES: usize = 100;
/// The mock confirms a receipt after this long.
const RECEIPT: u64 = 600;

fn validate_attachments(items: &[Attachment]) -> Result<()> {
    ensure!(
        items.len() <= attachments::MAX_COUNT,
        "Too many attachments"
    );
    for (i, item) in items.iter().enumerate() {
        item.validate()?;
        ensure!(
            !items[..i].iter().any(|a| a.sha256 == item.sha256),
            "Duplicate attachment"
        );
    }
    Ok(())
}

/// What the user wrote, and for whom.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    pub task: Id,
    pub workers: Vec<Id>,
    /// The earlier instruction that this one replaces. Empty adds context.
    pub replaces: String,
    pub text: String,
    pub references: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
}
/// Why finished work stays out of the combined branch.
pub(crate) const UNCORRECTED: &str = "This work ended without confirming your correction, so it may still follow the old instruction. Send the correction to the new attempt";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recipient {
    pub worker: Id,
    /// A later attempt has another session and never gets this update.
    pub session: Id,
    pub name: String,
}
/// Exactly what each recipient gets. The runtime builds it again to send it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Review {
    /// Two windows can review the same task. Only the first send may use
    /// this position, including after the runtime has been restarted.
    pub previous_update: Option<Id>,
    pub draft: Draft,
    pub recipients: Vec<Recipient>,
    pub message: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Receipt {
    Queued,
    Sent,
    /// The intended session has it. This says nothing about its work.
    Acknowledged,
    Failed,
    /// The immutable copy could no longer be verified before delivery.
    AttachmentUnavailable,
    /// Sent, but the answer was lost. It is not sent again.
    Unconfirmed,
}
impl Receipt {
    pub fn label(self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Sent => "Sent",
            Self::Acknowledged => "Acknowledged",
            Self::Failed => "Failed",
            Self::AttachmentUnavailable => "Attachment unavailable",
            Self::Unconfirmed => "Unconfirmed",
        }
    }
    fn open(self) -> bool {
        matches!(self, Self::Queued | Self::Sent)
    }
    fn can_become(self, next: Self) -> bool {
        match self {
            Self::Queued => matches!(
                next,
                Self::Sent | Self::Failed | Self::AttachmentUnavailable
            ),
            Self::Sent => matches!(next, Self::Acknowledged | Self::Unconfirmed),
            _ => false,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delivery {
    pub to: Recipient,
    pub receipt: Receipt,
    pub at: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Update {
    pub id: Id,
    pub at: u64,
    pub correction: bool,
    pub message: String,
    pub deliveries: Vec<Delivery>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
}

/// The user paused this worker. Its slot and worktree stay reserved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hold {
    pub at: u64,
    /// The runtime saw it stop between two steps.
    pub confirmed: bool,
}

impl Worker {
    pub fn can_pause(&self) -> bool {
        self.config.can().pause
            && self.hold.is_none()
            && self.killed.is_none()
            && !self.status().terminal()
            && !matches!(self.status(), Status::Stopping | Status::Interrupted)
    }
    pub fn hold_label(&self) -> Option<&'static str> {
        self.hold
            .map(|h| if h.confirmed { "Paused" } else { "Pausing" })
    }
    /// Still has work ahead that an update could change.
    pub fn can_steer(&self) -> bool {
        self.config.can().steer
            && self.killed.is_none()
            && self.review.is_none()
            && !self.status().terminal()
            && self.status() != Status::Stopping
    }
}
impl State {
    /// Nothing may start before these updates have arrived.
    pub fn awaits_update(&self, w: &Worker) -> bool {
        self.tasks.get(&w.task).is_some_and(|task| {
            task.updates
                .iter()
                .flat_map(|u| &u.deliveries)
                .any(|d| d.to.worker == w.id && d.receipt.open())
        })
    }
    /// Who the update seems to be about, and why. Uses only names, write scopes
    /// and the order of the work. It chooses nobody by itself.
    pub fn suggest_recipients(&self, draft: &Draft) -> Vec<(Id, String)> {
        let Some(task) = self.tasks.get(&draft.task) else {
            return vec![];
        };
        let text = format!("{} {}", draft.text, draft.replaces);
        let words: Vec<_> = text
            .split_whitespace()
            .map(|w| {
                w.trim_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '#' | '/' | '_'))
                    .to_lowercase()
            })
            .collect();
        let paths: Vec<_> = words
            .iter()
            .filter(|w| w.contains('/'))
            .map(PathBuf::from)
            .chain(draft.references.iter().cloned())
            .collect();
        let named = |w: &Worker| {
            let id = format!("#{}", w.id);
            let name: Vec<_> = w
                .config
                .name
                .split_whitespace()
                .map(str::to_lowercase)
                .collect();
            words.contains(&id)
                || (!name.is_empty() && words.windows(name.len()).any(|part| part == name))
        };
        let members: Vec<_> = self.members(task).collect();
        let mut found: std::collections::BTreeMap<Id, String> = members
            .iter()
            .filter_map(|w| {
                if named(w) {
                    return Some((w.id, "named in the text".into()));
                }
                let scope = w.scope.iter().find(|scope| {
                    let small = scope.to_lowercase();
                    paths
                        .iter()
                        .any(|p| p.starts_with(scope.as_str()) || p.starts_with(&small))
                })?;
                Some((w.id, format!("changes {scope}")))
            })
            .collect();
        // Everyone further down builds on what these workers deliver.
        loop {
            let next: Vec<_> = members
                .iter()
                .filter(|w| !found.contains_key(&w.id))
                .filter_map(|w| {
                    let from = self
                        .after(w)
                        .into_iter()
                        .find(|f| found.contains_key(&f.id))?;
                    Some((
                        w.id,
                        format!("uses the result of {} #{}", from.config.name, from.id),
                    ))
                })
                .collect();
            if next.is_empty() {
                break;
            }
            found.extend(next);
        }
        found.retain(|id, _| self.workers[id].can_steer());
        found.into_iter().collect()
    }
    /// The earlier attempt whose updates this one never received. A new attempt
    /// starts from the original brief, and the user decides what still applies.
    pub fn updates_left_behind(&self, w: &Worker) -> Option<Id> {
        let task = self.tasks.get(&w.task)?;
        let told = |id: Id| {
            let mut all = task.updates.iter().flat_map(|u| &u.deliveries);
            all.any(|d| d.to.worker == id)
        };
        if !w.can_steer() || told(w.id) {
            return None;
        }
        let mut next = w.id;
        while let Some(old) = task.workers.iter().find(|id| {
            self.workers
                .get(id)
                .is_some_and(|w| w.replaced_by == Some(next))
        }) {
            if told(*old) {
                return Some(*old);
            }
            next = *old;
        }
        None
    }
    /// This worker never confirmed its latest correction. A restart can lose
    /// the receipt, so nobody knows which instruction it follows.
    pub(crate) fn missed_correction(&self, w: &Worker) -> bool {
        self.tasks.get(&w.task).is_some_and(|task| {
            task.updates
                .iter()
                .filter(|u| u.correction)
                .flat_map(|u| &u.deliveries)
                .rfind(|d| d.to.worker == w.id)
                .is_some_and(|d| d.receipt != Receipt::Acknowledged)
        })
    }
    pub(crate) fn review_update(&self, draft: Draft) -> Result<Review> {
        let task = self.tasks.get(&draft.task).context("Task not found")?;
        let text = draft.text.trim();
        let replaces = draft.replaces.trim();
        ensure!(!text.is_empty(), "Write what the workers should know");
        ensure!(
            text.len() + replaces.len() <= MAX_TEXT && draft.references.len() <= MAX_FILES,
            "Keep an update below {MAX_TEXT} characters and {MAX_FILES} files"
        );
        ensure!(
            task.updates.len() < MAX_UPDATES,
            "This task already has {MAX_UPDATES} updates"
        );
        ensure!(!draft.workers.is_empty(), "Choose who receives this update");
        validate_attachments(&draft.attachments)?;
        let mut recipients = vec![];
        for id in &draft.workers {
            ensure!(
                task.workers.contains(id),
                "Worker #{id} is not in this task"
            );
            let w = self.worker(*id)?;
            ensure!(
                w.config.can().steer,
                "{} #{id} cannot receive updates while it runs. {} has no live input, so nothing was sent",
                w.config.name,
                crate::providers::label(&w.config.adapter)
            );
            ensure!(
                draft.attachments.is_empty() || w.config.can().attachments,
                "{} #{} cannot receive attachments",
                w.config.name,
                w.id
            );
            ensure!(
                w.can_steer(),
                "{} #{id} can no longer receive updates",
                w.config.name
            );
            ensure!(
                !recipients.iter().any(|r: &Recipient| r.worker == *id),
                "Choose each worker once"
            );
            recipients.push(Recipient {
                worker: *id,
                session: w.session,
                name: w.config.name.clone(),
            });
        }
        let mut message = if replaces.is_empty() {
            format!("## Context from the user\n{text}\n")
        } else {
            format!("## Correction from the user\n{text}\n\nThis replaces: {replaces}\n")
        };
        message.push_str("\nIt approves nothing and does not widen the write scope.\n");
        let root = &self.project(task.project)?.root;
        for file in &draft.references {
            message.push_str(&format!(
                "\n## Reference / {}\n{}\n",
                file.display(),
                config::read_reference(root, file)?
            ));
        }
        ensure!(
            message.len() <= 256 * 1024,
            "The update with its files exceeds 256 KiB"
        );
        Ok(Review {
            previous_update: task.updates.last().map(|u| u.id),
            draft,
            recipients,
            message,
        })
    }
    pub(crate) fn apply_update(&mut self, task: Id, update: &Update) -> Result<()> {
        validate_attachments(&update.attachments)?;
        let mut recipients = std::collections::BTreeSet::new();
        for d in &update.deliveries {
            let w = self.worker(d.to.worker)?;
            ensure!(
                recipients.insert(w.id)
                    && (update.attachments.is_empty() || w.config.can().attachments)
                    && w.task == task
                    && w.session == d.to.session
                    && w.can_steer()
                    && d.receipt == Receipt::Queued,
                "This worker cannot receive the update"
            );
        }
        let task = self.tasks.get_mut(&task).context("Task not found")?;
        ensure!(!update.deliveries.is_empty(), "Nobody receives this update");
        task.updates.push(update.clone());
        Ok(())
    }
    pub(crate) fn apply_receipt(
        &mut self,
        task: Id,
        update: Id,
        worker: Id,
        next: Receipt,
        at: u64,
    ) -> Result<()> {
        let found = self
            .tasks
            .get_mut(&task)
            .and_then(|t| t.updates.iter_mut().find(|u| u.id == update))
            .and_then(|u| u.deliveries.iter_mut().find(|d| d.to.worker == worker))
            .context("Unknown update")?;
        ensure!(found.receipt.can_become(next), "Stale receipt");
        found.receipt = next;
        found.at = at;
        Ok(())
    }
    pub(crate) fn apply_hold(&mut self, ids: &[Id], at: u64) -> Result<()> {
        for id in ids {
            let w = self.workers.get_mut(id).context("Worker not found")?;
            ensure!(w.can_pause(), "{} #{id} cannot pause now", w.config.name);
            w.hold = Some(Hold {
                at,
                confirmed: false,
            });
        }
        Ok(())
    }
    pub(crate) fn apply_held(&mut self, id: Id) -> Result<()> {
        let w = self.workers.get_mut(&id).context("Worker not found")?;
        let hold = w.hold.as_mut().context("This worker is not pausing")?;
        ensure!(!hold.confirmed, "This worker is already paused");
        hold.confirmed = true;
        Ok(())
    }
    pub(crate) fn apply_continue(&mut self, ids: &[Id], at: u64) -> Result<()> {
        for id in ids {
            let w = self.workers.get_mut(id).context("Worker not found")?;
            let hold = w.hold.take().context("This worker is not paused")?;
            // Time spent paused is not work.
            let paused = at.saturating_sub(hold.at);
            w.progress.since = w.progress.since.saturating_add(paused).min(at);
        }
        Ok(())
    }
    /// A worker that ended receives nothing more. One that lost its session
    /// cannot confirm what was sent, but still gets what is queued.
    pub(crate) fn close_updates(&mut self, worker: Id, at: u64) {
        let Some(w) = self.workers.get(&worker) else {
            return;
        };
        let ended = w.status().terminal() || w.killed.is_some() || w.status() == Status::Stopping;
        if !ended && w.status() != Status::Interrupted {
            return;
        }
        let Some(task) = self.tasks.get_mut(&w.task) else {
            return;
        };
        for d in task.updates.iter_mut().flat_map(|u| &mut u.deliveries) {
            if d.to.worker == worker && d.receipt.open() {
                d.receipt = match d.receipt {
                    Receipt::Queued if ended => Receipt::Failed,
                    Receipt::Queued => continue,
                    _ => Receipt::Unconfirmed,
                };
                d.at = at;
            }
        }
    }
}
impl Engine {
    pub(crate) fn send_update(&mut self, review: Review, now: u64) -> Result<()> {
        ensure!(
            self.state
                .tasks
                .get(&review.draft.task)
                .context("Task not found")?
                .updates
                .last()
                .map(|u| u.id)
                == review.previous_update,
            "Another update was sent. Review the update again."
        );
        let update = Update {
            id: self.state.revision + 1,
            attachments: review.draft.attachments,
            at: now,
            correction: !review.draft.replaces.trim().is_empty(),
            message: review.message,
            deliveries: review
                .recipients
                .into_iter()
                .map(|to| Delivery {
                    to,
                    receipt: Receipt::Queued,
                    at: now,
                })
                .collect(),
        };
        self.record(now, Change::Steered(review.draft.task, Box::new(update)))
    }
    /// One step per worker and call, oldest update first.
    pub(crate) fn deliver_updates(&mut self, now: u64, paths: Option<&Paths>) -> Result<()> {
        let mut steps = vec![];
        for task in self.state.tasks.values() {
            let mut busy = std::collections::BTreeSet::new();
            for update in &task.updates {
                // Check once per update on this tick, only if a queued
                // recipient is ready. Never open a copy while replaying.
                let mut available = None;
                for d in update.deliveries.iter().filter(|d| d.receipt.open()) {
                    let w = &self.state.workers[&d.to.worker];
                    // Work without a live session gets it once it has one.
                    if !busy.insert(w.id)
                        || matches!(w.status(), Status::Queued | Status::Interrupted)
                        // A Git worker has no session until worktree creation
                        // finishes. Slow Git must not consume its receipt window.
                        || (w.status() == Status::Starting && w.workspace.is_some())
                        || (w.hold.is_some() && d.receipt == Receipt::Queued)
                    {
                        continue;
                    }
                    let next = match d.receipt {
                        Receipt::Queued => {
                            if *available.get_or_insert_with(|| {
                                update.attachments.is_empty()
                                    || paths.is_some_and(|p| {
                                        attachments::verify(p, &update.attachments).is_ok()
                                    })
                            }) {
                                Receipt::Sent
                            } else {
                                Receipt::AttachmentUnavailable
                            }
                        }
                        _ if now.saturating_sub(d.at) >= RECEIPT => Receipt::Acknowledged,
                        _ => continue,
                    };
                    let step = Change::Delivered {
                        task: task.id,
                        update: update.id,
                        worker: w.id,
                        receipt: next,
                    };
                    steps.push((w.id, step));
                }
            }
        }
        for (worker, step) in steps {
            self.isolated(worker, now, |e| e.record(now, step))?;
        }
        Ok(())
    }
    fn held_by(&self, task: Id, worker: Option<Id>, held: bool) -> Result<Vec<Id>> {
        let found = self.state.tasks.get(&task).context("Task not found")?;
        if let Some(id) = worker {
            ensure!(
                found.workers.contains(&id),
                "Worker #{id} is not in this task"
            );
            let w = self.state.worker(id)?;
            ensure!(
                w.config.can().pause,
                "{} cannot pause. Cancel or kill it instead",
                crate::providers::label(&w.config.adapter)
            );
        }
        let ids: Vec<_> = found
            .workers
            .iter()
            .filter(|id| worker.is_none_or(|w| w == **id))
            .filter(|id| {
                let w = &self.state.workers[id];
                if held {
                    w.hold.is_some()
                } else {
                    w.can_pause()
                }
            })
            .copied()
            .collect();
        ensure!(
            !ids.is_empty(),
            "{}",
            if held {
                "Nothing is paused here"
            } else {
                "Nothing here can pause now"
            }
        );
        Ok(ids)
    }
    pub(crate) fn pause(&mut self, task: Id, worker: Option<Id>, now: u64) -> Result<()> {
        let ids = self.held_by(task, worker, false)?;
        self.record(now, Change::Pause(ids))
    }
    pub(crate) fn unpause(&mut self, task: Id, worker: Option<Id>, now: u64) -> Result<()> {
        let ids = self.held_by(task, worker, true)?;
        self.record(now, Change::Continue(ids))?;
        self.schedule(now)
    }
    /// A step that already runs ends first.
    pub(crate) fn confirm_pauses(
        &mut self,
        now: u64,
        working: impl Fn(Id, Id) -> bool,
    ) -> Result<()> {
        let stopped: Vec<_> = self
            .state
            .workers
            .values()
            .filter(|w| w.hold.is_some_and(|h| !h.confirmed) && !working(w.task, w.id))
            .map(|w| w.id)
            .collect();
        for id in stopped {
            self.isolated(id, now, |e| e.record(now, Change::Paused(id)))?;
        }
        Ok(())
    }
    /// After a restart nobody can tell whether a sent update arrived.
    pub(crate) fn lose_receipts(&mut self, now: u64) -> Result<()> {
        let lost: Vec<_> = self
            .state
            .tasks
            .values()
            .flat_map(|task| task.updates.iter().map(move |u| (task.id, u)))
            .flat_map(|(task, u)| u.deliveries.iter().map(move |d| (task, u.id, d)))
            .filter(|(_, _, d)| d.receipt == Receipt::Sent)
            .map(|(task, update, d)| Change::Delivered {
                task,
                update,
                worker: d.to.worker,
                receipt: Receipt::Unconfirmed,
            })
            .collect();
        lost.into_iter().try_for_each(|step| self.record(now, step))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::Assignment, worktree::Repository};

    #[test]
    fn a_slow_worktree_cannot_acknowledge_an_update_before_it_exists() {
        let (_dir, paths, coordinator, mut engine, projects) =
            crate::journal::tests::lab(&[Scenario::Pause]);
        let project = projects[0];
        let first = *engine.state.tasks.keys().next().unwrap();
        engine.cancel(first, 2).unwrap();
        let task = engine
            .submit(
                &coordinator,
                crate::engine::Draft {
                    project,
                    description: "Slow checkout".into(),
                    work: vec![Work {
                        scenario: Scenario::Edit,
                        assignment: Assignment {
                            role: "qa".into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    }],
                    repository: Some(Repository {
                        root: engine.state.projects[&project].root.clone(),
                        base: "a".repeat(40),
                    }),
                    ..Default::default()
                },
                3,
            )
            .unwrap();
        let worker = task * 100;
        let review = engine
            .state
            .review_update(Draft {
                task,
                workers: vec![worker],
                text: "Wait for the workspace".into(),
                ..Default::default()
            })
            .unwrap();
        engine.commit(&paths, |e| e.send_update(review, 4)).unwrap();
        let receipt = |e: &Engine| e.state.tasks[&task].updates[0].deliveries[0].receipt;
        // No worktree callback, even though many mock receipt periods elapsed.
        engine.tick(5).unwrap();
        engine.tick(60_000).unwrap();
        assert_eq!(receipt(&engine), Receipt::Queued);
        let mut engine = Engine::load(&paths).unwrap();
        assert_eq!(engine.state.workers[&worker].status(), Status::Starting);
        assert_eq!(receipt(&engine), Receipt::Queued);
        engine
            .transition(worker, 60_001, Status::Running, "Worktree ready", None)
            .unwrap();
        engine.tick(60_001).unwrap();
        assert_eq!(receipt(&engine), Receipt::Sent);
        assert!(crate::workspace::jobs(&engine.state).is_empty());
        engine.pause(task, Some(worker), 60_002).unwrap();
        engine.confirm_pauses(60_003, |_, _| false).unwrap();
        engine.tick(70_000).unwrap();
        assert_eq!(receipt(&engine), Receipt::Acknowledged);
        assert!(crate::workspace::jobs(&engine.state).is_empty());
        engine.unpause(task, Some(worker), 70_001).unwrap();
        assert_eq!(crate::workspace::jobs(&engine.state).len(), 1);
    }
}
