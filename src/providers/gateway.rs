//! Offline contract for a dedicated Hermes gateway. There is deliberately
//! no socket, prompt submission or authority to release a real worker here.
//! See Hermes 1.1.1's canonical_sessions.py and canonical.py. An empty CLI
//! flag is ambiguous. A gateway request can preserve an explicit empty array.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize, de::IgnoredAny};
use std::{collections::BTreeMap, path::Path};

fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    ensure!(bytes.len() <= 1024 * 1024, "Gateway reply exceeds 1 MiB");
    // Parser errors can quote arbitrary values from the user's profile.
    serde_json::from_slice(bytes).map_err(|_| anyhow::anyhow!("Unrecognized gateway reply"))
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Policy {
    source: String,
    cwd: String,
    provider: String,
    model: String,
    toolsets: Vec<String>,
    ignore_rules: bool,
    ignore_user_config: bool,
    safe_mode: bool,
    accept_hooks: bool,
    follow_profile_config: bool,
    yolo: bool,
}

#[derive(Deserialize)]
struct Snapshot {
    session_id: String,
    stored_session_id: String,
    authority_epoch: u64,
    execution_generation: u64,
    messages_omitted: Option<bool>,
    display_messages: Option<Vec<IgnoredAny>>,
    queue_held: Option<bool>,
    todo_state: Option<IgnoredAny>,
    messages: Vec<IgnoredAny>,
    message_count: u64,
    running: bool,
    pending: Vec<IgnoredAny>,
    prompts: Vec<IgnoredAny>,
    open_requests: Vec<IgnoredAny>,
    pending_connection: Option<IgnoredAny>,
    info: Info,
}

#[derive(Deserialize)]
struct Info {
    desktop_protocol: String,
    terminal_backend: String,
    profile_id: String,
    profile_name: String,
    config_warning: Option<String>,
    project: Option<IgnoredAny>,
    source: String,
    cwd: String,
    model: String,
    provider: String,
    lazy: bool,
    yolo: bool,
    launch_request: Policy,
    tools: BTreeMap<String, Vec<IgnoredAny>>,
    tool_count: u64,
    enabled_toolsets: Vec<IgnoredAny>,
    skills: BTreeMap<String, Vec<IgnoredAny>>,
    mcp_servers: Vec<IgnoredAny>,
}

/// Separate evidence from the owner of the live agent. Gateway inventory
/// helpers can suppress errors and return empty lists. Never construct this
/// from a gateway snapshot or accept it from the remote peer.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inventory {
    profile_id: String,
    session_id: String,
    authority_epoch: u64,
    cwd: String,
    provider: String,
    model: String,
    tools: u64,
    toolsets: u64,
    skills: u64,
    mcp_servers: u64,
    hooks: u64,
}

/// The caller must establish ownership of the dedicated, disposable profile
/// and temporary directory independently. Never attach to a personal gateway.
pub struct Review {
    profile: String,
    profile_id: String,
    policy: Policy,
}

const UNLOADED: &str = "Hermes has not loaded the agent. The tool inventory is a forecast.";

impl Review {
    pub fn new(
        profile: &str,
        profile_home: &Path,
        directory: &Path,
        provider: &str,
        model: &str,
    ) -> Result<Self> {
        ensure!(
            directory.is_absolute()
                && super::valid_name(profile, b"._-")
                && profile_home.is_absolute()
                && !directory.starts_with(profile_home)
                && !profile_home.starts_with(directory)
                && [directory, profile_home].iter().all(|p| !p
                    .components()
                    .any(|part| part == std::path::Component::ParentDir))
                && super::valid_name(provider, b"._-")
                && provider != "auto"
                && super::valid_name(model, b"._-/:@")
                && model != "default"
                && !model.contains("://"),
            "Select an exact gateway profile, directory, provider and model"
        );
        let cwd = directory
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("Invalid gateway directory"))?;
        Ok(Self {
            profile: profile.into(),
            // Hermes uses the absolute profile directory as the authority ID.
            // Compare it verbatim. Never resolve a path supplied in a reply.
            profile_id: profile_home
                .to_str()
                .ok_or_else(|| anyhow::anyhow!("Invalid profile directory"))?
                .into(),
            policy: Policy {
                source: "oneshot".into(),
                cwd: cwd.into(),
                provider: provider.into(),
                model: model.into(),
                toolsets: vec![],
                ignore_rules: true,
                ignore_user_config: true,
                safe_mode: true,
                accept_hooks: false,
                follow_profile_config: false,
                yolo: false,
            },
        })
    }

    /// Parameters for session.create only. No prompt, API key or project data.
    pub fn create_params(&self, request: &str) -> Result<serde_json::Value> {
        ensure!(
            super::valid_name(request, b"._-"),
            "Invalid gateway request ID"
        );
        let mut value = serde_json::to_value(&self.policy)?;
        value["request_id"] = request.into();
        value["profile"] = self.profile.clone().into();
        Ok(value)
    }

    /// Match the effective inventory as well as the echoed request. A lazy
    /// inventory is a forecast. It cannot establish which tools were loaded.
    pub fn inspect(self, bytes: &[u8], owner_inventory: &[u8]) -> Result<Session> {
        let reply: Snapshot = decode(bytes)?;
        let info = reply.info;
        ensure!(
            super::valid_name(&reply.session_id, b"._-")
                && reply.session_id == reply.stored_session_id
                && reply.authority_epoch > 0
                && reply.execution_generation == 0
                && !reply.running
                && !reply.messages_omitted.unwrap_or(false)
                && reply.display_messages.is_none_or(|rows| rows.is_empty())
                && !reply.queue_held.unwrap_or(false)
                && reply.todo_state.is_none()
                && reply.message_count == 0
                && reply.messages.is_empty()
                && reply.pending.is_empty()
                && reply.prompts.is_empty()
                && reply.open_requests.is_empty()
                && reply.pending_connection.is_none(),
            "The gateway session is not fresh and idle"
        );
        ensure!(
            info.desktop_protocol == "hermes-gateway-v1"
                && info.terminal_backend == "local"
                && info.profile_id == self.profile_id
                && info.profile_name == self.profile
                && info.config_warning.is_none()
                && info.project.is_none()
                && info.source == self.policy.source
                && info.cwd == self.policy.cwd
                && info.provider == self.policy.provider
                && info.model == self.policy.model
                && info.launch_request == self.policy,
            "The gateway route or policy differs from the review"
        );
        ensure!(!info.lazy, "{UNLOADED}");
        ensure!(
            !info.yolo
                && info.tool_count == 0
                && info.enabled_toolsets.is_empty()
                && info.skills.is_empty()
                && info.tools.is_empty()
                && info.mcp_servers.is_empty(),
            "The gateway did not confirm an empty tool inventory"
        );
        let actual: Inventory = decode(owner_inventory)?;
        ensure!(
            actual.profile_id == self.profile_id
                && actual.session_id == reply.session_id
                && actual.authority_epoch == reply.authority_epoch
                && actual.cwd == self.policy.cwd
                && actual.provider == self.policy.provider
                && actual.model == self.policy.model
                && actual.tools == 0
                && actual.toolsets == 0
                && actual.skills == 0
                && actual.mcp_servers == 0
                && actual.hooks == 0,
            "The agent inventory does not confirm the isolated session"
        );
        Ok(Session {
            identity: Identity {
                profile_id: self.profile_id,
                session_id: reply.session_id,
            },
            epoch: reply.authority_epoch,
        })
    }
}

#[derive(Deserialize, PartialEq, Eq)]
struct Identity {
    profile_id: String,
    session_id: String,
}

#[derive(Deserialize)]
struct Turn {
    #[serde(rename = "ref")]
    identity: Identity,
    authority_epoch: u64,
    admission_id: String,
    sequence: u64,
    // The canonical response includes this even when null. A missing field
    // cannot establish that a queued admission was never claimed.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    execution_generation: Option<u64>,
}

#[derive(Deserialize)]
struct Receipt {
    #[serde(flatten)]
    turn: Turn,
    status: String,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    outcome: Option<String>,
}

impl Receipt {
    fn active(&self) -> bool {
        self.outcome.is_none()
            && matches!(
                (self.status.as_str(), self.turn.execution_generation),
                ("queued", None) | ("started", Some(1..))
            )
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OwnerLookup {
    principal_id: String,
    input_id: String,
    turn: Turn,
}

pub struct Session {
    identity: Identity,
    epoch: u64,
}

impl Session {
    fn identify(self, turn: Turn) -> Result<Admission> {
        ensure!(
            turn.identity == self.identity
                && turn.authority_epoch == self.epoch
                && super::valid_name(&turn.admission_id, b"._-")
                && turn.sequence > 0
                && turn.execution_generation != Some(0),
            "Unconfirmed gateway admission"
        );
        Ok(Admission(turn))
    }

    /// Bind once to the prompt.submit response.
    pub fn bind(self, bytes: &[u8]) -> Result<Admission> {
        let receipt: Receipt = decode(bytes)?;
        ensure!(receipt.active(), "Unconfirmed gateway admission");
        self.identify(receipt.turn)
    }

    /// After a lost reply, use the principal and unique input ID recorded
    /// before dispatch. Only the trusted owner can look up the exact row.
    /// A viewer's pending list has no principal and omits settled admissions.
    /// Missing evidence never permits a retry or session-wide cancellation.
    pub fn recover(
        self,
        principal: &str,
        input_id: &str,
        owner_record: &[u8],
    ) -> Result<Admission> {
        let record: OwnerLookup = decode(owner_record)?;
        ensure!(
            !principal.trim().is_empty()
                && principal == record.principal_id
                && super::valid_name(input_id, b"._-")
                && input_id == record.input_id,
            "Gateway input lookup unconfirmed. Keep the slot reserved."
        );
        self.identify(record.turn)
    }
}

/// Identifies only the admitted turn. Keep it for prompt.receipt after
/// prompt.cancel. A request to stop or a closed transport is never proof.
pub struct Admission(Turn);
impl Admission {
    pub fn params(&self) -> serde_json::Value {
        serde_json::json!({"session_id": self.0.identity.session_id, "admission_id": self.0.admission_id})
    }

    fn matches(&self, turn: &Turn) -> bool {
        turn.identity == self.0.identity
            && turn.admission_id == self.0.admission_id
            && turn.authority_epoch == self.0.authority_epoch
            && turn.sequence == self.0.sequence
    }

    /// A worker can claim the queue entry during reconnect. Pin its first
    /// observed generation. Never move backwards or follow a restarted turn.
    pub fn observe(&mut self, bytes: &[u8]) -> Result<()> {
        let current: Receipt = decode(bytes)?;
        ensure!(
            current.active()
                && self.matches(&current.turn)
                && (self.0.execution_generation.is_none()
                    || self.0.execution_generation == current.turn.execution_generation),
            "Gateway admission changed. Keep the slot reserved."
        );
        self.0.execution_generation = current.turn.execution_generation;
        Ok(())
    }

    pub fn confirm_stop(&self, bytes: &[u8]) -> Result<()> {
        let end: Receipt = decode(bytes)?;
        ensure!(
            self.matches(&end.turn)
                && end.turn.execution_generation == self.0.execution_generation
                && end.status == "terminal"
                && matches!(
                    (end.outcome.as_deref(), end.turn.execution_generation),
                    (Some("cancelled"), _) | (Some("interrupted"), Some(1..))
                ),
            "Gateway stop unconfirmed. Keep the slot reserved."
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn review() -> Review {
        let cwd = if cfg!(windows) {
            r"C:\sandbox"
        } else {
            "/sandbox"
        };
        let home = Path::new(cwd).with_file_name("private profile");
        Review::new("isolated", &home, Path::new(cwd), "lab", "lab/model").unwrap()
    }
    fn snapshot() -> Value {
        let mut policy = review().create_params("test-1").unwrap();
        for key in ["request_id", "profile"] {
            policy.as_object_mut().unwrap().remove(key);
        }
        json!({
            "session_id": "session-1", "authority_epoch": 10,
            "stored_session_id":"session-1", "replay_epoch":"epoch-1",
            "last_sequence":0, "subscription_id":"subscription-1", "revision":0, "execution_generation":0,
            "messages": [], "message_count": 0, "running":false, "pending":[],
            "prompts":[], "open_requests":[],
            "messages_omitted":false, "display_messages":[], "queue_held":false, "todo_state":null,
            "info": {"desktop_protocol":"hermes-gateway-v1","terminal_backend":"local", "profile_id":review().profile_id,
                "profile_name":"isolated","config_warning":null,"project":null,
                "source":"oneshot","model":"lab/model","provider":"lab","cwd":policy["cwd"],
                "launch_request":policy,"tools":{},"tool_count":0,"enabled_toolsets":[],"skills":{},"mcp_servers":[],"lazy":false,"yolo":false}
        })
    }
    fn inventory() -> Value {
        json!({
            "profile_id": review().profile_id, "session_id": "session-1", "authority_epoch": 10,
            "cwd": review().policy.cwd, "provider": "lab", "model": "lab/model",
            "tools": 0, "toolsets": 0, "skills": 0, "mcp_servers": 0, "hooks": 0
        })
    }
    fn bytes(v: &Value) -> Vec<u8> {
        serde_json::to_vec(v).unwrap()
    }
    fn started() -> Value {
        json!({"ref":{"session_id":"session-1","profile_id":review().profile_id},"authority_epoch":10,
            "admission_id":"turn-1","sequence":1,"execution_generation":4,"status":"started","outcome":null})
    }

    #[test]
    fn tools_must_be_explicitly_off_in_the_request_and_effective_session() {
        let create = review().create_params("test-1").unwrap();
        assert_eq!(create["toolsets"], json!([]));
        assert_eq!(create["profile"], "isolated");
        assert!(create.get("text").is_none() && create.get("api_key").is_none());
        assert!(
            review()
                .inspect(&bytes(&snapshot()), &bytes(&inventory()))
                .is_ok()
        );
        for (key, value) in [
            ("/stored_session_id", json!("other")),
            ("/authority_epoch", json!(0)),
            ("/info/terminal_backend", json!("other")),
            ("/info/tools", json!({"file":["PRIVATE"]})),
            ("/info/enabled_toolsets", json!(["PRIVATE"])),
            ("/info/skills", json!({"unknown":["PRIVATE"]})),
            ("/info/tool_count", json!(1)),
            ("/info/mcp_servers", json!(["PRIVATE"])),
            ("/info/lazy", json!(true)),
            ("/info/yolo", json!(true)),
            ("/info/launch_request/toolsets", json!(null)),
            ("/info/launch_request/safe_mode", json!(false)),
            ("/info/launch_request/ignore_rules", json!(false)),
            ("/info/launch_request/ignore_user_config", json!(false)),
            ("/info/launch_request/accept_hooks", json!(true)),
            ("/info/profile_id", json!("other")),
            ("/info/profile_name", json!("other")),
            ("/info/project", json!({"path":"PRIVATE"})),
            ("/info/config_warning", json!("PRIVATE")),
            ("/messages_omitted", json!(true)),
            ("/display_messages", json!(["PRIVATE"])),
            ("/execution_generation", json!(1)),
            ("/queue_held", json!(true)),
            ("/todo_state", json!({"item":"PRIVATE"})),
            ("/info/provider", json!("other")),
            ("/info/model", json!("other")),
            ("/info/cwd", json!("PRIVATE")),
            ("/messages", json!(["PRIVATE"])),
            ("/running", json!(true)),
            ("/pending", json!([1])),
            ("/open_requests", json!([1])),
            ("/prompts", json!([1])),
        ] {
            let mut next = snapshot();
            *next.pointer_mut(key).unwrap() = value;
            let error = review()
                .inspect(&bytes(&next), &bytes(&inventory()))
                .err()
                .expect(key);
            assert!(!format!("{error:#}").contains("PRIVATE"));
        }
        for key in [
            "tools",
            "tool_count",
            "mcp_servers",
            "lazy",
            "launch_request",
        ] {
            let mut next = snapshot();
            next["info"].as_object_mut().unwrap().remove(key);
            assert!(
                review()
                    .inspect(&bytes(&next), &bytes(&inventory()))
                    .is_err()
            );
        }
    }

    #[test]
    fn gateway_banner_alone_cannot_prove_an_empty_inventory() {
        let raw = bytes(&snapshot());
        assert!(review().inspect(&raw, &[]).is_err());
        for (key, value) in inventory().as_object().unwrap() {
            let mut missing = inventory();
            missing.as_object_mut().unwrap().remove(key);
            assert!(review().inspect(&raw, &bytes(&missing)).is_err(), "{key}");
            let mut changed = inventory();
            changed[key] = if value.is_number() {
                json!(1)
            } else {
                json!("PRIVATE")
            };
            let error = review().inspect(&raw, &bytes(&changed)).err().expect(key);
            assert!(!format!("{error:#}").contains("PRIVATE"));
        }
    }

    fn installed(root: &Path, home: &Path, script: &str, input: &Value) {
        run_probe(root, home, script, input, 0);
    }

    fn run_probe(root: &Path, home: &Path, script: &str, input: &Value, expected_exit: i32) {
        use crate::codex::process::Owned;
        use std::{
            io::Write,
            process::{Command, Stdio},
            time::{Duration, Instant},
        };
        let python = std::path::PathBuf::from(std::env::var_os("MANDOOR_HERMES_PYTHON").unwrap());
        let source = std::path::PathBuf::from(std::env::var_os("MANDOOR_HERMES_SOURCE").unwrap());
        assert!(python.is_absolute() && source.is_absolute());
        let mut command = Command::new(python);
        command
            .args(["-I", "-B", "-c", script])
            .arg(source)
            .current_dir(root)
            .env_clear()
            .env("HOME", root)
            .env("USERPROFILE", root)
            .env("HERMES_HOME", home)
            .env("HERMES_DISABLE_LAZY_INSTALLS", "1")
            .env("HERMES_SAFE_MODE", "1")
            .env("HERMES_IGNORE_USER_CONFIG", "1")
            .stdin(Stdio::piped());
        for key in ["TMPDIR", "TMP", "TEMP", "APPDATA", "LOCALAPPDATA"] {
            command.env(key, root);
        }
        #[cfg(windows)]
        if let Some(win) = std::env::var_os("SystemRoot") {
            command.env("SystemRoot", win);
        }
        let mut child = Owned::spawn(&mut command).unwrap();
        child
            .child
            .stdin
            .take()
            .unwrap()
            .write_all(&bytes(input))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                assert_eq!(status.code(), Some(expected_exit), "Unexpected Hermes exit");
                break;
            }
            assert!(Instant::now() < deadline, "Offline Hermes check timed out");
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    #[test]
    #[ignore = "restarts a disposable offline Hermes owner after an abrupt process exit"]
    fn hermes_installed_crash_keeps_the_original_claim_unconfirmed() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let home = root.join(".hermes/profiles/isolated");
        let work = root.join("work");
        let mut input = Review::new("isolated", &home, &work, "lab", "lab/model")
            .unwrap()
            .create_params("crash-1")
            .unwrap();
        let script = include_str!("../../tests/fixtures/hermes_gateway.py");
        input["_offline_phase"] = json!("crash");
        run_probe(&root, &home, script, &input, 73);
        let before: Receipt = decode(&std::fs::read(root.join("before-crash")).unwrap()).unwrap();
        assert!(before.active() && before.status == "started");
        let mut admission = Admission(before.turn);
        installed(&root, &home, script, &json!({"_offline_phase": "recover"}));
        let bytes = std::fs::read(root.join("after-crash")).unwrap();
        let after: Receipt = decode(&bytes).unwrap();
        assert!(admission.matches(&after.turn));
        assert_eq!(
            admission.0.execution_generation,
            after.turn.execution_generation
        );
        assert_eq!(after.status, "unknown");
        assert!(admission.observe(&bytes).is_err());
        assert!(admission.confirm_stop(&bytes).is_err());
        assert!(work.read_dir().unwrap().next().is_none());
        temp.close().unwrap();
    }

    #[test]
    #[ignore = "imports a trusted Hermes installation and loads a local agent without submitting a prompt"]
    fn hermes_installed_gateway_inventory_and_disposable_ledger() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let home = root.join(".hermes/profiles/isolated");
        let work = root.join("work");
        let isolation = || Review::new("isolated", &home, &work, "lab", "lab/model").unwrap();
        let params = isolation().create_params("offline-1").unwrap();
        installed(
            &root,
            &home,
            include_str!("../../tests/fixtures/hermes_gateway.py"),
            &params,
        );
        let direct = std::fs::read(root.join("inventory")).unwrap();
        for phase in ["created", "resumed"] {
            let raw = std::fs::read(root.join(phase)).unwrap();
            let snapshot: Snapshot = decode(&raw).unwrap();
            assert_eq!(snapshot.info.tool_count, 0);
            assert!(snapshot.info.enabled_toolsets.is_empty());
            let error = isolation()
                .inspect(&raw, &direct)
                .err()
                .expect("Lazy gateway was admitted");
            assert_eq!(error.to_string(), UNLOADED);
            println!(
                "Hermes {phase} an empty session. Zero forecast tools, loaded inventory unconfirmed."
            );
        }
        let loaded = std::fs::read(root.join("loaded")).unwrap();
        let session = || isolation().inspect(&loaded, &direct).unwrap();
        // The safe scheduler selects a separate process. Run its installed
        // constructor on a synthetic claim, stopping at the turn boundary.
        // A successful check is not a permit for a different live child.
        installed(
            &root,
            &home,
            include_str!("../../tests/fixtures/hermes_gateway.py"),
            &json!({"_offline_phase": "child"}),
        );
        let worker = std::fs::read(root.join("worker-inventory")).unwrap();
        isolation().inspect(&loaded, &worker).unwrap();
        let mut changed: Value = decode(&worker).unwrap();
        changed["model"] = json!("changed");
        assert!(isolation().inspect(&loaded, &bytes(&changed)).is_err());
        let ledger: Value = decode(&std::fs::read(root.join("ledger")).unwrap()).unwrap();
        let recover = |label: &str, suffix: &str| {
            let record = &ledger[format!("{label}{suffix}_lookup")];
            session()
                .recover(ledger["principal"].as_str().unwrap(), label, &bytes(record))
                .unwrap()
        };
        let mut queued = recover("queued", "");
        let mut claimed = recover("started", "");
        assert!(queued.observe(&bytes(&ledger["started"])).is_err());
        queued.observe(&bytes(&ledger["queued"])).unwrap();
        claimed.observe(&bytes(&ledger["started"])).unwrap();
        assert_eq!(queued.params(), ledger["queued_target"]);
        assert_eq!(claimed.params(), ledger["started_target"]);
        let cancelled = bytes(&ledger["queued_end"]);
        let interrupted = bytes(&ledger["started_end"]);
        queued.confirm_stop(&cancelled).unwrap();
        claimed.confirm_stop(&interrupted).unwrap();
        recover("queued", "_end").confirm_stop(&cancelled).unwrap();
        recover("started", "_end")
            .confirm_stop(&interrupted)
            .unwrap();
        assert!(queued.confirm_stop(&interrupted).is_err());
        assert!(claimed.confirm_stop(&cancelled).is_err());
        // A replacement owner reports the original epoch for an uncertain
        // claim. Even a perfectly matching turn cannot prove that it stopped.
        let mut lost = recover("lost-owner", "");
        let unknown = bytes(&ledger["lost-owner_end"]);
        let receipt: Receipt = decode(&unknown).unwrap();
        assert_eq!(receipt.status, "unknown");
        assert!(lost.matches(&receipt.turn));
        assert_eq!(
            lost.0.execution_generation,
            receipt.turn.execution_generation
        );
        assert!(lost.observe(&unknown).is_err());
        assert!(lost.confirm_stop(&unknown).is_err());
        assert!(session().bind(&unknown).is_err());
        println!(
            "Refused a separate managed worker. Confirmed cancellation and interruption, kept the lost owner's claim reserved."
        );
        assert!(work.read_dir().unwrap().next().is_none());
        temp.close().unwrap();
    }

    /// Opt-in offline compatibility test. Import only the selected local
    /// installation. No gateway process, model, account or project is used.
    #[test]
    #[ignore = "requires the Hermes source directory and its Python interpreter"]
    fn hermes_installed_schema_and_empty_tool_policy() {
        let temp = tempfile::tempdir().unwrap();
        let target = review()
            .inspect(&bytes(&snapshot()), &bytes(&inventory()))
            .unwrap()
            .bind(&bytes(&started()))
            .unwrap();
        let input = json!({"create": review().create_params("test-1").unwrap(),
            "target": target.params(), "snapshot":snapshot(), "receipt":started()});
        installed(
            temp.path(),
            temp.path(),
            include_str!("../../tests/fixtures/hermes_contract.py"),
            &input,
        );
    }

    #[test]
    fn lost_reply_requires_owner_lookup_and_pins_the_first_claim() {
        let session = || {
            review()
                .inspect(&bytes(&snapshot()), &bytes(&inventory()))
                .unwrap()
        };
        let mut turn = started();
        for key in ["status", "outcome"] {
            turn.as_object_mut().unwrap().remove(key);
        }
        turn["execution_generation"] = Value::Null;
        let lookup = json!({"principal_id":"owner", "input_id":"input-3", "turn": turn});
        let recover = |row: &Value| session().recover("owner", "input-3", &bytes(row));
        for (path, value) in [
            ("/principal_id", json!("PRIVATE")),
            ("/input_id", json!("other")),
            ("/turn/ref/session_id", json!("other")),
            ("/turn/ref/profile_id", json!("other")),
            ("/turn/authority_epoch", json!(11)),
            ("/turn/execution_generation", json!(0)),
            ("/turn/sequence", json!(0)),
            ("/turn/admission_id", json!("")),
        ] {
            let mut other = lookup.clone();
            *other.pointer_mut(path).unwrap() = value;
            let error = recover(&other).err().expect(path);
            assert!(!format!("{error:#}").contains("PRIVATE"));
        }
        assert!(recover(&Value::Null).is_err());
        assert!(recover(&started()).is_err());
        let mut queued = started();
        queued["execution_generation"] = Value::Null;
        queued["status"] = "queued".into();
        let mut admission = recover(&lookup).unwrap();
        admission.observe(&bytes(&queued)).unwrap();
        let mut terminal = started();
        terminal["status"] = "terminal".into();
        terminal["outcome"] = "interrupted".into();
        assert!(admission.confirm_stop(&bytes(&terminal)).is_err());
        assert!(admission.observe(&bytes(&terminal)).is_err());
        for (key, value) in [
            ("admission_id", json!("different")),
            ("sequence", json!(2)),
            ("execution_generation", json!(0)),
            ("status", json!("unknown")),
            ("outcome", json!("completed")),
        ] {
            let mut other = started();
            other[key] = value;
            assert!(admission.observe(&bytes(&other)).is_err(), "{key}");
        }
        admission.observe(&bytes(&started())).unwrap();
        assert!(admission.observe(&bytes(&queued)).is_err());
        let mut restarted = started();
        restarted["execution_generation"] = json!(5);
        assert!(admission.observe(&bytes(&restarted)).is_err());
        admission.confirm_stop(&bytes(&terminal)).unwrap();
    }

    #[test]
    fn cancellation_needs_the_same_admission_and_a_terminal_receipt() {
        let session = || {
            review()
                .inspect(&bytes(&snapshot()), &bytes(&inventory()))
                .unwrap()
        };
        let receipt = started();
        let admission = session().bind(&bytes(&receipt)).unwrap();
        assert_eq!(
            admission.params(),
            json!({"session_id":"session-1","admission_id":"turn-1"})
        );
        assert!(admission.confirm_stop(&bytes(&receipt)).is_err());
        let mut terminal = started();
        terminal["status"] = "terminal".into();
        terminal["outcome"] = "interrupted".into();
        admission.confirm_stop(&bytes(&terminal)).unwrap();
        assert!(session().bind(&bytes(&terminal)).is_err());
        for (key, value) in [
            ("/ref/session_id", json!("another")),
            ("/ref/profile_id", json!("other")),
            ("/authority_epoch", json!(11)),
            ("/execution_generation", json!(5)),
            ("/sequence", json!(2)),
            ("/admission_id", json!("turn-2")),
            ("/status", json!("unknown")),
            ("/outcome", json!("completed")),
            ("/outcome", Value::Null),
        ] {
            let mut other = terminal.clone();
            *other.pointer_mut(key).unwrap() = value;
            assert!(admission.confirm_stop(&bytes(&other)).is_err(), "{key}");
        }
        let mut queued = started();
        queued["status"] = "queued".into();
        assert!(session().bind(&bytes(&queued)).is_err());
        queued["execution_generation"] = Value::Null;
        let admission = session().bind(&bytes(&queued)).unwrap();
        queued["status"] = "terminal".into();
        queued["outcome"] = "cancelled".into();
        admission.confirm_stop(&bytes(&queued)).unwrap();
        queued
            .as_object_mut()
            .unwrap()
            .remove("execution_generation");
        assert!(admission.confirm_stop(&bytes(&queued)).is_err());
    }
}
