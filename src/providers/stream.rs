//! Decoder for isolated read-only adapter trials. No process launch, permission
//! grants or session resume. Only the final result is eligible for a handoff.
use super::Provider;
use crate::{adapter::Interaction, engine::TokenUsage};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use std::io::{BufRead, Read};

const MAX_LINE: u64 = 1024 * 1024;
const MAX_STREAM: usize = 8 * 1024 * 1024;

#[derive(Debug)]
pub struct Answer {
    pub session: String,
    pub model: String,
    pub text: String,
    pub usage: TokenUsage,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Event {
    System {
        subtype: String,
        session_id: String,
        model: String,
        cwd: Option<std::path::PathBuf>,
        #[serde(rename = "permissionMode")]
        permission_mode: Option<String>,
        tools: Option<Vec<serde_json::Value>>,
        mcp_servers: Option<Vec<serde_json::Value>>,
        plugins: Option<Vec<serde_json::Value>>,
        agents: Option<Vec<serde_json::Value>>,
        slash_commands: Option<Vec<serde_json::Value>>,
        hooks: Option<Vec<serde_json::Value>>,
        skills: Option<Vec<serde_json::Value>>,
    },
    Text {
        text: String,
    },
    Assistant {
        session_id: String,
        message: Message,
        parent_tool_use_id: Option<String>,
        error: Option<serde_json::Value>,
    },
    ControlRequest {
        request: Control,
    },
    ToolUse {
        name: Option<String>,
    },
    ToolResult,
    #[serde(alias = "request_user_input", alias = "user_input_request")]
    InputRequest,
    #[serde(alias = "permission_request", alias = "request_approval")]
    ApprovalRequest,
    #[serde(alias = "file_changed")]
    FileChange,
    Result {
        session_id: String,
        error: Option<serde_json::Value>,
        is_error: Option<bool>,
        subtype: Option<String>,
        result: Option<String>,
        permission_denials: Option<Vec<serde_json::Value>>,
        usage: Option<ClaudeUsage>,
        exit_code: Option<i32>,
        text: Option<String>,
        tokens: Option<HermesUsage>,
        replay_gap: Option<bool>,
    },
}

#[derive(Deserialize)]
struct Control {
    subtype: String,
    tool_name: Option<String>,
}

#[derive(Deserialize)]
struct Message {
    role: String,
    content: Vec<Block>,
}
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Block {
    Text {
        text: String,
    },
    #[serde(alias = "server_tool_use")]
    ToolUse {
        name: Option<String>,
    },
    ToolResult,
    FileChange,
}

#[derive(Deserialize)]
struct ClaudeUsage {
    input_tokens: u64,
    output_tokens: u64,
    cache_read_input_tokens: Option<u64>,
}
#[derive(Deserialize)]
struct HermesUsage {
    input: u64,
    output: u64,
    cache_read: Option<u64>,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

/// Consume one bounded JSONL stream. The caller must separately establish
/// successful process exit. Reject partial, multi-session and tool-bearing
/// streams without echoing any event payload into diagnostics. `seen` runs for
/// each accepted event, with the session ID as soon as the CLI reports one.
pub fn read(
    provider: Provider,
    expected: &str,
    input: impl BufRead,
    seen: impl FnMut(Option<&str>) -> Result<()>,
) -> Result<Answer> {
    read_in(provider, expected, None, input, seen)
}

pub(crate) fn read_in(
    provider: Provider,
    expected: &str,
    workspace: Option<&std::path::Path>,
    mut input: impl BufRead,
    mut seen: impl FnMut(Option<&str>) -> Result<()>,
) -> Result<Answer> {
    let mut session = None;
    let mut model = String::new();
    let mut final_answer = None;
    let mut size = 0;
    let mut line = Vec::new();
    loop {
        line.clear();
        let count = (&mut input)
            .take(MAX_LINE + 1)
            .read_until(b'\n', &mut line)?;
        if count == 0 {
            break;
        }
        size += count;
        ensure!(
            count as u64 <= MAX_LINE && size <= MAX_STREAM,
            "Provider output limit exceeded"
        );
        ensure!(final_answer.is_none(), "Unexpected event after result");
        let event: Event = serde_json::from_slice(&line)
            .map_err(|_| anyhow::anyhow!("Invalid or unsupported provider event"))?;
        match event {
            Event::System {
                subtype,
                session_id,
                model: selected,
                cwd,
                permission_mode,
                tools,
                mcp_servers,
                plugins,
                agents,
                slash_commands,
                hooks,
                skills,
            } => {
                ensure!(
                    !subtype.starts_with("hook_"),
                    "Unexpected Claude Code hook event"
                );
                ensure!(
                    session.is_none() && subtype == "init",
                    "Unexpected provider initialization"
                );
                ensure!(
                    valid_id(&session_id)
                        || (provider == Provider::Hermes && session_id.is_empty()),
                    "Invalid provider session"
                );
                ensure!(
                    super::valid_name(&selected, b"._-/@:"),
                    "Invalid provider model"
                );
                let clean = |values: Option<Vec<serde_json::Value>>| match values {
                    Some(list) => list.is_empty(),
                    None => provider == Provider::Hermes,
                };
                // A trial checks its full inventory before reporting a session.
                // Plain stream decoding alone never authorizes execution.
                let absent_or_empty = |values: Option<Vec<serde_json::Value>>| match values {
                    Some(list) => list.is_empty(),
                    None => workspace.is_none(),
                };
                ensure!(
                    clean(tools) && clean(mcp_servers) && absent_or_empty(plugins),
                    "Unexpected tools, plugins or MCP servers"
                );
                ensure!(
                    absent_or_empty(hooks)
                        && absent_or_empty(skills)
                        && absent_or_empty(agents)
                        && absent_or_empty(slash_commands),
                    "Unverified provider hooks, skills, agents or commands"
                );
                if let Some(workspace) = workspace {
                    // The CLI supplies this string. Never resolve a path from
                    // the stream or open a file to check where it points.
                    let reported = cwd.as_deref().context("Missing Claude Code workspace")?;
                    ensure!(
                        crate::platform::command_path(reported)?
                            == crate::platform::command_path(workspace)?,
                        "Unexpected Claude Code workspace"
                    );
                    ensure!(
                        permission_mode.as_deref() == Some("dontAsk"),
                        "Unexpected Claude Code permission mode"
                    );
                }
                ensure!(selected == expected, "Unexpected provider model");
                seen(Some(session_id.as_str()).filter(|id| !id.is_empty()))?;
                model = selected;
                session = Some(session_id);
            }
            Event::Text { text } => {
                ensure!(
                    provider == Provider::Hermes && session.is_some() && !text.is_empty(),
                    "Unexpected text delta"
                );
                seen(None)?;
            }
            Event::ControlRequest { request } => {
                ensure!(
                    request.subtype == "can_use_tool",
                    "Unsupported provider control request"
                );
                if Interaction::tool(request.tool_name.as_deref()) == Interaction::InputRequest {
                    bail!(Interaction::InputRequest);
                }
                bail!(Interaction::ApprovalRequest);
            }
            Event::ToolUse { name } => bail!(Interaction::tool(name.as_deref())),
            Event::ToolResult => bail!(Interaction::ToolUse),
            Event::InputRequest => bail!(Interaction::InputRequest),
            Event::ApprovalRequest => bail!(Interaction::ApprovalRequest),
            Event::FileChange => bail!(Interaction::FileChange),
            Event::Assistant {
                session_id,
                message,
                parent_tool_use_id,
                error,
            } => {
                ensure!(
                    provider == Provider::Claude
                        && session.as_ref() == Some(&session_id)
                        && error.is_none()
                        && parent_tool_use_id.is_none()
                        && message.role == "assistant"
                        && !message.content.is_empty(),
                    "Unexpected assistant message"
                );
                for block in message.content {
                    match block {
                        Block::Text { text } => ensure!(!text.is_empty(), "Empty assistant text"),
                        Block::ToolUse { name } => bail!(Interaction::tool(name.as_deref())),
                        Block::ToolResult => bail!(Interaction::ToolUse),
                        Block::FileChange => bail!(Interaction::FileChange),
                    }
                }
                seen(None)?;
            }
            Event::Result {
                session_id,
                error,
                is_error,
                subtype,
                result,
                permission_denials,
                usage,
                exit_code,
                text,
                tokens,
                replay_gap,
            } => {
                let id = session.as_ref().context("Result before initialization")?;
                ensure!(
                    valid_id(&session_id) && (id.is_empty() || id == &session_id),
                    "Provider session changed"
                );
                ensure!(
                    error.is_none() && is_error != Some(true) && replay_gap != Some(true),
                    "Unsuccessful or interrupted provider result"
                );
                if permission_denials
                    .as_ref()
                    .is_some_and(|items| !items.is_empty())
                {
                    bail!(Interaction::ApprovalRequest);
                }
                let (text, usage) = match provider {
                    Provider::Claude => {
                        ensure!(
                            subtype.as_deref() == Some("success")
                                && is_error == Some(false)
                                && permission_denials.is_some_and(|denials| denials.is_empty())
                                && exit_code.is_none()
                                && tokens.is_none()
                                && text.is_none(),
                            "Claude result has errors or denied actions"
                        );
                        let u = usage.context("Missing Claude token usage")?;
                        (
                            result.context("Missing Claude answer")?,
                            TokenUsage {
                                input_tokens: u.input_tokens,
                                output_tokens: u.output_tokens,
                                cached_input_tokens: u.cache_read_input_tokens,
                            },
                        )
                    }
                    Provider::Hermes => {
                        ensure!(
                            exit_code == Some(0)
                                && subtype.is_none()
                                && permission_denials.is_none()
                                && result.is_none()
                                && usage.is_none(),
                            "Unsuccessful Hermes result"
                        );
                        let u = tokens.context("Missing Hermes token usage")?;
                        (
                            text.context("Missing Hermes answer")?,
                            TokenUsage {
                                input_tokens: u.input,
                                output_tokens: u.output,
                                cached_input_tokens: u.cache_read,
                            },
                        )
                    }
                };
                ensure!(!text.trim().is_empty(), "Empty provider answer");
                seen(id.is_empty().then_some(session_id.as_str()))?;
                final_answer = Some(Answer {
                    session: session_id,
                    model: std::mem::take(&mut model),
                    text,
                    usage,
                });
            }
        }
    }
    match final_answer {
        Some(answer) => Ok(answer),
        None => bail!("Provider stream ended without a result"),
    }
}

#[cfg(test)]
mod tests {
    use super::{Provider::*, *};
    use std::io::BufReader;

    fn read(provider: Provider, input: impl BufRead) -> Result<Answer> {
        super::read(provider, "lab-model", input, |_| Ok(()))
    }

    const INIT: &str = r#"{"type":"system","subtype":"init","session_id":"fixture-1","model":"lab-model","tools":[],"mcp_servers":[]}"#;
    const CLAUDE: &str = r#"{"type":"result","subtype":"success","session_id":"fixture-1","is_error":false,"result":"Final response","usage":{"input_tokens":45,"output_tokens":7,"cache_read_input_tokens":11},"permission_denials":[]}"#;
    const HERMES: &str = r#"{"type":"result","session_id":"fixture-1","exit_code":0,"text":"Final response","tokens":{"input":45,"output":7,"cache_read":11}}"#;

    #[test]
    fn claude_trial_requires_explicit_empty_discovery_lists() {
        let dir = tempfile::tempdir().unwrap();
        let mut init: serde_json::Value = serde_json::from_str(INIT).unwrap();
        init["cwd"] = serde_json::json!(dir.path());
        init["permissionMode"] = "dontAsk".into();
        let fields = ["plugins", "skills", "hooks", "agents", "slash_commands"];
        for field in fields {
            init[field] = serde_json::json!([]);
        }
        let inspect = |event: &serde_json::Value| {
            let stream = format!("{event}\n{CLAUDE}\n");
            super::read_in(
                Claude,
                "lab-model",
                Some(dir.path()),
                stream.as_bytes(),
                |_| Ok(()),
            )
        };
        assert!(inspect(&init).is_ok());
        for field in fields {
            let mut copy = init.clone();
            copy.as_object_mut().unwrap().remove(field);
            assert!(inspect(&copy).is_err(), "{field}");
            copy[field] = serde_json::json!(["PRIVATE"]);
            let error = inspect(&copy).unwrap_err();
            assert!(!format!("{error:#}").contains("PRIVATE"));
        }
    }

    #[test]
    fn split_frames_retain_only_the_final_answer_and_usage() {
        for (provider, delta, result) in [
            (
                Claude,
                r#"{"type":"assistant","session_id":"fixture-1","message":{"role":"assistant","content":[{"type":"text","text":"partial"}]}}"#,
                CLAUDE,
            ),
            (Hermes, r#"{"type":"text","text":"partial"}"#, HERMES),
        ] {
            let stream = format!("{INIT}\r\n{delta}\n{result}\n");
            let input = BufReader::with_capacity(3, stream.as_bytes());
            let answer = read(provider, input).unwrap();
            assert_eq!(
                (answer.model.as_str(), answer.session.as_str()),
                ("lab-model", "fixture-1")
            );
            assert_eq!(answer.text, "Final response");
            assert_eq!(answer.usage.input_tokens, 45);
            assert_eq!(answer.usage.output_tokens, 7);
            assert_eq!(answer.usage.cached_input_tokens, Some(11));
        }
    }

    #[test]
    fn read_only_results_reject_denials_tools_and_uncertain_outcomes() {
        for (provider, result) in [(Claude, CLAUDE), (Hermes, HERMES)] {
            for stream in [
                result.to_string(),
                INIT.to_string(),
                format!("{INIT}\n{INIT}\n{result}"),
                format!("{INIT}\n{result}\n{result}"),
                format!("{INIT}\n{}", result.replace("fixture-1", "another")),
                format!("{INIT}\n{}", result.replace("Final response", "  ")),
                format!("{INIT}\n{}", &result[..result.len() - 1]),
                format!("{INIT}\n{}", result.replace("45", "-1")),
                format!("{INIT}\n{{\"type\":\"tool_use\",\"input\":\"PRIVATE\"}}\n{result}"),
                format!("{INIT}\n{{\"type\":\"tool_result\",\"output\":\"PRIVATE\"}}\n{result}"),
                format!("{}\n{result}", INIT.replace("[]", "[\"PRIVATE\"]")),
                format!(
                    "{INIT}\n{}",
                    result.replacen('{', "{\"error\":\"PRIVATE\",", 1)
                ),
                format!(
                    "{INIT}\n{}",
                    result.replacen('{', "{\"session_id\":\"PRIVATE\",", 1)
                ),
            ] {
                let error = read(provider, stream.as_bytes()).unwrap_err();
                assert!(!format!("{error:#}").contains("PRIVATE"));
            }
        }
        for result in [
            CLAUDE.replace("false", "true"),
            CLAUDE.replace("[]", "[{\"tool_name\":\"Bash\"}]"),
            CLAUDE.replace("success", "error_during_execution"),
            HERMES.into(),
        ] {
            assert!(read(Claude, format!("{INIT}\n{result}").as_bytes()).is_err());
        }
        let nested = r#"{"type":"assistant","session_id":"fixture-1","message":{"role":"assistant","content":[{"type":"tool_use","name":"Write"}]}}"#;
        assert!(read(Claude, format!("{INIT}\n{nested}\n{CLAUDE}").as_bytes()).is_err());
        assert!(read(Hermes, format!("{INIT}\n{CLAUDE}").as_bytes()).is_err());
        for result in [
            HERMES.replace("exit_code\":0", "exit_code\":1"),
            HERMES.replacen('{', "{\"replay_gap\":true,", 1),
        ] {
            assert!(read(Hermes, format!("{INIT}\n{result}").as_bytes()).is_err());
        }
    }

    #[test]
    fn output_budget_covers_one_large_frame_and_many_small_frames() {
        let delta = |size| format!("{{\"type\":\"text\",\"text\":\"{}\"}}\n", "x".repeat(size));
        for data in [delta(MAX_LINE as usize), delta(16384).repeat(512)] {
            let stream = format!("{INIT}\n{data}{HERMES}");
            let error = read(Hermes, stream.as_bytes()).unwrap_err();
            assert!(error.to_string().contains("limit"));
        }
    }
}
