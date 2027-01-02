//! What the user can do with a task now, grouped by what they want to
//! achieve. It only describes the existing actions and never runs one.
use crate::engine::{Id, State, Task, Worker};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intent {
    Inform,
    Redirect,
    Stop,
    Fix,
}
impl Intent {
    pub const ALL: [Self; 4] = [Self::Inform, Self::Redirect, Self::Stop, Self::Fix];
    pub fn label(self) -> &'static str {
        match self {
            Self::Inform => "Add information",
            Self::Redirect => "Change direction",
            Self::Stop => "Stop",
            Self::Fix => "Fix a problem",
        }
    }
}

/// One action that at least one worker can take now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub intent: Intent,
    /// The label of its button elsewhere on the page.
    pub action: &'static str,
    pub effect: &'static str,
    pub workers: Vec<Id>,
    /// Other work it reaches, and how.
    pub reaches: Option<(&'static str, Vec<Id>)>,
}

/// Why a worker stopped, in its own words or those of the rule.
pub fn cause(w: &Worker) -> &str {
    (w.workspace.as_ref())
        .and_then(|w| w.blocked.as_deref())
        .or(w.progress.reason.as_ref().map(|r| r.text.as_str()))
        .unwrap_or(&w.progress.message)
}

impl State {
    /// Work that waits for these workers, directly or not.
    pub(crate) fn followers(
        &self,
        task: &Task,
        of: &[Id],
        keep: impl Fn(&Worker) -> bool,
    ) -> Vec<Id> {
        let mut found: BTreeSet<Id> = of.iter().copied().collect();
        loop {
            let before = found.len();
            for w in self.members(task) {
                if w.after.iter().any(|id| found.contains(id)) {
                    found.insert(w.id);
                }
            }
            if found.len() == before {
                break;
            }
        }
        let others = found.into_iter().filter(|id| !of.contains(id));
        others.filter(|id| keep(&self.workers[id])).collect()
    }
    /// The actions of a task in the order of `Intent::ALL`.
    pub fn choices(&self, task: &Task) -> Vec<Choice> {
        let can_add = self.can_change_plan(task);
        let mut found = vec![];
        let mut add = |intent, action, effect, can: &dyn Fn(&Worker) -> bool| {
            let workers: Vec<_> = (self.members(task).filter(|w| can(w)).map(|w| w.id)).collect();
            // New work needs nobody who can still change.
            if workers.is_empty() && !(action == "Replan" && can_add) {
                return;
            }
            let (how, others) = match action {
                "Cancel" | "Kill" => (
                    "Cannot start without them",
                    self.followers(task, &workers, |w| !w.status().terminal()),
                ),
                "Retry" | "Switch agent" => (
                    "Can start afterwards",
                    self.followers(task, &workers, |w| !w.done()),
                ),
                "Return for correction" => {
                    ("Runs again", self.followers(task, &workers, Worker::done))
                }
                _ => ("", vec![]),
            };
            found.push(Choice {
                intent,
                action,
                effect,
                workers,
                reaches: (!others.is_empty()).then_some((how, others)),
            });
        };
        add(
            Intent::Inform,
            "Add Context",
            "Shares more information before the next step. The instructions stay the same.",
            &Worker::can_steer,
        );
        add(
            Intent::Redirect,
            "Steer",
            "Replaces an earlier instruction before the next step. Finished steps stay as they are.",
            &Worker::can_steer,
        );
        add(
            Intent::Redirect,
            "Replan",
            "Changes or removes work that has not started, or adds more. Running work keeps its instructions.",
            &|w| self.can_replan(w),
        );
        add(
            Intent::Stop,
            "Pause",
            "Stops after the current step. Files, slots and open requests stay, and Resume goes on from there.",
            &Worker::can_pause,
        );
        add(
            Intent::Stop,
            "Cancel",
            "Ends work you no longer need. Results that are already combined stay.",
            &Worker::can_cancel,
        );
        add(
            Intent::Stop,
            "Kill",
            "Stops at once when you do not trust the work. Its unfinished output is never used.",
            &Worker::can_kill,
        );
        add(
            Intent::Fix,
            "Resume",
            "Goes on with paused work where it stopped. Nothing is repeated.",
            &|w| w.hold.is_some() && w.killed.is_none() && !w.status().terminal(),
        );
        add(
            Intent::Fix,
            "Retry",
            "Repeats the whole item in a new attempt on the combined result. The old files stay for inspection.",
            &|w| self.can_retry(w),
        );
        add(
            Intent::Fix,
            "Switch agent",
            "Another agent goes on after the last committed step. Files that were not committed stay behind.",
            &|w| self.can_hand_off(w),
        );
        add(
            Intent::Fix,
            "Return for correction",
            "Sends a rejected result back to its owner with your correction.",
            &|w| {
                (0..task.criteria.len())
                    .any(|n| self.can_return(task, n) && self.verdict_owner(task, n) == Some(w.id))
            },
        );
        add(
            Intent::Fix,
            "Restart with corrections",
            "Starts killed work again from the last good revision, without its conversation or approvals.",
            &|w| self.can_restart(w),
        );
        found
    }
}
