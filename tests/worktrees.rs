//! Worktrees and integration in disposable repositories.
#[path = "common/cli_fixture.rs"]
mod cli_fixture;
#[path = "common/process.rs"]
mod process;
use mandoor::{
    config::{MOCK, Project},
    engine::*,
    paths::Paths,
    preflight::Outcome,
    runtime::{self, Action},
    workspace::tree,
    worktree::{self, Merge, Tree},
};
use process::{Process, ask, prepare_executable, start};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(["-c", "commit.gpgSign=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().into()
}
fn repository(root: &Path) -> PathBuf {
    let repo = root.join("project");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "work"]);
    fs::write(repo.join("kept.txt"), "committed\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "first"]);
    // None of this may change, including the index and a hook that would fail.
    fs::write(repo.join("staged.txt"), "staged\n").unwrap();
    git(&repo, &["add", "staged.txt"]);
    fs::write(repo.join("kept.txt"), "edited by the user\n").unwrap();
    for hook in ["pre-commit", "pre-merge-commit", "post-checkout"] {
        let file = repo.join(".git/hooks").join(hook);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(
            &file,
            "#!/bin/sh\ntouch \"$(git rev-parse --git-common-dir)/ran\"\nexit 1\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    repo.canonicalize().unwrap()
}
/// The user's branch, commit, index and files.
fn checkout(repo: &Path) -> [String; 4] {
    assert!(!repo.join(".git/ran").exists(), "A repository hook ran");
    [
        git(repo, &["symbolic-ref", "HEAD"]),
        git(repo, &["rev-parse", "HEAD"]),
        git(repo, &["status", "--porcelain", "-uall"]),
        git(repo, &["diff", "HEAD"]),
    ]
}
fn branches(repo: &Path) -> String {
    git(
        repo,
        &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
    )
}
fn write(tree: &Tree, name: &str, text: &str) {
    fs::write(tree.path.join(name), text).unwrap();
    git(&tree.path, &["add", "."]);
    git(
        &tree.path,
        &["-c", "core.hooksPath=/dev/null", "commit", "-qm", name],
    );
}

#[test]
fn projects_without_a_usable_commit_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let plain = dir.path().join("plain");
    fs::create_dir(&plain).unwrap();
    let why = |path: &Path| worktree::survey(path).unwrap_err().to_string();
    assert!(why(&plain).contains("not in a Git repository"));
    git(&plain, &["init", "-q"]);
    assert!(why(&plain).contains("no commit"));
    fs::write(plain.join(".gitmodules"), "").unwrap();
    git(&plain, &["add", "."]);
    git(&plain, &["commit", "-qm", "first"]);
    assert!(why(&plain).contains("submodules"));

    let repo = repository(dir.path());
    fs::create_dir(repo.join("sub")).unwrap();
    let found = worktree::survey(&repo.join("sub")).unwrap();
    assert_eq!(found.root, repo);
    assert_eq!(found.base, git(&repo, &["rev-parse", "HEAD"]));
    assert_eq!(worktree::uncommitted(&repo).unwrap(), 2);
}

#[test]
fn scopes_cover_whole_path_parts() {
    let list = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let scope = list(&["src/api", "README.md"]);
    worktree::check_scope(&scope).unwrap();
    for bad in [
        "", "/etc", "../up", "src//a", "a/./b", "C:/x", "a\\b", "src/*", "src/",
    ] {
        assert!(worktree::check_scope(&list(&[bad])).is_err(), "{bad}");
    }
    let files = list(&["src/api/a.rs", "src/apis.rs", "README.md", "src/api"]);
    assert_eq!(worktree::outside(&scope, &files), ["src/apis.rs"]);
    assert!(worktree::outside(&[], &files).is_empty());
    assert!(worktree::overlap(&scope, &list(&["src"])));
    assert!(worktree::overlap(&scope, &[]));
    assert!(!worktree::overlap(&scope, &list(&["src/apis", "docs"])));
}

/// Run a real quoted check without depending on ping, sleep or a particular
/// runtime startup speed. All markers are siblings of the combined tree.
fn check_program(dir: &Path) -> String {
    let exe = dir.join(format!("merge check{}", std::env::consts::EXE_SUFFIX));
    cli_fixture::install("merge_check", &exe);
    let path = mandoor::platform::command_path(&exe).unwrap();
    #[cfg(windows)]
    return format!(r#""{path}""#);
    #[cfg(unix)]
    format!("'{}'", path.replace("'", r#"'\''"#))
}

#[test]
fn a_merge_that_fails_its_check_is_undone() {
    let dir = tempfile::tempdir().unwrap();
    let repo = repository(dir.path());
    let before = checkout(&repo);
    let base = git(&repo, &["rev-parse", "HEAD"]);
    let paths = Paths(dir.path().canonicalize().unwrap().join("data"));
    let (a, combined) = (tree(&paths, 9, Some(900)), tree(&paths, 9, None));
    worktree::create(&repo, &a, &base).unwrap();
    write(&a, "a.txt", "a");
    let (head, _) = worktree::finished(&repo, &a, &base).unwrap();
    let run = |command: &str, limit| {
        let Merge::Done(merged) =
            worktree::combine(&repo, &combined, &base, &head, "Combine").unwrap()
        else {
            panic!()
        };
        worktree::check(
            &repo,
            &combined,
            (&base, &base),
            merged,
            command,
            limit,
            &repo.join("never"),
        )
    };
    let at = || git(&combined.path, &["rev-parse", "HEAD"]);
    let minute = Duration::from_secs(60);
    let Merge::Failed(failure) = run("echo broken result&& exit 3", minute).unwrap() else {
        panic!()
    };
    assert_eq!(failure.run.code, Some(3));
    assert!(failure.candidate != base && failure.definitions.is_empty());
    let reason = failure.run.text();
    assert!(
        reason.contains("exit code 3") && reason.contains("broken result"),
        "{reason}"
    );
    assert_eq!(at(), base);
    assert!(!combined.path.join("a.txt").exists() && a.path.join("a.txt").exists());
    // A check that hangs ends together with the programs it started.
    let markers = combined.path.parent().unwrap();
    let hang = format!("{} hang", check_program(dir.path()));
    let started = Instant::now();
    let Merge::Failed(failure) = run(&hang, Duration::from_secs(5)).unwrap() else {
        panic!()
    };
    assert_eq!(failure.run.code, None);
    let reason = failure.run.text();
    assert!(reason.contains("did not finish"), "{reason}");
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(markers.join("started").exists());
    let lock = fs::File::options()
        .write(true)
        .open(markers.join("descendant.lock"))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while let Err(err) = lock.try_lock() {
        assert!(
            Instant::now() < deadline,
            "Descendant still holds the lock: {err}"
        );
        thread::sleep(Duration::from_millis(25));
    }
    drop(lock);
    assert_eq!(at(), base);
    // Files left behind would end up in the next merge, so they are refused.
    assert!(
        run("echo x> left.txt", minute)
            .unwrap_err()
            .to_string()
            .contains("ignore")
    );
    fs::remove_file(combined.path.join("left.txt")).unwrap();
    // The interrupted attempt above repeats its check before it counts.
    let Merge::Done(merged) = run("git rev-parse HEAD", minute).unwrap() else {
        panic!()
    };
    assert_eq!(at(), merged);
    assert!(combined.path.join("a.txt").exists());
    assert_eq!(checkout(&repo), before);
}

#[test]
fn interrupted_git_work_repeats_safely_and_never_loses_commits() {
    let dir = tempfile::tempdir().unwrap();
    let repo = repository(dir.path());
    let before = checkout(&repo);
    let base = git(&repo, &["rev-parse", "HEAD"]);
    let paths = Paths(dir.path().canonicalize().unwrap().join("data"));
    let [a, b, c] = [700, 701, 702].map(|id| tree(&paths, 7, Some(id)));
    let combined = tree(&paths, 7, None);

    for t in [&a, &b, &c] {
        worktree::create(&repo, t, &base).unwrap();
        // The process stopped before saving the result.
        worktree::create(&repo, t, &base).unwrap();
    }
    assert!(!a.path.join("staged.txt").exists());
    write(&a, "a.txt", "a");
    write(&b, "b.txt", "b");
    write(&c, "b.txt", "other");
    // A worktree with other commits is not silently adopted.
    assert!(worktree::create(&repo, &a, &base).is_err());
    fs::write(a.path.join("late.txt"), "").unwrap();
    assert!(worktree::finished(&repo, &a, &base).is_err());
    fs::remove_file(a.path.join("late.txt")).unwrap();
    let [(ha, fa), (hb, _), (hc, _)] =
        [&a, &b, &c].map(|t| worktree::finished(&repo, t, &base).unwrap());
    assert_eq!(fa, ["a.txt"]);

    let merge = |tip: &str, head: &str| worktree::combine(&repo, &combined, tip, head, "Combine");
    let Merge::Done(first) = merge(&base, &ha).unwrap() else {
        panic!()
    };
    // Run again with the old record, as after a crash before saving.
    assert_eq!(merge(&base, &ha).unwrap(), Merge::Done(first.clone()));
    let Merge::Done(second) = merge(&first, &hb).unwrap() else {
        panic!()
    };
    let conflict = Merge::Conflict(vec!["b.txt".into()]);
    assert_eq!(merge(&second, &hc).unwrap(), conflict);
    // Stop in the middle of a conflicting merge, then repeat it.
    let interrupted = Command::new("git")
        .current_dir(&combined.path)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args([
            "-c",
            "commit.gpgSign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(["merge", "-q", &hc])
        .output()
        .unwrap();
    assert_eq!(
        interrupted.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&interrupted.stderr)
    );
    assert_eq!(
        git(&combined.path, &["diff", "--name-only", "--diff-filter=U"]),
        "b.txt"
    );
    assert_eq!(merge(&second, &hc).unwrap(), conflict);
    assert_eq!(git(&combined.path, &["rev-parse", "HEAD"]), second);
    // A branch moved by someone else is left alone.
    assert!(merge(&first, &hc).is_err());
    assert_eq!(git(&combined.path, &["status", "--porcelain"]), "");

    let remove = |t: &Tree| worktree::remove(&repo, t, &base, &second, true);
    assert!(remove(&c).unwrap_err().to_string().contains("combined"));
    fs::write(b.path.join("unsaved.txt"), "").unwrap();
    assert!(remove(&b).unwrap_err().to_string().contains("committed"));
    assert!(b.path.join("unsaved.txt").exists());
    fs::remove_file(b.path.join("unsaved.txt")).unwrap();
    git(
        &repo,
        &[
            "worktree",
            "lock",
            mandoor::platform::command_path(&a.path).unwrap(),
        ],
    );
    assert!(remove(&a).is_err());
    git(
        &repo,
        &[
            "worktree",
            "unlock",
            mandoor::platform::command_path(&a.path).unwrap(),
        ],
    );
    for t in [&a, &b] {
        remove(t).unwrap();
        remove(t).unwrap();
        assert!(!t.path.exists());
    }
    worktree::remove(&repo, &combined, &base, &second, false).unwrap();
    assert_eq!(branches(&repo), "mandoor/7/702\nmandoor/7/combined\nwork");
    // A folder that Git does not know is never touched.
    fs::create_dir_all(&a.path).unwrap();
    assert!(worktree::create(&repo, &a, &base).is_err());
    assert!(remove(&a).is_err() && a.path.exists());
    assert_eq!(checkout(&repo), before);
}

fn until(paths: &Paths, what: &str, ready: impl Fn(&State) -> bool) -> State {
    until_with_timeout(paths, what, ready, Duration::from_secs(20))
}

fn until_with_timeout(
    paths: &Paths,
    what: &str,
    ready: impl Fn(&State) -> bool,
    timeout: Duration,
) -> State {
    let since = Instant::now();
    loop {
        let state = ask(paths, Action::Get).view.unwrap().state;
        if ready(&state) {
            return state;
        }
        assert!(
            since.elapsed() < timeout,
            "Timed out: {what}: {:#?}",
            state
                .workers
                .values()
                .map(|w| (&w.progress, &w.workspace))
                .collect::<Vec<_>>()
        );
        thread::sleep(Duration::from_millis(40));
    }
}

fn lab(check: &str) -> (tempfile::TempDir, PathBuf, Paths, Process, Id) {
    #[cfg(target_os = "macos")]
    let dir = tempfile::tempdir_in("/private/tmp").unwrap();
    #[cfg(not(target_os = "macos"))]
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let repo = repository(&root);
    let notes = root.join("notes");
    let coordinator = root.join("lab");
    fs::create_dir(&notes).unwrap();
    fs::create_dir_all(coordinator.join("worker")).unwrap();
    for role in ["one", "two", "check"] {
        fs::write(
            coordinator.join(format!("worker/{role}.md")),
            format!("# {role}"),
        )
        .unwrap();
    }
    fs::write(coordinator.join("agent.md"), "Work").unwrap();
    fs::write(
        coordinator.join("coordinator.yaml"),
        "schema_version: 1\nname: Lab\ninstructions: agent.md\nrules: []\nworkers_dir: worker\nagents:\n- {id: alpha, name: Alpha, adapter: mock, model: null}\n- {id: beta, name: Beta, adapter: mock, model: null}\nspecializations:\n  one: {parent: two}\n",
    )
    .unwrap();
    let paths = Paths(root.join(mandoor::paths::NAME));
    paths.prepare().unwrap();
    prepare_executable(&paths);
    let process = start(&paths);
    ask(&paths, Action::Select(coordinator));
    let project = ask(
        &paths,
        Action::Save(Project {
            name: "Lab".into(),
            root: repo.clone(),
            agent: Some(MOCK.into()),
            max_workers: Some(4),
            history: Some(notes.clone()),
            check: Some(check.into()),
            ..Default::default()
        }),
    )
    .saved
    .unwrap();
    (dir, repo, paths, process, project)
}

fn job(role: &str, scenario: Scenario, after: &[usize]) -> Work {
    Work {
        assignment: mandoor::config::Assignment {
            role: role.into(),
            ..Default::default()
        },
        scenario,
        after: after.to_vec(),
        scope: vec![],
        proposed: None,
    }
}
#[test]
fn parallel_writers_combine_recover_and_clean_up() {
    let (_dir, repo, paths, mut process, project) = lab("git log -1");
    let before = checkout(&repo);
    // Two roles write in parallel. The third item repeats a role, so it
    // conflicts. The fourth needs all of them.
    let mut draft = Draft {
        project,
        description: "Change files".into(),
        work: vec![
            job("one", Scenario::Edit, &[]),
            job("two", Scenario::Edit, &[]),
            job("one", Scenario::Edit, &[]),
            job("two", Scenario::Edit, &[0, 1, 2]),
            job("check", Scenario::Flood, &[3]),
        ],
        release: true,
        ..Default::default()
    };
    draft.work[4].assignment.writes = mandoor::config::Policy::Deny;
    // Worker 2 leaves its scope and needs consent before it is combined.
    draft.work[1].scope = vec!["docs".into()];
    fs::write(repo.join(".git/info/exclude"), ".env\n/deps/\n").unwrap();
    fs::write(repo.join(".env"), "TOKEN=private-value").unwrap();
    fs::create_dir(repo.join("deps")).unwrap();
    fs::write(repo.join("deps/library"), "built").unwrap();
    let direct = runtime::send(&paths, &Action::Launch(draft.clone())).unwrap();
    assert!(direct.error.unwrap().contains("Review the merge command"));
    let review = ask(&paths, Action::Preview(draft.clone()));
    let outcome = |name: &str| review.checks.iter().find(|c| c.name == name).unwrap();
    assert_eq!(outcome("Worktrees").outcome, Outcome::Passed);
    assert_eq!(outcome("Uncommitted changes").outcome, Outcome::Warning);
    let ignored = outcome("Ignored files");
    assert_eq!(ignored.outcome, Outcome::Warning);
    assert!(
        ignored.reason.contains(".env, deps/."),
        "{}",
        ignored.reason
    );
    assert!(!ignored.reason.contains("private-value"));
    let scopes = outcome("Write scopes");
    assert_eq!(scopes.outcome, Outcome::Warning);
    assert!(scopes.reason.contains("1 and 3"), "{}", scopes.reason);
    // The fourth worker waits for the others, so it cannot collide.
    assert!(!scopes.reason.contains('4'));
    // Reviewing creates nothing, and a new commit needs another review.
    assert_eq!(branches(&repo), "work");
    git(
        &repo,
        &[
            "-c",
            "core.hooksPath=/dev/null",
            "commit",
            "-q",
            "--only",
            "--allow-empty",
            "-m",
            "second",
        ],
    );
    let stale = Action::LaunchReviewed(review.review_id.unwrap());
    let refused = runtime::send(&paths, &stale).unwrap().error.unwrap();
    assert!(refused.contains("new commit"), "{refused}");
    let after_commit = checkout(&repo);
    assert_eq!(before[2..], after_commit[2..]);
    let review = ask(&paths, Action::Preview(draft));
    let task = ask(&paths, Action::LaunchReviewed(review.review_id.unwrap()))
        .saved
        .unwrap();
    let id = |n: Id| task * 100 + n;

    // Stop the runtime without warning at many points of the work.
    let blocked = |s: &State| {
        let workers = (0..3).map(|n| s.workers[&id(n)].workspace.as_ref());
        let done = |w: &Workspace| w.merged || w.blocked.is_some() || !w.unexpected.is_empty();
        workers.flatten().filter(|w| done(w)).count() == 3
    };
    for pause in [5, 60, 110, 160, 230] {
        thread::sleep(Duration::from_millis(pause));
        drop(process);
        process = start(&paths);
    }
    let state = until(&paths, "unexpected change", blocked);
    let two = &state.workers[&id(1)];
    let workspace = two.workspace.as_ref().unwrap();
    assert!(two.needs_consent() && !workspace.merged);
    assert!(two.visible() && !two.occupies_slot());
    assert_eq!(state.display_status(two), Status::WaitingApproval);
    assert!(!state.matches(&state.tasks[&task], Status::Running));
    assert_eq!(workspace.unexpected, ["mandoor-simulation/two.md"]);
    assert!(state.matches(&state.tasks[&task], Status::WaitingApproval));
    ask(&paths, Action::AcceptChanges(id(1)));
    let again = runtime::send(&paths, &Action::AcceptChanges(id(1))).unwrap();
    assert!(again.error.unwrap().contains("no decision"));
    let state = until(&paths, "conflict", |s| {
        let workspace = s.workers[&id(1)].workspace.as_ref().unwrap();
        blocked(s) && workspace.merged
    });
    let record = &state.tasks[&task];
    let conflicts: Vec<_> = (0..3)
        .map(|n| &state.workers[&id(n)])
        .filter(|w| w.workspace.as_ref().unwrap().blocked.is_some())
        .collect();
    assert_eq!(conflicts.len(), 1, "{conflicts:#?}");
    let conflicted = conflicts[0].id;
    let reason = conflicts[0].workspace.as_ref().unwrap().blocked.as_ref();
    assert!(reason.unwrap().contains("mandoor-simulation/one.md"));
    assert!(state.held(&state.workers[&id(3)]));
    assert!(state.matches(record, Status::Failed));
    assert!(!state.matches(record, Status::Completed));
    assert_eq!(checkout(&repo), after_commit);
    let worker = &state.workers[&conflicted];
    assert_eq!(worker.status(), Status::Completed);
    assert_eq!(state.display_status(worker), Status::Failed);
    assert!(worker.visible() && !worker.occupies_slot());
    let acked = ask(&paths, Action::Acknowledge(conflicted))
        .view
        .unwrap()
        .state;
    assert!(!acked.workers[&conflicted].visible());
    assert!(acked.matches(&acked.tasks[&task], Status::Failed));
    assert!(acked.can_retry(&acked.workers[&conflicted]));
    assert!(
        runtime::send(&paths, &Action::Acknowledge(conflicted))
            .unwrap()
            .error
            .is_some()
    );

    // Another attempt starts from the combined result, so it fits.
    ask(&paths, Action::Retry(conflicted));
    let state = until(&paths, "release decision", |s| {
        s.awaiting_release(&s.tasks[&task])
    });
    let record = &state.tasks[&task];
    let tip = &record.combined.as_ref().unwrap().tip;
    let combined = tree(&paths, task, None);
    assert_eq!(&git(&combined.path, &["rev-parse", "HEAD"]), tip);
    let file = |name: &str| {
        git(
            &repo,
            &["show", &format!("{tip}:mandoor-simulation/{name}.md")],
        )
    };
    assert_eq!(file("one").lines().count(), 2);
    assert_eq!(file("two").lines().count(), 2);
    let dependent = state.workers[&id(3)].workspace.as_ref().unwrap();
    assert_ne!(
        dependent.base,
        record.combined.as_ref().unwrap().repository.base
    );
    assert!(state.busy(project) && !state.idle());
    assert_eq!(state.occupied(), 0);
    assert!(
        runtime::send(&paths, &Action::Remove(project))
            .unwrap()
            .error
            .is_some()
    );
    assert!(
        runtime::send(&paths, &Action::ExitIfIdle)
            .unwrap()
            .error
            .is_some()
    );
    let candidate = state.candidate(record).unwrap();
    let approve = Action::Release {
        task,
        candidate,
        approved: true,
    };
    let refused = |reason: &str| {
        let error = runtime::send(&paths, &approve).unwrap().error.unwrap();
        assert!(error.contains(reason), "{error}");
        let pending = ask(&paths, Action::Get).view.unwrap().state;
        assert_eq!(pending.revision, state.revision);
        assert!(pending.awaiting_release(&pending.tasks[&task]));
        assert_eq!(checkout(&repo), after_commit);
    };
    let unexpected = combined.path.join("late-edit.txt");
    fs::write(&unexpected, "preserve this").unwrap();
    refused("uncommitted changes");
    assert_eq!(fs::read_to_string(&unexpected).unwrap(), "preserve this");
    fs::remove_file(unexpected).unwrap();
    // Move the disposable branch without touching the index or user checkout.
    git(
        &combined.path,
        &[
            "-c",
            "core.hooksPath=/dev/null",
            "commit",
            "--allow-empty",
            "-qm",
            "outside review",
        ],
    );
    let moved = git(&combined.path, &["rev-parse", "HEAD"]);
    assert_ne!(&moved, tip);
    refused("branch moved");
    assert_eq!(git(&combined.path, &["rev-parse", "HEAD"]), moved);
    git(&combined.path, &["update-ref", "HEAD", tip, &moved]);
    ask(&paths, approve);
    let state = until(&paths, "clean-up and release summary", |s| {
        s.idle() && s.tasks[&task].history_saved
    });
    assert!(!state.busy(project));
    assert!(!combined.path.exists());
    // The result stays. So does the attempt whose commit was never combined.
    assert_eq!(
        branches(&repo),
        format!("mandoor/{task}/{conflicted}\nmandoor/{task}/combined\nwork")
    );
    for w in state.workers.values().filter(|w| w.workspace.is_some()) {
        let removed = w.workspace.as_ref().unwrap().place == Place::Removed;
        assert_eq!(removed, w.id != conflicted);
        assert_eq!(tree(&paths, task, Some(w.id)).path.exists(), !removed);
    }
    ask(&paths, Action::RemoveWorktree(conflicted));
    let state = until(&paths, "refused removal", |s| {
        matches!(
            s.workers[&conflicted].workspace.as_ref().unwrap().place,
            Place::Kept(_)
        )
    });
    assert!(state.idle());
    assert!(tree(&paths, task, Some(conflicted)).path.exists());
    assert_eq!(checkout(&repo), after_commit);
    drop(process);
    let (engine, _) = Engine::recover(&paths, runtime::now()).unwrap();
    let recovered = &engine.state.tasks[&task];
    assert_eq!(&recovered.combined.as_ref().unwrap().tip, tip);
    // Compare the pinned commits after cleanup and recovery. The checkout
    // and the rejected worker have different content, neither may leak in.
    let diff = engine.state.comparison(recovered).unwrap().read().unwrap();
    let patch = diff.patch.unwrap();
    assert!(patch.contains("mandoor-simulation/one.md"));
    assert!(patch.contains("mandoor-simulation/two.md"));
    assert!(!patch.contains("edited by the user") && !patch.contains("staged.txt"));
    assert!(!diff.files.contains_key(&Some(conflicted)));
    assert!(
        diff.files
            .get(&None)
            .is_some_and(|paths| paths.iter().any(|s| s.ends_with("one.md")))
    );
    let mut lost = recovered.clone();
    lost.combined.as_mut().unwrap().tip = "f".repeat(40);
    assert!(
        engine
            .state
            .comparison(&lost)
            .unwrap()
            .read()
            .unwrap_err()
            .to_string()
            .contains("combined commit")
    );
    assert_eq!(checkout(&repo), after_commit);
    // Replay rejects a mismatched commit but keeps older digest-only releases readable.
    let mut replay = State::default();
    for event in &engine.journal.events {
        if let Change::Release(id, decision) = &event.change {
            let mut copy = decision.clone();
            copy.combined_commit = Some(moved.clone());
            let mut wrong = event.clone();
            wrong.change = Change::Release(*id, copy.clone());
            assert!(replay.apply(&wrong).is_err());
            assert!(replay.awaiting_release(&replay.tasks[id]));
            copy.combined_commit = None;
            wrong.change = Change::Release(*id, copy);
            let legacy = serde_json::to_string(&wrong).unwrap();
            assert!(!legacy.contains("combined_commit"));
            replay
                .apply(&serde_json::from_str(&legacy).unwrap())
                .unwrap();
        } else {
            replay.apply(event).unwrap();
        }
    }
    let legacy = replay.tasks[&task].decision.as_ref().unwrap();
    assert!(legacy.approved && legacy.combined_commit.is_none());
    let decision = recovered.decision.as_ref().unwrap();
    assert_eq!(legacy.candidate, decision.candidate);
    assert_eq!(decision.combined_commit.as_ref(), Some(tip));
    let timeline = mandoor::timeline::build(&engine.journal.events, task);
    let detail = format!("Candidate {} · Combined commit {tip}", decision.candidate);
    assert!(
        timeline
            .entries
            .iter()
            .any(|e| e.detail.as_ref() == Some(&detail))
    );
    // Saving again must recognise the exact existing file, even after cleanup.
    let summary = mandoor::history::save(
        &engine.state,
        recovered,
        &timeline,
        recovered.history.as_ref().unwrap(),
    )
    .unwrap();
    let text = fs::read_to_string(summary).unwrap();
    let header: serde_json::Value =
        serde_saphyr::from_str(text.split("---").nth(1).unwrap()).unwrap();
    assert_eq!(header["release"]["combined_commit"], tip.as_str());
    assert_eq!(header["release"]["candidate"], decision.candidate);
}

#[test]
fn parallel_review_survives_restart_and_rejection_preserves_late_edits() {
    let (_dir, repo, paths, process, project) = lab("git log -1");
    let before = checkout(&repo);
    let mut reviewer = job("check", Scenario::Input, &[0]);
    reviewer.assignment.writes = mandoor::config::Policy::Deny;
    let preview = ask(
        &paths,
        Action::Preview(Draft {
            project,
            description: "Two independent checks".into(),
            work: vec![job("one", Scenario::Edit, &[]), reviewer.clone(), reviewer],
            release: true,
            ..Default::default()
        }),
    );
    let task = ask(&paths, Action::LaunchReviewed(preview.review_id.unwrap()))
        .saved
        .unwrap();
    let [author, first, second] = [0, 1, 2].map(|n| task * 100 + n);
    let state = until(&paths, "both read-only checks", |s| {
        [first, second]
            .iter()
            .all(|id| s.workers[id].status() == Status::WaitingInput)
    });
    assert!(state.workers[&author].workspace.as_ref().unwrap().merged);
    let tip = &state.tasks[&task].combined.as_ref().unwrap().tip;
    let combined = tree(&paths, task, None);
    assert_eq!(git(&combined.path, &["rev-parse", "HEAD"]), *tip);
    let answer = |id| {
        let w = &state.workers[&id];
        assert_eq!(w.config.writes, mandoor::config::Policy::Deny);
        assert_eq!(&w.review.as_ref().unwrap().commit, tip);
        assert!(w.workspace.is_none());
        assert_eq!(state.handoffs(w)[0].id, author);
        Action::Reply(Reply {
            worker: id,
            session: w.session,
            request: w.progress.request.as_ref().unwrap().id,
            answer: Answer::Text("check only the combined revision".into()),
        })
    };
    ask(&paths, answer(second));
    let one_left = until(&paths, "second check", |s| s.workers[&second].done());
    assert_eq!(one_left.workers[&first].status(), Status::WaitingInput);
    assert!(!one_left.awaiting_release(&one_left.tasks[&task]));
    drop(process);
    let _restarted = start(&paths);
    let restored = ask(&paths, Action::Get).view.unwrap().state;
    assert!(restored.workers[&author].review.is_none());
    for id in [first, second] {
        assert_eq!(&restored.workers[&id].review.as_ref().unwrap().commit, tip);
    }
    assert!(
        runtime::send(&paths, &answer(second))
            .unwrap()
            .error
            .is_some()
    );
    ask(&paths, answer(first));
    let ready = until(&paths, "pending release", |s| {
        s.awaiting_release(&s.tasks[&task])
    });
    let timeline = ask(&paths, Action::Timeline(task)).timeline.unwrap();
    for id in [first, second] {
        let commits: Vec<_> = timeline
            .entries
            .iter()
            .filter(|e| e.worker == Some(id))
            .filter_map(|e| e.detail.as_deref())
            .filter(|t| t.contains(tip))
            .collect();
        assert_eq!(
            commits,
            [
                format!("Assigned combined commit {tip}"),
                format!("Verified combined commit {tip}")
            ]
        );
    }
    let decision = |approved| Action::Release {
        task,
        candidate: ready.candidate(&ready.tasks[&task]).unwrap(),
        approved,
    };
    // Replaying an older decision must not invent evidence. For a pending
    // legacy release we can still reject, but cannot approve an unknown input.
    let mut legacy = Engine::default();
    let mut bad_tip_checked = false;
    for mut event in Engine::load(&paths).unwrap().journal.events {
        if matches!(event.change, Change::ReviewSubmitted(..)) {
            continue;
        }
        if let Change::Progress(_, p) = &mut event.change
            && let Some(r) = &mut p.reason
            && r.review_commit.take().is_some()
            && !bad_tip_checked
        {
            let mut wrong = event.clone();
            if let Change::Progress(_, progress) = &mut wrong.change {
                progress.reason.as_mut().unwrap().review_commit = Some("a".repeat(40));
            }
            assert!(legacy.state.apply(&wrong).is_err());
            bad_tip_checked = true;
        }
        // Preserve the original request IDs when constructing the older log.
        event.id = legacy.state.revision + 1;
        legacy.state.apply(&event).unwrap();
    }
    assert!(bad_tip_checked);
    let old = &legacy.state.tasks[&task];
    let digest = legacy.state.candidate(old).unwrap();
    assert_eq!(legacy.state.missing_reviews(old), [first, second]);
    assert!(
        legacy
            .decide_release(&paths, task, digest.clone(), true, runtime::now())
            .unwrap_err()
            .to_string()
            .contains("No recorded combined revision")
    );
    legacy
        .decide_release(&paths, task, digest, false, runtime::now())
        .unwrap();

    let path = combined.path.join("mandoor-simulation/one.md");
    fs::write(&path, "external edit").unwrap();
    git(&combined.path, &["add", "--", "mandoor-simulation/one.md"]);
    assert!(
        runtime::send(&paths, &decision(true))
            .unwrap()
            .error
            .unwrap()
            .contains("uncommitted changes")
    );
    ask(&paths, decision(false));
    let rejected = until(&paths, "kept worktree", |s| {
        s.tasks[&task].history_saved
            && matches!(
                s.tasks[&task].combined.as_ref().unwrap().place,
                Place::Kept(_)
            )
    });
    let record = rejected.tasks[&task].decision.as_ref().unwrap();
    assert!(!record.approved);
    assert_eq!(record.combined_commit.as_ref(), Some(tip));
    assert!(
        runtime::send(&paths, &decision(true))
            .unwrap()
            .error
            .unwrap()
            .contains("not waiting")
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "external edit");
    assert_eq!(
        git(&combined.path, &["show", ":mandoor-simulation/one.md"]),
        "external edit"
    );
    let saved = &rejected.tasks[&task];
    let summary = mandoor::history::save(
        &rejected,
        saved,
        &ask(&paths, Action::Timeline(task)).timeline.unwrap(),
        saved.history.as_ref().unwrap(),
    )
    .unwrap();
    let text = fs::read_to_string(summary).unwrap();
    let header: serde_json::Value =
        serde_saphyr::from_str(text.split("---").nth(1).unwrap()).unwrap();
    for (i, member) in header["workers"].as_array().unwrap().iter().enumerate() {
        if i == 0 {
            assert!(member.get("review_commit").is_none());
        } else {
            assert_eq!(member["review_commit"], tip.as_str());
            assert_eq!(member["review_verified"], true);
        }
    }
    assert!(!text.contains("check only the combined revision"));
    assert_eq!(checkout(&repo), before);
}

#[test]
fn a_checked_merge_survives_runtime_loss_and_late_consent() {
    // A marker outside the combined checkout counts real executions. The first
    // worker needs consent, so the second starts its merge before the first.
    let tools = tempfile::tempdir().unwrap();
    let check = format!(r#"{} wait "check & report" 0"#, check_program(tools.path()));
    let (_dir, repo, paths, mut process, project) = lab(&check);
    let before = checkout(&repo);
    let mut first = job("one", Scenario::Edit, &[]);
    first.scope = vec!["other".into()];
    let draft = Draft {
        project,
        description: "Restart during a merge check".into(),
        work: vec![first, job("two", Scenario::Edit, &[])],
        ..Default::default()
    };
    let review = ask(&paths, Action::Preview(draft));
    let task = ask(&paths, Action::LaunchReviewed(review.review_id.unwrap()))
        .saved
        .unwrap();
    let first = task * 100;
    let combined = tree(&paths, task, None);
    let calls = combined.path.parent().unwrap().join("calls");
    let count = || {
        fs::read_to_string(&calls)
            .unwrap_or_default()
            .lines()
            .count()
    };
    let waiting = until(&paths, "first check", |s| {
        s.workers[&first].needs_consent() && count() == 1
    });
    assert!(waiting.busy(project) && !waiting.idle());
    assert_eq!(waiting.usage(project), (0, 0));
    assert!(!waiting.matches(&waiting.tasks[&task], Status::Running));
    assert!(waiting.matches(&waiting.tasks[&task], Status::WaitingApproval));
    let mut moved = waiting.projects[&project].clone();
    moved.root = _dir.path().join("elsewhere");
    fs::create_dir(&moved.root).unwrap();
    assert!(
        runtime::send(&paths, &Action::Save(moved))
            .unwrap()
            .error
            .unwrap()
            .contains("active tasks")
    );
    ask(&paths, Action::AcceptChanges(first));
    for _ in 0..2 {
        drop(process);
        process = start(&paths);
        thread::sleep(Duration::from_millis(350));
        let state = ask(&paths, Action::Get).view.unwrap().state;
        assert_eq!(
            state.tasks[&task].combined.as_ref().unwrap().merging,
            Some(first + 1)
        );
        assert_eq!(count(), 1);
        assert_eq!(state.display_status(&state.workers[&first]), Status::Queued);
        assert_eq!(
            state.waiting_for_merge(&state.workers[&first]),
            Some(first + 1)
        );
        assert_eq!(
            state.display_status(&state.workers[&(first + 1)]),
            Status::Running
        );
        let mut replay = Engine::load(&paths).unwrap();
        let tip = state.tasks[&task].combined.as_ref().unwrap().tip.clone();
        assert!(
            replay
                .record(runtime::now(), Change::Combined(first, tip))
                .is_err()
        );
        assert_eq!(replay.state.revision, state.revision);
        assert!(state.matches(&state.tasks[&task], Status::Running));
        assert!(!state.matches(&state.tasks[&task], Status::WaitingApproval));
        assert_eq!(state.usage(project), (0, 0));
    }
    fs::write(calls.with_file_name("resume"), b"").unwrap();
    let state = until(&paths, "two checked merges", |s| s.idle());
    let record = &state.tasks[&task];
    assert!(state.matches(record, Status::Completed));
    assert_eq!(count(), 2);
    assert_eq!(record.combined.as_ref().unwrap().merging, None);
    let timeline = ask(&paths, Action::Timeline(task)).timeline.unwrap();
    use mandoor::timeline::Phase;
    let bar = timeline.bars.iter().find(|b| b.worker == first).unwrap();
    let tail: Vec<_> = bar.spans.iter().rev().take(2).map(|s| s.phase).collect();
    assert_eq!(tail, [Phase::Waiting, Phase::NeedsYou]);
    assert_eq!(bar.spans.last().unwrap().to, timeline.last_activity());
    assert!(timeline.last_activity().unwrap() > state.workers[&first].progress.since);
    assert!(
        timeline
            .bars
            .iter()
            .all(|b| b.spans.iter().all(|s| s.to.is_some()))
    );
    let finished = mandoor::timeline::summary(&state, record, &timeline, u64::MAX);
    assert!(finished.starts_with("Finished in "), "{}", finished);
    assert!(!finished.contains("Waiting"));
    let selections: Vec<_> = timeline
        .entries
        .iter()
        .filter(|e| e.text.contains("selected") && e.text.contains("for integration"))
        .collect();
    assert_eq!(
        selections
            .iter()
            .filter_map(|e| e.worker)
            .collect::<Vec<_>>(),
        [first + 1, first]
    );
    let wait = timeline
        .entries
        .iter()
        .find(|e| e.text.contains("queued for integration"))
        .unwrap();
    assert_eq!(wait.worker, Some(first));
    assert!(wait.text.contains(&format!("#{}", first + 1)));
    assert!(selections[0].event < wait.event && wait.event < selections[1].event);
    assert!(
        wait.reason
            .as_ref()
            .is_some_and(|why| why.source == Author::Rule)
    );
    assert!(selections.iter().all(|e| e.target.is_none()));
    let revisions: Vec<_> = timeline
        .entries
        .iter()
        .filter_map(|e| match &e.target {
            Some(mandoor::timeline::Target::Revision(commit)) => Some((e.worker.unwrap(), commit)),
            _ => None,
        })
        .collect();
    assert_eq!(revisions.len(), 2);
    assert_eq!(revisions[0].0, first + 1);
    assert_eq!(revisions[1].0, first);
    assert_ne!(revisions[0].1, revisions[1].1);
    assert_eq!(revisions[1].1, &record.combined.as_ref().unwrap().tip);
    assert!(!combined.path.exists());
    assert_eq!(checkout(&repo), before);
    // A stale request cannot invoke an old check or recreate a removed tree.
    assert!(mandoor::workspace::check_merge(&paths, task, first).is_err());
    assert_eq!(count(), 2);
    drop(process);
}

/// The command sees only the recorded base, and its folder is gone afterwards.
#[test]
fn a_check_on_the_base_leaves_nothing_behind() {
    let dir = tempfile::tempdir().unwrap();
    let repo = repository(dir.path());
    let base = git(&repo, &["rev-parse", "HEAD"]);
    let root = dir.path().canonicalize().unwrap();
    fs::write(repo.join("private.txt"), "not committed").unwrap();
    let before = checkout(&repo);
    let (path, branch) = (root.join("data/base"), "mandoor/9/base".to_owned());
    let place = worktree::Tree { path, branch };
    let run = |command: &str| {
        let (minute, never) = (Duration::from_secs(60), root.join("never"));
        worktree::check_base(&repo, &place, &base, command, minute, &never).unwrap()
    };
    let print = if cfg!(windows) { "cd" } else { "pwd" };
    let found = run(&format!(
        "git rev-parse HEAD&& {print}&& echo left> left.txt&& exit 4"
    ));
    assert_eq!((found.code, found.cut), (Some(4), false));
    let lines: Vec<_> = found.output.lines().map(str::trim).collect();
    assert_eq!(lines, [base.as_str(), "."]);
    let show = if cfg!(windows) { "type" } else { "cat" };
    assert!(!run(&format!("{show} private.txt")).passed());
    assert!(run("git rev-parse HEAD").passed());
    // A commit in it is never thrown away.
    let add = "git -c user.name=x -c user.email=x@example.invalid -c commit.gpgSign=false commit --no-verify --allow-empty -m kept";
    assert!(run(add).reason.contains("The check added commits"));
    assert!(place.path.exists());
    assert_eq!(checkout(&repo), before);
}

#[test]
fn a_failed_check_is_compared_with_the_base_once_per_request() {
    use mandoor::base_check::{Step, Verdict};
    let tools = tempfile::tempdir().unwrap();
    let check = format!(r#"{} wait "check & report" 7"#, check_program(tools.path()));
    let (_dir, repo, paths, process, project) = lab(&check);
    let before = checkout(&repo);
    let launch = |description: &str, work| {
        let review = ask(
            &paths,
            Action::Preview(Draft {
                project,
                description: description.into(),
                work,
                ..Default::default()
            }),
        );
        ask(&paths, Action::LaunchReviewed(review.review_id.unwrap()))
            .saved
            .unwrap()
    };
    let task = launch(
        "Compare a failed check",
        vec![
            job("one", Scenario::Edit, &[]),
            job("two", Scenario::Pause, &[]),
        ],
    );
    let worker = task * 100;
    let folder = tree(&paths, task, None).path.with_file_name("base");
    let (calls, resume) = (
        folder.with_file_name("calls"),
        folder.with_file_name("resume"),
    );
    let count = || fs::read_to_string(&calls).map_or(0, |text| text.lines().count());
    let checked = |s: &State| s.tasks[&task].combined.as_ref().unwrap().base_check.clone();
    let refused = || {
        let reply = runtime::send(&paths, &Action::CheckBase(task)).unwrap();
        reply.error.is_some()
    };
    until(&paths, "check running", |_| count() == 1);
    // Nothing failed yet, so there is nothing to compare.
    assert!(refused());
    fs::write(&resume, b"").unwrap();
    let state = until(&paths, "failed check", |s| {
        s.workers[&worker].failed_check.is_some()
    });
    assert_eq!(state.base_verdict(&state.workers[&worker]), None);
    assert_eq!(count(), 1, "Nothing runs before the user asks");

    // The runtime disappears while the command runs on the base.
    fs::remove_file(&resume).unwrap();
    ask(&paths, Action::CheckBase(task));
    assert!(refused());
    until(&paths, "check on the base", |_| count() == 2);
    assert_eq!(git(&folder, &["rev-parse", "HEAD"]), before[1]);
    drop(process);
    fs::write(&resume, b"").unwrap();
    let _process = start(&paths);
    let done = |n: usize| {
        until(&paths, "base result", |s| {
            checked(s).step == Step::Idle && checked(s).runs.len() == n
        })
    };
    let state = done(1);
    assert_eq!(count(), 2);
    assert_eq!(
        state.base_verdict(&state.workers[&worker]),
        Some(Verdict::Same)
    );
    assert!(!folder.exists());
    // The comparison never lets the merge through.
    assert!(!state.workers[&worker].workspace.as_ref().unwrap().merged);

    // Both ways to stop end the command instead of waiting for it.
    fs::remove_file(&resume).unwrap();
    for (run, stop) in [
        (2, Action::StopBaseCheck(task)),
        (3, Action::Kill { task, worker: None }),
    ] {
        ask(&paths, Action::CheckBase(task));
        until(&paths, "another run", |_| count() == run + 1);
        ask(&paths, stop);
        let state = done(run);
        assert!(
            checked(&state).runs[run - 1]
                .reason
                .contains("You stopped this check")
        );
        let verdict = state.base_verdict(&state.workers[&worker]).unwrap();
        assert_eq!(verdict.label(), "Inconclusive");
        assert!(!folder.exists());
    }
    until(&paths, "everything stopped", State::idle);
    assert_eq!(checkout(&repo), before);
}

#[test]
fn work_that_breaks_a_passing_base_is_named() {
    use mandoor::base_check::Verdict;
    let file = Path::new("mandoor-simulation").join("one.md");
    let check = if cfg!(windows) {
        format!("if exist {} exit 1", file.display())
    } else {
        format!("test ! -e {}", file.display())
    };
    let (_dir, repo, paths, _process, project) = lab(&check);
    let before = checkout(&repo);
    let review = ask(
        &paths,
        Action::Preview(Draft {
            project,
            description: "Break the base".into(),
            work: vec![job("one", Scenario::Edit, &[])],
            ..Default::default()
        }),
    );
    let launch = Action::LaunchReviewed(review.review_id.unwrap());
    let task = ask(&paths, launch).saved.unwrap();
    let worker = task * 100;
    until(&paths, "failed check", |s| {
        s.workers[&worker].failed_check.is_some()
    });
    let state = ask(&paths, Action::Get).view.unwrap().state;
    for commit in [
        &state.workers[&worker]
            .workspace
            .as_ref()
            .unwrap()
            .head
            .clone()
            .unwrap(),
        &state.workers[&worker]
            .failed_check
            .as_ref()
            .unwrap()
            .candidate,
    ] {
        let hits = state.search(&commit[..9]);
        assert_eq!((hits.len(), hits[0].attempts[0].0), (1, worker));
    }
    ask(&paths, Action::CheckBase(task));
    let state = until(&paths, "verdict", |s| {
        s.base_verdict(&s.workers[&worker]).is_some()
    });
    assert_eq!(
        state.base_verdict(&state.workers[&worker]),
        Some(Verdict::OnlyCandidate)
    );
    assert_eq!(checkout(&repo), before);
}

#[test]
fn a_failed_check_rolls_back_once_even_if_runtime_was_offline() {
    let tools = tempfile::tempdir().unwrap();
    let check = format!(r#"{} wait "check & report" 7"#, check_program(tools.path()));
    let (_dir, repo, paths, process, project) = lab(&check);
    let before = checkout(&repo);
    let review = ask(
        &paths,
        Action::Preview(Draft {
            project,
            description: "Reject a merge".into(),
            work: vec![job("one", Scenario::Edit, &[])],
            ..Default::default()
        }),
    );
    let task = ask(&paths, Action::LaunchReviewed(review.review_id.unwrap()))
        .saved
        .unwrap();
    let combined = tree(&paths, task, None);
    let calls = combined.path.parent().unwrap().join("calls");
    until(&paths, "check running", |_| calls.exists());
    drop(process);
    fs::write(calls.with_file_name("resume"), b"").unwrap();
    // Wait for the supervisor to finish, leaving the journal unacknowledged.
    mandoor::workspace::check_merge(&paths, task, task * 100).unwrap();
    let _process = start(&paths);
    let state = until(&paths, "recovered rejection", |s| {
        s.workers[&(task * 100)]
            .workspace
            .as_ref()
            .unwrap()
            .blocked
            .is_some()
    });
    let error = state.workers[&(task * 100)]
        .workspace
        .as_ref()
        .unwrap()
        .blocked
        .as_ref()
        .unwrap();
    assert!(error.contains("exit code 7"), "{error}");
    assert_eq!(git(&combined.path, &["rev-parse", "HEAD"]), before[1]);
    assert_eq!(fs::read_to_string(calls).unwrap().lines().count(), 1);
    assert_eq!(checkout(&repo), before);
}

#[test]
fn an_uncertain_check_does_not_replay_a_command() {
    let (_dir, repo, paths, _process, project) = lab("echo replayed > ../calls");
    let before = checkout(&repo);
    let review = ask(
        &paths,
        Action::Preview(Draft {
            project,
            description: "Interrupted supervisor".into(),
            work: vec![job("one", Scenario::Edit, &[])],
            ..Default::default()
        }),
    );
    // Model the private record left if the supervisor itself was killed.
    // A non-matching worker must not be allowed to bypass it either.
    let task = review.view.unwrap().state.revision + 1;
    let folder = paths.0.join("runtime/checks");
    fs::create_dir_all(&folder).unwrap();
    let receipt = folder.join(format!("{task}.json"));
    let interrupted =
        serde_json::json!({"worker": task*100+1, "fingerprint": vec![0;32], "outcome": null});
    mandoor::paths::write_json(&receipt, &interrupted).unwrap();
    let saved = ask(&paths, Action::LaunchReviewed(review.review_id.unwrap()))
        .saved
        .unwrap();
    assert_eq!(task, saved);
    let state = until(&paths, "check refused", |s| {
        s.workers[&(task * 100)]
            .workspace
            .as_ref()
            .is_some_and(|w| w.blocked.is_some())
    });
    let workspace = state.workers[&(task * 100)].workspace.as_ref().unwrap();
    assert!(
        workspace
            .blocked
            .as_deref()
            .unwrap()
            .contains("No automatic replay")
    );
    assert!(!workspace.merged);
    assert_eq!(
        mandoor::paths::read_json::<serde_json::Value>(&receipt).unwrap(),
        interrupted
    );
    let combined = tree(&paths, task, None);
    assert!(!combined.path.exists() && !combined.path.parent().unwrap().join("calls").exists());
    assert_eq!(checkout(&repo), before);
}

/// Exercise the same scheduler with Git writers, noisy workers and blocked
/// requests. One project must finish while the other remains at its limit.
#[test]
fn mixed_queues_and_parallel_writers_stay_isolated_across_projects() {
    use Scenario::*;
    let (dir, a, paths, process, web) = lab("git log -1");
    let other = dir.path().join("second project");
    fs::create_dir(&other).unwrap();
    let b = repository(&other);
    let api = ask(
        &paths,
        Action::Save(Project {
            name: "Second".into(),
            root: b.clone(),
            agent: Some(MOCK.into()),
            max_workers: Some(5),
            ..Default::default()
        }),
    )
    .saved
    .unwrap();
    let originals = [checkout(&a), checkout(&b)];
    let launch = |project| {
        let mut work = vec![
            job("check", Approval, &[]),
            job("check", Input, &[]),
            job("check", Multiple, &[]),
            job("one", Edit, &[]),
            job("two", Edit, &[]),
            job("check", Single, &[]),
            job("check", Confirmation, &[]),
            job("check", Approval, &[]),
            job("check", Clarification, &[]),
            job("check", Input, &[]),
            job("check", Flood, &[3, 4]),
            job("check", Edit, &[0, 3, 4]),
        ];
        for i in [3, 4, 11] {
            work[i].scope = vec![format!("mandoor-simulation/{}.md", work[i].assignment.role)];
        }
        let review = ask(
            &paths,
            Action::Preview(Draft {
                project,
                work,
                description: "Exercise independent queues".into(),
                ..Default::default()
            }),
        );
        let review = review
            .review_id
            .unwrap_or_else(|| panic!("{:?}", review.checks));
        ask(&paths, Action::LaunchReviewed(review)).saved.unwrap()
    };
    let x = launch(web);
    let y = launch(api);
    let pending = |s: &State, task: Id| {
        s.tasks[&task]
            .workers
            .iter()
            .filter_map(|id| {
                let w = &s.workers[id];
                let r = w.progress.request.as_ref()?;
                let answer = match r.kind {
                    Kind::Confirmation | Kind::Approval => Answer::Decision(true),
                    Kind::Text | Kind::Clarification => {
                        Answer::Text("private fixture reply".into())
                    }
                    Kind::Single | Kind::Multiple => Answer::Choice(vec!["Tests".into()]),
                    _ => panic!("Unexpected question"),
                };
                Some(Reply {
                    worker: w.id,
                    request: r.id,
                    session: w.session,
                    answer,
                })
            })
            .collect::<Vec<_>>()
    };
    let capacity = |s: &State| {
        assert!(s.usage(web).0 <= 4 && s.usage(api).0 <= 5);
        assert!(s.occupied() <= 9);
    };
    let before = until(
        &paths,
        "nine blocked sessions and four independent merges",
        |s| {
            capacity(s);
            [x, y]
                .iter()
                .all(|id| (3..=4).all(|i| s.workers[&(id * 100 + i)].done()))
                && pending(s, x).len() == 4
                && pending(s, y).len() == 5
        },
    );
    assert_eq!(before.occupied(), 9);
    for id in [x, y] {
        assert!(before.matches(&before.tasks[&id], Status::WaitingInput));
        assert!(before.matches(&before.tasks[&id], Status::WaitingApproval));
        assert!(before.workers[&(id * 100 + 11)].workspace.is_none());
    }
    drop(process);
    let _restarted = start(&paths);
    let keys = |s: &State, task| pending(s, task).iter().map(Reply::key).collect::<Vec<_>>();
    let restored = ask(&paths, Action::Get).view.unwrap().state;
    for id in [x, y] {
        assert_eq!(keys(&before, id), keys(&restored, id));
    }
    let mut wrong = pending(&restored, x).remove(0);
    wrong.request = pending(&restored, y)[0].request;
    assert!(
        runtime::send(&paths, &Action::Reply(wrong))
            .unwrap()
            .error
            .is_some()
    );
    for task in [y, x] {
        let mut delivered = 0;
        while delivered < 8 {
            let state = until(&paths, "next input batch", |s| {
                capacity(s);
                !pending(s, task).is_empty()
            });
            for reply in pending(&state, task).into_iter().rev() {
                let action = Action::Reply(reply);
                let after = ask(&paths, action.clone()).view.unwrap().state;
                capacity(&after);
                assert!(runtime::send(&paths, &action).unwrap().error.is_some());
                delivered += 1;
            }
        }
        assert_eq!(delivered, 8);
        let done = until(&paths, "dependent writer and flood", |s| {
            capacity(s);
            s.matches(&s.tasks[&task], Status::Completed)
        });
        if task == y {
            assert_eq!(keys(&before, x), keys(&done, x));
            assert_eq!(done.usage(web).0, 4);
        }
        let t = ask(&paths, Action::Timeline(task)).timeline.unwrap();
        assert_eq!(t.receipts.len(), 8);
        assert_eq!(
            t.receipts
                .values()
                .filter(|r| r.outcome == mandoor::timeline::Outcome::ApprovalConfirmed)
                .count(),
            2
        );
    }
    let state = until(&paths, "all worktrees cleaned", State::idle);
    assert_eq!(state.occupied(), 0);
    assert!(
        !fs::read_to_string(paths.state())
            .unwrap()
            .contains("private fixture reply")
    );
    for ((repo, task), original) in [(&a, x), (&b, y)].into_iter().zip(originals) {
        assert_eq!(checkout(repo), original);
        assert_eq!(branches(repo), format!("mandoor/{task}/combined\nwork"));
        for (index, name) in [(3, "one"), (4, "two"), (11, "check")] {
            let path = format!("mandoor/{task}/combined:mandoor-simulation/{name}.md");
            assert_eq!(
                git(repo, &["show", &path]),
                format!("- Task {task}, worker {}", task * 100 + index)
            );
        }
    }
}

#[test]
fn a_dirty_restart_invalidates_submitted_and_waiting_checks_until_fresh_attempts() {
    let (_dir, repo, paths, process, project) = lab("git log -1");
    let before = checkout(&repo);
    let mut check = job("check", Scenario::Input, &[0]);
    check.assignment.writes = mandoor::config::Policy::Deny;
    let mut downstream = job("check", Scenario::Flood, &[1, 2]);
    downstream.assignment.writes = mandoor::config::Policy::Deny;
    let review = ask(
        &paths,
        Action::Preview(Draft {
            project,
            description: "Check the exact commit".into(),
            work: vec![
                job("one", Scenario::Edit, &[]),
                check.clone(),
                check,
                downstream,
            ],
            release: true,
            ..Default::default()
        }),
    );
    let task = ask(&paths, Action::LaunchReviewed(review.review_id.unwrap()))
        .saved
        .unwrap();
    let [author, a, b, last, replacement_a, replacement_b] =
        [0, 1, 2, 3, 4, 5].map(|i| task * 100 + i);
    let pending = |id: Id, s: &State| {
        let w = &s.workers[&id];
        Reply {
            worker: id,
            session: w.session,
            request: w.progress.request.as_ref().unwrap().id,
            answer: Answer::Text("private response".into()),
        }
    };
    let waiting = until(&paths, "two pending checks", |s| {
        [a, b]
            .iter()
            .all(|id| s.workers[id].status() == Status::WaitingInput)
    });
    let combined = tree(&paths, task, None);
    let tip = &waiting.tasks[&task].combined.as_ref().unwrap().tip;
    drop(process);
    // Reproduce exactly the gap between a durable submission and verification,
    // without racing the runtime's background Git thread.
    let mut engine = Engine::load(&paths).unwrap();
    let at = runtime::now();
    engine.reply(&paths, pending(a, &waiting), at).unwrap();
    engine.commit(&paths, |e| e.tick(at + 2000)).unwrap();
    assert!(
        engine.state.workers[&a]
            .review
            .as_ref()
            .unwrap()
            .submitted
            .is_some()
    );
    assert!(!engine.state.workers[&a].done());
    assert!(
        engine
            .transition(a, at + 2001, Status::Completed, "unverified", None)
            .is_err()
    );
    drop(engine);
    let late = combined.path.join("outside.txt");
    fs::write(&late, "do not remove").unwrap();
    let _again = start(&paths);
    let failed = until(&paths, "stale checks stopped", |s| {
        [a, b]
            .iter()
            .all(|id| s.workers[id].status() == Status::Failed)
    });
    assert_eq!(failed.occupied(), 0);
    assert!(failed.workers[&author].done());
    assert!(failed.held(&failed.workers[&last]));
    let receipts = ask(&paths, Action::Timeline(task))
        .timeline
        .unwrap()
        .receipts;
    assert_eq!(
        receipts[&pending(b, &waiting).request].outcome,
        mandoor::timeline::Outcome::ReviewInvalidated
    );
    assert_eq!(
        receipts[&pending(a, &waiting).request].outcome,
        mandoor::timeline::Outcome::Reply(ReplyResult::Answered)
    );
    assert!(!failed.awaiting_release(&failed.tasks[&task]));
    assert!(
        runtime::send(&paths, &Action::Reply(pending(b, &waiting)))
            .unwrap()
            .error
            .is_some()
    );
    for id in [a, b] {
        let w = &failed.workers[&id];
        assert!(failed.can_retry(w));
        assert!(
            w.progress
                .message
                .contains(&format!("Check #{id} needs to run again"))
        );
        assert!(w.progress.request.is_none());
        assert_eq!(&w.review.as_ref().unwrap().commit, tip);
    }
    let stale = Action::Release {
        task,
        candidate: failed.candidate(&failed.tasks[&task]).unwrap(),
        approved: true,
    };
    assert_eq!(fs::read_to_string(&late).unwrap(), "do not remove");
    fs::remove_file(late).unwrap();
    assert!(runtime::send(&paths, &stale).unwrap().error.is_some());
    for id in [a, b] {
        ask(&paths, Action::Retry(id));
    }
    let fresh = until(&paths, "fresh checks", |s| {
        [replacement_a, replacement_b]
            .iter()
            .all(|id| s.workers[id].status() == Status::WaitingInput)
    });
    for id in [replacement_a, replacement_b] {
        assert_eq!(&fresh.workers[&id].review.as_ref().unwrap().commit, tip);
        ask(&paths, Action::Reply(pending(id, &fresh)));
    }
    let ready = until(&paths, "verified release", |s| {
        s.awaiting_release(&s.tasks[&task])
    });
    assert_eq!(&ready.workers[&last].review.as_ref().unwrap().commit, tip);
    assert_eq!(ready.workers[&last].after, [replacement_a, replacement_b]);
    assert!(runtime::send(&paths, &stale).unwrap().error.is_some());
    ask(
        &paths,
        Action::Release {
            task,
            candidate: ready.candidate(&ready.tasks[&task]).unwrap(),
            approved: true,
        },
    );
    let finished = until(&paths, "review cleanup", |s| s.idle());
    assert!(finished.tasks[&task].decision.as_ref().unwrap().approved);
    assert_eq!(checkout(&repo), before);
}

#[test]
fn another_agent_continues_from_the_last_verified_step() {
    let (_dir, repo, paths, mut process, project) = lab("git log -1");
    let before = checkout(&repo);
    let mut first = job("one", Scenario::Steps, &[]);
    first.assignment.agent = Some("alpha".into());
    first.scope = vec!["mandoor-simulation".into()];
    let draft = Draft {
        project,
        description: "Change files in steps".into(),
        attempt_limit: Some(2),
        work: vec![
            first,
            job("two", Scenario::Edit, &[0]),
            job("check", Scenario::Edit, &[]),
        ],
        ..Default::default()
    };
    let review = ask(&paths, Action::Preview(draft));
    let launched = ask(&paths, Action::LaunchReviewed(review.review_id.unwrap()));
    let task = launched.saved.unwrap();
    let id = |n: Id| task * 100 + n;
    let refuse = |action| {
        runtime::send(&paths, &action)
            .unwrap()
            .error
            .expect("must be refused")
    };
    let offer = |agent: &str| Action::OfferHandoff {
        worker: id(0),
        agent: agent.into(),
    };
    // Alpha commits one step and stops in the second. Other work goes on.
    let state = until(&paths, "the source stops", |s| {
        s.workers[&id(0)].status() == Status::Failed
            && s.workers[&id(2)]
                .workspace
                .as_ref()
                .is_some_and(|w| w.merged)
    });
    assert_eq!(state.workers[&id(1)].status(), Status::Queued);
    assert!(!state.can_hand_off(&state.workers[&id(2)]));
    assert!(refuse(offer("alpha")).contains("already had"));
    assert!(refuse(offer("nobody")).contains("Missing agent"));
    let given = ask(&paths, offer("beta")).handoff.unwrap();
    let point = &given.checkpoint;
    let source = tree(&paths, task, Some(id(0)));
    assert_eq!(point.agent, "alpha");
    assert_eq!(point.commit, git(&repo, &["rev-parse", &source.branch]));
    assert_eq!(point.steps, [worktree::STEPS[0]]);
    assert_eq!(point.files, ["mandoor-simulation/one-step-1.md"]);
    assert_eq!(point.left, ["mandoor-simulation/one-step-2.md"]);
    assert_eq!(point.next, worktree::STEPS[1]);
    assert!(point.claim.contains("quota"));
    assert!(point.brief().contains("not verified"));
    assert_eq!(given.config.agent, "beta");
    // The specialization and everything it builds on moves along.
    assert_eq!(given.config.parents, ["two"]);
    assert_eq!(given.config.context.matches("# one").count(), 1);
    // A file that changed after the review needs another look.
    fs::write(source.path.join("late.txt"), "late").unwrap();
    assert!(refuse(Action::HandOff(given.clone())).contains("changed"));
    // So does a project that now denies writes.
    let saved = state.projects[&project].clone();
    let locked = Project {
        writes: mandoor::config::Policy::Deny,
        ..saved.clone()
    };
    ask(&paths, Action::Save(locked));
    refuse(offer("beta"));
    ask(&paths, Action::Save(saved));
    let given = ask(&paths, offer("beta")).handoff.unwrap();
    assert_eq!(given.checkpoint.left.len(), 2);

    // The offer outlives a restart, and it can be accepted only once.
    drop(process);
    process = start(&paths);
    ask(&paths, Action::HandOff(given.clone()));
    refuse(Action::HandOff(given.clone()));
    drop(process);
    let _process = start(&paths);
    let blocked = ask(&paths, Action::Get).view.unwrap().state;
    assert_eq!(blocked.tasks[&task].attempts, 2);
    assert!(blocked.needs_attempt(&blocked.workers[&id(3)]));
    assert!(blocked.workers[&id(3)].workspace.is_none());
    assert!(!tree(&paths, task, Some(id(3))).path.exists());
    ask(&paths, Action::ApproveAttempt { task, limit: 2 });
    let checked = until(&paths, "the replacement is combined", |s| {
        s.workers[&id(3)].done()
    });
    assert_eq!(checked.tasks[&task].attempts, 3);
    assert!(checked.needs_attempt(&checked.workers[&id(1)]));
    ask(&paths, Action::ApproveAttempt { task, limit: 3 });
    let state = until(&paths, "the work is combined", |s| {
        s.matches(&s.tasks[&task], Status::Completed)
            && s.workers[&id(1)]
                .workspace
                .as_ref()
                .is_some_and(|w| w.place == Place::Removed)
    });
    assert_eq!(state.tasks[&task].workers.len(), 4);
    assert_eq!(state.tasks[&task].attempts, 4);
    let next = &state.workers[&id(3)];
    assert_eq!(state.workers[&id(0)].replaced_by, Some(id(3)));
    assert_eq!(next.config.agent, "beta");
    assert_ne!(next.session, state.workers[&id(0)].session);
    assert_eq!(next.checkpoint.as_ref(), Some(&given.checkpoint));
    assert_eq!(next.scope, ["mandoor-simulation"]);
    assert_eq!(state.workers[&id(1)].after, [id(3)]);
    // The first step was not repeated. All three count as its change.
    let done = next.workspace.as_ref().unwrap();
    assert_eq!(done.files.len(), 3);
    let range = format!("{}..{}", done.base, done.head.as_ref().unwrap());
    let log = git(&repo, &["log", "--reverse", "--format=%H %s", &range]);
    let log: Vec<_> = log.lines().collect();
    assert_eq!(log.len(), 3);
    assert!(log[0].starts_with(&given.checkpoint.commit));
    assert!(log[2].ends_with(worktree::STEPS[2]));
    // Edits that were left out are still there, also when asked to clean up.
    ask(&paths, Action::RemoveWorktree(id(0)));
    until(&paths, "the old worktree is kept", |s| {
        let place = &s.workers[&id(0)].workspace.as_ref().unwrap().place;
        matches!(place, Place::Kept(_))
    });
    assert!(source.path.join("late.txt").exists());
    let entries = ask(&paths, Action::Timeline(task)).timeline.unwrap();
    let text = serde_json::to_string(&entries).unwrap();
    assert!(text.contains("You moved the work from alpha to beta after 1 finished step(s)"));
    assert_eq!(checkout(&repo), before);
}

#[test]
fn a_kill_ends_a_running_check_and_undoes_its_merge_across_a_restart() {
    let tools = tempfile::tempdir().unwrap();
    let check = format!("{} hang", check_program(tools.path()));
    let (_dir, repo, paths, process, project) = lab(&check);
    let before = checkout(&repo);
    let launch = |work: Vec<Work>| {
        let draft = Draft {
            project,
            description: "Work to kill".into(),
            work,
            ..Default::default()
        };
        let review = ask(&paths, Action::Preview(draft));
        ask(&paths, Action::LaunchReviewed(review.review_id.unwrap()))
            .saved
            .unwrap()
    };
    let other = launch(vec![job("check", Scenario::Pause, &[])]);
    let mut outside = job("two", Scenario::Edit, &[]);
    outside.scope = vec!["elsewhere".into()];
    let task = launch(vec![
        job("one", Scenario::Edit, &[]),
        outside,
        job("check", Scenario::Approval, &[]),
        job("two", Scenario::Edit, &[0]),
    ]);
    let id = |n: Id| task * 100 + n;
    let combined = tree(&paths, task, None);
    let beside = |name: &str| combined.path.parent().unwrap().join(name);
    let running = until(&paths, "a running check and an open approval", |s| {
        beside("started").exists()
            && s.workers[&id(1)].needs_consent()
            && s.workers[&id(2)].progress.request.is_some()
    });
    let base = running.tasks[&task].combined.as_ref().unwrap().tip.clone();
    assert_ne!(git(&repo, &["rev-parse", &combined.branch]), base);
    let approval = Action::Reply(Reply {
        worker: id(2),
        session: id(2),
        request: running.workers[&id(2)]
            .progress
            .request
            .as_ref()
            .unwrap()
            .id,
        answer: Answer::Decision(true),
    });
    let refuse = |action| {
        let error = runtime::send(&paths, &action).unwrap().error;
        error.expect("must be refused")
    };

    // A file that the check changed is not Mandoor's to discard.
    let kept = combined.path.join("kept.txt");
    // The working copy can have CRLF even when the blob uses LF.
    let original = fs::read(&kept).unwrap();
    fs::write(&kept, "changed by the check").unwrap();
    // The runtime dies right after the kill is saved. The next one finishes it.
    let killed = ask(&paths, Action::Kill { task, worker: None });
    drop(process);
    let state = killed.view.unwrap().state;
    assert_eq!(state.workers[&id(0)].kill_label(), Some("Stopping"));
    assert_eq!(state.workers[&id(3)].kill_label(), Some("Killed"));
    let _process = start(&paths);
    refuse(approval);
    let state = until(&paths, "an unconfirmed kill", |s| {
        s.workers[&id(0)].kill_label() == Some("Kill not confirmed")
    });
    let record = &state.tasks[&task];
    assert_eq!(record.combined.as_ref().unwrap().merging, Some(id(0)));
    assert!(!state.matches(record, Status::Cancelled));
    assert!(state.workers[&id(0)].occupies_slot());
    fs::write(&kept, original).unwrap();
    assert!(git(&combined.path, &["status", "--porcelain"]).is_empty());
    ask(
        &paths,
        Action::Kill {
            task,
            worker: Some(id(0)),
        },
    );
    let state = until(&paths, "every stop is confirmed", |s| {
        (0..4).all(|n| s.workers[&id(n)].kill_label() == Some("Killed"))
    });
    // The command and its child are gone, and nothing of the merge remains.
    let lock = fs::File::open(beside("descendant.lock")).unwrap();
    lock.try_lock().expect("The check still runs");
    drop(lock);
    assert_eq!(git(&combined.path, &["rev-parse", "HEAD"]), base);
    assert!(git(&combined.path, &["status", "--porcelain"]).is_empty());
    let record = &state.tasks[&task];
    assert_eq!(record.combined.as_ref().unwrap().tip, base);
    assert_eq!(record.combined.as_ref().unwrap().merging, None);
    assert!(state.matches(record, Status::Cancelled) && !state.awaiting_release(record));
    assert!(state.unconfirmed.is_empty());
    // Files stay for inspection, and no path brings the result back.
    assert!(tree(&paths, task, Some(id(0))).path.is_dir());
    for action in [
        Action::Retry(id(0)),
        Action::AcceptChanges(id(1)),
        Action::Resume(id(2)),
        Action::OfferHandoff {
            worker: id(0),
            agent: "beta".into(),
        },
        Action::Kill { task, worker: None },
    ] {
        refuse(action);
    }
    // The other task never noticed.
    assert_eq!(state.workers[&(other * 100)].status(), Status::Running);
    fs::remove_file(beside("started")).unwrap();
    thread::sleep(Duration::from_millis(700));
    assert!(!beside("started").exists(), "A new check started");
    let timeline = ask(&paths, Action::Timeline(task)).timeline.unwrap();
    let text = serde_json::to_string(&timeline).unwrap();
    assert!(text.contains("You killed one #") && text.contains("has stopped"));
    assert_eq!(checkout(&repo), before);
}

#[test]
fn killed_work_restarts_from_the_combined_revision_with_a_correction() {
    let (_dir, repo, paths, process, project) = lab("git log -1");
    let mut waiting = job("two", Scenario::Approval, &[0]);
    waiting.assignment.instructions = "Original brief".into();
    let draft = Draft {
        project,
        description: "Work to correct".into(),
        work: vec![
            job("one", Scenario::Edit, &[]),
            waiting,
            job("check", Scenario::Edit, &[1]),
        ],
        ..Default::default()
    };
    let review = ask(&paths, Action::Preview(draft));
    let task = ask(&paths, Action::LaunchReviewed(review.review_id.unwrap()))
        .saved
        .unwrap();
    let id = |n: Id| task * 100 + n;
    let refuse = |action| {
        let error = runtime::send(&paths, &action).unwrap().error;
        error.expect("must be refused")
    };
    let offer = |correction: &str| Action::OfferRestart {
        task,
        worker: None,
        correction: correction.into(),
    };
    until(&paths, "an open approval", |s| {
        s.workers[&id(1)].progress.request.is_some()
    });
    assert!(refuse(offer("Too early")).contains("confirmed stop"));
    let reason = Action::KillReason {
        task,
        text: "Made things up".into(),
    };
    assert!(refuse(reason.clone()).contains("Nothing in this task was killed"));
    ask(&paths, Action::Kill { task, worker: None });
    let state = until(&paths, "a confirmed kill", |s| {
        [1, 2].iter().all(|n| s.can_restart(&s.workers[&id(*n)]))
    });
    let tip = state.tasks[&task].combined.as_ref().unwrap().tip.clone();
    assert_eq!(state.workers[&id(0)].status(), Status::Completed);
    ask(&paths, reason);
    assert!(refuse(offer("  ")).contains("differently"));
    let shown = ask(&paths, offer("Use the public API only"))
        .restart
        .unwrap();
    assert_eq!(shown.items.len(), 2, "Finished work is not repeated");
    let context = &shown.items[0].config.context;
    assert!(context.contains("Original brief"));
    assert!(context.contains("Correction: Use the public API only"));
    assert!(!context.contains("simulated file change"));
    // Settings that changed after the review need another look.
    let saved = state.projects[&project].clone();
    let edited = Project {
        context: "New context".into(),
        ..saved.clone()
    };
    ask(&paths, Action::Save(edited));
    assert!(refuse(Action::Restart(shown.clone())).contains("changed"));
    ask(&paths, Action::Save(saved));
    drop(process);
    let _process = start(&paths);
    ask(&paths, Action::Restart(shown.clone()));
    refuse(Action::Restart(shown));
    // The old approval is gone. The new attempt asks for its own.
    let state = until(&paths, "a new approval", |s| {
        s.workers
            .get(&id(3))
            .is_some_and(|w| w.progress.request.is_some())
    });
    let next = &state.workers[&id(3)];
    assert!(next.killed.is_none() && next.session != id(1));
    assert_eq!(state.workers[&id(1)].kill_label(), Some("Killed"));
    assert_eq!(state.workers[&id(4)].after, [id(3)]);
    ask(
        &paths,
        Action::Reply(Reply {
            worker: next.id,
            session: next.session,
            request: next.progress.request.as_ref().unwrap().id,
            answer: Answer::Decision(true),
        }),
    );
    let state = until(&paths, "the corrected result", |s| {
        s.matches(&s.tasks[&task], Status::Completed)
    });
    let last = state.workers[&id(4)].workspace.as_ref().unwrap();
    assert_eq!(last.base, tip);
    assert!(last.merged);
    let branch = tree(&paths, task, None).branch;
    let files = git(&repo, &["ls-tree", "-r", "--name-only", &branch]);
    assert!(files.contains("mandoor-simulation/one.md"));
    assert!(files.contains("mandoor-simulation/check.md"));
    let timeline = ask(&paths, Action::Timeline(task)).timeline.unwrap();
    let text = serde_json::to_string(&timeline).unwrap();
    assert!(text.contains("Made things up") && text.contains("Use the public API only"));
}

#[test]
fn killed_changes_are_shown_and_deleted_only_as_confirmed() {
    let (_dir, repo, paths, process, project) = lab("git log -1");
    let before = checkout(&repo);
    let mut outside = job("two", Scenario::Edit, &[]);
    outside.scope = vec!["elsewhere".into()];
    let draft = Draft {
        project,
        description: "Work to discard".into(),
        work: vec![job("one", Scenario::Edit, &[]), outside.clone(), outside],
        ..Default::default()
    };
    let review = ask(&paths, Action::Preview(draft));
    let task = ask(&paths, Action::LaunchReviewed(review.review_id.unwrap()))
        .saved
        .unwrap();
    let id = |n: Id| task * 100 + n;
    let refuse = |action| {
        let error = runtime::send(&paths, &action).unwrap().error;
        error.expect("must be refused")
    };
    let state = until(&paths, "finished edits", |s| {
        s.workers[&id(1)].needs_consent()
            && s.workers[&id(2)].needs_consent()
            && s.workers[&id(0)].workspace.as_ref().unwrap().merged
    });
    let tip = state.tasks[&task].combined.as_ref().unwrap().tip.clone();
    // Work that was not killed is never offered for deletion.
    assert!(refuse(Action::ViewChanges(task)).contains("left no files"));
    ask(
        &paths,
        Action::Kill {
            task,
            worker: Some(id(1)),
        },
    );
    until(&paths, "a confirmed kill", |s| {
        s.workers[&id(1)].kill_label() == Some("Killed")
    });
    let killed = tree(&paths, task, Some(id(1)));
    let extra = killed.path.join("draft note.txt");
    fs::write(&extra, "one").unwrap();
    let exclude = git(&killed.path, &["rev-parse", "--git-path", "info/exclude"]);
    fs::write(killed.path.join(exclude), "*.log\n").unwrap();
    fs::write(killed.path.join("run.log"), "log").unwrap();

    let view = || ask(&paths, Action::ViewChanges(task)).changes.unwrap();
    let shown = view();
    assert_eq!(shown.items.len(), 1);
    let item = &shown.items[0];
    assert_eq!((item.worker, &item.branch), (id(1), &killed.branch));
    assert_eq!(item.found.head, git(&repo, &["rev-parse", &killed.branch]));
    assert_eq!(item.found.steps.len(), 1);
    assert_eq!(item.found.files, ["mandoor-simulation/two.md"]);
    assert_eq!(item.found.left, ["draft note.txt"]);
    assert_eq!(item.found.ignored, ["run.log"]);
    // The same name with other content needs another look.
    fs::write(&extra, "other content").unwrap();
    assert!(refuse(Action::DiscardChanges(shown)).contains("files changed"));
    // A user's lock wins, and nothing is lost.
    let path = killed.path.to_str().unwrap();
    git(&repo, &["worktree", "lock", path]);
    ask(&paths, Action::DiscardChanges(view()));
    until(&paths, "a kept worktree", |s| {
        matches!(&s.workers[&id(1)].workspace.as_ref().unwrap().place,
            Place::Kept(why) if why.contains("locked"))
    });
    assert_eq!(fs::read_to_string(&extra).unwrap(), "other content");
    git(&repo, &["worktree", "unlock", path]);
    // The next runtime finishes what the user confirmed.
    ask(&paths, Action::DiscardChanges(view()));
    drop(process);
    let _process = start(&paths);
    let state = until(&paths, "deleted changes", |s| {
        s.workers[&id(1)].workspace.as_ref().unwrap().place == Place::Removed
    });
    assert!(!killed.path.exists());
    assert!(git(&repo, &["branch", "--list", &killed.branch]).is_empty());
    // Everything else is where it was.
    assert!(tree(&paths, task, Some(id(2))).path.is_dir());
    assert!(state.workers[&id(2)].needs_consent());
    let combined = tree(&paths, task, None);
    assert_eq!(git(&combined.path, &["rev-parse", "HEAD"]), tip);
    assert_eq!(checkout(&repo), before);
    refuse(Action::ViewChanges(task));
    assert!(state.can_restart(&state.workers[&id(1)]));
    let timeline = ask(&paths, Action::Timeline(task)).timeline.unwrap();
    let text = serde_json::to_string(&timeline).unwrap();
    assert!(text.contains("You discarded the changes of two #"));
}

#[test]
fn a_discard_rechecks_the_files_before_it_deletes_them() {
    let (_dir, repo, _paths, _process, _project) = lab("git log -1");
    let base = git(&repo, &["rev-parse", "HEAD"]);
    let killed = worktree::Tree {
        path: repo.parent().unwrap().join("killed"),
        branch: "mandoor/test/killed".into(),
    };
    worktree::create(&repo, &killed, &base).unwrap();
    let read = || worktree::contents(&repo, &killed, &base).unwrap().unwrap();
    let discard =
        |c: &worktree::Contents| worktree::discard(&repo, &killed, &base, &c.head, c.mark);
    let seen = read();
    fs::write(killed.path.join("late.txt"), "late").unwrap();
    assert!(discard(&seen).unwrap_err().to_string().contains("changed"));
    assert!(killed.path.join("late.txt").exists());
    let seen = read();
    git(&killed.path, &["add", "."]);
    git(
        &killed.path,
        &["commit", "--quiet", "--no-verify", "-m", "Late"],
    );
    assert!(discard(&seen).is_err() && killed.path.exists());
    discard(&read()).unwrap();
    assert!(!killed.path.exists());
    assert!(git(&repo, &["branch", "--list", &killed.branch]).is_empty());
}

#[test]
fn a_running_writer_outside_its_scope_warns_without_being_stopped() {
    let (_dir, _repo, paths, _process, project) = lab("git log -1");
    let scoped = |role: &str, scope: &str| {
        let mut work = job(role, Scenario::SlowEdit, &[]);
        work.scope = vec![scope.into()];
        work
    };
    let draft = Draft {
        project,
        description: "Stay in scope".into(),
        work: vec![
            scoped("one", "elsewhere"),
            scoped("two", "mandoor-simulation"),
            scoped("check", "src"),
        ],
        ..Default::default()
    };
    let review = ask(&paths, Action::Preview(draft));
    let task = ask(&paths, Action::LaunchReviewed(review.review_id.unwrap()))
        .saved
        .unwrap();
    let id = |n: Id| task * 100 + n;
    let state = until(&paths, "warnings while they run", |s| {
        [0, 2]
            .iter()
            .all(|n| !s.workers[&id(*n)].off_track.is_empty())
    });
    let w = &state.workers[&id(0)];
    assert_eq!(w.off_track, ["mandoor-simulation/one.md"]);
    assert_eq!(w.status(), Status::Running);
    assert!(w.workspace.as_ref().unwrap().head.is_none());
    // The user stops one of them. The other finishes and waits for consent.
    ask(
        &paths,
        Action::Kill {
            task,
            worker: Some(id(2)),
        },
    );
    let state = until(&paths, "the decision of the user", |s| {
        s.workers[&id(0)].needs_consent()
            && s.workers[&id(1)].workspace.as_ref().unwrap().merged
            && s.workers[&id(2)].kill_label() == Some("Killed")
    });
    assert!(state.workers[&id(1)].off_track.is_empty());
    assert!(!state.workers[&id(2)].workspace.as_ref().unwrap().merged);
    let timeline = ask(&paths, Action::Timeline(task)).timeline.unwrap();
    let text = serde_json::to_string(&timeline).unwrap();
    assert_eq!(text.matches("may be off track").count(), 2);
    assert!(text.contains("outside its write scope: mandoor-simulation/one.md"));
}

#[test]
fn a_pause_lets_the_running_edit_end_and_starts_nothing_new() {
    let (_dir, _repo, paths, _process, project) = lab("git log -1");
    let draft = Draft {
        project,
        description: "Pause between edits".into(),
        work: vec![
            job("one", Scenario::SlowEdit, &[]),
            job("two", Scenario::Edit, &[0]),
        ],
        ..Default::default()
    };
    let review = ask(&paths, Action::Preview(draft));
    let task = ask(&paths, Action::LaunchReviewed(review.review_id.unwrap()))
        .saved
        .unwrap();
    let (first, second) = (task * 100, task * 100 + 1);
    until(&paths, "a running edit", |s| {
        s.workers[&first].status() == Status::Running
    });
    // Let the edit begin. It takes four seconds.
    std::thread::sleep(std::time::Duration::from_millis(700));
    ask(&paths, Action::Pause { task, worker: None });
    std::thread::sleep(std::time::Duration::from_millis(900));
    let state = ask(&paths, Action::Get).view.unwrap().state;
    assert_eq!(state.workers[&first].hold_label(), Some("Pausing"));
    assert_eq!(state.workers[&second].hold_label(), Some("Paused"));
    until(&paths, "the end of the edit", |s| {
        let w = &s.workers[&first];
        w.hold.is_none() && w.workspace.as_ref().unwrap().merged
    });
    std::thread::sleep(std::time::Duration::from_millis(900));
    let state = ask(&paths, Action::Get).view.unwrap().state;
    let w = &state.workers[&second];
    assert!(w.status() == Status::Queued && w.workspace.is_none());
    ask(&paths, Action::Continue { task, worker: None });
    until(&paths, "the second edit", |s| {
        s.workers[&second]
            .workspace
            .as_ref()
            .is_some_and(|w| w.merged)
    });
}

#[test]
fn revised_pagination_contract_supersedes_only_dependent_checks_on_the_same_commit() {
    use mandoor::criteria::{Criterion, Progress};
    let (_dir, repo, paths, process, project) = lab("git log -1");
    let before = checkout(&repo);
    let mut config = ask(&paths, Action::Get).view.unwrap().state.projects[&project].clone();
    config.max_workers = Some(2);
    ask(&paths, Action::Save(config));
    let read = |role, scenario, after| {
        let mut w = job(role, scenario, &[after]);
        w.assignment.writes = mandoor::config::Policy::Deny;
        w
    };
    let result = |text: &str, owner| Criterion {
        output: None,
        text: text.into(),
        check: "Compare CSV rows and order IDs".into(),
        owner: Some(owner),
        verifier: Some(owner + 1),
    };
    let mut draft = Draft {
        project,
        description: "Flutter CSV export using Go pagination v1".into(),
        work: vec![
            job("one", Scenario::Edit, &[]),
            read("one", Scenario::Complete, 0),
            read("check", Scenario::Input, 1),
            read("two", Scenario::Complete, 2),
            read("check", Scenario::Complete, 3),
            read("one", Scenario::Complete, 4),
            read("check", Scenario::Complete, 5),
            // Formatting waits for the check, but doesn't consume pagination.
            read("two", Scenario::Complete, 2),
            read("check", Scenario::Complete, 7),
            read("check", Scenario::Complete, 1),
            // This check of the same author is ordered through formatting.
            // Its evidence depends on the author even without an output ID.
            read("check", Scenario::Complete, 7),
        ],
        criteria: vec![
            result("Pagination contract", 1),
            result("Flutter client", 3),
            result("CSV export", 5),
            result("Formatting", 7),
            Criterion {
                verifier: Some(9),
                output: Some(mandoor::criteria::Output {
                    id: "sorting".into(),
                    consumers: vec![3],
                }),
                ..result("Stable sorting", 1)
            },
            Criterion {
                verifier: Some(10),
                ..result("Examples in the contract", 1)
            },
        ],
        release: true,
        ..Default::default()
    };
    draft.work[3].after.push(9);
    draft.criteria[0].output = Some(mandoor::criteria::Output {
        id: "pagination".into(),
        consumers: vec![3],
    });
    let review = ask(&paths, Action::Preview(draft));
    let task = ask(&paths, Action::LaunchReviewed(review.review_id.unwrap()))
        .saved
        .unwrap();
    let id = |n: Id| task * 100 + n;
    let answer = |s: &State, version: &str| {
        let w = s.latest(id(2)).unwrap();
        Action::Reply(Reply {
            worker: w.id,
            session: w.session,
            request: w.progress.request.as_ref().unwrap().id,
            answer: Answer::Text(version.into()),
        })
    };
    let waiting = |s: &State| s.latest(id(2)).unwrap().status() == Status::WaitingInput;
    let ready = |s: &State| {
        let record = &s.tasks[&task];
        s.awaiting_release(record) && s.unverified_results(record).is_empty()
    };
    let v1 = answer(&until(&paths, "first version", waiting), "v1");
    ask(&paths, v1.clone());
    let old = until_with_timeout(
        &paths,
        "all six original findings",
        ready,
        Duration::from_secs(90),
    );
    let record = &old.tasks[&task];
    let check_inputs = |s: &State| {
        let consumer = s.latest(id(3)).unwrap();
        assert_eq!(
            consumer.inputs,
            [
                mandoor::criteria::Input {
                    id: "pagination".into(),
                    producer: s.latest(id(1)).unwrap().id,
                    verifier: s.latest(id(2)).unwrap().id
                },
                mandoor::criteria::Input {
                    id: "sorting".into(),
                    producer: s.latest(id(1)).unwrap().id,
                    verifier: s.latest(id(9)).unwrap().id,
                }
            ]
        );
        let unrelated = s.latest(id(7)).unwrap();
        assert!(unrelated.inputs.is_empty() && s.handoffs(unrelated).is_empty());
    };
    check_inputs(&old);
    let candidate = old.candidate(record).unwrap();
    let shown = ask(
        &paths,
        Action::OfferRevision {
            task,
            criterion: 0,
            correction: "Use cursor pagination v2".into(),
        },
    )
    .returning
    .unwrap();
    let impact = shown.revision.as_ref().unwrap();
    assert_eq!(impact.direct, [id(2), id(3), id(9), id(10)]);
    assert_eq!(impact.indirect, [id(4), id(5), id(6)]);
    assert_eq!(impact.results, [1, 2, 3, 5, 6]);
    assert_eq!(impact.candidate, candidate);
    assert_eq!(impact.next_owner, id(11));
    let mut altered = shown.clone();
    altered.revision.as_mut().unwrap().results.pop();
    assert!(
        runtime::send(&paths, &Action::Return(altered))
            .unwrap()
            .error
            .is_some()
    );
    assert!(ready(&ask(&paths, Action::Get).view.unwrap().state));
    ask(&paths, Action::Return(shown.clone()));
    until(&paths, "replacement check", waiting);
    drop(process);
    let _second = start(&paths);
    let mut current = until(&paths, "recovered check", waiting);
    // The other two checks of the new author can finish while pagination waits for input.
    let pending = current.unverified_results(&current.tasks[&task]);
    assert!(pending.starts_with(&[1, 2, 3]) && !pending.contains(&4));
    let review = current.session_summary(&current.tasks[&task]);
    assert_eq!(review.required, 6);
    assert_eq!(review.passed + pending.len(), 6);
    assert!(
        review.results[..pending.len()]
            .iter()
            .all(|(n, status)| pending.contains(&(n + 1)) && *status != Progress::Passed)
    );
    assert!(
        review
            .remaining
            .iter()
            .any(|w| w.status == Status::WaitingInput)
    );
    assert!(
        current
            .latest(id(1))
            .unwrap()
            .config
            .context
            .contains("cursor pagination v2")
    );
    assert_eq!(current.progress(&current.tasks[&task], 3), Progress::Passed);
    assert_eq!(current.latest(id(3)).unwrap().status(), Status::Queued);
    assert!(runtime::send(&paths, &v1).unwrap().error.is_some());
    assert!(
        runtime::send(&paths, &Action::Return(shown))
            .unwrap()
            .error
            .is_some()
    );
    let late = Event {
        id: current.revision + 1,
        at: runtime::now(),
        integration: None,
        change: Change::Verdict(task, old.verdict(record, 2).unwrap().clone()),
    };
    assert!(current.apply(&late).is_err());
    ask(&paths, answer(&current, "v2"));
    let fresh = until_with_timeout(
        &paths,
        "dependent checks repeated",
        ready,
        Duration::from_secs(90),
    );
    check_inputs(&fresh);
    let updated = &fresh.tasks[&task];
    assert_eq!(updated.combined, record.combined);
    assert_eq!(fresh.verdict(updated, 3), old.verdict(record, 3));
    let review = fresh.session_summary(updated);
    assert_eq!(review.passed, 6);
    assert!(review.remaining.is_empty());
    assert!(fresh.awaiting_release(updated));
    assert_eq!(updated.workers.len(), 19);
    for n in [0, 1, 2, 4, 5] {
        let now = fresh.verdict(updated, n).unwrap();
        let previous = old.verdict(record, n).unwrap();
        assert_ne!(now.owner, previous.owner);
        assert_ne!(now.worker, previous.worker);
        assert_eq!(now.revision, previous.revision);
    }
    let approve = |candidate| Action::Release {
        task,
        candidate,
        approved: true,
    };
    assert!(
        runtime::send(&paths, &approve(candidate))
            .unwrap()
            .error
            .is_some()
    );
    ask(&paths, approve(fresh.candidate(updated).unwrap()));
    assert_eq!(checkout(&repo), before);
}

#[test]
fn changed_contract_requires_a_new_check_before_release() {
    use mandoor::criteria::{Criterion, Progress};

    let (_dir, repo, paths, process, project) = lab("git log -1");
    let before = checkout(&repo);
    let check = |after: &[usize]| {
        let mut item = job("check", Scenario::Complete, after);
        item.assignment.writes = mandoor::config::Policy::Deny;
        item
    };
    // Two consecutive edits by the same role change the same simulated
    // contract. The final general review cannot replace the API check.
    let draft = Draft {
        project,
        description: "Revise the orders API contract after testing v1".into(),
        work: vec![
            job("one", Scenario::Edit, &[]),
            check(&[0]),
            job("one", Scenario::Edit, &[1]),
            check(&[2]),
        ],
        criteria: vec![Criterion {
            output: None,
            text: "Orders response matches the contract".into(),
            check: "Verify the returned order IDs".into(),
            owner: Some(0),
            verifier: Some(1),
        }],
        release: true,
        ..Default::default()
    };
    let preview = ask(&paths, Action::Preview(draft));
    let task = ask(&paths, Action::LaunchReviewed(preview.review_id.unwrap()))
        .saved
        .unwrap();
    let [author, tester, editor, final_check] = [0, 1, 2, 3].map(|id| task * 100 + id);
    let ready = |s: &State| s.awaiting_release(&s.tasks[&task]);
    let old = until(&paths, "updated contract awaiting approval", ready);
    let record = &old.tasks[&task];
    let original = &old.workers[&tester].review.as_ref().unwrap().commit;
    let tip = &record.combined.as_ref().unwrap().tip;
    assert_ne!(original, tip);
    assert_eq!(
        git(&repo, &["diff", "--name-only", original, tip]),
        "mandoor-simulation/one.md"
    );
    assert_eq!(
        &old.workers[&final_check].review.as_ref().unwrap().commit,
        tip
    );
    assert_eq!(old.progress(record, 0), Progress::Outdated);
    let approve = |candidate| Action::Release {
        task,
        candidate,
        approved: true,
    };
    let stale = approve(old.candidate(record).unwrap());
    drop(process);
    let _second = start(&paths);
    let restored = ask(&paths, Action::Get).view.unwrap().state;
    assert_eq!(restored.unverified_results(&restored.tasks[&task]), [1]);
    assert!(
        runtime::send(&paths, &stale)
            .unwrap()
            .error
            .unwrap()
            .contains("current independent check")
    );
    assert!(restored.can_recheck(&restored.workers[&tester]));
    for id in [author, editor, final_check] {
        assert!(!restored.can_recheck(&restored.workers[&id]));
    }
    ask(&paths, Action::Retry(tester));
    assert!(
        runtime::send(&paths, &Action::Retry(tester))
            .unwrap()
            .error
            .is_some()
    );
    let fresh = until(&paths, "fresh verification", |s| {
        ready(s) && s.progress(&s.tasks[&task], 0) == Progress::Passed
    });
    let record = &fresh.tasks[&task];
    assert_eq!(record.workers.len(), 5);
    let latest = fresh.latest(tester).unwrap();
    assert!(!fresh.can_recheck(latest));
    assert_eq!(fresh.verdict(record, 0).unwrap().worker, latest.id);
    assert_eq!(
        fresh.verdict(record, 0).unwrap().revision.as_ref(),
        Some(tip)
    );
    assert!(fresh.unverified_results(record).is_empty());
    assert!(runtime::send(&paths, &stale).unwrap().error.is_some());
    ask(&paths, approve(fresh.candidate(record).unwrap()));
    assert_eq!(checkout(&repo), before);
}

/// Start work at level 4 in a project that allows it.
fn autonomous(paths: &Paths, project: Id, work: Vec<Work>) -> Id {
    use mandoor::autonomy::Level;
    let state = until(paths, "the project", |s| s.projects.contains_key(&project));
    let mut saved = state.projects[&project].clone();
    saved.autonomy = Some(Level::Autonomous);
    ask(paths, Action::Save(saved));
    let draft = Draft {
        project,
        description: "Correct failed checks".into(),
        work,
        attempt_limit: Some(8),
        autonomy: Some(Level::Autonomous),
        ..Default::default()
    };
    let review = ask(paths, Action::Preview(draft)).review_id.unwrap();
    ask(paths, Action::LaunchReviewed(review)).saved.unwrap()
}

#[test]
fn a_failed_check_is_corrected_without_the_user_at_level_4() {
    let check = if cfg!(windows) {
        r"mkdir ..\once 2>nul && exit 3 || exit 0"
    } else {
        "mkdir ../once 2>/dev/null && exit 3 || exit 0"
    };
    let (_dir, _repo, paths, _process, project) = lab(check);
    let task = autonomous(&paths, project, vec![job("one", Scenario::Edit, &[])]);
    let state = until(&paths, "the corrected work", |s| {
        s.matches(&s.tasks[&task], Status::Completed)
    });
    let second = &state.workers[&(task * 100 + 1)];
    assert_eq!(state.workers[&(task * 100)].replaced_by, Some(second.id));
    assert_eq!(second.delegated.as_ref().unwrap().source, Author::Rule);
    assert!(second.config.context.contains("## Failed check"));
    assert_eq!(state.tasks[&task].attempts, 2);
}

#[test]
fn two_equal_failures_pause_the_correction_and_nothing_else() {
    let file = Path::new("mandoor-simulation").join("one.md");
    let check = if cfg!(windows) {
        format!("if exist {} exit 1", file.display())
    } else {
        format!("test ! -e {}", file.display())
    };
    let (_dir, _repo, paths, process, project) = lab(&check);
    let work = ["one", "two"].map(|role| job(role, Scenario::Edit, &[]));
    let task = autonomous(&paths, project, work.into());
    let held = |s: &State| {
        let mut all = s.tasks[&task].workers.iter().map(|id| &s.workers[id]);
        all.find(|w| s.repeated_failure(w).is_some()).map(|w| w.id)
    };
    let state = until(&paths, "two equal failures", |s| held(s).is_some());
    let paused = &state.workers[&held(&state).unwrap()];
    let [before, last] = state.repeated_failure(paused).unwrap();
    assert_eq!(before.replaced_by, Some(last.id));
    assert_eq!(state.display_status(paused), Status::WaitingInput);
    assert_eq!(paused.config.context.matches("## Failed check").count(), 1);
    // Another agent is no way around the pause.
    for w in [paused, last] {
        assert!(!state.can_hand_off(w));
        let offer = Action::OfferHandoff {
            worker: w.id,
            agent: "beta".into(),
        };
        assert!(runtime::send(&paths, &offer).unwrap().error.is_some());
    }
    // The other item does not wait for this decision.
    until(&paths, "the unrelated work", |s| {
        s.workers[&(task * 100 + 1)].done()
    });

    // A restart keeps the pause and the remaining attempts.
    let used = state.tasks[&task].attempts;
    drop(process);
    let _second = start(&paths);
    let state = until(&paths, "the restarted runtime", |s| {
        s.tasks.contains_key(&task)
    });
    assert_eq!(
        (held(&state), state.tasks[&task].attempts),
        (Some(paused.id), used)
    );

    // The user can go on. The next equal failure pauses it again.
    let worker = Some(paused.id);
    ask(&paths, Action::Continue { task, worker });
    let state = until(&paths, "the third equal failure", |s| {
        held(s).is_some_and(|id| Some(id) != worker)
    });
    // The other item may have changed the revision. A failure on a new one
    // counts again from the start.
    let attempts = state.tasks[&task].attempts;
    assert!(
        (used + 1..=used + 2).contains(&attempts),
        "{used} {attempts}"
    );
    let id = held(&state).unwrap();
    let session = state.workers[&id].session;
    ask(
        &paths,
        Action::CancelWorker {
            worker: id,
            session,
        },
    );
    let state = until(&paths, "the cancelled item", |s| {
        s.workers[&id].status() == Status::Cancelled
    });
    assert_eq!(held(&state), None);
}

#[test]
fn a_rejection_by_a_reviewer_never_starts_a_correction_at_level_4() {
    use mandoor::{
        autonomy::Level,
        criteria::{Criterion, Progress},
    };
    let (_dir, _repo, paths, process, project) = lab("git log -1");
    let first = autonomous(&paths, project, vec![job("one", Scenario::Edit, &[])]);
    until(&paths, "the work without a reviewer", |s| {
        s.matches(&s.tasks[&first], Status::Completed)
    });
    let mut reviewer = job("check", Scenario::Fail, &[0]);
    reviewer.assignment.instructions = "Look only".into();
    let draft = Draft {
        project,
        description: "Export orders".into(),
        work: vec![job("one", Scenario::Edit, &[]), reviewer],
        criteria: vec![Criterion {
            output: None,
            text: "All orders".into(),
            check: "Compare 25 order IDs".into(),
            owner: Some(0),
            verifier: Some(1),
        }],
        attempt_limit: Some(8),
        autonomy: Some(Level::Autonomous),
        ..Default::default()
    };
    let review = ask(&paths, Action::Preview(draft)).review_id.unwrap();
    let task = ask(&paths, Action::LaunchReviewed(review)).saved.unwrap();
    let rejected = |s: &State| s.progress(&s.tasks[&task], 0) == Progress::Rejected;
    until(&paths, "the rejection", rejected);
    // Neither time nor a restart turns the finding into another attempt.
    thread::sleep(Duration::from_secs(2));
    drop(process);
    let _second = start(&paths);
    until(&paths, "the restarted runtime", |s| {
        s.tasks.contains_key(&task)
    });
    thread::sleep(Duration::from_secs(2));
    let state = ask(&paths, Action::Get).view.unwrap().state;
    assert!(rejected(&state));
    let record = &state.tasks[&task];
    assert_eq!((record.attempts, record.workers.len()), (2, 2));
    assert!((record.workers.iter()).all(|id| state.workers[id].replaced_by.is_none()));
}

#[test]
fn a_planned_input_needs_earlier_work_that_creates_it() {
    let (_dir, repo, paths, _process, project) = lab("git log -1");
    let made = "mandoor-simulation/one.md";
    let draft = |file: &str, scope: &str, after: &[usize]| {
        let mut first = job("one", Scenario::Edit, &[]);
        first.scope = vec![scope.into()];
        let mut second = job("two", Scenario::Edit, after);
        second.assignment.planned = vec![file.into()];
        Draft {
            project,
            description: "Write a contract, then use it".into(),
            work: vec![first, second],
            ..Default::default()
        }
    };
    let failure = |draft: Draft| {
        let reply = mandoor::runtime::send(&paths, &Action::Preview(draft)).unwrap();
        let checks = reply.checks;
        let failed = (checks.iter()).filter(|c| c.outcome == mandoor::preflight::Outcome::Failed);
        failed
            .map(|c| format!("{} {}\n", c.name, c.reason))
            .collect::<String>()
    };
    // No order, another scope and a path outside the project are all refused.
    assert!(failure(draft(made, "mandoor-simulation", &[])).contains("Item 2 needs"));
    assert!(failure(draft(made, "docs", &[0])).contains("Item 2 needs"));
    assert!(failure(draft("../api.md", "docs", &[0])).contains("Planned inputs of item 2"));
    // A reference to the missing file points to the planned input.
    let mut wrong = draft(made, "mandoor-simulation", &[0]);
    let files = std::mem::take(&mut wrong.work[1].assignment.planned);
    wrong.work[1].assignment.references = files.iter().map(Into::into).collect();
    assert!(failure(wrong).contains("name it as a planned input"));

    let launch = |draft: Draft| {
        let review = ask(&paths, Action::Preview(draft));
        ask(&paths, Action::LaunchReviewed(review.review_id.unwrap()))
            .saved
            .unwrap()
    };
    let task = launch(draft(made, "mandoor-simulation", &[0]));
    let state = until(&paths, "both items", |s| {
        s.tasks[&task].workers.iter().all(|id| s.workers[id].done())
    });
    let used = &state.workers[&(task * 100 + 1)];
    assert!(used.config.context.contains(made));
    assert!(!repo.join(made).exists());

    // The first item finishes without the promised file, so the second waits.
    let task = launch(draft(
        "mandoor-simulation/api.md",
        "mandoor-simulation",
        &[0],
    ));
    let state = until(&paths, "the missing input", |s| {
        let reason = &s.workers[&(task * 100 + 1)].progress.reason;
        reason
            .as_ref()
            .is_some_and(|r| r.text.contains("without creating"))
    });
    let waiting = &state.workers[&(task * 100 + 1)];
    assert_eq!(waiting.status(), Status::Queued);
    assert_eq!(
        state.missing_input(waiting),
        Some("mandoor-simulation/api.md")
    );
}

#[test]
fn a_rejected_result_returns_to_its_owner_and_old_evidence_expires() {
    use mandoor::criteria::{Criterion, Progress};

    let (_dir, repo, paths, process, project) = lab("git log -1");
    // The fixture has edits of the user that must stay as they are.
    let before = checkout(&repo);
    let criterion = |text: &str, owner| Criterion {
        output: None,
        text: text.into(),
        check: "Compare 25 order IDs".into(),
        owner: Some(owner),
        verifier: Some(2),
    };
    let mut failing = job("check", Scenario::Fail, &[0, 1]);
    failing.assignment.instructions = "Look only".into();
    let draft = Draft {
        project,
        description: "Export filtered orders".into(),
        work: vec![
            job("one", Scenario::Edit, &[]),
            job("two", Scenario::Edit, &[]),
            failing,
        ],
        criteria: vec![criterion("All orders", 0), criterion("A button", 1)],
        ..Default::default()
    };
    let review = ask(&paths, Action::Preview(draft));
    let task = ask(&paths, Action::LaunchReviewed(review.review_id.unwrap()))
        .saved
        .unwrap();
    let (api, page, tester) = (task * 100, task * 100 + 1, task * 100 + 2);
    let at = |s: &State, n: usize| s.progress(&s.tasks[&task], n);
    let first = until(&paths, "the rejection", |s| at(s, 0) == Progress::Rejected);
    let found = first.verdict(&first.tasks[&task], 0).unwrap();
    assert_eq!((found.owner, found.worker), (api, tester));
    let old = first.tasks[&task].combined.as_ref().unwrap().tip.clone();
    assert_eq!(found.revision.as_ref(), Some(&old));
    assert!(first.workers[&page].workspace.as_ref().unwrap().merged);

    // The offer names only the owner and the worker that used its result.
    let offer = |text: &str| Action::OfferReturn {
        task,
        criterion: 0,
        correction: text.into(),
    };
    let refused = |action: Action| {
        mandoor::runtime::send(&paths, &action)
            .unwrap()
            .error
            .unwrap()
    };
    assert!(refused(offer(" ")).contains("Write what to do"));
    let shown = ask(&paths, offer("Read every page")).returning.unwrap();
    let ids: Vec<_> = shown.items.iter().map(|item| item.worker).collect();
    assert_eq!(ids, [api, tester]);
    assert!(shown.items[0].config.context.contains("Read every page"));
    assert!(!shown.items[1].config.context.contains("Read every page"));
    let mut changed = shown.clone();
    changed.items.pop();
    assert!(refused(Action::Return(changed)).contains("Review the return again"));
    ask(&paths, Action::Return(shown.clone()));
    assert!(
        mandoor::runtime::send(&paths, &Action::Return(shown))
            .unwrap()
            .error
            .is_some()
    );
    drop(process);
    let _again = start(&paths);

    let last = until(&paths, "the corrected result", |s| {
        let (api, tester) = (s.latest(api).unwrap(), s.latest(tester).unwrap());
        // Nobody may pass on the evidence of the earlier attempt.
        assert!(at(s, 0) != Progress::Passed || (api.done() && tester.done()));
        at(s, 0) == Progress::Passed && at(s, 1) == Progress::Passed
    });
    let record = &last.tasks[&task];
    assert_eq!(record.workers.len(), 5, "One correction and one new check");
    let now = last.verdict(record, 0).unwrap();
    assert_ne!(now.revision.as_ref(), Some(&old));
    assert_eq!(now.owner, last.workers[&api].replaced_by.unwrap());
    assert!(last.workers[&page].replaced_by.is_none());
    assert_eq!(record.verdicts.iter().filter(|v| !v.passed).count(), 2);
    assert!(refused(offer("Again")).contains("not rejected"));
    // The result names its revision, and its command really opens it.
    let branch = tree(&paths, task, None).branch;
    let rejected = first.outcome(&first.tasks[&task], &branch).unwrap();
    let line = |found: &mandoor::outcomes::Outcome, label: &str| {
        let lines = found.lines.iter().find(|(name, _)| *name == label);
        lines.unwrap_or_else(|| panic!("{label}")).1.clone()
    };
    assert!(line(&rejected, "Not verified").contains("Rejected"));
    let ended = last.outcome(record, &branch).unwrap();
    assert!(line(&ended, "Outcome").starts_with("2 of 2"));
    assert!(line(&ended, "Where it is").contains(&branch));
    assert!(ended.lines.iter().any(|(name, _)| *name == "Simulated"));
    let run = |label: &str| {
        let found = ended.commands.iter().find(|(name, _)| *name == label);
        found.unwrap_or_else(|| panic!("{label}")).1.clone()
    };
    let command = run("Try it");
    // The hooks of this repository fail on purpose.
    let mut args = vec!["-c", "core.hooksPath=/dev/null"];
    args.extend(command.split(' ').skip(1));
    git(&repo, &args);
    let opened = repo.parent().unwrap().join(format!("mandoor-{task}"));
    assert!(opened.join("mandoor-simulation").is_dir());
    // Keep and undo work on any branch. Here they run on the old base.
    let quiet = |command: &str| {
        let mut args = vec!["-c", "core.hooksPath=/dev/null"];
        args.extend(command.split(' ').skip(1));
        git(&opened, &args);
    };
    let base = &record.combined.as_ref().unwrap().repository.base;
    quiet(&format!("git checkout -q --detach {base}"));
    assert!(!opened.join("mandoor-simulation").exists());
    quiet(&run("Keep it"));
    assert!(opened.join("mandoor-simulation").is_dir());
    quiet(&run("Undo the merge"));
    assert_eq!(&git(&opened, &["rev-parse", "HEAD"]), base);
    git(&repo, &["worktree", "remove", opened.to_str().unwrap()]);
    // The user's own checkout never changed.
    assert_eq!(checkout(&repo), before);
    let timeline = ask(&paths, Action::Timeline(task)).timeline.unwrap();
    let text = serde_json::to_string(&timeline).unwrap();
    assert!(text.contains("rejected result 1") && text.contains("found result 1 to be met"));
    assert!(text.contains("You returned it for correction"));
    // The records keep the failed first checks apart from the final result.
    let found = ask(&paths, Action::Performance(Some(project))).performance;
    let sum = |f: fn(&mandoor::performance::Record) -> usize| -> usize {
        found.iter().map(|(_, record)| f(record)).sum()
    };
    assert_eq!((sum(|r| r.attempts), sum(|r| r.replaced)), (5, 2));
    assert_eq!(
        (sum(|r| r.first_checks.0), sum(|r| r.first_checks.1)),
        (0, 2)
    );
    assert_eq!((sum(|r| r.verified.0), sum(|r| r.verified.1)), (2, 2));
    assert!(
        found
            .iter()
            .all(|(setup, r)| setup.simulated && r.working > 0)
    );
    let other = ask(&paths, Action::Performance(Some(project + 1))).performance;
    assert!(other.is_empty());

    // The draft of a note names the results. Only saving links the commit.
    use mandoor::memory::{self, Kind, Note};
    let note = memory::draft(&last, record).unwrap();
    assert_eq!((note.kind, note.task), (Kind::Outcome, Some(task)));
    assert!(
        note.text
            .starts_with("Export filtered orders\nEvery result passed")
    );
    assert!(note.text.contains("All orders") && note.text.contains("A button"));
    assert!(ask(&paths, Action::Memory(project)).memory.is_empty());
    let tip = Some(record.combined.as_ref().unwrap().tip.clone());
    let saved = ask(&paths, Action::Remember(project, note.clone()));
    assert_eq!(saved.memory[0].entry.revision, tip);
    // A correction keeps the commit, and a note without a task has none.
    let again = Note {
        id: saved.saved,
        text: "Exports pass".into(),
        ..note
    };
    let saved = ask(&paths, Action::Remember(project, again));
    assert_eq!(saved.memory[0].entry.revision, tip);
    let plain = Note {
        text: "Use euros".into(),
        ..Default::default()
    };
    let saved = ask(&paths, Action::Remember(project, plain));
    assert_eq!(saved.memory[0].entry.revision, None);
    assert!(memory::draft(&first, &first.tasks[&task]).is_none_or(|n| n.kind == Kind::Question));
}

#[test]
fn paused_work_resumes_only_in_an_unchanged_worktree() {
    let (_dir, repo, paths, process, project) = lab("git log -1");
    let before = checkout(&repo);
    let draft = Draft {
        project,
        description: "Pause before the edit".into(),
        work: vec![
            job("one", Scenario::SlowEdit, &[]),
            job("two", Scenario::Edit, &[0]),
        ],
        ..Default::default()
    };
    let review = ask(&paths, Action::Preview(draft));
    let task = ask(&paths, Action::LaunchReviewed(review.review_id.unwrap()))
        .saved
        .unwrap();
    let second = task * 100 + 1;
    // The edit waits for this update, so the pause comes before it.
    let update = mandoor::steer::Draft {
        task,
        workers: vec![second],
        text: "Keep the old name".into(),
        ..Default::default()
    };
    let shown = ask(&paths, Action::ReviewUpdate(update)).update.unwrap();
    ask(&paths, Action::SendUpdate(shown));
    until(&paths, "a worker that waits for its update", |s| {
        let w = &s.workers[&second];
        w.status() == Status::Running && s.awaits_update(w)
    });
    let worker = Some(second);
    ask(&paths, Action::Pause { task, worker });
    let paused = until(&paths, "the pause", |s| {
        s.workers[&second].hold_label() == Some("Paused")
    });
    let workspace = paused.workers[&second].workspace.as_ref().unwrap();
    assert!(workspace.head.is_none());
    drop(process);
    let _again = start(&paths);

    let path = paths.0.join(format!("worktrees/{task}/{second}"));
    let resume = || runtime::send(&paths, &Action::Continue { task, worker }).unwrap();
    let refused = || {
        let error = resume().error.unwrap();
        assert!(error.contains("cannot resume"), "{error}");
        let state = ask(&paths, Action::Get).view.unwrap().state;
        assert_eq!(state.workers[&second].hold_label(), Some("Paused"));
    };
    fs::write(path.join("foreign.txt"), "Not from the worker").unwrap();
    refused();
    git(&path, &["add", "foreign.txt"]);
    let quiet = ["-c", "core.hooksPath=/dev/null"];
    git(&path, &[&quiet[..], &["commit", "-qm", "Foreign"]].concat());
    refused();
    git(&path, &["reset", "--quiet", "--hard", &workspace.base]);
    assert!(resume().error.is_none());
    let done = until(&paths, "the edit", |s| {
        s.workers[&second].workspace.as_ref().unwrap().merged
    });
    let files = &done.workers[&second].workspace.as_ref().unwrap().files;
    assert!(!files.iter().any(|f| f == "foreign.txt"));
    assert_eq!(checkout(&repo), before);
}

#[test]
fn an_edit_that_missed_a_correction_is_not_combined() {
    use mandoor::steer::{Draft as Update, Receipt};

    let (_dir, repo, paths, _process, project) = lab("git log -1");
    let before = checkout(&repo);
    let draft = Draft {
        project,
        description: "Correct a running edit".into(),
        work: vec![
            job("one", Scenario::SlowEdit, &[]),
            job("two", Scenario::SlowEdit, &[]),
            job("check", Scenario::Complete, &[0]),
        ],
        ..Default::default()
    };
    let review = ask(&paths, Action::Preview(draft));
    let task = ask(&paths, Action::LaunchReviewed(review.review_id.unwrap()))
        .saved
        .unwrap();
    let id = |n: Id| task * 100 + n;
    until(&paths, "running edits", |s| {
        (0..2).all(|n| s.workers[&id(n)].status() == Status::Running)
    });
    // Let both edits begin. They take four seconds.
    thread::sleep(Duration::from_millis(700));
    let send = |worker, replaces: &str| {
        let update = Update {
            task,
            workers: vec![worker],
            replaces: replaces.into(),
            text: "Use the new name".into(),
            ..Default::default()
        };
        let shown = ask(&paths, Action::ReviewUpdate(update)).update.unwrap();
        ask(&paths, Action::SendUpdate(shown));
    };
    // Pausing keeps the updates from arriving while the edits run.
    ask(&paths, Action::Pause { task, worker: None });
    send(id(0), "Use the old name");
    send(id(1), "");
    let state = until(&paths, "both edits", |s| {
        (0..2).all(|n| s.workers[&id(n)].status() == Status::Completed)
            && s.workers[&id(1)].workspace.as_ref().unwrap().merged
    });
    let late = &state.workers[&id(0)];
    let workspace = late.workspace.as_ref().unwrap();
    assert!(!workspace.merged && workspace.head.is_some());
    let why = workspace.blocked.as_ref().unwrap();
    assert!(why.contains("without confirming your correction"), "{why}");
    let receipts: Vec<_> = state.tasks[&task]
        .updates
        .iter()
        .map(|u| u.deliveries[0].receipt)
        .collect();
    assert_eq!(receipts, [Receipt::Failed; 2]);

    // The work that needs it waits for a new attempt.
    ask(&paths, Action::Continue { task, worker: None });
    thread::sleep(Duration::from_millis(900));
    let state = ask(&paths, Action::Get).view.unwrap().state;
    assert_eq!(state.workers[&id(2)].status(), Status::Queued);
    ask(&paths, Action::Retry(id(0)));
    let state = ask(&paths, Action::Get).view.unwrap().state;
    let fresh = &state.workers[&state.workers[&id(0)].replaced_by.unwrap()];
    assert_eq!(state.updates_left_behind(fresh), Some(id(0)));
    assert_eq!(state.updates_left_behind(&state.workers[&id(2)]), None);
    let state = until(&paths, "the end", |s| {
        s.matches(&s.tasks[&task], Status::Completed)
    });
    let again = state.workers[&id(0)].replaced_by.unwrap();
    assert!(state.workers[&again].workspace.as_ref().unwrap().merged);
    // Nothing was sent to the new attempt by itself.
    let sent = state.tasks[&task]
        .updates
        .iter()
        .flat_map(|u| &u.deliveries);
    assert!(
        sent.into_iter()
            .all(|d| d.receipt == Receipt::Failed && d.to.worker != again)
    );
    assert_eq!(checkout(&repo), before);
}

#[test]
fn a_lost_receipt_for_a_correction_keeps_the_edit_apart() {
    use mandoor::steer::{Draft as Update, Receipt};

    let (_dir, _repo, paths, mut process, project) = lab("git log -1");
    let draft = Draft {
        project,
        description: "Lose a receipt".into(),
        work: vec![
            job("one", Scenario::SlowEdit, &[]),
            job("two", Scenario::Edit, &[0]),
        ],
        ..Default::default()
    };
    let review = ask(&paths, Action::Preview(draft));
    let task = ask(&paths, Action::LaunchReviewed(review.review_id.unwrap()))
        .saved
        .unwrap();
    let second = task * 100 + 1;
    let correct = |text: &str| {
        let update = Update {
            task,
            workers: vec![second],
            replaces: "Use the old name".into(),
            text: text.into(),
            ..Default::default()
        };
        let shown = ask(&paths, Action::ReviewUpdate(update)).update.unwrap();
        ask(&paths, Action::SendUpdate(shown));
    };
    correct("Use the new name");
    let receipt = |s: &State, n: usize| s.tasks[&task].updates[n].deliveries[0].receipt;
    until(&paths, "a sent correction", |s| {
        receipt(s, 0) == Receipt::Sent
    });
    process.0.kill().unwrap();
    process.0.wait().unwrap();
    process = start(&paths);
    let state = until(&paths, "the edit", |s| {
        s.workers[&second].status() == Status::Completed
    });
    assert_eq!(receipt(&state, 0), Receipt::Unconfirmed);
    let workspace = state.workers[&second].workspace.as_ref().unwrap();
    assert!(workspace.blocked.is_some() && !workspace.merged);
    drop(process);
}

#[test]
fn reviewed_contract_revision_keeps_the_old_edit_and_expires_its_consent() {
    use mandoor::criteria::{Criterion, Output};
    let (_dir, repo, paths, process, project) = lab("git log -1");
    let before = checkout(&repo);
    let mut producer = job("one", Scenario::Complete, &[]);
    producer.assignment.writes = mandoor::config::Policy::Deny;
    let mut writer = job("two", Scenario::Edit, &[1]);
    writer.scope = vec!["other".into()];
    let draft = Draft {
        project,
        description: "Use the reviewed pagination contract for the CSV".into(),
        work: vec![producer, job("check", Scenario::Complete, &[0]), writer],
        criteria: vec![Criterion {
            owner: Some(0),
            verifier: Some(1),
            text: "Cursor pagination".into(),
            check: "Verify all pages".into(),
            output: Some(Output {
                id: "pagination".into(),
                consumers: vec![2],
            }),
        }],
        ..Default::default()
    };
    let review = ask(&paths, Action::Preview(draft));
    let task = ask(&paths, Action::LaunchReviewed(review.review_id.unwrap()))
        .saved
        .unwrap();
    let author = task * 100;
    let old = author + 2;
    let pending = |s: &State| s.latest(old).unwrap().needs_consent();
    let wait = |label| until_with_timeout(&paths, label, pending, Duration::from_secs(60));
    let v1 = wait("v1 edit");
    let original = v1.workers[&old].workspace.as_ref().unwrap().clone();
    assert_eq!(v1.workers[&old].inputs[0].producer, author);
    let offer = ask(
        &paths,
        Action::OfferRevision {
            task,
            criterion: 0,
            correction: "Use pagination v2".into(),
        },
    )
    .returning
    .unwrap();
    let impact = offer.revision.as_ref().unwrap();
    assert_eq!(impact.retained, [(old, original.clone())]);
    let mut modified = offer.clone();
    modified.revision.as_mut().unwrap().retained.clear();
    assert!(
        runtime::send(&paths, &Action::Return(modified))
            .unwrap()
            .error
            .is_some()
    );
    ask(&paths, Action::Return(offer.clone()));
    drop(process);
    let _restarted = start(&paths);
    let mut v2 = wait("fresh edit requiring its own consent");
    let new = v2.latest(old).unwrap();
    let new_id = new.id;
    assert_ne!(new_id, old);
    assert_eq!(new.inputs[0].producer, author + 3);
    assert_eq!(new.inputs[0].verifier, author + 4);
    assert_eq!(v2.workers[&old].workspace.as_ref(), Some(&original));
    assert!(tree(&paths, task, Some(old)).path.is_dir());
    for late in [Action::AcceptChanges(old), Action::Return(offer)] {
        assert!(runtime::send(&paths, &late).unwrap().error.is_some());
    }
    let late = Event {
        id: v2.revision + 1,
        at: runtime::now(),
        integration: None,
        change: Change::Combined(old, original.head.unwrap()),
    };
    assert!(v2.apply(&late).is_err());
    assert_eq!(v2.tasks[&task].combined, v1.tasks[&task].combined);
    // Even a merge from the current worker cannot use the old input
    // identity, regardless of which Git commit it reports.
    let mut stale = v2.clone();
    let w = stale.workers.get_mut(&new_id).unwrap();
    w.inputs[0].producer = author;
    w.workspace.as_mut().unwrap().accepted = true;
    let result = Event {
        change: Change::Combined(new_id, w.workspace.as_ref().unwrap().head.clone().unwrap()),
        ..late
    };
    let reason = stale.apply(&result).unwrap_err().to_string();
    assert!(reason.contains("earlier version"), "{reason}");
    assert_eq!(stale.tasks[&task].combined, v1.tasks[&task].combined);
    ask(&paths, Action::AcceptChanges(new_id));
    until_with_timeout(
        &paths,
        "v2 merged",
        |s| s.workers[&new_id].done(),
        Duration::from_secs(60),
    );
    assert_eq!(checkout(&repo), before);
}
