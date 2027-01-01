//! Moves unfinished work to another agent. The checkpoint is read from the
//! source's own worktree, so it holds what Git can prove. What the source said
//! about its work is kept apart and never counts as a finished step.
use crate::{
    config::{Assignment, Coordinator, Resolved},
    engine::*,
    paths::Paths,
    workspace, worktree,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkpoint {
    pub source: Id,
    /// The agent that did the steps below.
    pub agent: String,
    /// Where the work item started, so its whole change is still checked.
    pub base: String,
    /// The last committed state. The next agent starts here.
    pub commit: String,
    /// One line per commit, oldest first.
    pub steps: Vec<String>,
    pub files: Vec<String>,
    /// Not committed. These stay in the source's worktree and are not sent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<String>,
    /// The source's last message, unverified.
    pub claim: String,
    pub next: String,
}
/// What the user reviews. The runtime builds it again before it acts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub worker: Id,
    pub assignment: Assignment,
    pub config: Resolved,
    pub checkpoint: Checkpoint,
}

impl Checkpoint {
    /// The text that joins the brief of the next agent.
    pub fn brief(&self) -> String {
        let list = |items: &[String]| match items {
            [] => "none".to_owned(),
            items => items.join("; "),
        };
        let mut text = format!(
            "## Checkpoint\nContinue from commit {}. Do not repeat the finished steps.\n- Finished and committed by {}: {}\n- Changed files: {}\n- Next: {}\n",
            self.commit,
            self.agent,
            list(&self.steps),
            list(&self.files),
            self.next
        );
        if !self.left.is_empty() {
            text.push_str(&format!(
                "- Unfinished edits that were left out: {}\n",
                self.left.join("; ")
            ));
        }
        text.push_str(&format!(
            "- Last message from {}, not verified: {}\nEarlier approvals do not carry over.\n",
            self.agent,
            self.claim.replace('\n', " ")
        ));
        text
    }
}

/// Call only when no Git work runs for this worker, so its files are still.
pub(crate) fn offer(
    paths: &Paths,
    state: &State,
    coordinator: &Coordinator,
    id: Id,
    agent: &str,
) -> Result<Offer> {
    let w = state.worker(id)?;
    ensure!(
        state.can_hand_off(w),
        "Only a stopped, unfinished worker with its own worktree can be handed off"
    );
    ensure!(w.config.agent != agent, "{agent} already had this work");
    let mut assignment = w
        .assignment
        .clone()
        .context("This older task does not allow another agent")?;
    assignment.agent = Some(agent.into());
    // The new agent brings its own model.
    assignment.model = None;
    let task = &state.tasks[&w.task];
    let mut config = state
        .project(w.project)?
        .resolve(coordinator, &assignment)?;
    config.context.push_str(&task.memory);
    config.context.push_str(&w.criteria);
    crate::preflight::verify(&config, task.mode, w.scenario)?;
    ensure!(
        config.writes == w.config.writes,
        "{} would have a different write policy. Start a new task to review it",
        config.agent
    );
    let root = &task.combined.as_ref().context("Missing repository")?;
    let base = &w.workspace.as_ref().context("Missing worktree")?.base;
    let tree = workspace::tree(paths, w.task, Some(id));
    let found = worktree::progress(&root.repository.root, &tree, base)?;
    let next = match w.scenario {
        Scenario::Steps => worktree::STEPS
            .get(found.steps.len())
            .map(|step| (*step).to_owned())
            .context("Every step is already committed. Retry the work instead")?,
        _ => "Finish the assigned work".into(),
    };
    Ok(Offer {
        worker: id,
        assignment,
        config,
        checkpoint: Checkpoint {
            source: id,
            agent: w.config.agent.clone(),
            base: base.clone(),
            commit: found.head,
            steps: found.steps,
            files: found.files,
            left: found.left,
            claim: w.progress.message.clone(),
            next,
        },
    })
}

impl Engine {
    pub(crate) fn hand_off(&mut self, offer: Offer, now: u64) -> Result<()> {
        let why = format!(
            "You moved the work from {} to {} after {} finished step(s)",
            offer.checkpoint.agent,
            offer.config.agent,
            offer.checkpoint.steps.len()
        );
        let reason = Reason::new(Author::User, why);
        self.record(now, Change::HandedOff(Box::new(offer), reason))?;
        self.schedule(now)
    }
}
