//! Worktrees and integration in disposable repositories.
use mandoor::{
    config::{MOCK, Project},
    engine::*,
    paths::Paths,
    preflight::Outcome,
    runtime::{self, Action, Response},
    workspace::tree,
    worktree::{self, Merge, Tree},
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command},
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
        worktree::check(&repo, &combined, &base, merged, command, limit)
    };
    let at = || git(&combined.path, &["rev-parse", "HEAD"]);
    let minute = Duration::from_secs(60);
    let Merge::Rejected(reason) = run("echo broken result&& exit 3", minute).unwrap() else {
        panic!()
    };
    assert!(
        reason.contains("exit code 3") && reason.contains("broken result"),
        "{reason}"
    );
    assert_eq!(at(), base);
    assert!(!combined.path.join("a.txt").exists() && a.path.join("a.txt").exists());
    // A check that hangs ends together with the programs it started.
    #[cfg(unix)]
    {
        let started = Instant::now();
        let late = dir.path().join("late");
        let hang = format!("(sleep 2; touch '{}') & sleep 30", late.display());
        let Merge::Rejected(reason) = run(&hang, Duration::from_millis(600)).unwrap() else {
            panic!()
        };
        assert!(reason.contains("did not finish"), "{reason}");
        assert!(started.elapsed() < Duration::from_secs(10));
        thread::sleep(Duration::from_millis(2300));
        assert!(!late.exists());
        assert_eq!(at(), base);
    }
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
    let _ = Command::new("git")
        .current_dir(&combined.path)
        .args(["merge", "-q", &hc])
        .output();
    assert!(!git(&combined.path, &["status", "--porcelain"]).is_empty());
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
    git(&repo, &["worktree", "lock", a.path.to_str().unwrap()]);
    assert!(remove(&a).is_err());
    git(&repo, &["worktree", "unlock", a.path.to_str().unwrap()]);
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

struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn start(paths: &Paths) -> Process {
    let child = Process(
        Command::new(env!("CARGO_BIN_EXE_mandoor"))
            .arg("--runtime")
            .env("MANDOOR_DATA_DIR", paths.0.parent().unwrap())
            .spawn()
            .unwrap(),
    );
    let since = Instant::now();
    while runtime::send(paths, &Action::Get).is_err() {
        assert!(since.elapsed() < Duration::from_secs(8));
        thread::sleep(Duration::from_millis(40));
    }
    child
}
fn ask(paths: &Paths, action: Action) -> Response {
    let reply = runtime::send(paths, &action).unwrap();
    assert!(reply.error.is_none(), "{:?}", reply.error);
    reply
}
fn until(paths: &Paths, what: &str, ready: impl Fn(&State) -> bool) -> State {
    let since = Instant::now();
    loop {
        let state = ask(paths, Action::Get).view.unwrap().state;
        if ready(&state) {
            return state;
        }
        assert!(
            since.elapsed() < Duration::from_secs(20),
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

#[test]
fn parallel_writers_combine_recover_and_clean_up() {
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
        "schema_version: 1\nname: Lab\ninstructions: agent.md\nrules: []\nworkers_dir: worker\nagents: []\n",
    )
    .unwrap();
    unsafe { std::env::set_var("MANDOOR_DATA_DIR", &root) };
    let paths = Paths::for_user().unwrap();
    paths.prepare().unwrap();
    let mut process = start(&paths);
    ask(&paths, Action::Select(coordinator));
    let project = ask(
        &paths,
        Action::Save(Project {
            name: "Lab".into(),
            root: repo.clone(),
            agent: Some(MOCK.into()),
            max_workers: Some(4),
            history: Some(notes.clone()),
            // A passing check must not change the outcome below.
            check: Some("git log -1".into()),
            ..Default::default()
        }),
    )
    .saved
    .unwrap();
    let before = checkout(&repo);
    let job = |role: &str, scenario, after: &[usize]| Work {
        assignment: mandoor::config::Assignment {
            role: role.into(),
            ..Default::default()
        },
        scenario,
        after: after.to_vec(),
        scope: vec![],
    };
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
    let candidate = state.candidate(record).unwrap();
    ask(
        &paths,
        Action::Release {
            task,
            candidate,
            approved: true,
        },
    );
    let state = until(&paths, "clean-up", |s| s.idle());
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
    assert_eq!(
        &engine.state.tasks[&task].combined.as_ref().unwrap().tip,
        tip
    );
}
