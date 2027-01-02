//! How far a task may go without the user. A level only narrows what the mode,
//! the adapter and the permissions already allow.
use crate::engine::{Draft, Id, RunMode, State, Task, Worker};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Observe,
    Propose,
    Assisted,
    /// What Mandoor did before levels existed.
    #[default]
    Supervised,
    Autonomous,
}
impl Level {
    pub const ALL: [Self; 5] = [
        Self::Observe,
        Self::Propose,
        Self::Assisted,
        Self::Supervised,
        Self::Autonomous,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Observe => "0 · Observe",
            Self::Propose => "1 · Propose",
            Self::Assisted => "2 · Assisted",
            Self::Supervised => "3 · Supervised",
            Self::Autonomous => "4 · Autonomous",
        }
    }
    pub fn allows(self, mode: RunMode) -> bool {
        match mode {
            RunMode::Ask => true,
            RunMode::Plan => self >= Self::Propose,
            RunMode::Task => self >= Self::Assisted,
        }
    }
    /// What can proceed, and what still needs the user.
    pub fn effect(self) -> &'static str {
        match self {
            Self::Observe => "Ask can read and answer. Plan and Task cannot start.",
            Self::Propose => "Ask and Plan can run. Task cannot start.",
            Self::Assisted => "Every start of a work item waits for your approval.",
            Self::Supervised => {
                "Reviewed work starts by itself. Requests, limits, files outside the scope and releases wait for you."
            }
            Self::Autonomous => {
                "Like level 3, and work that fails the project check runs again within the attempt limit. Two equal failures in a row wait for you."
            }
        }
    }
}

/// The level of a task within the limit of its project. Level 4 is always an
/// explicit choice of both.
pub fn effective(limit: Option<Level>, draft: &Draft) -> Result<Level> {
    let limit = limit.unwrap_or_default();
    let level = draft.autonomy.unwrap_or(limit.min(Level::Supervised));
    ensure!(
        level <= limit,
        "This project allows autonomy up to {}. Choose a lower level",
        limit.label()
    );
    ensure!(
        level.allows(draft.mode),
        "Autonomy level {} does not allow {:?}. {}",
        level.label(),
        draft.mode,
        level.effect()
    );
    ensure!(
        level < Level::Autonomous || draft.attempt_limit.is_some(),
        "Autonomy level {} needs a task attempt limit",
        level.label()
    );
    Ok(level)
}

impl State {
    /// Items of a task whose start waits for the user.
    pub fn waiting_starts<'a>(&'a self, task: &'a Task) -> impl Iterator<Item = &'a Worker> {
        self.members(task).filter(|w| self.needs_start(w))
    }
    /// Only the user's approval holds this start.
    pub fn needs_start(&self, w: &Worker) -> bool {
        self.unapproved(w) && self.only_allowance_missing(w)
    }
    pub(crate) fn unapproved(&self, w: &Worker) -> bool {
        !w.start_approved
            && (self.tasks.get(&w.task)).is_some_and(|t| t.autonomy == Some(Level::Assisted))
    }
    pub(crate) fn apply_start(&mut self, id: Id) -> Result<()> {
        ensure!(
            self.needs_start(self.worker(id)?),
            "This item no longer waits for your approval to start"
        );
        if let Some(w) = self.workers.get_mut(&id) {
            w.start_approved = true;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_only_narrows() {
        use Level::{Assisted, Autonomous, Observe, Propose, Supervised};
        let level = |limit, autonomy, mode| {
            let draft = Draft {
                mode,
                autonomy,
                ..Default::default()
            };
            effective(limit, &draft).ok()
        };
        assert_eq!(level(None, None, RunMode::Task), Some(Supervised));
        assert_eq!(level(None, Some(Assisted), RunMode::Task), Some(Assisted));
        assert_eq!(level(Some(Assisted), None, RunMode::Task), Some(Assisted));
        assert_eq!(level(Some(Assisted), Some(Supervised), RunMode::Task), None);
        assert_eq!(level(Some(Propose), None, RunMode::Task), None);
        assert_eq!(level(Some(Propose), None, RunMode::Plan), Some(Propose));
        assert_eq!(level(Some(Observe), None, RunMode::Plan), None);
        assert_eq!(level(Some(Observe), None, RunMode::Ask), Some(Observe));

        // Level 4 needs the project, the task and an attempt limit.
        assert_eq!(
            level(Some(Autonomous), None, RunMode::Task),
            Some(Supervised)
        );
        let mut draft = Draft {
            autonomy: Some(Autonomous),
            ..Default::default()
        };
        assert!(effective(Some(Autonomous), &draft).is_err());
        draft.attempt_limit = Some(4);
        assert_eq!(effective(Some(Autonomous), &draft).ok(), Some(Autonomous));
        assert!(effective(None, &draft).is_err());
    }
}
