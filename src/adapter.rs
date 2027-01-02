//! What each adapter can do. The engine asks for an ability and never for a
//! name, so a new adapter starts with everything switched off.
use crate::engine::{Status, TokenUsage};
use crate::{
    config::{CODEX, MOCK, Policy, Resolved},
    providers,
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::sync::mpsc;

/// Process events are ephemeral. The engine journals only verified state
/// transitions. Dispatch must be acknowledged before any prompt is written.
pub(crate) enum Event {
    Dispatch(u32, mpsc::Sender<()>),
    Connected,
    Ready(String),
    Message(String),
    Usage(TokenUsage),
    Interaction(Interaction),
    End(Status, String),
}

/// These external runs have no reply channel or write permission. Keep just
/// the category, never arguments, question text, tool output or filenames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Interaction {
    InputRequest,
    ApprovalRequest,
    ToolUse,
    FileChange,
}

impl std::fmt::Display for Interaction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InputRequest => "The provider requested input during a non-interactive run.",
            Self::ApprovalRequest => "The provider requested approval. No permission was granted.",
            Self::ToolUse => "The provider reported tool use during a read-only run.",
            Self::FileChange => "The provider reported a file change during a read-only run.",
        })
    }
}
impl std::error::Error for Interaction {}

impl Interaction {
    pub(crate) fn from_kind(kind: &str) -> Option<Self> {
        match kind {
            "request_user_input" | "input_request" | "user_input_request" => {
                Some(Self::InputRequest)
            }
            "approval_request" | "permission_request" | "request_approval" => {
                Some(Self::ApprovalRequest)
            }
            "file_change" | "file_changed" => Some(Self::FileChange),
            "tool_use" | "tool_result" | "server_tool_use" | "command_execution"
            | "mcp_tool_call" | "collab_tool_call" | "web_search" | "dynamic_tool_call" => {
                Some(Self::ToolUse)
            }
            _ => None,
        }
    }

    pub(crate) fn tool(name: Option<&str>) -> Self {
        match name {
            Some("AskUserQuestion" | "request_user_input") => Self::InputRequest,
            _ => Self::ToolUse,
        }
    }
}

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
    /// Counts the tokens of a request before it is sent.
    pub counts_tokens: bool,
    pub enforce_writes: bool,
    /// Files and images sent with the prompt.
    pub attachments: bool,
    /// Mandoor can start it in this build.
    pub runs: bool,
    /// Lives inside the runtime. It sends nothing out, so no prompt needs a
    /// review and no process can outlive the runtime.
    pub simulated: bool,
    /// Changes files in a worktree of its own.
    pub edits: bool,
    /// Takes an update while it works.
    pub steer: bool,
    /// Can start a separate reviewed prompt from a completed answer.
    pub follow_up: bool,
    /// Stops between two steps and continues later.
    pub pause: bool,
    /// A new attempt can join the same task without another review.
    pub retry: bool,
    /// Its work can change, join or leave while the task runs.
    pub replan: bool,
    /// Checks the combined revision and reports a verdict for each result.
    pub checks: bool,
    /// Reports an exhausted account, which another account can take over.
    pub quota: bool,
}
pub fn capabilities(adapter: &str) -> Capabilities {
    if providers::external(adapter) {
        Capabilities {
            streaming: true,
            structured: true,
            cancel: true,
            usage: true,
            enforce_writes: true,
            runs: true,
            quota: adapter == CODEX,
            follow_up: adapter == CODEX,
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
            enforce_writes: true,
            attachments: true,
            runs: true,
            simulated: true,
            edits: true,
            steer: true,
            pause: true,
            retry: true,
            replan: true,
            checks: true,
            counts_tokens: true,
            ..Default::default()
        }
    } else {
        Capabilities::default()
    }
}

impl Resolved {
    pub fn can(&self) -> Capabilities {
        capabilities(&self.adapter)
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
    pub fn features(self) -> [(&'static str, bool); 13] {
        [
            ("Streaming", self.streaming),
            ("Structured events", self.structured),
            ("Input", self.input),
            ("Approvals", self.approvals),
            ("Cancel", self.cancel),
            ("Session resume", self.resume),
            ("Reviewed follow-up", self.follow_up),
            ("Session fork", self.session_fork),
            ("Native subagents", self.subagents),
            ("Agent-managed worktrees", self.native_worktrees),
            ("Model discovery", self.models),
            ("Usage reporting", self.usage),
            ("Attachments", self.attachments),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Scenario, Status};

    /// Every adapter goes through the same questions, so an ability that is
    /// declared but not honored, or the reverse, fails here.
    #[test]
    fn the_engine_follows_the_declared_abilities_of_every_adapter() {
        for adapter in [MOCK, CODEX, "claude", "hermes", "unknown"] {
            let can = capabilities(adapter);
            let (_dir, _, _, mut engine, _) = crate::journal::tests::lab(&[Scenario::Pause]);
            let id = *engine.state.workers.keys().next().unwrap();
            let mut with = |status| {
                let w = engine.state.workers.get_mut(&id).unwrap();
                w.config.adapter = adapter.into();
                w.progress.status = status;
                (w.clone(), engine.state.clone())
            };
            let (w, state) = with(Status::Running);
            assert_eq!(w.can_pause(), can.pause, "{adapter}");
            assert_eq!(w.can_steer(), can.steer, "{adapter}");
            assert_eq!(w.can_cancel(), can.cancel, "{adapter}");
            let task = &state.tasks[&w.task];
            assert_eq!(state.can_change_plan(task), can.replan, "{adapter}");
            let (w, state) = with(Status::Interrupted);
            assert_eq!(state.can_resume(&w), can.resume, "{adapter}");
            let (w, state) = with(Status::Failed);
            assert_eq!(state.can_retry(&w), can.retry, "{adapter}");
            let (w, state) = with(Status::Queued);
            assert_eq!(state.can_replan(&w), can.replan, "{adapter}");
            // Nothing outside the runtime starts without a review, and nobody
            // gets live features without being able to run.
            assert!(can.runs || !(can.cancel || can.steer || can.edits || can.quota));
            assert!(can.simulated || !(can.retry || can.replan), "{adapter}");
        }
    }

    #[test]
    fn shared_code_asks_for_abilities_instead_of_names() {
        for (file, text) in [
            ("engine.rs", include_str!("engine.rs")),
            ("steer.rs", include_str!("steer.rs")),
            ("replan.rs", include_str!("replan.rs")),
            ("criteria.rs", include_str!("criteria.rs")),
            ("kill.rs", include_str!("kill.rs")),
        ] {
            for name in ["adapter == MOCK", "adapter != MOCK", "adapter == CODEX"] {
                assert!(!text.contains(name), "{file} compares `{name}`");
            }
        }
    }
}
