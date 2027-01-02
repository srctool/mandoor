//! A negative check before a Claude fixture launch. These three messages
//! contain no conversation, prompt, path, credentials or approval response.
//! Passing this check never enables live execution.
use super::Provider;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, de::IgnoredAny};
use serde_json::value::RawValue;
use std::{
    collections::BTreeMap,
    io::{Seek, Write},
    process::{Command, Stdio},
};

pub(super) fn prepare(command: &mut Command, model: &str) -> Result<()> {
    let mut stream = tempfile::tempfile()?;
    for name in ["initialize", "get_settings", "mcp_status"] {
        let query = serde_json::json!({
            "type":"control_request","request_id":name,"request":{"subtype":name}
        });
        writeln!(stream, "{query}")?;
    }
    stream.rewind()?;
    command
        .args(Provider::Claude.arguments(model, None))
        .args(["--input-format", "stream-json"])
        .stdin(Stdio::from(stream));
    Ok(())
}

#[derive(Deserialize)]
struct Frame {
    #[serde(rename = "type")]
    kind: String,
    subtype: Option<String>,
    response: Option<Reply>,
}
#[derive(Deserialize)]
struct Reply {
    request_id: String,
    subtype: String,
    response: Box<RawValue>,
}

#[derive(Deserialize)]
struct Init {
    commands: Vec<IgnoredAny>,
    agents: Vec<IgnoredAny>,
    current_permission_mode: String,
    remote_control_auto_enable: bool,
    remote_control_auto_connect_default: bool,
    remote_control_auto_on_by_default: bool,
    work_in_flight: Activity,
}

#[derive(Deserialize)]
struct Activity {
    background_tasks: u64,
    session_crons: u64,
    session_cron_list: Vec<IgnoredAny>,
    busy: bool,
}

#[derive(Deserialize)]
struct Applied {
    model: String,
}
#[derive(Deserialize)]
struct Settings {
    served_settings_state: String,
    effective: BTreeMap<String, IgnoredAny>,
    sources: Vec<IgnoredAny>,
    applied: Applied,
}
#[derive(Deserialize)]
struct Servers {
    #[serde(rename = "mcpServers")]
    servers: Vec<IgnoredAny>,
}

pub(super) struct Report {
    init: Init,
    settings: Settings,
    servers: Servers,
}

const INCOMPLETE: &str = "Incomplete Claude Code control report. Nothing was sent to the model.";

fn parse<T: serde::de::DeserializeOwned>(json: &str) -> Result<T> {
    // Never echo a value or a fragment of managed settings.
    serde_json::from_str(json).map_err(|_| anyhow::anyhow!(INCOMPLETE))
}

impl Report {
    pub(super) fn read(output: &str) -> Result<Self> {
        let (mut init, mut settings, mut servers) = (None, None, None);
        for line in output.lines() {
            let frame: Frame = parse(line)?;
            if frame.kind == "system"
                && frame.subtype.as_deref() == Some("ui_invalidate")
                && frame.response.is_none()
            {
                continue;
            }
            ensure!(
                frame.kind == "control_response" && frame.subtype.is_none(),
                INCOMPLETE
            );
            let reply = frame.response.context(INCOMPLETE)?;
            ensure!(reply.subtype == "success", INCOMPLETE);
            let data = reply.response.get();
            match reply.request_id.as_str() {
                "initialize" if init.is_none() => init = Some(parse(data)?),
                "get_settings" if settings.is_none() => settings = Some(parse(data)?),
                "mcp_status" if servers.is_none() => servers = Some(parse(data)?),
                _ => anyhow::bail!(INCOMPLETE),
            }
        }
        Ok(Self {
            init: init.context(INCOMPLETE)?,
            settings: settings.context(INCOMPLETE)?,
            servers: servers.context(INCOMPLETE)?,
        })
    }

    pub(super) fn check(&self, model: &str) -> Result<()> {
        // Only the state observed in an isolated empty profile is known.
        // An empty settings map while policy is being fetched proves nothing.
        ensure!(
            self.settings.served_settings_state == "ineligible",
            "Claude Code managed settings are unverified. Nothing was sent."
        );
        let work = &self.init.work_in_flight;
        ensure!(
            !self.init.remote_control_auto_enable
                && !self.init.remote_control_auto_connect_default
                && !self.init.remote_control_auto_on_by_default
                && work.background_tasks == 0
                && work.session_crons == 0
                && work.session_cron_list.is_empty()
                && !work.busy,
            "Claude Code reported automatic remote control or existing work. Nothing was sent."
        );
        ensure!(
            self.settings.effective.is_empty() && self.settings.sources.is_empty(),
            "Claude Code loaded settings or hooks before dispatch. Nothing was sent to the model."
        );
        ensure!(
            self.settings.applied.model == model && self.init.current_permission_mode == "dontAsk",
            "Claude Code model or permission mode changed before dispatch."
        );
        ensure!(
            self.init.agents.is_empty()
                && self.init.commands.is_empty()
                && self.servers.servers.is_empty(),
            "Claude Code reported agents, commands or MCP servers before dispatch."
        );
        Ok(())
    }

    #[cfg(all(test, target_os = "macos"))]
    pub(super) fn counts(&self) -> (usize, usize, bool) {
        (
            self.init.agents.len(),
            self.servers.servers.len(),
            self.settings.effective.contains_key("hooks"),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn each_control_needs_one_complete_reply_without_side_effects() {
        let frame = |name, data| json!({"type":"control_response","response":{"request_id":name,"subtype":"success","response":data}});
        let replies = vec![
            frame(
                "get_settings",
                json!({"applied":{"model":"lab"},"effective":{},"sources":[],"served_settings_state":"ineligible"}),
            ),
            frame(
                "initialize",
                json!({
                    "agents":[],"commands":[],"current_permission_mode":"dontAsk",
                    "remote_control_auto_enable":false, "remote_control_auto_connect_default":false,
                    "remote_control_auto_on_by_default":false,
                    "work_in_flight":{"background_tasks":0,"session_crons":0,"session_cron_list":[],"busy":false}
                }),
            ),
            frame("mcp_status", json!({"mcpServers":[]})),
        ];
        let verify = |frames: &[serde_json::Value]| {
            Report::read(
                &frames
                    .iter()
                    .map(|v| v.to_string())
                    .collect::<Vec<_>>()
                    .join("\n"),
            )?
            .check("lab")
        };
        verify(&replies).unwrap();
        for i in 0..replies.len() {
            let mut changed = replies.clone();
            let frame = changed.remove(i);
            assert!(verify(&changed).is_err());
            changed.extend([frame.clone(), frame]);
            assert!(verify(&changed).is_err());
        }
        for (i, key, value) in [
            (
                0,
                "/response/response/served_settings_state",
                json!("PRIVATE"),
            ),
            (
                1,
                "/response/response/remote_control_auto_enable",
                json!(true),
            ),
            (
                1,
                "/response/response/remote_control_auto_connect_default",
                json!(true),
            ),
            (
                1,
                "/response/response/remote_control_auto_on_by_default",
                json!(true),
            ),
            (1, "/response/response/work_in_flight/busy", json!(true)),
            (
                1,
                "/response/response/work_in_flight/session_crons",
                json!(1),
            ),
            (
                1,
                "/response/response/work_in_flight/background_tasks",
                json!(1),
            ),
            (
                1,
                "/response/response/work_in_flight/session_cron_list",
                json!(["PRIVATE"]),
            ),
            (
                0,
                "/response/response/effective",
                json!({"hooks":{"UserPromptSubmit":"PRIVATE"}}),
            ),
            (
                0,
                "/response/response/sources",
                json!([{"source":"managedSettings","settings":"PRIVATE"}]),
            ),
            (0, "/response/response/applied/model", json!("other")),
            (
                1,
                "/response/response/current_permission_mode",
                json!("default"),
            ),
            (1, "/response/response/commands", json!(["PRIVATE"])),
            (1, "/response/response/agents", json!([{}])),
            (2, "/response/subtype", json!("error")),
            (2, "/response/response/mcpServers", json!([{}])),
            (2, "/response/response/mcpServers", json!(null)),
        ] {
            let mut changed = replies.clone();
            *changed[i].pointer_mut(key).unwrap() = value;
            assert!(!format!("{:#}", verify(&changed).unwrap_err()).contains("PRIVATE"));
        }
        for extra in [
            json!({"type":"system","subtype":"hook_started"}),
            json!({"type":"control_request"}),
        ] {
            let mut changed = replies.clone();
            changed.push(extra);
            assert!(verify(&changed).is_err());
        }
    }
}
