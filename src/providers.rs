//! Installation checks for the next two adapters. These operations never
//! accept task context. A working CLI says nothing about tool isolation.
mod claude_control;
pub mod gateway;
pub(crate) mod isolation;
pub mod stream;
#[cfg(test)]
mod trials;
use crate::{
    codex::{Binary, process::Owned},
    config::*,
    engine::{RunMode, Scenario},
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::Read,
    path::{Path, PathBuf},
    process::{ChildStdout, Command, ExitStatus, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Claude,
    Hermes,
}

pub type Installations = BTreeMap<Provider, Installation>;

/// Only a runtime compiled for this crate's own unit tests can send a prompt
/// to these CLIs. Every installed build is limited to local previews.
pub(crate) fn runs(adapter: &str) -> bool {
    cfg!(test) && Provider::from_adapter(adapter).is_some()
}
/// Mandoor runs this adapter as a separate process.
pub(crate) fn external(adapter: &str) -> bool {
    adapter == CODEX || runs(adapter)
}
pub(crate) fn label(adapter: &str) -> &str {
    match Provider::from_adapter(adapter) {
        Some(provider) => provider.label(),
        None if adapter == CODEX => "Codex",
        None => adapter,
    }
}

/// The executable and settings that the user reviewed.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Pinned {
    pub(crate) binary: Binary,
    pub(crate) install: Installation,
}
pub type Launches = BTreeMap<Provider, Pinned>;

/// Every external executable behind one review.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Pins {
    pub codex: Option<Binary>,
    pub providers: Launches,
}
impl Pins {
    pub fn is_empty(&self) -> bool {
        self.codex.is_none() && self.providers.is_empty()
    }
    pub fn covers(&self, adapter: &str) -> bool {
        match Provider::from_adapter(adapter) {
            Some(provider) => self.providers.contains_key(&provider),
            None => adapter != CODEX || self.codex.is_some(),
        }
    }
    pub fn installations(&self) -> Installations {
        self.providers
            .iter()
            .map(|(provider, pinned)| (*provider, pinned.install.clone()))
            .collect()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Installation {
    pub path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Hermes uses a provider-specific status command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
}

impl Provider {
    pub const ALL: [Self; 2] = [Self::Claude, Self::Hermes];

    pub fn from_adapter(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.id() == name)
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Hermes => "hermes",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Hermes => "Hermes Agent",
        }
    }

    /// Identify what remains unverified even when the installed executable
    /// exposes all the expected command options.
    pub fn run_limit(self) -> &'static str {
        match self {
            Self::Claude => {
                "Before live runs, Mandoor still needs to verify hook, project file and session isolation."
            }
            Self::Hermes => {
                "Closing Hermes chat can leave work running on its gateway. Mandoor needs confirmation that tools are off and cancellations have finished."
            }
        }
    }

    fn filename(self) -> String {
        format!("{}{}", self.id(), std::env::consts::EXE_SUFFIX)
    }

    fn required(self) -> &'static [&'static str] {
        match self {
            Self::Claude => &[
                "--print",
                "--model",
                "--output-format",
                "--tools",
                "--verbose",
                "--restricted",
                "--include-hook-events",
                "--setting-sources",
                "--safe-mode",
                "--strict-mcp-config",
                "--no-session-persistence",
                "--disable-slash-commands",
                "--permission-mode",
                "--permission-prompts",
                "--no-chrome",
            ],
            Self::Hermes => &[
                "--query-file",
                "--oneshot",
                "--format",
                "--model",
                "--provider",
                "--toolsets",
                "--ignore-rules",
                "--safe-mode",
            ],
        }
    }

    pub fn suggestion(self) -> Option<PathBuf> {
        let mut dirs = vec![];
        if let Some(home) = std::env::home_dir() {
            dirs.push(home.join(".local/bin"));
        }
        #[cfg(unix)]
        dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from));
        dirs.into_iter()
            .map(|dir| dir.join(self.filename()))
            .find(|p| p.is_absolute() && p.is_file())
    }

    /// Ending the CLI also ends the work it accepted. Hermes hands the prompt
    /// to its own gateway, which continues after the client has gone.
    pub(crate) fn owns_work(self) -> bool {
        self != Self::Hermes
    }

    pub(crate) fn pin(self, install: &Installation) -> Result<Pinned> {
        self.validate(install)?;
        ensure!(
            self != Self::Hermes || install.provider.is_some(),
            "Enter a Hermes provider ID"
        );
        Ok(Pinned {
            binary: Binary::named(&install.path, &self.filename())?,
            install: install.clone(),
        })
    }

    pub(crate) fn validate_run(
        self,
        config: &Resolved,
        mode: RunMode,
        scenario: Scenario,
    ) -> Result<()> {
        let name = self.label();
        ensure!(
            mode.read_only() && config.writes == Policy::Deny,
            "{name} supports read-only Ask and Plan only. Task execution is disabled."
        );
        ensure!(
            scenario == Scenario::Complete,
            "Choose a mock agent to run a simulation scenario"
        );
        // A default or an alias can change after the review.
        ensure!(
            config.model != "default"
                && valid_name(&config.model, b"._-/:@")
                && !config.model.contains("://"),
            "Choose an exact {name} model"
        );
        Ok(())
    }

    /// The prompt arrives on standard input, so it never appears in a process
    /// list and the process can wait until its launch is recorded.
    fn arguments(self, model: &str, route: Option<&str>) -> Vec<String> {
        let mut args: Vec<&str> = match self {
            Self::Claude => vec![
                "--print",
                "--output-format",
                "stream-json",
                "--verbose",
                "--tools",
                "",
                "--restricted",
                "--include-hook-events",
                "--setting-sources",
                "",
                "--safe-mode",
                "--strict-mcp-config",
                "--no-session-persistence",
                "--disable-slash-commands",
                "--no-chrome",
                "--permission-mode",
                "dontAsk",
                "--permission-prompts",
                "none",
            ],
            // An empty list means every default tool to Hermes, and no name
            // for zero tools exists yet. It refuses this one, so a real
            // installation cannot run with tools by accident.
            Self::Hermes => vec![
                "chat",
                "--query-file",
                "-",
                "--oneshot",
                "--format",
                "stream-json",
                "--toolsets",
                "none",
                "--ignore-rules",
                "--safe-mode",
            ],
        };
        args.extend(["--model", model]);
        if let Some(route) = route {
            args.extend(["--provider", route]);
        }
        args.into_iter().map(str::to_owned).collect()
    }

    pub fn validate(self, install: &Installation) -> Result<()> {
        let path = &install.path;
        let name = self.filename();
        ensure!(
            path.is_absolute() && path.file_name() == Some(name.as_ref()),
            "Select the absolute path to a trusted {name} executable"
        );
        let meta = path.metadata().context("Executable unavailable")?;
        ensure!(meta.is_file(), "Select an executable file");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            ensure!(
                meta.permissions().mode() & 0o111 != 0,
                "File is not executable"
            );
        }
        if let Some(model) = &install.model {
            ensure!(
                valid_name(model, b"._-/:@") && !model.contains("://"),
                "Invalid model ID"
            );
        }
        if let Some(provider) = &install.provider {
            ensure!(
                self == Self::Hermes && valid_name(provider, b"._-") && provider.len() <= 64,
                "Invalid Hermes provider ID"
            );
        }
        Ok(())
    }

    pub(crate) fn preview(self, install: Option<&Installation>, model: &str) -> Result<String> {
        ensure!(
            valid_name(model, b"._-/:@") && !model.contains("://"),
            "Invalid model ID"
        );
        let target = install.and_then(|s| s.provider.as_deref());
        let name = self.label();
        let via = target.map_or_else(String::new, |id| format!(" via {id}"));
        Ok(format!(
            "{name}{via} · {model} · Preview only. No prompt will be sent. {}",
            self.run_limit()
        ))
    }

    /// Check only local help and version output. No provider sign-in or model call.
    pub fn inspect(self, install: &Installation) -> Result<String> {
        self.inspect_until(install, &AtomicBool::default())
    }

    pub fn inspect_until(self, install: &Installation, cancelled: &AtomicBool) -> Result<String> {
        self.inspect_in(install, cancelled, None)
    }

    fn inspect_in(
        self,
        install: &Installation,
        cancelled: &AtomicBool,
        trial: Option<&isolation::TrialDirectories>,
    ) -> Result<String> {
        self.validate(install)?;
        let dir = tempfile::tempdir()?;
        let exe = install.path.canonicalize()?;
        let run = |args: &[&str]| probe(self, &exe, dir.path(), args, cancelled, trial);
        let output = run(&["--version"])?;
        let version = self.version(&output)?.to_owned();
        let help = match self {
            Self::Claude => run(&["--help"])?,
            Self::Hermes => run(&["chat", "--help"])?,
        };
        for flag in self.required() {
            ensure!(has_option(&help, flag), "Missing required option {flag}");
        }
        ensure!(help.contains("stream-json"), "Missing stream-json support");
        let status = run(&["auth", "status", "--help"])?;
        ensure!(
            match self {
                Self::Claude => has_option(&status, "--json"),
                Self::Hermes => status.split_whitespace().any(|part| part == "provider"),
            },
            "Unrecognized sign-in command"
        );
        Ok(version)
    }

    /// Only run on a separate, explicit sign-in check. Never return the raw
    /// status text, which can include profile details even on failure.
    pub fn signed_in(self, install: &Installation) -> Result<bool> {
        self.signed_in_until(install, &AtomicBool::default())
    }

    pub fn signed_in_until(self, install: &Installation, cancelled: &AtomicBool) -> Result<bool> {
        self.check_login(install, cancelled, None)
    }

    fn check_login(
        self,
        install: &Installation,
        cancelled: &AtomicBool,
        trial: Option<&isolation::TrialDirectories>,
    ) -> Result<bool> {
        self.validate(install)?;
        let dir = tempfile::tempdir()?;
        let exe = install.path.canonicalize()?;
        let mut args = vec!["auth", "status"];
        match self {
            Self::Claude => args.push("--json"),
            Self::Hermes => args.push(
                install
                    .provider
                    .as_deref()
                    .context("Enter a Hermes provider ID to check sign-in")?,
            ),
        }
        let output = probe(self, &exe, dir.path(), &args, cancelled, trial)
            .context("Cannot confirm sign-in")?;
        self.parse_status(&output, install.provider.as_deref())
    }

    fn parse_status(self, output: &str, provider: Option<&str>) -> Result<bool> {
        let found = match self {
            Self::Claude => {
                #[derive(Deserialize)]
                struct Status {
                    #[serde(rename = "loggedIn")]
                    logged_in: bool,
                }
                serde_json::from_str::<Status>(output)
                    .ok()
                    .map(|s| s.logged_in)
            }
            Self::Hermes => {
                let id = provider.context("Missing provider ID")?;
                let mut statuses = output.lines().filter_map(|line| {
                    let status = line.trim().strip_prefix(id)?.strip_prefix(": ")?;
                    match status {
                        "logged in" => Some(true),
                        "logged out" => Some(false),
                        s if s.starts_with("logged out (") => Some(false),
                        _ => None,
                    }
                });
                let result = statuses.next();
                ensure!(statuses.next().is_none(), "Ambiguous sign-in status");
                result
            }
        };
        found.context("Unrecognized sign-in status")
    }

    fn version(self, output: &str) -> Result<&str> {
        let line = output.lines().next().unwrap_or_default().trim();
        let version = match self {
            Self::Claude => line.strip_suffix(" (Claude Code)"),
            Self::Hermes => line
                .strip_prefix("Hermes Agent v")
                .and_then(|s| s.split_whitespace().next()),
        }
        .context("Wrong CLI identity")?;
        ensure!(
            version.len() <= 32
                && version.split('.').count() == 3
                && version
                    .split('.')
                    .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())),
            "Unsupported version format"
        );
        Ok(version)
    }
}

impl Pinned {
    /// Checks the options and sign-in again right before the launch.
    pub(crate) fn probe(
        &self,
        provider: Provider,
        model: &str,
        cancelled: &AtomicBool,
        trial: Option<&isolation::TrialDirectories>,
    ) -> Result<()> {
        ensure!(
            trial.is_some() == (provider == Provider::Claude),
            "Missing provider isolation"
        );
        provider.inspect_in(&self.install, cancelled, trial)?;
        if let Some(trial) = trial {
            let plugins = probe(
                provider,
                self.binary.path(),
                trial.work(),
                &isolation::plugins(),
                cancelled,
                Some(trial),
            )?;
            isolation::check_plugins(&plugins)?;
            trial.verify()?;
            let mut cmd = command(provider, self.binary.path(), trial.work());
            trial.apply(&mut cmd);
            claude_control::prepare(&mut cmd, model)?;
            let report = run_diagnostic(provider, cmd, &[], cancelled, Some(trial))?;
            claude_control::Report::read(&report)?.check(model)?;
        }
        let signed_in = provider.check_login(&self.install, cancelled, trial)?;
        if !signed_in {
            if trial.is_some() {
                bail!(
                    "Claude Code sign-in is unavailable in the isolated profile. Nothing was sent."
                );
            }
            bail!(
                "{} is signed out. Sign in with its CLI in your terminal.",
                provider.label()
            );
        }
        Ok(())
    }
    pub(crate) fn command(&self, provider: Provider, dir: &Path, model: &str) -> Command {
        let mut cmd = command(provider, self.binary.path(), dir);
        cmd.args(provider.arguments(model, self.install.provider.as_deref()));
        cmd
    }
}

fn valid_name(text: &str, separators: &[u8]) -> bool {
    text.len() <= 160
        && text
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || separators.contains(&b))
}

fn has_option(output: &str, name: &str) -> bool {
    output
        .split(|c: char| c.is_whitespace() || "[],=".contains(c))
        .any(|s| s == name)
}

fn probe(
    provider: Provider,
    exe: &Path,
    dir: &Path,
    args: &[&str],
    cancelled: &AtomicBool,
    trial: Option<&isolation::TrialDirectories>,
) -> Result<String> {
    let mut cmd = command(provider, exe, dir);
    if let Some(trial) = trial {
        trial.verify()?;
        trial.apply(&mut cmd);
    }
    cmd.args(args);
    run_diagnostic(provider, cmd, args, cancelled, trial)
}

fn run_diagnostic(
    provider: Provider,
    mut cmd: Command,
    args: &[&str],
    cancelled: &AtomicBool,
    trial: Option<&isolation::TrialDirectories>,
) -> Result<String> {
    const LIMIT: u64 = 256 * 1024;
    let (status, output) = supervise(
        &mut cmd,
        cancelled,
        Some(Duration::from_secs(10)),
        |stdout| {
            let mut bytes = Vec::new();
            stdout.take(LIMIT + 1).read_to_end(&mut bytes)?;
            ensure!(bytes.len() <= LIMIT as usize, "CLI check output too large");
            String::from_utf8(bytes).context("Invalid CLI output")
        },
    )?;
    if let Some(trial) = trial {
        trial.verify()?;
    }
    // Claude 2.1.358 returns 1 for an empty profile. Only its explicit
    // signed-out JSON is meaningful on that exit. Never accept a failed
    // command as positive authentication, even if it wrote a valid payload.
    ensure!(
        status.success()
            || (provider == Provider::Claude
                && args == ["auth", "status", "--json"]
                && status.code() == Some(1)
                && matches!(provider.parse_status(&output, None), Ok(false))),
        "CLI exited unsuccessfully"
    );
    Ok(output)
}

fn command(provider: Provider, exe: &Path, dir: &Path) -> Command {
    let mut cmd = Command::new(exe);
    cmd.current_dir(dir)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for key in [
        "HOME",
        "USER",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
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
    match provider {
        Provider::Claude => {
            cmd.env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1");
        }
        Provider::Hermes => {
            cmd.env("HERMES_IGNORE_USER_CONFIG", "1")
                .env("HERMES_SAFE_MODE", "1");
        }
    }
    cmd
}

/// A complete payload alone is insufficient. Wait for both EOF and a
/// process exit. The diagnostic must check the exit status. A failed decoder, cancellation or an expired deadline
/// drops the owned process tree even when the child is blocked on stdout.
fn supervise<T: Send + 'static>(
    cmd: &mut Command,
    cancelled: &AtomicBool,
    timeout: Option<Duration>,
    decode: impl FnOnce(ChildStdout) -> Result<T> + Send + 'static,
) -> Result<(ExitStatus, T)> {
    ensure!(!cancelled.load(Ordering::Relaxed), "CLI cancelled");
    let mut child = Owned::spawn(cmd).context("Cannot start CLI")?;
    let stdout = child
        .child
        .stdout
        .take()
        .context("Missing CLI output pipe")?;
    let (tx, rx) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let _ = tx.send(decode(stdout));
    });
    let start = Instant::now();
    let mut output = None;
    let mut exited = None;
    loop {
        ensure!(!cancelled.load(Ordering::Relaxed), "CLI cancelled");
        if output.is_none() {
            match rx.try_recv() {
                Ok(result) => output = Some(result?),
                Err(mpsc::TryRecvError::Disconnected) => bail!("CLI output reader failed"),
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if exited.is_none()
            && let Some(status) = child.try_wait()?
        {
            exited = Some((status, Instant::now()));
        }
        if let Some((status, end)) = exited {
            // A short-lived helper can exit immediately after the parent.
            if child.empty()
                && let Some(result) = output.take()
            {
                return Ok((status, result));
            }
            ensure!(
                end.elapsed() < Duration::from_secs(2),
                "CLI output or background process still active"
            );
        }
        if timeout.is_some_and(|limit| start.elapsed() >= limit) {
            bail!("CLI timed out");
        }
        thread::sleep(Duration::from_millis(25));
    }
}
