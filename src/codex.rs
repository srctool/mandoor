//! Explicitly enabled, non-interactive Codex CLI for reviewed Ask and Plan runs.
//! Only the prompt and resolved context cross the process boundary.
use crate::{config::*, engine::*};
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};
pub(crate) mod process;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Binary {
    path: PathBuf,
    len: u64,
    modified: SystemTime,
}

impl Binary {
    pub fn resolve(path: &Path) -> Result<Self> {
        let name = if cfg!(windows) { "codex.exe" } else { "codex" };
        ensure!(
            path.is_absolute() && path.file_name() == Some(OsStr::new(name)),
            "Select the absolute path to the trusted {name} executable"
        );
        let path = path.canonicalize().context("Cannot locate Codex CLI")?;
        let metadata = path.metadata()?;
        ensure!(metadata.is_file(), "Expected a CLI executable");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            ensure!(
                metadata.permissions().mode() & 0o111 != 0,
                "Codex CLI is not executable"
            );
        }
        Ok(Self {
            path,
            len: metadata.len(),
            modified: metadata.modified()?,
        })
    }
    fn command(&self, dir: &Path) -> Command {
        let mut cmd = Command::new(&self.path);
        cmd.current_dir(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // Exclude inherited tokens, proxy overrides, agent configuration, dynamic
        // loader variables, and project-specific environment from child processes.
        cmd.env_clear();
        for key in [
            "HOME",
            "USER",
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
            "CODEX_HOME",
            "TMPDIR",
            "TEMP",
            "TMP",
            "SystemRoot",
            "SystemDrive",
            "LANG",
        ] {
            if let Some(value) = std::env::var_os(key) {
                cmd.env(key, value);
            }
        }
        #[cfg(unix)]
        cmd.env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        cmd
    }

    fn exec(&self, dir: &Path) -> Command {
        let mut cmd = self.command(dir);
        cmd.args([
            "--ask-for-approval",
            "never",
            "exec",
            "--json",
            "--ephemeral",
            "--ignore-user-config",
            "--skip-git-repo-check",
            "--sandbox",
            "read-only",
            "--web-search",
            "disabled",
            "--no-read-memories",
            "--no-subagents",
        ]);
        for name in [
            "shell_tool",
            "unified_exec",
            "plugins",
            "apps",
            "hooks",
            "computer_use",
            "browser_use",
            "image_generation",
            "multi_agent_v2",
        ] {
            cmd.args(["--disable", name]);
        }
        cmd
    }

    fn probe(&self, dir: &Path) -> Result<()> {
        check_command(self.exec(dir).arg("--version"))
            .context("Codex CLI does not accept the required read-only flags")?;
        check_command(self.command(dir).args(["login", "status"]))
            .context("Codex login unavailable. Sign in using codex login in your terminal.")?;
        Ok(())
    }
}

pub fn inspect(path: &Path) -> Result<()> {
    let binary = Binary::resolve(path)?;
    let temp = tempfile::tempdir()?;
    binary.probe(temp.path())
}

fn check_command(cmd: &mut Command) -> Result<()> {
    let mut child = process::Owned::spawn(cmd)?;
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        if let Some(status) = child.try_wait()? {
            ensure!(status.success(), "CLI exited unsuccessfully");
            return Ok(());
        }
        if Instant::now() >= deadline {
            bail!("Codex preflight timed out");
        }
        thread::sleep(Duration::from_millis(25));
    }
}

pub(crate) fn validate(config: &Resolved, mode: RunMode, scenario: Scenario) -> Result<()> {
    ensure!(
        mode.read_only() && config.writes == Policy::Deny,
        "Codex supports read-only Ask and Plan only. Task execution is disabled."
    );
    ensure!(
        scenario == Scenario::Complete,
        "Choose a mock agent to run a simulation scenario"
    );
    ensure!(
        !config.model.is_empty()
            && config.model.len() <= 128
            && config.model.as_bytes()[0].is_ascii_alphanumeric()
            && config
                .model
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)),
        "Choose a valid Codex model name or leave it blank"
    );
    Ok(())
}

fn prompt(task: &Task, w: &Worker) -> String {
    let goal = match task.mode {
        RunMode::Ask => "Answer the question. Cite supplied references when relevant.",
        RunMode::Plan => {
            "Propose steps, affected areas, risks and acceptance checks. Stop after the plan."
        }
        RunMode::Task => unreachable!(),
    };
    // One proposal per task leaves no choice between lists.
    let goal = if !task.roles.is_empty() && task.workers.first() == Some(&w.id) {
        format!("{goal} {}", crate::proposal::request(&task.roles))
    } else {
        goal.to_owned()
    };
    format!(
        "Read-only {:?} for {}. {goal}\nUse only the supplied context. Do not run tools, change files, or perform external actions. Explain any missing context.\n\nRole: {}\n{}\n\nUser prompt:\n{}",
        task.mode, task.project_name, w.config.name, w.config.context, task.description
    )
}

const MAX_LINE: u64 = 1024 * 1024;
const MAX_ANSWER: usize = 64 * 1024;
enum Signal {
    Dispatch(u32, mpsc::Sender<()>),
    Ready(String),
    Message(String),
    Usage(TokenUsage),
    End(Status, String),
}
type Outcome = (Status, String);

// Live observations belong to the current process, never to the replay log.
// Use monotonic time so changing the system clock cannot trigger an alert.
#[derive(Debug)]
struct Monitor {
    start: Instant,
    activity: AtomicU64,
    checked: AtomicU64,
}

impl Monitor {
    fn new() -> Self {
        Self {
            start: Instant::now(),
            activity: AtomicU64::new(0),
            checked: AtomicU64::new(0),
        }
    }
    fn elapsed(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }
    fn snapshot(&self, threshold: u32) -> Health {
        let now = self.elapsed();
        let quiet_seconds = now.saturating_sub(self.activity.load(Ordering::Relaxed)) / 1000;
        let probe = self.checked.load(Ordering::Relaxed);
        Health {
            quiet_seconds,
            warning: quiet_seconds >= u64::from(threshold),
            process_live: probe > 0 && now.saturating_sub(probe) <= 2000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Health {
    pub quiet_seconds: u64,
    pub warning: bool,
    pub process_live: bool,
}

fn read_events(
    stdout: impl io::Read,
    tx: &SyncSender<Signal>,
    monitor: &Monitor,
) -> Result<String> {
    use std::io::Read;
    let mut input = BufReader::new(stdout);
    let mut line = Vec::new();
    let mut started = false;
    let mut complete = false;
    let mut answer = None;
    let mut updates = 0;
    loop {
        line.clear();
        if input
            .by_ref()
            .take(MAX_LINE + 1)
            .read_until(b'\n', &mut line)?
            == 0
        {
            break;
        }
        ensure!(line.len() as u64 <= MAX_LINE, "Codex event exceeded 1 MiB");
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        // Never forward arbitrary JSON, stderr, raw tool output or reasoning.
        let value: serde_json::Value = serde_json::from_slice(&line)
            .map_err(|_| anyhow::anyhow!("Invalid Codex JSONL event"))?;
        match value["type"].as_str() {
            Some("thread.started") => {
                let id = value["thread_id"]
                    .as_str()
                    .context("Missing Codex thread ID")?;
                ensure!(
                    !started && valid_id(id),
                    "Invalid or duplicate Codex thread"
                );
                started = true;
                tx.try_send(Signal::Ready(id.into()))
                    .map_err(|_| anyhow::anyhow!("Runtime unavailable"))?;
            }
            Some("item.completed" | "item.started" | "item.updated") => {
                ensure!(started && !complete, "Unexpected Codex event order");
                let item = &value["item"];
                match item["type"].as_str() {
                    Some("agent_message") if value["type"] == "item.completed" => {
                        let text = item["text"].as_str().context("Missing response text")?;
                        ensure!(text.len() <= MAX_ANSWER, "Codex answer exceeded 64 KiB");
                        let text: String = text
                            .chars()
                            .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
                            .collect();
                        if updates < 8 {
                            let _ = tx.try_send(Signal::Message(text.clone()));
                            updates += 1;
                        }
                        answer = Some(text);
                    }
                    Some("reasoning" | "agent_message" | "todo_list" | "plan") => {}
                    _ => bail!("Unsupported tool or interaction in a read-only run"),
                }
            }
            Some("turn.completed") => {
                ensure!(started && !complete, "Unexpected Codex completion");
                complete = true;
                // Usage is optional metadata. Never estimate missing values or
                // persist arbitrary provider fields with the reviewed answer.
                if let Ok(usage) = serde_json::from_value(value["usage"].clone()) {
                    let _ = tx.try_send(Signal::Usage(usage));
                }
            }
            Some("turn.failed" | "error") => bail!(
                "Codex reported an error. Verify login, connectivity, model and usage limits."
            ),
            Some("turn.started") if started && !complete => {}
            _ => bail!("Unrecognized Codex protocol event"),
        }
        monitor.activity.store(monitor.elapsed(), Ordering::Relaxed);
    }
    ensure!(complete, "Codex ended before confirming the turn");
    answer
        .filter(|s| !s.trim().is_empty())
        .context("Codex returned no answer")
}

fn execute(
    binary: &Binary,
    task: &Task,
    worker: &Worker,
    tx: &SyncSender<Signal>,
    cancel: Arc<AtomicBool>,
    monitor: Arc<Monitor>,
) -> Result<Outcome> {
    validate(&worker.config, task.mode, worker.scenario)?;
    let dir = tempfile::tempdir()?;
    ensure!(
        Binary::resolve(&binary.path)? == *binary,
        "Codex executable changed after review"
    );
    binary.probe(dir.path())?;
    ensure!(
        Binary::resolve(&binary.path)? == *binary,
        "Codex changed during preflight"
    );
    if cancel.load(Ordering::Acquire) {
        return Ok((Status::Cancelled, "Cancelled before dispatch".into()));
    }
    let mut cmd = binary.exec(dir.path());
    if worker.config.model != "default" {
        cmd.arg("--model").arg(&worker.config.model);
    }
    cmd.arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = process::Owned::spawn(&mut cmd).context("Cannot start Codex")?;
    // Keep stdin closed to project data until the runtime has durably
    // recorded process ownership. Dropping the gate aborts the dispatch.
    let (gate, permission) = mpsc::channel();
    tx.send(Signal::Dispatch(child.child.id(), gate))
        .map_err(|_| anyhow::anyhow!("Runtime disconnected"))?;
    if permission.recv().is_err() || cancel.load(Ordering::Acquire) {
        child.stop()?;
        return Ok((Status::Cancelled, "Cancelled before prompt delivery".into()));
    }
    let stdout = child.child.stdout.take().unwrap();
    let mut stderr = child.child.stderr.take().unwrap();
    let mut stdin = child.child.stdin.take().unwrap();
    let prompt = prompt(task, worker);
    let output = tx.clone();
    let drain = thread::spawn(move || io::copy(&mut stderr, &mut io::sink()));
    let protocol_failure = Arc::new(AtomicBool::new(false));
    let failed = protocol_failure.clone();
    let activity = monitor.clone();
    monitor.activity.store(monitor.elapsed(), Ordering::Relaxed);
    let reader = thread::spawn(move || {
        let result = read_events(stdout, &output, &activity);
        failed.store(result.is_err(), Ordering::Release);
        result
    });
    let writer = thread::spawn(move || stdin.write_all(prompt.as_bytes()));
    let mut stopping = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Err(_) => return Ok(unknown()),
            Ok(None) => monitor.checked.store(monitor.elapsed(), Ordering::Relaxed),
        }
        // Valid EOF can precede a slow, clean shutdown. Only a rejected
        // event stream or an explicit cancellation warrants killing the job.
        stopping = cancel.load(Ordering::Acquire);
        if (stopping || protocol_failure.load(Ordering::Acquire)) && child.stop().is_err() {
            return Ok(unknown());
        }
        thread::sleep(Duration::from_millis(40));
    };
    for _ in 0..25 {
        if child.empty() && reader.is_finished() && drain.is_finished() && writer.is_finished() {
            break;
        }
        thread::sleep(Duration::from_millis(40));
    }
    if !child.empty() || !reader.is_finished() || !drain.is_finished() || !writer.is_finished() {
        return Ok(unknown());
    }
    if stopping {
        return Ok((Status::Cancelled, "Codex process stopped".into()));
    }
    let answer = reader
        .join()
        .map_err(|_| anyhow::anyhow!("Codex reader stopped"))??;
    ensure!(status.success(), "Codex process exited unsuccessfully");
    ensure!(
        matches!(writer.join(), Ok(Ok(()))),
        "Could not deliver the prompt"
    );
    Ok((Status::Completed, answer))
}
fn unknown() -> Outcome {
    (
        Status::Interrupted,
        "Codex termination unconfirmed. Slot held. Check the external session. No automatic retry."
            .into(),
    )
}

struct Running {
    monitor: Arc<Monitor>,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Signal>,
    duplicate_session: bool,
}
impl Drop for Running {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

#[derive(Default)]
pub(crate) struct Pool {
    active: BTreeMap<Id, Running>,
    pending: Vec<mpsc::Sender<()>>,
}
impl Pool {
    pub fn health(&self, state: &State, threshold: u32) -> BTreeMap<Id, Health> {
        self.active
            .iter()
            .filter_map(|(&id, job)| {
                let worker = state.workers.get(&id)?;
                (worker.backend_pid.is_some()
                    && matches!(worker.status(), Status::Starting | Status::Running))
                .then(|| (id, job.monitor.snapshot(threshold)))
            })
            .collect()
    }
    pub fn committed(&mut self) {
        for gate in self.pending.drain(..) {
            let _ = gate.send(());
        }
    }
    // Dispatch only attempts with a committed review and no delivery intent.
    // Re-check machine settings after every queue wait and cold restart.
    pub fn poll(
        &mut self,
        engine: &mut Engine,
        paths: &crate::paths::Paths,
        now: u64,
    ) -> Result<()> {
        let candidates = engine
            .state
            .workers
            .values()
            .filter(|w| {
                w.config.adapter == CODEX
                    && !self.active.contains_key(&w.id)
                    && matches!(w.status(), Status::Starting | Status::Stopping)
            })
            .map(|w| w.id)
            .collect::<Vec<_>>();
        for id in candidates {
            let worker = engine.state.worker(id)?.clone();
            ensure!(
                worker.backend_pid.is_none() && worker.backend_session.is_none(),
                "Codex dispatch already recorded"
            );
            if worker.status() == Status::Stopping {
                engine.transition(
                    id,
                    now,
                    Status::Cancelled,
                    "Cancelled before dispatch",
                    None,
                )?;
                continue;
            }
            let task = engine.state.tasks[&worker.task].clone();
            let current = Settings::codex(paths)
                .ok()
                .flatten()
                .and_then(|path| Binary::resolve(&path).ok());
            let Some(binary) = current.filter(|cli| Some(cli) == task.codex_cli.as_ref()) else {
                engine.transition(
                    id,
                    now,
                    Status::Failed,
                    "Codex CLI changed or was disabled. Review again.",
                    None,
                )?;
                continue;
            };
            let (tx, rx) = mpsc::sync_channel(12);
            let cancel = Arc::new(AtomicBool::new(false));
            let monitor = Arc::new(Monitor::new());
            self.active.insert(
                id,
                Running {
                    monitor: monitor.clone(),
                    cancel: cancel.clone(),
                    rx,
                    duplicate_session: false,
                },
            );
            thread::spawn(move || {
                let (status, message) = execute(&binary, &task, &worker, &tx, cancel, monitor)
                    .unwrap_or_else(|err| (Status::Failed, format!("{err:#}")));
                let _ = tx.send(Signal::End(status, message));
            });
        }
        let mut finished = vec![];
        for (&id, job) in &mut self.active {
            let stopping = engine.state.workers[&id].status() == Status::Stopping;
            if stopping {
                job.cancel.store(true, Ordering::Release);
            }
            loop {
                let event = match job.rx.try_recv() {
                    Ok(value) => value,
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        let (s, m) = unknown();
                        Signal::End(s, m)
                    }
                };
                match event {
                    Signal::Dispatch(pid, gate) if !stopping => {
                        engine.record(now, Change::CodexDispatch(id, pid))?;
                        self.pending.push(gate);
                    }
                    Signal::Ready(session) if !stopping => {
                        if engine
                            .state
                            .workers
                            .values()
                            .any(|w| w.backend_session.as_ref() == Some(&session))
                        {
                            // A bad provider ID must not terminate the runtime or
                            // attach a new response to an existing worker.
                            job.duplicate_session = true;
                            job.cancel.store(true, Ordering::Release);
                            continue;
                        }
                        engine.transition(
                            id,
                            now,
                            Status::Running,
                            "Codex connected. Waiting for response.",
                            None,
                        )?;
                        engine.record(now, Change::CodexThread(id, session))?;
                    }
                    Signal::Message(text) if !stopping && !job.duplicate_session => {
                        engine.record(now, Change::CodexMessage(id, text))?;
                    }
                    Signal::Usage(usage) if !stopping && !job.duplicate_session => {
                        engine.record(now, Change::CodexUsage(id, usage))?;
                    }
                    Signal::End(status, message) => {
                        if stopping && status != Status::Interrupted {
                            engine.transition(id, now, Status::Cancelled, "Codex stopped", None)?;
                        } else if job.duplicate_session && status != Status::Interrupted {
                            engine.transition(
                                id,
                                now,
                                Status::Failed,
                                "Codex reused an existing session ID",
                                None,
                            )?;
                        } else {
                            engine.transition(id, now, status, &message, None)?;
                        }
                        finished.push(id);
                        break;
                    }
                    _ => {}
                }
            }
        }
        for id in finished {
            self.active.remove(&id);
        }
        Ok(())
    }
}

pub(crate) fn close_interrupted(engine: &mut Engine, worker: Id, now: u64) -> Result<()> {
    let w = engine.state.worker(worker)?;
    ensure!(
        w.config.adapter == CODEX && w.status() == Status::Interrupted,
        "Only an interrupted Codex attempt can be closed"
    );
    let pid = w
        .backend_pid
        .context("Cannot verify the previous process identity.")?;
    ensure!(
        process::gone(pid),
        "Codex process may still be active. The slot is reserved. Check the process before retrying."
    );
    engine.transition(
        worker,
        now,
        Status::Failed,
        "Closed after interruption. Process ended, result unknown. No retry sent.",
        None,
    )?;
    engine.schedule(now)
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: &str = "{\"type\":\"thread.started\",\"thread_id\":\"test\"}\n";
    const MESSAGE: &str = "{\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\",\"text\":\"response\"}}\n";

    #[test]
    fn bounded_updates_leave_room_for_usage_and_final_answer() {
        let mut stream = String::from(START);
        stream.push_str(&MESSAGE.repeat(4000));
        stream.push_str(&MESSAGE.replace("response", "final"));
        stream.push_str(r#"{"type":"turn.completed","usage":{"input_tokens":41,"cached_input_tokens":18,"output_tokens":19,"ignored":"private"}}"#);
        let (tx, rx) = mpsc::sync_channel(12);
        assert_eq!(
            read_events(stream.as_bytes(), &tx, &Monitor::new()).unwrap(),
            "final"
        );
        assert!(matches!(rx.try_recv(), Ok(Signal::Ready(_))));
        for _ in 0..8 {
            assert!(matches!(rx.try_recv(), Ok(Signal::Message(_))));
        }
        let Ok(Signal::Usage(usage)) = rx.try_recv() else {
            panic!()
        };
        assert_eq!(
            (
                usage.input_tokens,
                usage.cached_input_tokens,
                usage.output_tokens
            ),
            (41, Some(18), 19)
        );
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn unexpected_tools_invalid_order_and_oversized_events_fail_closed() {
        let oversized = MESSAGE.replace("response", &"x".repeat(MAX_ANSWER + 1));
        let line = " ".repeat(MAX_LINE as usize + 1);
        for data in [
            MESSAGE.to_owned(),
            START.repeat(2),
            format!("{START}{MESSAGE}"),
            format!("{START}{oversized}"),
            format!("{START}{line}"),
            format!(
                r#"{START}{{"type":"item.started","item":{{"type":"command_execution","command":"private"}}}}"#
            ),
            format!(r#"{START}{{"type":"error","message":"private"}}"#),
        ] {
            let (tx, _rx) = mpsc::sync_channel(12);
            let error = read_events(data.as_bytes(), &tx, &Monitor::new()).unwrap_err();
            assert!(!error.to_string().contains("private"));
        }
    }
}
