//! Git operations on Mandoor's own worktrees and branches. Each one first
//! compares the record with Git, so it can run again after a crash. The user's
//! checkout, index and current branch are never touched, and nothing is forced.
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Merge {
    Done(String),
    Conflict(Vec<String>),
    /// The check rejected the merged files. Holds the end of its output.
    Rejected(String),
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
    let list = git(root, &["worktree", "list", "--porcelain"])?;
    let path = tree.path.canonicalize().unwrap_or(tree.path.clone());
    let entry = list.split("\n\n").find(|entry| {
        let found = entry
            .lines()
            .find_map(|line| line.strip_prefix("worktree "))
            .map(PathBuf::from);
        found.is_some_and(|found| found == path || found == tree.path)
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
        changes: git(&tree.path, &["status", "--porcelain"])?.lines().count(),
    })
}

/// Creates the worktree and its branch at `base`, or accepts an identical one
/// from an interrupted attempt.
pub fn create(root: &Path, tree: &Tree, base: &str) -> Result<()> {
    if matches!(inspect(root, tree)?, Found::Missing) {
        let path = tree.path.to_str().context("Unsupported worktree path")?;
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
pub fn simulate_edit(root: &Path, tree: &Tree, role: &str, line: &str) -> Result<()> {
    ensure!(
        matches!(inspect(root, tree)?, Found::Present { .. }),
        "The worktree at {} is gone",
        tree.path.display()
    );
    let name: String = role
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    let file = Path::new("mandoor-simulation").join(format!("{name}.md"));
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

/// Runs the project's own command in a combined worktree. Returns why it did
/// not pass, with the end of its output.
fn run_check(dir: &Path, command: &str, limit: Duration) -> Result<Option<String>> {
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
        cmd.raw_arg("/D /S /C \"").raw_arg(command).raw_arg("\"");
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
    let reason = loop {
        if let Some(status) = child.try_wait()? {
            if status.success() {
                return Ok(None);
            }
            break match status.code() {
                Some(code) => format!("The check failed with exit code {code}"),
                None => "The check was stopped".into(),
            };
        }
        if Instant::now() >= deadline {
            child.stop()?;
            break format!(
                "The check did not finish in {} minutes",
                limit.as_secs().div_ceil(60)
            );
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let length = output.seek(SeekFrom::End(0))?;
    output.seek(SeekFrom::Start(length.saturating_sub(800)))?;
    let mut tail = vec![];
    output.take(800).read_to_end(&mut tail)?;
    let tail = String::from_utf8_lossy(&tail);
    let tail = tail.trim();
    Ok(Some(if tail.is_empty() {
        reason
    } else {
        format!("{reason}. {tail}")
    }))
}
/// Checks a merge before it is recorded. A merge that does not pass is undone
/// in Mandoor's own worktree. Its item keeps its branch.
pub fn check(
    root: &Path,
    combined: &Tree,
    tip: &str,
    merged: String,
    command: &str,
    limit: Duration,
) -> Result<Merge> {
    if merged == tip {
        return Ok(Merge::Done(merged));
    }
    let Some(reason) = run_check(&combined.path, command, limit)? else {
        let Found::Present { head, changes } = inspect(root, combined)? else {
            bail!("The check removed the combined worktree");
        };
        ensure!(
            head == merged && changes == 0,
            "The check changed files in {}. Let Git ignore files that it creates, then remove them",
            combined.path.display()
        );
        return Ok(Merge::Done(merged));
    };
    ensure!(
        git(&combined.path, &["rev-parse", "HEAD"])? == merged,
        "Branch {} changed during the check",
        combined.branch
    );
    // Unlike --hard, this refuses to discard changed files.
    git(&combined.path, &["reset", "--quiet", "--keep", tip])
        .with_context(|| format!("{reason}. Cannot return to the last good revision"))?;
    Ok(Merge::Rejected(reason))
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
        let path = tree.path.to_str().context("Unsupported worktree path")?;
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
