//! Explicitly enabled, non-interactive Codex CLI for reviewed Ask and Plan runs.
//! Only the prompt and resolved context cross the process boundary.
use crate::{
    accounts::{self, Account},
    adapter::{Event as Signal, Interaction},
    config::*,
    engine::*,
    providers::{self, Pinned, Provider},
};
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
        Self::named(path, if cfg!(windows) { "codex.exe" } else { "codex" })
    }
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
    pub(crate) fn named(path: &Path, name: &str) -> Result<Self> {
        ensure!(
            path.is_absolute() && path.file_name() == Some(OsStr::new(name)),
            "Select the absolute path to the trusted {name} executable"
        );
        let path = path
            .canonicalize()
            .with_context(|| format!("Cannot locate {name}"))?;
        let metadata = path.metadata()?;
        ensure!(metadata.is_file(), "Expected a CLI executable");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            ensure!(
                metadata.permissions().mode() & 0o111 != 0,
                "{name} is not executable"
            );
        }
        Ok(Self {
            path,
            len: metadata.len(),
            modified: metadata.modified()?,
        })
    }
    fn command(&self, dir: &Path, account: Option<&Account>) -> Command {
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
        if let Some(account) = account {
            // Never change the parent's environment, even for concurrent workers.
            cmd.env("CODEX_HOME", &account.home);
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

    fn exec(&self, dir: &Path, account: Option<&Account>) -> Command {
        let mut cmd = self.command(dir, account);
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

    fn probe(&self, dir: &Path, account: Option<&Account>) -> Result<()> {
        check_command(self.exec(dir, account).arg("--version"))
            .context("Codex CLI does not accept the required read-only flags")?;
        check_command(self.command(dir, account).args(["login", "status"]))
            .context("Codex login unavailable. Sign in using codex login in your terminal.")?;
        Ok(())
    }
}

pub fn inspect(path: &Path) -> Result<()> {
    inspect_account(path, None)
}
pub fn inspect_account(path: &Path, account: Option<&Account>) -> Result<()> {
    let binary = Binary::resolve(path)?;
    let temp = tempfile::tempdir()?;
    binary.probe(temp.path(), account)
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
    let goal = if !task.roles.is_empty() && task.proposer() == Some(w.id) {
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
type Outcome = (Status, String);

#[derive(Debug)]
struct NoQuota;
impl std::fmt::Display for NoQuota {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Codex reported that credit or quota is exhausted")
    }
}
impl std::error::Error for NoQuota {}

// Only actual error envelopes can request an account change. Do not treat
// a transient rate limit or explanations in model output as exhaustion.
fn out_of_quota(event: &serde_json::Value) -> bool {
    let error = &event["error"];
    [&event["code"], &error["code"], &error["type"]]
        .iter()
        .any(|v| {
            matches!(
                v.as_str(),
                Some(
                    "insufficient_quota"
                        | "usage_limit_reached"
                        | "credits_exhausted"
                        | "credit_balance_exhausted"
                )
            )
        })
        || [&event["message"], &error["message"]]
            .iter()
            .filter_map(|v| v.as_str())
            .any(|m| {
                let m = m.trim_start().to_ascii_lowercase();
                [
                    "you've hit your usage limit",
                    "you have reached your usage limit",
                    "you exceeded your current quota",
                    "you are out of credits",
                ]
                .iter()
                .any(|s| m.starts_with(s))
            })
}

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

fn clean(text: &str) -> Result<String> {
    ensure!(text.len() <= MAX_ANSWER, "The answer exceeded 64 KiB");
    let text: String = text
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect();
    Ok(crate::logs::clean(&text))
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
        // Typed discriminators reject duplicate type fields, including a
        // second, benign item type after a command or file change.
        #[derive(serde::Deserialize)]
        struct Frame {
            #[serde(rename = "type")]
            kind: String,
            item: Option<Item>,
            thread_id: Option<String>,
            usage: Option<serde_json::Value>,
        }
        #[derive(serde::Deserialize)]
        struct Item {
            #[serde(rename = "type")]
            kind: String,
            text: Option<String>,
        }
        let frame: Frame = serde_json::from_slice(&line)
            .map_err(|_| anyhow::anyhow!("Invalid Codex JSONL event"))?;
        if let Some(action) = Interaction::from_kind(&frame.kind) {
            bail!(action);
        }
        match frame.kind.as_str() {
            "thread.started" => {
                let id = frame
                    .thread_id
                    .as_deref()
                    .context("Missing Codex thread ID")?;
                ensure!(
                    !started && valid_id(id),
                    "Invalid or duplicate Codex thread"
                );
                started = true;
                tx.try_send(Signal::Ready(id.into()))
                    .map_err(|_| anyhow::anyhow!("Runtime unavailable"))?;
            }
            "item.completed" | "item.started" | "item.updated" => {
                ensure!(started && !complete, "Unexpected Codex event order");
                let item = frame.item.context("Missing Codex item")?;
                if let Some(action) = Interaction::from_kind(&item.kind) {
                    bail!(action);
                }
                match item.kind.as_str() {
                    "agent_message" if frame.kind == "item.completed" => {
                        let text = item.text.as_deref().context("Missing response text")?;
                        let text = clean(text)?;
                        if updates < 8 {
                            let _ = tx.try_send(Signal::Message(text.clone()));
                            updates += 1;
                        }
                        answer = Some(text);
                    }
                    "reasoning" | "agent_message" | "todo_list" | "plan" => {}
                    _ => bail!("Unsupported tool or interaction in a read-only run"),
                }
            }
            "turn.completed" => {
                ensure!(started && !complete, "Unexpected Codex completion");
                complete = true;
                // Usage is optional metadata. Never estimate missing values or
                // persist arbitrary provider fields with the reviewed answer.
                if let Some(usage) = frame.usage.and_then(|v| serde_json::from_value(v).ok()) {
                    let _ = tx.try_send(Signal::Usage(usage));
                }
            }
            "turn.failed" | "error" => {
                if !complete && out_of_quota(&serde_json::from_slice(&line)?) {
                    return Err(NoQuota.into());
                }
                bail!(
                    "Codex reported an error. Verify login, connectivity, model and usage limits."
                )
            }
            "turn.started" if started && !complete => {}
            _ => bail!("Unrecognized Codex protocol event"),
        }
        monitor.activity.store(monitor.elapsed(), Ordering::Relaxed);
    }
    ensure!(complete, "Codex ended before confirming the turn");
    answer
        .filter(|s| !s.trim().is_empty())
        .context("Codex returned no answer")
}

/// The reviewed executable behind one worker.
enum Target {
    Codex(Binary, Option<Account>),
    Provider(Provider, Pinned),
}
impl Target {
    /// Match the current settings with the review. Queue waits and restarts
    /// can take long, so this runs again before every dispatch.
    fn find(task: &Task, worker: &Worker, paths: &crate::paths::Paths) -> Result<Self, String> {
        let settings = Settings::load(paths).ok().flatten().map(|(_, s)| s);
        let name = providers::label(&worker.config.adapter);
        if let Some(provider) = Provider::from_adapter(&worker.config.adapter) {
            return settings
                .and_then(|s| provider.pin(s.provider_clis.get(&provider)?).ok())
                .filter(|now| Some(now) == task.provider_clis.get(&provider))
                .map(|pinned| Self::Provider(provider, pinned))
                .ok_or_else(|| format!("{name} changed or was disabled. Review again."));
        }
        let binary = settings
            .as_ref()
            .and_then(|s| Binary::resolve(s.codex_cli.as_ref()?).ok())
            .filter(|cli| Some(cli) == task.codex_cli.as_ref())
            .ok_or("Codex CLI changed or was disabled. Review again.")?;
        let accounts = settings.map(|s| s.codex_accounts).unwrap_or_default();
        let account = accounts::find(&accounts, worker.config.account.as_deref())
            .map_err(|_| "Codex account changed or unavailable. Review again.")?;
        Ok(Self::Codex(binary, account.cloned()))
    }
    fn unchanged(&self) -> Result<()> {
        let same = match self {
            Self::Codex(binary, _) => Binary::resolve(&binary.path)? == *binary,
            Self::Provider(provider, pinned) => provider.pin(&pinned.install)? == *pinned,
        };
        ensure!(same, "{} changed after review", self.name());
        Ok(())
    }
    fn name(&self) -> &'static str {
        match self {
            Self::Codex(..) => "Codex",
            Self::Provider(provider, _) => provider.label(),
        }
    }
    fn probe(
        &self,
        dir: &Path,
        model: &str,
        cancel: &AtomicBool,
        trial: Option<&providers::isolation::TrialDirectories>,
    ) -> Result<()> {
        match self {
            Self::Codex(binary, account) => binary.probe(dir, account.as_ref()),
            Self::Provider(provider, pinned) => pinned.probe(*provider, model, cancel, trial),
        }
    }
    fn command(&self, dir: &Path, model: &str) -> Command {
        match self {
            Self::Codex(binary, account) => {
                let mut cmd = binary.exec(dir, account.as_ref());
                if model != "default" {
                    cmd.arg("--model").arg(model);
                }
                cmd.arg("-");
                cmd
            }
            Self::Provider(provider, pinned) => pinned.command(*provider, dir, model),
        }
    }
    fn owns_work(&self) -> bool {
        match self {
            Self::Codex(..) => true,
            Self::Provider(provider, _) => provider.owns_work(),
        }
    }
}

/// Publish the session and usage. Interim text stays out, because only the
/// final result has passed every check.
fn read_answer(
    provider: Provider,
    model: &str,
    workspace: Option<&Path>,
    stdout: impl io::Read,
    tx: &SyncSender<Signal>,
    monitor: &Monitor,
) -> Result<String> {
    let mut connected = false;
    let answer = providers::stream::read_in(
        provider,
        model,
        workspace,
        BufReader::new(stdout),
        |session| {
            monitor.activity.store(monitor.elapsed(), Ordering::Relaxed);
            let signal = match session {
                Some(id) => Signal::Ready(id.into()),
                None if !connected => Signal::Connected,
                None => return Ok(()),
            };
            connected = true;
            tx.try_send(signal)
                .map_err(|_| anyhow::anyhow!("Runtime unavailable"))
        },
    )?;
    let text = clean(&answer.text)?;
    let _ = tx.try_send(Signal::Usage(answer.usage));
    Ok(text)
}

/// Normalize reports from every external decoder at the same boundary.
/// A rejected interaction also aborts the reader. A disconnected runtime
/// cannot make the remainder of the stream eligible for acceptance.
fn decode(
    provider: Option<Provider>,
    model: &str,
    workspace: Option<&Path>,
    stdout: impl io::Read,
    tx: &SyncSender<Signal>,
    monitor: &Monitor,
) -> Result<String> {
    let result = match provider {
        None => read_events(stdout, tx, monitor),
        Some(provider) => read_answer(provider, model, workspace, stdout, tx, monitor),
    };
    if let Err(error) = &result
        && let Some(action) = error.downcast_ref::<Interaction>()
    {
        let _ = tx.try_send(Signal::Interaction(*action));
    }
    result
}

fn execute(
    target: Target,
    task: &Task,
    worker: &Worker,
    tx: &SyncSender<Signal>,
    cancel: Arc<AtomicBool>,
    monitor: Arc<Monitor>,
) -> Result<Outcome> {
    crate::preflight::verify(&worker.config, task.mode, worker.scenario)?;
    let name = target.name();
    let dir = tempfile::tempdir()?;
    target.unchanged()?;
    let isolation = matches!(target, Target::Provider(Provider::Claude, _))
        .then(|| providers::isolation::TrialDirectories::prepare(dir.path()))
        .transpose()?;
    target.probe(
        dir.path(),
        &worker.config.model,
        &cancel,
        isolation.as_ref(),
    )?;
    target.unchanged()?;
    if cancel.load(Ordering::Acquire) {
        return Ok((Status::Cancelled, "Cancelled before dispatch".into()));
    }
    let mut cmd = target.command(dir.path(), &worker.config.model);
    if let Some(trial) = &isolation {
        trial.verify()?;
        trial.apply(&mut cmd);
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child =
        process::Owned::spawn(&mut cmd).with_context(|| format!("Cannot start {name}"))?;
    // Keep stdin closed to project data until the runtime has durably
    // recorded process ownership. Dropping the gate aborts the dispatch.
    let (gate, permission) = mpsc::channel();
    tx.send(Signal::Dispatch(child.child.id(), gate))
        .map_err(|_| anyhow::anyhow!("Runtime disconnected"))?;
    if permission.recv().is_err() || cancel.load(Ordering::Acquire) {
        child.stop()?;
        return Ok((Status::Cancelled, "Cancelled before prompt delivery".into()));
    }
    // The prompt is on its way. From here on only a clean result proves that
    // a client without its own work has nothing left running elsewhere.
    let owned = target.owns_work();
    let route = OutputRoute {
        name,
        provider: match target {
            Target::Codex(..) => None,
            Target::Provider(p, _) => Some(p),
        },
        workspace: isolation.as_ref().map(|t| t.work().to_owned()),
    };
    let outcome = deliver(route, task, worker, tx, cancel, monitor, child);
    match outcome {
        Ok((Status::Completed, answer)) => {
            if let Some(trial) = isolation {
                trial.verify()?;
            }
            Ok((Status::Completed, answer))
        }
        _ if !owned => Ok((Status::Interrupted, detached(name))),
        other => other,
    }
}

struct OutputRoute {
    name: &'static str,
    provider: Option<Provider>,
    workspace: Option<PathBuf>,
}

fn deliver(
    route: OutputRoute,
    task: &Task,
    worker: &Worker,
    tx: &SyncSender<Signal>,
    cancel: Arc<AtomicBool>,
    monitor: Arc<Monitor>,
    mut child: process::Owned,
) -> Result<Outcome> {
    let name = route.name;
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
    let model = worker.config.model.clone();
    let reader = thread::spawn(move || {
        let result = decode(
            route.provider,
            &model,
            route.workspace.as_deref(),
            stdout,
            &output,
            &activity,
        );
        failed.store(result.is_err(), Ordering::Release);
        result
    });
    let writer = thread::spawn(move || stdin.write_all(prompt.as_bytes()));
    let mut stopping = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Err(_) => return Ok(unknown(name)),
            Ok(None) => monitor.checked.store(monitor.elapsed(), Ordering::Relaxed),
        }
        // Valid EOF can precede a slow, clean shutdown. Only a rejected
        // event stream or an explicit cancellation warrants killing the job.
        stopping = cancel.load(Ordering::Acquire);
        if (stopping || protocol_failure.load(Ordering::Acquire)) && child.stop().is_err() {
            return Ok(unknown(name));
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
        return Ok(unknown(name));
    }
    if stopping {
        return Ok((Status::Cancelled, format!("{name} process stopped")));
    }
    let answer = reader
        .join()
        .map_err(|_| anyhow::anyhow!("{name} reader stopped"))??;
    ensure!(status.success(), "{name} process exited unsuccessfully");
    ensure!(
        matches!(writer.join(), Ok(Ok(()))),
        "Could not deliver the prompt"
    );
    Ok((Status::Completed, answer))
}
fn unknown(name: &str) -> Outcome {
    (
        Status::Interrupted,
        format!(
            "{name} termination unconfirmed. Slot held. Check the external session. No automatic retry."
        ),
    )
}
fn detached(name: &str) -> String {
    format!(
        "The {name} client ended without a result. Its gateway can still be working on the prompt. Slot held. No automatic retry."
    )
}

struct Running {
    monitor: Arc<Monitor>,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Signal>,
    duplicate_session: bool,
    rejected: Option<Interaction>,
    /// Its state could not be recorded. Later signals no longer count.
    broken: bool,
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
                providers::external(&w.config.adapter)
                    && !self.active.contains_key(&w.id)
                    && matches!(w.status(), Status::Starting | Status::Stopping)
            })
            .map(|w| w.id)
            .collect::<Vec<_>>();
        for id in candidates {
            engine.isolated(id, now, |e| self.dispatch(e, paths, id, now))?;
        }
        let mut finished = vec![];
        for (&id, job) in &mut self.active {
            let w = &engine.state.workers[&id];
            let stopping = w.status() == Status::Stopping;
            let name = &providers::label(&w.config.adapter).to_owned();
            if stopping {
                job.cancel.store(true, Ordering::Release);
            }
            loop {
                let event = match job.rx.try_recv() {
                    Ok(value) => value,
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        let (s, m) = unknown(name);
                        Signal::End(s, m)
                    }
                };
                let quiet =
                    stopping || job.broken || job.duplicate_session || job.rejected.is_some();
                let stands = match event {
                    Signal::Dispatch(pid, gate) if !quiet => {
                        let dispatched = Change::CodexDispatch(id, pid, process::birth(pid));
                        let stands = engine.isolated(id, now, |e| e.record(now, dispatched))?;
                        // Without its record the gate closes and no prompt is sent.
                        if stands {
                            self.pending.push(gate);
                        }
                        stands
                    }
                    Signal::Connected if !quiet => {
                        let message = format!("{name} connected. Waiting for response.");
                        engine.isolated(id, now, |e| {
                            e.transition(id, now, Status::Running, &message, None)
                        })?
                    }
                    Signal::Ready(session) if !quiet => {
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
                        engine.isolated(id, now, |e| {
                            if e.state.workers[&id].status() == Status::Starting {
                                let message = format!("{name} connected. Waiting for response.");
                                e.transition(id, now, Status::Running, &message, None)?;
                            }
                            e.record(now, Change::CodexThread(id, session))
                        })?
                    }
                    Signal::Message(text) if !quiet => engine
                        .isolated(id, now, |e| e.record(now, Change::CodexMessage(id, text)))?,
                    Signal::Usage(usage) if !quiet => engine
                        .isolated(id, now, |e| e.record(now, Change::CodexUsage(id, usage)))?,
                    Signal::Interaction(action) if !quiet => {
                        job.rejected = Some(action);
                        job.cancel.store(true, Ordering::Release);
                        true
                    }
                    Signal::End(status, message) => {
                        let ended = status != Status::Interrupted;
                        let (broken, duplicate) = (job.broken, job.duplicate_session);
                        engine.isolated(id, now, |e| {
                            let (status, message) = if stopping && ended {
                                (Status::Cancelled, format!("{name} stopped"))
                            } else if broken {
                                // Set aside already. Free its slot once the
                                // process is known to have stopped.
                                if !ended || e.state.worker(id)?.status().terminal() {
                                    return Ok(());
                                }
                                let message =
                                    format!("{name} stopped. Mandoor could not record its work.");
                                (Status::Failed, message)
                            } else if duplicate && ended {
                                let message = format!("{name} reused an existing session ID");
                                (Status::Failed, message)
                            } else if let Some(reason) = job.rejected {
                                if ended {
                                    (Status::Failed, reason.to_string())
                                } else {
                                    (Status::Interrupted, format!("{reason} {message}"))
                                }
                            } else if status == Status::WaitingInput {
                                return e.block_quota(id, now);
                            } else {
                                (status, message)
                            };
                            e.transition(id, now, status, &message, None)
                        })?;
                        finished.push(id);
                        break;
                    }
                    _ => true,
                };
                if !stands {
                    job.broken = true;
                    job.cancel.store(true, Ordering::Release);
                }
            }
        }
        for id in finished {
            self.active.remove(&id);
        }
        end_survivors(engine, now, |id| self.active.contains_key(&id))
    }
    fn dispatch(
        &mut self,
        engine: &mut Engine,
        paths: &crate::paths::Paths,
        id: Id,
        now: u64,
    ) -> Result<()> {
        let worker = engine.state.worker(id)?.clone();
        ensure!(
            worker.backend_pid.is_none() && worker.backend_session.is_none(),
            "Dispatch already recorded"
        );
        if worker.status() == Status::Stopping {
            engine.transition(
                id,
                now,
                Status::Cancelled,
                "Cancelled before dispatch",
                None,
            )?;
            return Ok(());
        }
        let task = engine.state.tasks[&worker.task].clone();
        let target = match Target::find(&task, &worker, paths) {
            Ok(target) => target,
            Err(why) => {
                engine.transition(id, now, Status::Failed, &why, None)?;
                return Ok(());
            }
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
                rejected: None,
                broken: false,
            },
        );
        thread::spawn(move || {
            let (status, message) = execute(target, &task, &worker, &tx, cancel, monitor)
                .unwrap_or_else(|err| {
                    if err.is::<NoQuota>() {
                        (Status::WaitingInput, NoQuota.to_string())
                    } else {
                        (Status::Failed, crate::logs::clean(&format!("{err:#}")))
                    }
                });
            let _ = tx.send(Signal::End(status, message));
        });
        Ok(())
    }
}

/// A killed process can outlive the runtime that started it. End it only when
/// it is provably the same process, and report the kill once nothing is left.
fn end_survivors(engine: &mut Engine, now: u64, owned: impl Fn(Id) -> bool) -> Result<()> {
    let survivors: Vec<_> = engine
        .state
        .workers
        .values()
        .filter(|w| {
            w.killed.is_some()
                && w.status() == Status::Interrupted
                && providers::external(&w.config.adapter)
                && !owned(w.id)
        })
        .filter_map(|w| Some((w.clone(), w.backend_pid?)))
        .collect();
    for (w, pid) in survivors {
        if !process::gone(pid) {
            process::stop_survivor(pid, w.backend_birth.as_deref());
        } else if Provider::from_adapter(&w.config.adapter).is_none_or(Provider::owns_work) {
            engine.isolated(w.id, now, |e| {
                e.transition(w.id, now, Status::Cancelled, crate::kill::STOPPED, None)?;
                e.schedule(now)
            })?;
        }
    }
    Ok(())
}

pub(crate) fn close_interrupted(engine: &mut Engine, worker: Id, now: u64) -> Result<()> {
    let w = engine.state.worker(worker)?;
    ensure!(
        providers::external(&w.config.adapter) && w.status() == Status::Interrupted,
        "Only an interrupted external attempt can be closed"
    );
    let name = providers::label(&w.config.adapter);
    let pid = w
        .backend_pid
        .context("Cannot verify the previous process identity.")?;
    ensure!(
        process::gone(pid),
        "{name} process may still be active. The slot is reserved. Check the process before retrying."
    );
    // Ending the client says nothing about work inside the Hermes gateway.
    let message = match Provider::from_adapter(&w.config.adapter) {
        Some(provider) if !provider.owns_work() => format!(
            "Closed after interruption. The client ended, but the {name} gateway may still finish this prompt. No retry sent."
        ),
        _ => "Closed after interruption. Process ended, result unknown. No retry sent.".into(),
    };
    let status = if w.killed.is_some() {
        Status::Cancelled
    } else {
        Status::Failed
    };
    engine.transition(worker, now, status, &message, None)?;
    engine.schedule(now)
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: &str = "{\"type\":\"thread.started\",\"thread_id\":\"test\"}\n";
    const MESSAGE: &str = "{\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\",\"text\":\"response\"}}\n";

    #[test]
    fn a_report_that_cannot_be_recorded_stops_only_its_own_agent() {
        let scenarios = [Scenario::Pause, Scenario::Pause];
        let (_dir, paths, _, mut engine, _) = crate::journal::tests::lab(&scenarios);
        let mut pool = Pool::default();
        let mut agents = vec![];
        for (id, w) in &mut engine.state.workers {
            w.config.adapter = CODEX.into();
            w.backend_pid = Some(u32::MAX >> 1);
            w.progress.status = Status::Running;
            let (tx, rx) = mpsc::sync_channel(12);
            let cancel = Arc::new(AtomicBool::new(false));
            let running = Running {
                monitor: Arc::new(Monitor::new()),
                cancel: cancel.clone(),
                rx,
                duplicate_session: false,
                rejected: None,
                broken: false,
            };
            pool.active.insert(*id, running);
            agents.push((*id, tx, cancel));
        }
        let [(bad, to_bad, stop_bad), (good, to_good, stop_good)] = &agents[..] else {
            unreachable!()
        };
        // Text before the session ID is refused by the journal.
        to_bad.send(Signal::Message("early".into())).unwrap();
        to_good.send(Signal::Ready("session-1".into())).unwrap();
        let mut turn = |engine: &mut Engine, now| {
            engine
                .absorb(&paths, |e| pool.poll(e, &paths, now))
                .unwrap();
        };
        turn(&mut engine, 10);
        // Its process may still run, so the slot stays reserved until it ends.
        let w = engine.state.worker(*bad).unwrap();
        assert_eq!(w.status(), Status::Interrupted);
        assert!(w.progress.message.contains("could not record"));
        assert!(stop_bad.load(Ordering::Acquire) && !stop_good.load(Ordering::Acquire));
        let w = engine.state.worker(*good).unwrap();
        assert_eq!(w.backend_session.as_deref(), Some("session-1"));
        let end = |text: &str, status| Signal::End(status, text.into());
        to_bad.send(end("late", Status::Completed)).unwrap();
        to_good.send(end("Answer", Status::Completed)).unwrap();
        turn(&mut engine, 20);
        let status = |id| engine.state.worker(id).unwrap().status();
        assert_eq!(status(*bad), Status::Failed);
        assert_eq!(status(*good), Status::Completed);
    }

    #[test]
    fn only_explicit_provider_exhaustion_requests_an_account_switch() {
        let parse = |data: &str| {
            let (tx, _rx) = mpsc::sync_channel(12);
            read_events(data.as_bytes(), &tx, &Monitor::new())
        };
        for event in [
            r#"{"type":"turn.failed","error":{"code":"insufficient_quota","message":"private details"}}"#,
            r#"{"type":"error","message":"You've hit your usage limit. private details"}"#,
            r#"{"type":"turn.failed","error":{"type":"usage_limit_reached"}}"#,
        ] {
            let error = parse(event).unwrap_err();
            assert!(error.is::<NoQuota>());
            assert!(!error.to_string().contains("private"));
        }
        for event in [
            r#"{"type":"error","code":"rate_limit_exceeded","message":"429 Too Many Requests"}"#,
            r#"{"type":"error","message":"Login required"}"#,
            r#"{"type":"turn.failed","error":{"message":"An article about insufficient_quota"}}"#,
            r#"{"type":"unknown","code":"insufficient_quota"}"#,
        ] {
            assert!(!parse(event).unwrap_err().is::<NoQuota>());
        }
        let answer = "You are out of credits";
        let message = MESSAGE.replace("response", answer);
        let stream = format!(r#"{START}{message}{{"type":"turn.completed"}}"#);
        assert_eq!(parse(&stream).unwrap(), answer);
    }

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

    #[test]
    fn a_key_in_an_answer_is_removed_before_it_is_reported() {
        let key = format!("ghp_{}", "A1b2".repeat(9));
        // Control characters go first, so they cannot split a key.
        let text = format!("Found {}\u{7}{} here", &key[..12], &key[12..]);
        assert_eq!(clean(&text).unwrap(), "Found [key removed] here");
    }
}

#[cfg(test)]
mod streams;
