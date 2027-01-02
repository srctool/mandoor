//! Only a journalled merge may start a command. A runtime can be replaced
//! while the supervisor still owns the command, timeout and rollback.
use super::{CHECK_LIMIT, Engine, Id, Job, Merge, Paths, Step, Tree, jobs, tree, worktree};
use crate::worktree::Run;
use crate::{
    paths::{read_json, write_json},
    platform,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    path::PathBuf,
    process::{Command, Stdio},
};

/// One receipt per task. Do not store the command or project path again.
#[derive(Serialize, Deserialize)]
struct Receipt {
    /// The task itself for a check on the base.
    worker: Id,
    fingerprint: [u8; 32],
    outcome: Option<Result<Merge, String>>,
    /// Instead of an outcome, for a check on the base.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base: Option<Run>,
}

fn receipt(paths: &Paths, task: Id) -> PathBuf {
    paths.0.join("runtime/checks").join(format!("{task}.json"))
}
/// The supervisor outlives the runtime, so a kill reaches it through a file.
fn stop_file(paths: &Paths, task: Id, worker: Id) -> PathBuf {
    paths
        .0
        .join("runtime/checks")
        .join(format!("{task}-{worker}.stop"))
}
pub(super) fn ask_to_stop(paths: &Paths, task: Id, worker: Id) -> Result<()> {
    let file = stop_file(paths, task, worker);
    platform::private_directory(file.parent().context("Missing checks directory")?)?;
    Ok(std::fs::write(file, [])?)
}
/// Waits for the supervisor to leave, then undoes its merge.
pub(super) fn undo(job: &Job, paths: &Paths) -> Result<()> {
    let (task, worker) = job.key;
    let worker = worker.context("Missing check owner")?;
    ask_to_stop(paths, task, worker)?;
    let file = receipt(paths, task);
    let lock = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(file.with_extension("lock"))?;
    lock.lock()?;
    if file.try_exists()? {
        let saved: Receipt = read_json(&file)?;
        ensure!(
            saved.outcome.is_some(),
            "The check supervisor ended early, so its command may still run"
        );
    }
    worktree::undo(&job.root, &tree(paths, task, None), &job.tip)?;
    Ok(std::fs::remove_file(stop_file(paths, task, worker))?)
}
fn fingerprint(job: &Job) -> Result<[u8; 32]> {
    let Step::Merge {
        head,
        check: Some(command),
    } = &job.step
    else {
        anyhow::bail!("This is not a checked merge");
    };
    let input = (job.key, &job.root, &job.tip, head, command);
    Ok(Sha256::digest(serde_json::to_vec(&input)?).into())
}

pub(super) fn supervise(job: &Job, paths: &Paths) -> Result<Merge> {
    let (task, worker) = job.key;
    let worker = worker.context("Missing check owner")?;
    let mut cmd = Command::new(std::env::current_exe()?);
    platform::detach(&mut cmd);
    let status = cmd
        .arg("--merge-check")
        .arg(task.to_string())
        .arg(worker.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    ensure!(
        status.success(),
        "Cannot verify the previous merge check. Inspect the combined worktree and runtime/checks/{task}.json before retrying. No automatic replay."
    );
    let saved: Receipt = read_json(&receipt(paths, task))?;
    ensure!(
        saved.worker == worker && saved.fingerprint == fingerprint(job)?,
        "The saved check belongs to another merge"
    );
    let merge = saved
        .outcome
        .context("Missing check result")?
        .map_err(anyhow::Error::msg)?;
    if let Merge::Done(tip) = &merge {
        worktree::verify_checked(&job.root, &tree(paths, task, None), tip)?;
    }
    Ok(merge)
}

/// Internal CLI entry point. Read the reviewed command from committed state
/// only after obtaining the task lock. A second supervisor waits for the first
/// and returns its saved result without ever touching the combined tree.
pub fn check_merge(paths: &Paths, task: Id, worker: Id) -> Result<()> {
    let file = receipt(paths, task);
    platform::private_directory(file.parent().context("Missing checks directory")?)?;
    let lock = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(file.with_extension("lock"))?;
    lock.lock()?;
    let state = Engine::load(paths)?.state;
    let job = jobs(&state)
        .into_iter()
        .find(|j| j.key == (task, Some(worker)))
        .context("This worker no longer owns the merge")?;
    let mut next = Receipt {
        worker,
        fingerprint: fingerprint(&job)?,
        outcome: None,
        base: None,
    };
    if file.try_exists()? {
        let old: Receipt = read_json(&file)?;
        // If the supervisor itself died, the command may still be running.
        // Refuse further changes to this tree until it has been inspected.
        ensure!(old.outcome.is_some(), "Interrupted merge supervisor");
        if old.worker == worker {
            ensure!(old.fingerprint == next.fingerprint, "Merge changed");
            return Ok(());
        }
    }
    let Step::Merge {
        head,
        check: Some(command),
    } = &job.step
    else {
        anyhow::bail!("Missing check");
    };
    let combined = tree(paths, task, None);
    let base = &state.tasks[&task]
        .combined
        .as_ref()
        .context("Missing combined branch")?
        .repository
        .base;
    let title = format!("Combine {}", tree(paths, task, Some(worker)).branch);
    write_json(&file, &next)?;
    let result = worktree::combine(&job.root, &combined, &job.tip, head, &title).and_then(
        |merge| match merge {
            Merge::Done(tip) => worktree::check(
                &job.root,
                &combined,
                (base, &job.tip),
                tip,
                command,
                CHECK_LIMIT,
                &stop_file(paths, task, worker),
            ),
            other => Ok(other),
        },
    );
    next.outcome = Some(result.map_err(|e| format!("{e:#}")));
    write_json(&file, &next)
}

fn base_receipt(paths: &Paths, task: Id) -> PathBuf {
    paths
        .0
        .join("runtime/checks")
        .join(format!("{task}-base.json"))
}
fn base_stop(paths: &Paths, task: Id) -> PathBuf {
    base_receipt(paths, task).with_extension("stop")
}
pub(super) fn ask_to_stop_base(paths: &Paths, task: Id) -> Result<()> {
    let file = base_stop(paths, task);
    platform::private_directory(file.parent().context("Missing checks directory")?)?;
    Ok(std::fs::write(file, [])?)
}
fn base_fingerprint(job: &Job) -> Result<[u8; 32]> {
    let Step::CheckBase { command, runs } = &job.step else {
        anyhow::bail!("This is not a check on the base");
    };
    let input = (job.key, &job.root, &job.base, command, runs);
    Ok(Sha256::digest(serde_json::to_vec(&input)?).into())
}
/// A run that cannot be confirmed is a result too. It never starts again by
/// itself.
pub(super) fn supervise_base(job: &Job, paths: &Paths) -> Run {
    let task = job.key.0;
    let run = || -> Result<Run> {
        let mut cmd = Command::new(std::env::current_exe()?);
        platform::detach(&mut cmd);
        let status = (cmd.arg("--base-check").arg(task.to_string()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()?;
        ensure!(
            status.success(),
            "Its supervisor ended early, so the command may still run. Inspect runtime/checks/{task}-base.json"
        );
        let saved: Receipt = read_json(&base_receipt(paths, task))?;
        ensure!(
            saved.fingerprint == base_fingerprint(job)?,
            "The saved result belongs to another run"
        );
        saved.base.context("Missing check result")
    };
    run().unwrap_or_else(|err| Run {
        code: None,
        reason: format!("The check could not run. {err:#}"),
        output: String::new(),
        cut: false,
    })
}
/// Internal CLI entry point. Shares the lock with the merges of the task, so
/// two checks never disturb each other.
pub fn check_base(paths: &Paths, task: Id) -> Result<()> {
    let file = base_receipt(paths, task);
    platform::private_directory(file.parent().context("Missing checks directory")?)?;
    let lock = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(receipt(paths, task).with_extension("lock"))?;
    lock.lock()?;
    let state = Engine::load(paths)?.state;
    let job = jobs(&state)
        .into_iter()
        .find(|j| j.key == (task, None) && matches!(j.step, Step::CheckBase { .. }))
        .context("No check on the base was requested")?;
    let mut next = Receipt {
        worker: task,
        fingerprint: base_fingerprint(&job)?,
        outcome: None,
        base: None,
    };
    if file.try_exists()? {
        let old: Receipt = read_json(&file)?;
        ensure!(old.base.is_some(), "Interrupted check supervisor");
        if old.fingerprint == next.fingerprint {
            return Ok(());
        }
    }
    let Step::CheckBase { command, .. } = &job.step else {
        anyhow::bail!("Missing check");
    };
    let stop = base_stop(paths, task);
    let stopping = state.tasks[&task]
        .combined
        .as_ref()
        .is_some_and(|c| c.base_check.step == crate::base_check::Step::Stopping);
    if !stopping && stop.try_exists()? {
        // Left by an earlier run.
        std::fs::remove_file(&stop)?;
    }
    let base = Tree {
        path: paths
            .0
            .join("worktrees")
            .join(task.to_string())
            .join("base"),
        branch: format!("mandoor/{task}/base"),
    };
    write_json(&file, &next)?;
    let run = worktree::check_base(&job.root, &base, &job.base, command, CHECK_LIMIT, &stop);
    next.base = Some(run.unwrap_or_else(|err| Run {
        code: None,
        reason: format!("The check could not run. {err:#}"),
        output: String::new(),
        cut: false,
    }));
    write_json(&file, &next)
}
