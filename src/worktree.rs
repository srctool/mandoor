//! Git operations on Mandoor's own worktrees and branches. Each one first
//! compares the record with Git, so it can run again after a crash. The user's
//! checkout, index and current branch are never touched. Only a folder made for
//! one run of a check, or one whose loss the user confirmed, is forced away.
use crate::checkout;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

const TIMEOUT: Duration = Duration::from_secs(120);
/// A review answers a waiting window, so it must stay short.
const QUICK: Duration = Duration::from_millis(1200);

/// Where a task's worktrees come from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repository {
    pub root: PathBuf,
    pub base: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tree {
    pub path: PathBuf,
    pub branch: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Merge {
    Done(String),
    Conflict(Vec<String>),
    /// Only in receipts of earlier builds. Holds the end of the output.
    Rejected(String),
    /// The check rejected the merged files.
    Failed(Box<Failure>),
}
/// How one check ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    /// Nothing if it did not end by itself.
    pub code: Option<i32>,
    pub reason: String,
    /// The end of the output. Its own folder is written as a dot.
    pub output: String,
    pub cut: bool,
}
impl Run {
    pub fn passed(&self) -> bool {
        self.code == Some(0)
    }
    pub fn text(&self) -> String {
        if self.output.is_empty() {
            self.reason.clone()
        } else {
            format!("{}. {}", self.reason, self.output)
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failure {
    /// The merged commit. The combined branch left it again.
    pub candidate: String,
    pub run: Run,
    /// Changed files that may define the check or its tests.
    #[serde(default)]
    pub definitions: Vec<String>,
}

fn git(dir: &Path, args: &[&str]) -> Result<String> {
    checkout::git(args, dir, TIMEOUT)
}
/// Commits by Mandoor never use the user's identity or signing key.
fn commit(dir: &Path, args: &[&str]) -> Result<String> {
    let mut all = vec![
        "-c",
        "user.name=Mandoor",
        "-c",
        "user.email=mandoor@localhost",
        "-c",
        "commit.gpgSign=false",
    ];
    all.extend(args);
    git(dir, &all)
}
fn branch_commit(root: &Path, branch: &str) -> Result<Option<String>> {
    let found = git(
        root,
        &[
            "for-each-ref",
            "--format=%(objectname)",
            &format!("refs/heads/{branch}"),
        ],
    )?;
    Ok((!found.is_empty()).then_some(found))
}
fn contains(root: &Path, newer: &str, older: &str) -> bool {
    git(root, &["merge-base", "--is-ancestor", older, newer]).is_ok()
}

/// Explains why a project cannot have separate worktrees.
pub fn survey(project: &Path) -> Result<Repository> {
    let quick = |args: &[&str]| checkout::git(args, project, QUICK);
    let root = quick(&["rev-parse", "--show-toplevel"])
        .ok()
        .filter(|root| !root.is_empty())
        .context("This project is not in a Git repository")?;
    let base = quick(&["rev-parse", "--verify", "--quiet", "HEAD^{commit}"])
        .context("This repository has no commit yet")?;
    ensure!(
        quick(&["cat-file", "-e", "HEAD:.gitmodules"]).is_err(),
        "Projects with submodules are not supported yet"
    );
    Ok(Repository {
        root: PathBuf::from(root).canonicalize()?,
        base,
    })
}
/// Files in the user's checkout that a worktree will not contain.
pub fn uncommitted(project: &Path) -> Result<usize> {
    let changes = checkout::git(&["status", "--porcelain"], project, QUICK)
        .context("Cannot check for uncommitted changes in time")?;
    Ok(changes.lines().count())
}
/// Ignored files and folders, such as dependencies and local settings. Only
/// their names are read. They can hold credentials, so Mandoor never copies them.
pub fn ignored(root: &Path) -> Result<Vec<String>> {
    let list = checkout::git(
        &[
            "ls-files",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--directory",
            "-z",
        ],
        root,
        QUICK,
    )
    .context("Cannot list ignored files in time")?;
    Ok(list
        .split('\0')
        .filter(|name| !name.is_empty() && !name.ends_with(".DS_Store"))
        .map(str::to_owned)
        .collect())
}

enum Found {
    Missing,
    Present { head: String, changes: usize },
}
fn inspect(root: &Path, tree: &Tree) -> Result<Found> {
    inspect_within(root, tree, TIMEOUT)
}

fn inspect_within(root: &Path, tree: &Tree, timeout: Duration) -> Result<Found> {
    let deadline = std::time::Instant::now() + timeout;
    let git = |dir: &Path, args: &[&str]| {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        ensure!(!left.is_zero(), "Git did not finish in time");
        checkout::git(args, dir, left)
    };
    let list = git(root, &["worktree", "list", "--porcelain"])?;
    let path = tree.path.canonicalize().unwrap_or(tree.path.clone());
    let entry = list.split("\n\n").find(|entry| {
        let found = entry
            .lines()
            .find_map(|line| line.strip_prefix("worktree "))
            .map(PathBuf::from);
        found.is_some_and(|found| {
            found == path
                || found == tree.path
                || (cfg!(windows) && found.canonicalize().is_ok_and(|p| p == path))
        })
    });
    let Some(entry) = entry else {
        ensure!(
            !tree.path.try_exists()?,
            "{} exists, but Git does not list it as a worktree",
            tree.path.display()
        );
        return Ok(Found::Missing);
    };
    ensure!(
        tree.path.is_dir(),
        "Git lists {}, but the folder is gone",
        tree.path.display()
    );
    ensure!(
        entry
            .lines()
            .any(|line| line == format!("branch refs/heads/{}", tree.branch)),
        "{} is no longer on branch {}",
        tree.path.display(),
        tree.branch
    );
    Ok(Found::Present {
        head: git(&tree.path, &["rev-parse", "HEAD"])?,
        changes: git(
            &tree.path,
            &[
                "--no-optional-locks",
                "status",
                "--porcelain",
                "--untracked-files=normal",
            ],
        )?
        .lines()
        .count(),
    })
}

/// Used for admission, monitoring, result verification and final approval.
/// Never repair, clean or check out files for a decision.
pub(crate) fn verify_combined(root: &Path, combined: &Tree, tip: &str) -> Result<()> {
    let Found::Present { head, changes } =
        inspect_within(root, combined, QUICK).context("Cannot verify the combined worktree")?
    else {
        bail!("The combined worktree is missing");
    };
    ensure!(
        head == tip,
        "The combined branch moved. Expected {tip}, found {head}."
    );
    ensure!(
        changes == 0,
        "The combined worktree has uncommitted changes. Inspect {}.",
        combined.path.display()
    );
    Ok(())
}

pub(crate) fn verify_checked(root: &Path, combined: &Tree, merged: &str) -> Result<()> {
    let Found::Present { head, changes } = inspect(root, combined)? else {
        bail!("The checked worktree is missing");
    };
    ensure!(
        head == merged && changes == 0,
        "The checked revision or files changed in {}. Let Git ignore files that the check creates, then remove them",
        combined.path.display()
    );
    Ok(())
}

/// Creates the worktree and its branch at `base`, or accepts an identical one
/// from an interrupted attempt.
pub fn create(root: &Path, tree: &Tree, base: &str) -> Result<()> {
    if matches!(inspect(root, tree)?, Found::Missing) {
        let path = crate::platform::command_path(&tree.path)?;
        let parent = tree.path.parent().context("Missing worktree folder")?;
        fs::create_dir_all(parent)?;
        match branch_commit(root, &tree.branch)? {
            None => git(
                root,
                &["worktree", "add", "--quiet", "-b", &tree.branch, path, base],
            ),
            Some(found) => {
                ensure!(
                    found == base,
                    "Branch {} already has other commits",
                    tree.branch
                );
                git(root, &["worktree", "add", "--quiet", path, &tree.branch])
            }
        }
        .with_context(|| format!("Cannot create the worktree at {path}"))?;
    }
    untouched(root, tree, base)
}
/// Nothing was committed, edited or removed since the worktree was created.
pub fn untouched(root: &Path, tree: &Tree, base: &str) -> Result<()> {
    match inspect(root, tree)? {
        Found::Present { head, changes: 0 } if head == base => Ok(()),
        _ => bail!(
            "The worktree at {} does not match its record. Check it before trying again",
            tree.path.display()
        ),
    }
}

/// Files changed since `base`. Fails when uncommitted work would be left out.
pub fn finished(root: &Path, tree: &Tree, base: &str) -> Result<(String, Vec<String>)> {
    let Found::Present { head, changes } = inspect(root, tree)? else {
        bail!("The worktree at {} is gone", tree.path.display());
    };
    ensure!(changes == 0, "{changes} file(s) are not committed");
    ensure!(
        contains(root, &head, base),
        "Branch {} no longer contains its starting commit",
        tree.branch
    );
    let files = git(
        root,
        &[
            "-c",
            "core.quotePath=false",
            "diff",
            "--name-only",
            base,
            &head,
        ],
    )?;
    Ok((head, files.lines().map(Into::into).collect()))
}

/// Scopes are project paths, so the same rule works on every platform.
pub fn check_scope(scope: &[String]) -> Result<()> {
    ensure!(scope.len() <= 32, "Use at most 32 files or folders");
    for entry in scope {
        ensure!(
            !entry.is_empty()
                && entry.len() <= 512
                && !entry.contains(['\\', ':', '*', '?'])
                && !entry.chars().any(char::is_control)
                && entry
                    .split('/')
                    .all(|part| !matches!(part, "" | "." | "..") && part == part.trim()),
            "Use paths inside the project such as src/api, without wildcards"
        );
    }
    Ok(())
}
fn inside(entry: &str, file: &str) -> bool {
    file.strip_prefix(entry)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}
/// Files that the scope does not cover.
pub fn outside(scope: &[String], files: &[String]) -> Vec<String> {
    if scope.is_empty() {
        return vec![];
    }
    files
        .iter()
        .filter(|file| !scope.iter().any(|entry| inside(entry, file)))
        .cloned()
        .collect()
}
/// An empty scope covers everything.
pub fn overlap(a: &[String], b: &[String]) -> bool {
    a.is_empty()
        || b.is_empty()
        || a.iter()
            .any(|a| b.iter().any(|b| inside(a, b) || inside(b, a)))
}

/// The mock's only real change: one line in a file named after the role. Two
/// workers with the same role therefore conflict when they start together.
/// `pause` leaves the change uncommitted for a while, like an agent at work.
pub fn simulate_edit(
    root: &Path,
    tree: &Tree,
    role: &str,
    line: &str,
    pause: Duration,
) -> Result<()> {
    ensure!(
        matches!(inspect(root, tree)?, Found::Present { .. }),
        "The worktree at {} is gone",
        tree.path.display()
    );
    let file = simulated_file(role);
    let target = tree.path.join(&file);
    fs::create_dir_all(target.parent().context("Missing folder")?)?;
    let mut text = match fs::read_to_string(&target) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(err.into()),
    };
    if !text.lines().any(|found| found == line) {
        text.push_str(line);
        text.push('\n');
        fs::write(&target, text)?;
    }
    std::thread::sleep(pause);
    // A repository may ignore this name. The simulation should still show it.
    let file = file.to_str().context("Unsupported file name")?;
    git(&tree.path, &["add", "--force", "--", file])?;
    if !git(&tree.path, &["status", "--porcelain"])?.is_empty() {
        commit(
            &tree.path,
            &["commit", "--quiet", "-m", "Simulated change by Mandoor"],
        )?;
    }
    Ok(())
}

/// What a stopped worker left behind.
pub struct Left {
    pub head: String,
    pub steps: Vec<String>,
    pub files: Vec<String>,
    /// Edits that were never committed.
    pub left: Vec<String>,
}
fn names(text: &str) -> Vec<String> {
    text.lines().map(Into::into).collect()
}
/// Reads only. Nothing in the worktree changes.
pub fn progress(root: &Path, tree: &Tree, base: &str) -> Result<Left> {
    let Found::Present { head, .. } = inspect(root, tree)? else {
        bail!("The worktree at {} is gone", tree.path.display());
    };
    ensure!(
        contains(root, &head, base),
        "Branch {} no longer contains its starting commit",
        tree.branch
    );
    let quiet = ["--no-optional-locks", "-c", "core.quotePath=false"];
    let read = |args: &[&str]| git(&tree.path, &[&quiet[..], args].concat());
    let range = format!("{base}..{head}");
    let mut left = names(&read(&["diff", "--name-only", "HEAD"])?);
    left.extend(names(&read(&[
        "ls-files",
        "--others",
        "--exclude-standard",
    ])?));
    Ok(Left {
        steps: names(&read(&["log", "--reverse", "--format=%s", &range])?),
        files: names(&read(&["diff", "--name-only", base, &head])?),
        left,
        head,
    })
}

/// Everything that deleting a worktree and its branch would lose.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Contents {
    pub head: String,
    pub steps: Vec<String>,
    pub files: Vec<String>,
    /// Edits that were never committed.
    pub left: Vec<String>,
    /// Files and folders that Git ignores.
    pub ignored: Vec<String>,
    /// Changes when one of the uncommitted files is written again.
    pub mark: u32,
}
/// Reads only. Nothing if the worktree was never created or is gone.
pub fn contents(root: &Path, tree: &Tree, base: &str) -> Result<Option<Contents>> {
    if !tree.path.try_exists()? {
        return Ok(None);
    }
    let found = progress(root, tree, base)?;
    let ignored = names(&git(
        &tree.path,
        &[
            "--no-optional-locks",
            "-c",
            "core.quotePath=false",
            "ls-files",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--directory",
        ],
    )?);
    let mut mark = crc32fast::Hasher::new();
    for name in &found.left {
        let data = fs::symlink_metadata(tree.path.join(name)).ok();
        let data = data.map(|d| (d.len(), d.modified().ok()));
        mark.update(format!("{name}\n{data:?}\n").as_bytes());
    }
    mark.update(ignored.join("\n").as_bytes());
    Ok(Some(Contents {
        head: found.head,
        steps: found.steps,
        files: found.files,
        left: found.left,
        ignored,
        mark: mark.finalize(),
    }))
}
/// Deletes a worktree and its branch with everything in them, but only while
/// both still are what the user confirmed.
pub fn discard(root: &Path, tree: &Tree, base: &str, head: &str, mark: u32) -> Result<()> {
    if let Some(now) = contents(root, tree, base)? {
        ensure!(
            now.head == head && now.mark == mark,
            "Kept because its files changed after you confirmed. View the changes again"
        );
        let path = crate::platform::command_path(&tree.path)?;
        // One --force accepts changed files. A user's lock still wins.
        git(root, &["worktree", "remove", "--force", path])
            .context("Kept because Git refused to remove it. It may be locked")?;
    }
    if let Some(now) = branch_commit(root, &tree.branch)? {
        ensure!(
            now == head,
            "Branch {} has commits that you have not seen",
            tree.branch
        );
        let name = format!("refs/heads/{}", tree.branch);
        git(root, &["update-ref", "-d", &name, head])?;
    }
    Ok(())
}

pub const STEPS: [&str; 3] = [
    "Step 1 of 3 · Outline",
    "Step 2 of 3 · Change",
    "Step 3 of 3 · Check",
];
/// Continues after the steps that are already committed. Without a checkpoint
/// the simulated agent stops with an uncommitted file in the second step.
pub fn simulate_steps(
    root: &Path,
    tree: &Tree,
    base: &str,
    role: &str,
    continues: bool,
) -> Result<()> {
    let done = progress(root, tree, base)?.steps.len();
    for (n, step) in STEPS.iter().enumerate().skip(done) {
        let file = simulated_file(&format!("{role}-step-{}", n + 1));
        let target = tree.path.join(&file);
        fs::create_dir_all(target.parent().context("Missing folder")?)?;
        fs::write(&target, format!("- {step}\n"))?;
        ensure!(
            continues || n != 1,
            "The simulated agent ran out of quota during step 2 of 3. Its session ended"
        );
        let file = file.to_str().context("Unsupported file name")?;
        git(&tree.path, &["add", "--force", "--", file])?;
        commit(&tree.path, &["commit", "--quiet", "-m", step])?;
    }
    Ok(())
}
fn simulated_file(name: &str) -> PathBuf {
    let name: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    Path::new("mandoor-simulation").join(format!("{name}.md"))
}

/// Merges one finished item into the combined branch. `tip` is the recorded
/// last good revision, and stays in place when the merge fails.
pub fn combine(root: &Path, combined: &Tree, tip: &str, head: &str, title: &str) -> Result<Merge> {
    if matches!(inspect(root, combined)?, Found::Missing) {
        match branch_commit(root, &combined.branch)? {
            // The merge finished before its worktree was lost.
            Some(found) if found != tip => create(root, combined, &found)?,
            _ => create(root, combined, tip)?,
        }
    }
    let dir = &combined.path;
    // An interrupted merge never moved the branch, so it can be undone.
    if git(dir, &["rev-parse", "--verify", "--quiet", "MERGE_HEAD"]).is_ok() {
        git(dir, &["merge", "--abort"]).context("Cannot undo an interrupted merge")?;
    }
    let Found::Present { head: now, changes } = inspect(root, combined)? else {
        bail!("The combined worktree is gone");
    };
    ensure!(
        changes == 0,
        "The combined worktree at {} has uncommitted changes",
        dir.display()
    );
    if contains(root, &now, head) && contains(root, &now, tip) {
        return Ok(Merge::Done(now));
    }
    ensure!(
        now == tip,
        "Branch {} changed outside Mandoor",
        combined.branch
    );
    let merged = commit(
        dir,
        &[
            "merge",
            "--quiet",
            "--no-ff",
            "--no-edit",
            "-m",
            title,
            head,
        ],
    );
    if merged.is_ok() {
        return Ok(Merge::Done(git(dir, &["rev-parse", "HEAD"])?));
    }
    let files = git(
        dir,
        &[
            "-c",
            "core.quotePath=false",
            "diff",
            "--name-only",
            "--diff-filter=U",
        ],
    )?;
    // Git may refuse before it starts, which leaves nothing to undo.
    if git(dir, &["rev-parse", "--verify", "--quiet", "MERGE_HEAD"]).is_ok() {
        git(dir, &["merge", "--abort"]).context("Cannot undo the failed merge")?;
    }
    ensure!(!files.is_empty(), "Git could not merge this item");
    Ok(Merge::Conflict(files.lines().map(Into::into).collect()))
}

/// Returns the combined branch to the last good revision after a kill.
pub fn undo(root: &Path, combined: &Tree, tip: &str) -> Result<()> {
    if matches!(inspect(root, combined)?, Found::Missing) {
        return Ok(());
    }
    let dir = &combined.path;
    if git(dir, &["rev-parse", "--verify", "--quiet", "MERGE_HEAD"]).is_ok() {
        git(dir, &["merge", "--abort"]).context("Cannot undo an interrupted merge")?;
    }
    let now = git(dir, &["rev-parse", "HEAD"])?;
    ensure!(
        contains(root, &now, tip),
        "Branch {} changed outside Mandoor",
        combined.branch
    );
    // Refuses to discard files that the check changed.
    git(dir, &["reset", "--quiet", "--keep", tip])
        .context("Cannot return to the last good revision")?;
    verify_combined(root, combined, tip)
}

/// Runs the project's own command in one of Mandoor's worktrees.
fn run_check(
    dir: &Path,
    command: &str,
    limit: Duration,
    stop: &Path,
    stopped: &str,
) -> Result<Run> {
    use crate::codex::process::Owned;
    use std::{
        io::{Read, Seek, SeekFrom},
        process::{Command, Stdio},
        time::Instant,
    };
    // A login shell finds tools that an app started from the desktop misses.
    #[cfg(unix)]
    let mut cmd = {
        let shell = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into());
        let mut cmd = Command::new(shell);
        cmd.args(["-l", "-c", command]);
        cmd
    };
    #[cfg(windows)]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        let mut cmd = Command::new("cmd");
        // The command line reaches cmd as typed, including its quotes.
        cmd.raw_arg(format!(r#"/D /S /C "{command}""#));
        cmd.creation_flags(0x08000000);
        cmd
    };
    // A file cannot fill up and stop the command like a pipe.
    let mut output = tempfile::tempfile()?;
    cmd.current_dir(dir)
        .stdin(Stdio::null())
        .stdout(output.try_clone()?)
        .stderr(output.try_clone()?);
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
    ] {
        cmd.env_remove(key);
    }
    let mut child = Owned::spawn(&mut cmd).context("Cannot start the check")?;
    let deadline = Instant::now() + limit;
    let (code, reason) = loop {
        if let Some(status) = child.try_wait()? {
            break match status.code() {
                Some(0) => (Some(0), "The check passed".into()),
                Some(code) => (
                    Some(code),
                    format!("The check failed with exit code {code}"),
                ),
                None => (None, "The check was stopped".into()),
            };
        }
        if stop.exists() {
            child.stop()?;
            break (None, stopped.into());
        }
        if Instant::now() >= deadline {
            child.stop()?;
            let minutes = limit.as_secs().div_ceil(60);
            break (
                None,
                format!("The check did not finish in {minutes} minutes"),
            );
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let length = output.seek(SeekFrom::End(0))?;
    output.seek(SeekFrom::Start(length.saturating_sub(800)))?;
    let mut tail = vec![];
    output.take(800).read_to_end(&mut tail)?;
    let mut text = String::from_utf8_lossy(&tail).into_owned();
    let cut = length > 800;
    if cut && let Some(end) = text.find('\n') {
        // Its first line is rarely whole.
        text.drain(..=end);
    }
    // Two folders must not make two equal results look different.
    for folder in [dir.canonicalize().unwrap_or_default(), dir.to_owned()] {
        if let Some(folder) = folder.to_str().filter(|f| !f.is_empty()) {
            text = text.replace(folder, ".");
        }
    }
    Ok(Run {
        code,
        reason,
        output: text.trim().into(),
        cut,
    })
}
/// Files that may decide what a check runs.
fn defines_check(path: &str) -> bool {
    let path = path.to_lowercase();
    let name = path.rsplit('/').next().unwrap_or_default();
    path.contains("test")
        || path.contains("spec")
        || ["package.json", "makefile", "justfile"].contains(&name)
}
/// Runs a check on `base` in a worktree that exists only for this run.
pub fn check_base(
    root: &Path,
    tree: &Tree,
    base: &str,
    command: &str,
    limit: Duration,
    stop: &Path,
) -> Result<Run> {
    create(root, tree, base)?;
    let run = run_check(&tree.path, command, limit, stop, "You stopped this check");
    let clean = || -> Result<()> {
        ensure!(
            git(&tree.path, &["rev-parse", "HEAD"])? == base,
            "The check added commits"
        );
        // Everything else in it came from the check itself.
        let path = crate::platform::command_path(&tree.path)?;
        git(root, &["worktree", "remove", "--force", path])?;
        let name = format!("refs/heads/{}", tree.branch);
        git(root, &["update-ref", "-d", &name, base]).map(|_| ())
    };
    let cleaned = clean();
    let mut run = run?;
    if let Err(err) = cleaned {
        run.reason.push_str(&format!(
            ". Its folder {} is kept. {err:#}",
            tree.path.display()
        ));
    }
    Ok(run)
}
/// Checks a merge before it is recorded. A merge that does not pass is undone
/// in Mandoor's own worktree. Its item keeps its branch.
pub fn check(
    root: &Path,
    combined: &Tree,
    (base, tip): (&str, &str),
    merged: String,
    command: &str,
    limit: Duration,
    stop: &Path,
) -> Result<Merge> {
    if merged == tip {
        return Ok(Merge::Done(merged));
    }
    let stopped = "You killed this work during the check";
    let run = run_check(&combined.path, command, limit, stop, stopped)?;
    if run.passed() {
        verify_checked(root, combined, &merged)?;
        return Ok(Merge::Done(merged));
    }
    ensure!(
        git(&combined.path, &["rev-parse", "HEAD"])? == merged,
        "Branch {} changed during the check",
        combined.branch
    );
    // Unlike --hard, this refuses to discard changed files.
    git(&combined.path, &["reset", "--quiet", "--keep", tip])
        .with_context(|| format!("{}. Cannot return to the last good revision", run.text()))?;
    let quiet = ["-c", "core.quotePath=false", "diff", "--name-only"];
    let changed = git(root, &[&quiet[..], &[base, &merged]].concat())?;
    let found = changed.lines().filter(|path| defines_check(path)).take(5);
    Ok(Merge::Failed(Box::new(Failure {
        definitions: found.map(Into::into).collect(),
        candidate: merged,
        run,
    })))
}

fn size(path: &Path) -> u64 {
    fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| match entry.metadata() {
            Ok(data) if data.is_dir() => size(&entry.path()),
            Ok(data) => data.len(),
            Err(_) => 0,
        })
        .sum()
}
/// Removes a clean worktree whose commits are all in `base` or `tip`. Keeps
/// everything else and says why. `branch` also deletes the merged branch.
pub fn remove(root: &Path, tree: &Tree, base: &str, tip: &str, branch: bool) -> Result<()> {
    let integrated = |head: &str| contains(root, base, head) || contains(root, tip, head);
    if let Found::Present { head, changes } = inspect(root, tree)? {
        let reason = if changes > 0 {
            Some(format!("{changes} file(s) are not committed"))
        } else if !integrated(&head) {
            Some("its commits are not in the combined branch".into())
        } else {
            None
        };
        if let Some(reason) = reason {
            bail!(
                "Kept because {reason} ({} KB)",
                size(&tree.path).div_ceil(1024)
            );
        }
        let path = crate::platform::command_path(&tree.path)?;
        // Without --force Git checks again for changes and a user's lock.
        git(root, &["worktree", "remove", path])
            .context("Kept because Git refused to remove it. It may be locked")?;
    }
    if branch && let Some(head) = branch_commit(root, &tree.branch)? {
        ensure!(
            integrated(&head),
            "Branch {} has commits that are not combined",
            tree.branch
        );
        // Naming the expected commit protects a branch that just moved.
        git(
            root,
            &[
                "update-ref",
                "-d",
                &format!("refs/heads/{}", tree.branch),
                &head,
            ],
        )?;
    }
    Ok(())
}

/// Two unordered mock writers. Paths are declared scopes, never an
/// inference about which files a command will actually touch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedWrite {
    pub first: usize,
    pub second: usize,
    pub targets: Vec<String>,
}

impl crate::engine::Draft {
    pub fn shared_writes(&self) -> Vec<SharedWrite> {
        use crate::engine::upstream;
        if self.work.iter().filter(|j| j.scenario.edits()).count() < 2 || self.levels().is_err() {
            return vec![];
        }
        let order = self
            .work
            .iter()
            .map(|j| j.after.clone())
            .collect::<Vec<_>>();
        let ancestors = (0..self.work.len())
            .map(|i| upstream(&order, i))
            .collect::<Vec<_>>();
        let mut pairs = vec![];
        for (first, a) in self
            .work
            .iter()
            .enumerate()
            .filter(|(_, j)| j.scenario.edits())
        {
            for (second, b) in self
                .work
                .iter()
                .enumerate()
                .skip(first + 1)
                .filter(|(_, j)| j.scenario.edits())
            {
                if ancestors[first].contains(&second)
                    || ancestors[second].contains(&first)
                    || !overlap(&a.scope, &b.scope)
                {
                    continue;
                }
                let targets = if a.scope.is_empty() && b.scope.is_empty() {
                    vec!["whole project".into()]
                } else {
                    let shared = |path: &String, scope: &[String]| {
                        scope.is_empty() || scope.iter().any(|entry| inside(entry, path))
                    };
                    a.scope
                        .iter()
                        .filter(|path| shared(path, &b.scope))
                        .chain(b.scope.iter().filter(|path| shared(path, &a.scope)))
                        .cloned()
                        .collect::<std::collections::BTreeSet<_>>()
                        .into_iter()
                        .collect()
                };
                pairs.push(SharedWrite {
                    first,
                    second,
                    targets,
                });
            }
        }
        pairs
    }
}
