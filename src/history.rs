//! Opt-in task summaries for one project, written to a folder the user chose.
//! The journal remains the source of truth. A second opt-in commits them
//! locally. Nothing here contacts a remote.
use crate::{
    engine::*,
    paths::{NAME, Paths},
    timeline::{Kind, Timeline, totals},
};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    collections::BTreeSet,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

// The runtime waits for local commits only. Keep a stuck one short.
const GIT_TIMEOUT: Duration = Duration::from_secs(8);

fn git(dir: &Path, args: &[&str]) -> Result<Option<String>> {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(dir)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    for key in ["GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR", "GIT_CONFIG"] {
        cmd.env_remove(key);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let output = cmd.output().context("Git is needed to check this folder")?;
    Ok(output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned()))
}

/// Treat HTTPS, SSH and scp-style addresses of one repository as equal.
fn remote_key(url: &str) -> String {
    let url = url.trim().to_lowercase();
    let rest = match url.split_once("://") {
        Some((_, rest)) => rest.to_owned(),
        // A drive letter is not a host name.
        None => match url.split_once(':') {
            Some((host, path)) if host.len() > 1 && !host.contains('/') => {
                format!("{host}/{}", path.trim_start_matches('/'))
            }
            _ => url,
        },
    };
    let (host, path) = rest.split_once('/').unwrap_or((rest.as_str(), ""));
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    let path = path.trim_end_matches('/').trim_end_matches(".git");
    format!("{host}/{path}")
}

/// The shared object store and every remote. None means outside any repository.
fn repository(dir: &Path) -> Result<Option<BTreeSet<String>>> {
    if !dir.ancestors().any(|path| path.join(".git").exists()) {
        return Ok(None);
    }
    let common = git(dir, &["rev-parse", "--git-common-dir"])?
        .context("Cannot inspect the Git repository containing this folder")?;
    let common = dir.join(common).canonicalize()?;
    let mut ids = BTreeSet::from([common.display().to_string()]);
    // Git exits unsuccessfully when a repository has no remotes.
    let remotes = git(
        dir,
        &["config", "--get-regexp", r"^remote\..*\.(push)?url$"],
    )?;
    for line in remotes.unwrap_or_default().lines() {
        if let Some((_, url)) = line.split_once(' ') {
            ids.insert(remote_key(url));
        }
    }
    Ok(Some(ids))
}

/// Validate on selection and again before each write. Either side may change.
pub fn destination(
    paths: &Paths,
    state: &State,
    coordinator: Option<&Path>,
    folder: &Path,
) -> Result<PathBuf> {
    ensure!(
        folder.is_absolute() && folder.is_dir(),
        "History folder unavailable: {}",
        folder.display()
    );
    let folder = folder.canonicalize()?;
    if let Ok(data) = paths.0.canonicalize() {
        ensure!(
            !folder.starts_with(data),
            "Choose a history folder outside Mandoor's own data"
        );
    }
    for project in state.projects.values() {
        ensure!(
            !folder.starts_with(&project.root),
            "Choose a history folder outside the project {}",
            project.name
        );
    }
    if let Some(root) = coordinator {
        let root = root
            .canonicalize()
            .context("Cannot compare the history folder with the coordinator")?;
        ensure!(
            !folder.starts_with(&root),
            "The coordinator cannot store project history"
        );
        if let Some(target) = repository(&folder)?
            && let Some(shared) = repository(&root)?
        {
            ensure!(
                target.is_disjoint(&shared),
                "This folder belongs to the coordinator's repository. Choose a separate one"
            );
        }
    }
    Ok(folder)
}

/// Commits need a repository that is separate from every registered project.
pub fn check_repository(state: &State, folder: &Path) -> Result<()> {
    let target = repository(folder)?
        .context("Commits need a history folder inside its own Git repository")?;
    for project in state.projects.values() {
        // A missing project cannot be compared, so it cannot be ruled out.
        let source = repository(&project.root)
            .with_context(|| format!("Cannot compare the repository of {}", project.name))?;
        ensure!(
            source.is_none_or(|ids| ids.is_disjoint(&target)),
            "The history folder shares a repository with the project {}",
            project.name
        );
    }
    Ok(())
}

/// Commit one summary and nothing else. Other staged changes stay staged.
/// Hooks are off because one could push. Signing could wait for a password.
pub fn commit(folder: &Path, file: &Path, task: Id) -> Result<()> {
    let name = file
        .file_name()
        .and_then(|name| name.to_str())
        .context("Invalid summary name")?;
    let git = |args: &[&str]| crate::checkout::git(args, folder, GIT_TIMEOUT);
    git(&["add", "--", name]).context("Cannot add the summary to the history repository")?;
    // An earlier attempt may have stopped after the commit itself.
    if git(&["status", "--porcelain", "--", name])?.is_empty() {
        return Ok(());
    }
    git(&[
        "commit",
        "--quiet",
        "--no-gpg-sign",
        "--only",
        "-m",
        &format!("Add summary for {NAME} task {task}"),
        "--",
        name,
    ])
    .context("Summary saved, but not committed. Check the Git identity and any unfinished merge in the history repository")?;
    Ok(())
}

/// UTC without a calendar dependency (proleptic Gregorian).
pub(crate) fn timestamp(ms: u64) -> String {
    let seconds = ms / 1000;
    let days = (seconds / 86400) as i64 + 719_468;
    let era = days / 146_097;
    let day_of_era = days % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    let (hour, minute, second) = (seconds / 3600 % 24, seconds / 60 % 60, seconds % 60);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

#[derive(Serialize)]
struct Header<'a> {
    schema_version: u32,
    app: &'a str,
    task: Id,
    mode: RunMode,
    project: &'a str,
    outcome: &'a str,
    created_at: String,
    finished_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    release: Option<Release<'a>>,
    workers: Vec<Member<'a>>,
}
#[derive(Serialize)]
struct Release<'a> {
    decision: &'a str,
    candidate: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    combined_commit: Option<&'a str>,
    decided_at: String,
}
#[derive(Serialize)]
struct Member<'a> {
    id: Id,
    role: &'a str,
    agent: &'a str,
    model: &'a str,
    outcome: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    review_commit: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    review_verified: Option<bool>,
    finished_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    input_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    output_tokens: Option<u64>,
}

/// Export outcomes and timings only. A final result can echo the prompt,
/// private context or arbitrary process output, even when it looks harmless.
fn render(state: &State, task: &Task, timeline: &Timeline) -> Result<String> {
    let members = task
        .workers
        .iter()
        .map(|id| state.worker(*id))
        .collect::<Result<Vec<_>>>()?;
    let outcome = [Status::Completed, Status::Failed, Status::Cancelled]
        .into_iter()
        .find(|s| state.matches(task, *s))
        .context("Task has not finished")?;
    let finished = timeline.last_activity().unwrap_or(task.created);
    let outcome_label = |w: &Worker| {
        if w.workspace.as_ref().is_some_and(|ws| ws.blocked.is_some()) {
            "Integration failed"
        } else {
            w.status().label()
        }
    };
    let header = Header {
        schema_version: 1,
        app: NAME,
        task: task.id,
        mode: task.mode,
        project: &task.project_name,
        outcome: outcome.label(),
        created_at: timestamp(task.created),
        finished_at: timestamp(finished),
        release: task.decision.as_ref().map(|d| Release {
            decision: if d.approved { "Approved" } else { "Rejected" },
            candidate: &d.candidate,
            combined_commit: d.combined_commit.as_deref(),
            decided_at: timestamp(d.at),
        }),
        workers: members
            .iter()
            .map(|w| Member {
                id: w.id,
                role: &w.config.role,
                agent: &w.config.agent,
                model: &w.config.model,
                outcome: outcome_label(w),
                review_commit: w.review.as_ref().map(|r| r.commit.as_str()),
                review_verified: w.review.as_ref().map(|_| w.done()),
                finished_at: timestamp(
                    timeline
                        .bars
                        .iter()
                        .find(|b| b.worker == w.id)
                        .and_then(|b| b.spans.last()?.to)
                        .unwrap_or(w.progress.since),
                ),
                input_tokens: w.token_usage.as_ref().map(|t| t.input_tokens),
                output_tokens: w.token_usage.as_ref().map(|t| t.output_tokens),
            })
            .collect(),
    };
    let mut text = format!(
        "---\n{}\n---\n\n# {:?} #{} · {}\n\n## Outcomes\n\n",
        serde_saphyr::to_string(&header)?.trim_end(),
        task.mode,
        task.id,
        task.project_name
    );
    for w in members {
        text.push_str(&format!(
            "- {} #{} · {}\n",
            w.config.name,
            w.id,
            outcome_label(w)
        ));
    }
    text.push_str(&format!(
        "\n## Timeline\n\n{}\n\n",
        totals(state, task, timeline, finished)
    ));
    // Later housekeeping would change a file that was already written.
    for entry in timeline.entries.iter().filter(|e| !e.housekeeping) {
        text.push_str(&format!("- {} · {}", timestamp(entry.at), entry.text));
        // Worker messages and problem details can hold program output and local
        // paths, so they stay in the journal. Other reasons are Mandoor's own
        // and end before anything that they quote.
        let own = entry.reason.as_ref().filter(|r| {
            matches!(r.source, Author::Rule | Author::User) && entry.kind != Kind::Problem
        });
        if let Some(reason) = own {
            let own = reason.text.split(". ").next().unwrap_or_default();
            text.push_str(&format!(" · {}", own.replace('\n', " ")));
        }
        text.push('\n');
    }
    Ok(text)
}

/// A summary already on disk with the same content means that the process
/// stopped before recording success. Never replace a different file.
pub fn save(state: &State, task: &Task, timeline: &Timeline, folder: &Path) -> Result<PathBuf> {
    // A retried task gets another summary next to the earlier one.
    let attempts = task
        .workers
        .iter()
        .filter(|id| state.workers[id].replaced_by.is_some())
        .count();
    let file = folder.join(format!(
        "{}-task-{}-{}{}.md",
        NAME.to_lowercase().replace(' ', "-"),
        task.id,
        task.created,
        if attempts == 0 {
            String::new()
        } else {
            format!("-retry-{attempts}")
        }
    ));
    let text = render(state, task, timeline)?;
    let mut staged = tempfile::Builder::new()
        .prefix(".mandoor-history-")
        .tempfile_in(folder)
        .with_context(|| format!("Cannot write to {}", folder.display()))?;
    staged.write_all(text.as_bytes())?;
    staged.as_file().sync_all()?;
    match staged.persist_noclobber(&file) {
        Ok(_) => Ok(file),
        Err(err) if err.error.kind() == ErrorKind::AlreadyExists => {
            ensure!(
                std::fs::read(&file).is_ok_and(|old| old == text.as_bytes()),
                "A different file already exists at {}",
                file.display()
            );
            Ok(file)
        }
        Err(err) => Err(err.error).with_context(|| format!("Cannot write {}", file.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::{remote_key, timestamp};

    #[test]
    fn equivalent_remotes_match_and_dates_are_utc() {
        for url in [
            "https://github.com/Team/Rules.git",
            "https://token@github.com/team/rules/",
            "git@github.com:team/rules.git",
            "ssh://git@github.com:22/team/rules",
        ] {
            assert_eq!(remote_key(url), "github.com/team/rules", "{url}");
        }
        assert_ne!(
            remote_key("git@github.com:team/rules-history.git"),
            "github.com/team/rules"
        );
        assert_eq!(
            remote_key("/srv/rules.git"),
            remote_key("file:///srv/rules")
        );
        for (ms, text) in [
            (0, "1970-01-01T00:00:00Z"),
            (951_827_696_789, "2000-02-29T12:34:56Z"),
            (1_798_761_599_000, "2026-12-31T23:59:59Z"),
            (1_798_761_600_000, "2027-01-01T00:00:00Z"),
        ] {
            assert_eq!(timestamp(ms), text);
        }
    }
}
