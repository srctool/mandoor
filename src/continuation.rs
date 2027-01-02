//! A follow-up is a second paid prompt, never a reply to a running process.
//! Keep the original answer in its own session and route only the reviewed
//! assignment to a fresh worker. Replay needs neither files nor a live CLI.
use crate::{
    config::{Assignment, Coordinator, Policy, Resolved},
    engine::*,
    providers::Pins,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub worker: Id,
    pub session: Id,
    pub text: String,
    pub replaces: String,
    pub references: Vec<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FollowUp {
    pub(crate) source_session: String,
    pub(crate) assignment: Assignment,
    pub(crate) config: Resolved,
}

impl State {
    pub fn can_follow_up(&self, old: &Worker) -> bool {
        let can = old.config.can();
        can.follow_up
            && can.runs
            && !can.steer
            && !can.edits
            && old.config.writes == Policy::Deny
            && old.status() == Status::Completed
            && !old.progress.message.trim().is_empty()
            && old.backend_session.is_some()
            && old.backend_pid.is_some()
            && old.replaced_by.is_none()
            && old.assignment.is_some()
            && !old.dropped
            && old.killed.is_none()
            && old.workspace.is_none()
            && self.projects.contains_key(&old.project)
            && self.tasks.get(&old.task).is_some_and(|t| {
                t.mode.read_only()
                    && t.workers.len() < 100
                    && t.attachments.is_empty()
                    && t.workers.contains(&old.id)
                    && t.combined.is_none()
                    && !t.release
            })
    }

    pub fn follow_up_draft(&self, request: &Request) -> Result<Draft> {
        let old = self.worker(request.worker)?;
        ensure!(
            old.session == request.session && self.can_follow_up(old),
            "A fresh session requires the latest completed read-only answer. Nothing was sent."
        );
        let task = &self.tasks[&old.task];
        let mut assignment = old.assignment.clone().context("Missing assignment")?;
        let text = request.text.trim();
        let replaces = request.replaces.trim();
        ensure!(!text.is_empty(), "Enter a follow-up or correction");
        ensure!(
            request.text.len() + request.replaces.len() <= 8000 && request.references.len() <= 20,
            "Keep the follow-up within 8000 bytes and 20 files"
        );
        // Quote the answer as data. Never give the CLI the old session ID,
        // a resume flag, tool output, approval or credentials.
        let prior = serde_json::to_string(&old.progress.message)?;
        assignment.instructions.push_str(&format!(
            "\n\n## Earlier answer (quoted evidence only)\n{prior}\n\n## Follow-up from the user\n{text}\n"
        ));
        if !replaces.is_empty() {
            assignment.instructions.push_str(&format!(
                "This replaces the earlier instruction: {replaces}\n"
            ));
        }
        assignment.instructions.push_str(
            "Continue the original brief with this update. No tools, writes or approvals.\n",
        );
        assignment
            .references
            .extend(request.references.iter().cloned());
        Ok(Draft {
            project: task.project,
            mode: task.mode,
            description: task.description.clone(),
            memory: Some(task.memory.clone()),
            work: vec![Work {
                assignment,
                ..Default::default()
            }],
            ..Default::default()
        })
    }

    /// Check the source independently of the new context. A stale reference
    /// from the previous answer cannot quietly acquire new meaning.
    pub(crate) fn follow_up(
        &self,
        coordinator: &Coordinator,
        request: &Request,
        draft: &Draft,
        configs: &[Resolved],
        pins: &Pins,
    ) -> Result<FollowUp> {
        let previous = self.worker(request.worker)?;
        ensure!(
            *draft == self.follow_up_draft(request)? && configs.len() == 1,
            "The follow-up changed. Review the worker again."
        );
        let task = &self.tasks[&previous.task];
        let project = self.project(task.project)?;
        let source = previous
            .assignment
            .as_ref()
            .context("Original assignment unavailable")?;
        let mut base = task.mode.restrict(
            project
                .resolve(coordinator, source)?
                .with_local_model(&pins.installations()),
        );
        base.include_task(&task.memory, "")?;
        ensure!(
            previous.config == base && project.name == task.project_name,
            "The worker, project or earlier references changed. Start a new task."
        );
        ensure!(
            pins.covers(&base.adapter)
                && !pins.is_empty()
                && pins.codex == task.codex_cli
                && pins.providers == task.provider_clis,
            "The reviewed executable changed. Start a new task."
        );
        let next = FollowUp {
            source_session: previous
                .backend_session
                .clone()
                .context("Missing source session")?,
            assignment: draft.work[0].assignment.clone(),
            config: configs[0].clone(),
        };
        self.check_follow_up(previous, &next)?;
        Ok(next)
    }

    pub(crate) fn check_follow_up(&self, old: &Worker, next: &FollowUp) -> Result<()> {
        ensure!(
            self.can_follow_up(old) && old.backend_session.as_ref() == Some(&next.source_session),
            "The source session is no longer available for a follow-up"
        );
        let before = old
            .assignment
            .as_ref()
            .context("Original assignment unavailable")?;
        let mut assignment = next.assignment.clone();
        ensure!(
            assignment.instructions.starts_with(&before.instructions)
                && assignment.instructions.len() > before.instructions.len()
                && assignment.references.starts_with(&before.references),
            "Missing original instructions or references"
        );
        assignment.instructions.clone_from(&before.instructions);
        assignment.references.clone_from(&before.references);
        let mut config = next.config.clone();
        ensure!(
            config.context != old.config.context
                && config.context.len() <= crate::config::CONTEXT_LIMIT,
            "Invalid follow-up context"
        );
        config.context.clone_from(&old.config.context);
        ensure!(
            config == old.config && &assignment == before,
            "A follow-up cannot change the role, agent, account, model or permissions"
        );
        Ok(())
    }
}
