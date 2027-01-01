use mandoor::{
    config::{Assignment, MOCK, Project},
    engine::*,
    paths::{NAME, Paths},
    runtime::{self, Action, Response},
};
use std::{
    fs,
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};
struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn test_executable(paths: &Paths) -> std::path::PathBuf {
    paths
        .0
        .parent()
        .unwrap()
        .join(format!("mandoor-fixture{}", std::env::consts::EXE_SUFFIX))
}
fn start(paths: &Paths) -> Process {
    let mut child = Process(
        Command::new(test_executable(paths))
            .arg("--runtime")
            .env("MANDOOR_DATA_DIR", paths.0.parent().unwrap())
            .spawn()
            .unwrap(),
    );
    let since = Instant::now();
    loop {
        if runtime::send(paths, &Action::Get).is_ok() {
            return child;
        }
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "Runtime exited during startup"
        );
        assert!(
            since.elapsed() < Duration::from_secs(8),
            "Runtime startup timed out"
        );
        thread::sleep(Duration::from_millis(50));
    }
}
fn ask(paths: &Paths, action: Action) -> Response {
    let reply = runtime::send(paths, &action).unwrap();
    assert!(reply.error.is_none(), "{:?}", reply.error);
    reply
}
fn setup() -> (tempfile::TempDir, Paths, Process, std::path::PathBuf, Id) {
    #[cfg(target_os = "macos")]
    let dir = tempfile::tempdir_in("/private/tmp").unwrap();
    #[cfg(not(target_os = "macos"))]
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths(dir.path().join(NAME));
    // Cargo reuses target/debug/mandoor for both flavors. Keep every runtime
    // restart and every window in this test on the original executable.
    let binary = test_executable(&paths);
    fs::copy(env!("CARGO_BIN_EXE_mandoor"), &binary).unwrap();
    #[cfg(feature = "desktop")]
    assert!(
        Command::new(&binary)
            .args(["--verify-desktop", mandoor::paths::APP_ID])
            .env("MANDOOR_DATA_DIR", dir.path())
            .status()
            .unwrap()
            .success(),
        "Wrong test executable. Run the two flavor builds in sequence."
    );
    let root = dir.path().join("Example Project");
    fs::create_dir_all(root.join("workers")).unwrap();
    fs::write(root.join("agent.md"), "Test").unwrap();
    fs::write(root.join("workers/demo.md"), "# QA").unwrap();
    fs::write(
        root.join("coordinator.yaml"),
        "\
schema_version: 1
name: Test
instructions: agent.md
workers_dir: workers
rules: []
agents: []
",
    )
    .unwrap();
    let first = start(&paths);
    ask(&paths, Action::Select(root.clone()));
    assert!(paths.0.join("settings.yaml").is_file());
    assert!(!paths.0.join("settings.json").exists());
    let p = Project {
        root: root.clone(),
        name: "Example".into(),
        agent: Some(MOCK.into()),
        defaults: vec!["demo".into()],
        ..Default::default()
    };
    let id = ask(&paths, Action::Save(p)).saved.unwrap();
    (dir, paths, first, root, id)
}
fn draft(id: Id, jobs: impl IntoIterator<Item = Scenario>) -> Draft {
    Draft {
        release: false,
        attachments: vec![],
        repository: None,
        mode: Default::default(),
        project: id,
        description: "Test persistence".into(),
        work: jobs
            .into_iter()
            .map(|scenario| Work {
                after: vec![],
                scope: vec![],
                scenario,
                assignment: Assignment {
                    role: "demo".into(),
                    ..Default::default()
                },
            })
            .collect(),
    }
}
#[test]
fn durable_requests_across_client_and_runtime_restarts() {
    let (_dir, paths, first, root, id) = setup();
    let mut project = ask(&paths, Action::Get).view.unwrap().state.projects[&id].clone();
    project.max_workers = Some(10);
    ask(&paths, Action::Save(project));
    let jobs = [
        Scenario::Input,
        Scenario::Approval,
        Scenario::Fail,
        Scenario::Pause,
        Scenario::Complete,
        Scenario::Single,
        Scenario::Multiple,
        Scenario::Clarification,
        Scenario::Confirmation,
        Scenario::Authentication,
    ];
    let draft = draft(id, jobs);
    let task = ask(&paths, Action::Launch(draft.clone())).saved.unwrap();
    // Each request uses a new, short-lived client. Leave the process alone while the mock advances.
    let since = Instant::now();
    let state = loop {
        thread::sleep(Duration::from_millis(250));
        let state = ask(&paths, Action::Get).view.unwrap().state;
        if state
            .workers
            .values()
            .filter(|w| w.progress.request.is_some())
            .count()
            == 7
        {
            break state;
        }
        assert!(since.elapsed() < Duration::from_secs(10));
    };
    let worker = &state.workers[&state.tasks[&task].workers[0]];
    let reply = Action::Reply(Reply {
        worker: worker.id,
        session: worker.session,
        request: worker.progress.request.as_ref().unwrap().id,
        answer: Answer::Text("private answer".into()),
    });
    // Bad edits block new launches without interrupting work waiting for a reply.
    let manifest = root.join("coordinator.yaml");
    let original = fs::read_to_string(&manifest).unwrap();
    fs::write(&manifest, "schema_version: [").unwrap();
    let invalid = ask(&paths, Action::Reload).view.unwrap();
    assert!(invalid.warning.unwrap().contains("coordinator.yaml"));
    assert_eq!(invalid.coordinator.unwrap().name, "Test");
    assert!(
        runtime::send(&paths, &Action::Launch(draft))
            .unwrap()
            .error
            .is_some()
    );
    fs::write(&manifest, original.replace("name: Test", "name: Updated")).unwrap();
    let repaired = ask(&paths, Action::Reload).view.unwrap();
    assert!(repaired.warning.is_none());
    assert_eq!(repaired.coordinator.unwrap().name, "Updated");
    assert_eq!(repaired.state.tasks.len(), 1);
    #[cfg(feature = "desktop")]
    if std::env::var_os("MANDOOR_TEST_WINDOW").is_some() {
        let result = Command::new(test_executable(&paths))
            .arg("--smoke")
            .env("MANDOOR_SMOKE_ANSWERS", "1")
            .env("MANDOOR_DATA_DIR", _dir.path())
            .status()
            .unwrap();
        assert!(result.success(), "GPUI smoke flow failed");
        let snapshot = ask(&paths, Action::Get).view.unwrap().state;
        assert!(snapshot.matches(&snapshot.tasks[&task], Status::WaitingInput));
        assert!(snapshot.matches(&snapshot.tasks[&task], Status::WaitingApproval));
    }
    drop(first);
    let _second = start(&paths);
    let pending = |n: usize, answer| {
        let w = &state.workers[&state.tasks[&task].workers[n]];
        Action::Reply(Reply {
            worker: w.id,
            session: w.session,
            request: w.progress.request.as_ref().unwrap().id,
            answer,
        })
    };
    let two = Answer::Choice(vec!["Documentation".into(), "Tests".into()]);
    for invalid in [
        pending(9, Answer::Text("forbidden-credential".into())),
        pending(6, Answer::Choice(vec!["Tests".into(), "Tests".into()])),
        pending(5, two.clone()),
    ] {
        assert!(runtime::send(&paths, &invalid).unwrap().error.is_some());
    }
    let auth = &state.workers[&state.tasks[&task].workers[9]];
    ask(
        &paths,
        Action::CancelWorker {
            worker: auth.id,
            session: auth.session,
        },
    );
    for valid in [
        pending(8, Answer::Decision(true)),
        pending(7, Answer::Text("Review the documentation".into())),
        pending(6, two),
        pending(5, Answer::Choice(vec!["Tests".into()])),
    ] {
        ask(&paths, valid.clone());
        assert!(runtime::send(&paths, &valid).unwrap().error.is_some());
    }
    assert!(
        !fs::read_to_string(paths.state())
            .unwrap()
            .contains("forbidden-credential")
    );
    let after = ask(&paths, reply.clone()).view.unwrap().state;
    assert_eq!(after.workers[&worker.id].status(), Status::Running);
    assert!(after.matches(&after.tasks[&task], Status::WaitingApproval));
    assert!(!after.matches(&after.tasks[&task], Status::WaitingInput));
    assert!(runtime::send(&paths, &reply).unwrap().error.is_some());
    assert!(
        !fs::read_to_string(paths.state())
            .unwrap()
            .contains("private answer")
    );
    assert!(
        runtime::send(&paths, &Action::Remove(id))
            .unwrap()
            .error
            .is_some()
    );
    ask(&paths, Action::Cancel(task));
    ask(&paths, Action::Remove(id));
    assert!(root.join("agent.md").is_file());
}

#[cfg(feature = "desktop")]
#[test]
#[ignore = "needs a native display and 22 seconds without any client"]
fn forced_ui_exit_preserves_live_work_and_pending_requests() {
    use Status::*;
    use std::{
        io::{BufRead, BufReader},
        process::Stdio,
        sync::mpsc,
    };
    let (dir, paths, mut service, root, id) = setup();
    let cli = fixture_cli(&dir);
    ask(&paths, Action::ConfigureCodex(Some(cli.clone())));
    let mut project = ask(&paths, Action::Get).view.unwrap().state.projects[&id].clone();
    project.max_workers = Some(4);
    project.context = "Scoped context".into();
    project.references.push("notes.md".into());
    fs::write(root.join("notes.md"), "Reference example").unwrap();
    ask(&paths, Action::Save(project));
    let launch_ui = || {
        let mut cmd = Command::new(test_executable(&paths));
        cmd.arg("--smoke")
            .env("MANDOOR_DATA_DIR", dir.path())
            .env_remove("MANDOOR_SMOKE_HOLD");
        cmd
    };
    let mut ui = Process(
        launch_ui()
            .env("MANDOOR_SMOKE_HOLD", "1")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let stdout = ui.0.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if line.contains("window and IPC ready") {
                let _ = tx.send(());
                break;
            }
        }
    });
    rx.recv_timeout(Duration::from_secs(30))
        .expect("waiting for live GPUI client");
    let mut external = draft(id, [Scenario::Complete]);
    external.mode = RunMode::Plan;
    external.description = "finish while away".into();
    external.work[0].assignment.agent = Some("codex".into());
    external.work[0].assignment.model = Some("fixture".into());
    let review = ask(&paths, Action::ReadOnly(external)).review_id.unwrap();
    let external = ask(&paths, Action::LaunchReviewed(review)).saved.unwrap();
    let task = ask(
        &paths,
        Action::Launch(draft(
            id,
            [
                Scenario::Input,
                Scenario::Approval,
                Scenario::Complete,
                Scenario::Complete,
            ],
        )),
    )
    .saved
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let before = loop {
        let view = ask(&paths, Action::Get).view.unwrap();
        if view.state.workers.values().map(Worker::status).eq([
            Running,
            WaitingInput,
            WaitingApproval,
            Running,
            Queued,
        ]) {
            break view;
        }
        assert!(
            Instant::now() < deadline,
            "expected the project to be at capacity"
        );
        thread::sleep(Duration::from_millis(100));
    };
    let ids = &before.state.tasks[&task].workers;
    let process = before.state.tasks[&external].workers[0];
    let session = &before.state.workers[&process].backend_session;
    assert!(session.is_some());
    assert!(ui.0.try_wait().unwrap().is_none());
    ui.0.kill().unwrap();
    assert!(!ui.0.wait().unwrap().success());
    // Exceed the runtime's 20 s idle timeout without even polling it.
    thread::sleep(Duration::from_secs(22));
    assert!(service.0.try_wait().unwrap().is_none());
    let away = Engine::load(&paths).unwrap();
    let finished = &away.state.workers[&process];
    assert_eq!(finished.status(), Completed);
    assert_eq!(&finished.backend_session, session);
    assert_eq!(finished.progress.message, "Final result");
    assert_eq!(
        fs::read_to_string(cli.with_extension("runs")).unwrap(),
        "run\n"
    );
    assert_eq!(away.state.workers[&ids[2]].status(), Completed);
    assert_eq!(away.state.workers[&ids[3]].status(), Completed);
    assert!(launch_ui().status().unwrap().success());
    let after = ask(&paths, Action::Get).view.unwrap();
    assert_eq!(after.generation, before.generation);
    assert_eq!(after.state.tasks.len(), 2);
    assert_eq!(&after.state.tasks[&task].workers, ids);
    assert_eq!(after.state.revision, away.state.revision);
    for (i, answer) in [Answer::Text("Fixture".into()), Answer::Decision(true)]
        .into_iter()
        .enumerate()
    {
        let w = &before.state.workers[&ids[i]];
        let request = w.progress.request.as_ref().unwrap().id;
        let current = &after.state.workers[&w.id];
        assert_eq!(current.session, w.session);
        assert_eq!(current.progress.request.as_ref().unwrap().id, request);
        let action = Action::Reply(Reply {
            worker: w.id,
            session: w.session,
            request,
            answer,
        });
        ask(&paths, action.clone());
        assert!(runtime::send(&paths, &action).unwrap().error.is_some());
    }
    ask(&paths, Action::Cancel(task));
}

#[test]
fn changing_a_reference_invalidates_review_without_starting_a_worker() {
    let (_dir, paths, _service, root, id) = setup();
    let file = root.join("guidance.md");
    fs::write(&file, "First review").unwrap();
    let mut p = ask(&paths, Action::Get).view.unwrap().state.projects[&id].clone();
    p.references.push("guidance.md".into());
    ask(&paths, Action::Save(p));
    let preview = || ask(&paths, Action::Preview(draft(id, [Scenario::Pause])));
    let old = preview();
    assert!(old.preview.unwrap()[0].context.contains("First review"));
    fs::write(&file, "Revised instructions").unwrap();
    let action = Action::LaunchReviewed(old.review_id.unwrap());
    let rejection = runtime::send(&paths, &action).unwrap();
    assert!(rejection.error.unwrap().contains("reference files changed"));
    assert!(
        ask(&paths, Action::Get)
            .view
            .unwrap()
            .state
            .workers
            .is_empty()
    );
    let new = preview();
    let action = Action::LaunchReviewed(new.review_id.unwrap());
    let state = ask(&paths, action.clone()).view.unwrap().state;
    assert_eq!(
        state.workers.values().next().unwrap().config,
        new.preview.unwrap()[0]
    );
    assert!(runtime::send(&paths, &action).unwrap().error.is_some());
    assert_eq!(ask(&paths, Action::Get).view.unwrap().state.tasks.len(), 1);
}

#[test]
fn sudden_runtime_loss_restores_fifo_and_accepts_approval_exactly_once() {
    use Status::*;
    let (_dir, paths, mut service, _, id) = setup();
    let mut p = ask(&paths, Action::Get).view.unwrap().state.projects[&id].clone();
    p.max_workers = Some(2);
    ask(&paths, Action::Save(p));
    let task = ask(
        &paths,
        Action::Launch(draft(
            id,
            [
                Scenario::Approval,
                Scenario::Input,
                Scenario::Pause,
                Scenario::Complete,
            ],
        )),
    )
    .saved
    .unwrap();
    let wait_for = |statuses: [Status; 4]| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let view = ask(&paths, Action::Get).view.unwrap();
            if view.state.workers.values().map(Worker::status).eq(statuses) {
                break view;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {statuses:?}"
            );
            thread::sleep(Duration::from_millis(100));
        }
    };
    let at_capacity = [WaitingApproval, WaitingInput, Queued, Queued];
    let before = wait_for(at_capacity);
    assert!(
        runtime::send(&paths, &Action::ExitIfIdle)
            .unwrap()
            .error
            .is_some()
    );
    assert!(before.recovered.is_empty());
    let ids = &before.state.tasks[&task].workers;
    let approval = &before.state.workers[&ids[0]];
    let approve = Action::Reply(Reply {
        worker: approval.id,
        session: approval.session,
        request: approval.progress.request.as_ref().unwrap().id,
        answer: Answer::Decision(true),
    });
    for _ in 0..2 {
        drop(service);
        fs::write(
            paths.state().with_file_name(".state.json-crash"),
            b"{\"schema_version\":",
        )
        .unwrap();
        service = start(&paths);
        let current = wait_for(at_capacity);
        assert_eq!(current.state.revision, before.state.revision);
        assert_eq!(current.state.usage(id), (2, 2));
        assert!(current.recovered.iter().eq(ids.iter()));
        for worker in ids {
            let prior = &before.state.workers[worker];
            let after = &current.state.workers[worker];
            assert_eq!(prior.session, after.session);
            assert_eq!(
                prior.progress.request.as_ref().map(|r| r.id),
                after.progress.request.as_ref().map(|r| r.id)
            );
        }
    }
    let accepted = ask(&paths, approve.clone()).view.unwrap();
    assert_eq!(accepted.state.revision, before.state.revision + 2);
    drop(service);
    let _service = start(&paths);
    assert!(runtime::send(&paths, &approve).unwrap().error.is_some());
    let after = wait_for([Completed, WaitingInput, Running, Queued]);
    assert_eq!(after.state.usage(id), (2, 1));
    assert_eq!(&after.state.tasks[&task].workers, ids);
    let events = Engine::load(&paths).unwrap().journal.events;
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e.change, Change::ApprovalIntent(_)))
            .count(),
        1
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e.change, Change::ApprovalConfirmed(_)))
            .count(),
        1
    );
    ask(&paths, Action::Cancel(task));
}

#[test]
fn updates_may_only_stop_an_idle_runtime() {
    let (_dir, paths, mut service, _, project) = setup();
    let task = ask(&paths, Action::Launch(draft(project, [Scenario::Input])))
        .saved
        .unwrap();
    assert!(
        runtime::send(&paths, &Action::ExitIfIdle)
            .unwrap()
            .error
            .is_some()
    );
    assert!(runtime::runtime_lock(&paths).is_err());
    assert!(service.0.try_wait().unwrap().is_none());
    ask(&paths, Action::Cancel(task));
    ask(&paths, Action::ExitIfIdle);
    let deadline = Instant::now() + Duration::from_secs(5);
    while service.0.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(25));
    }
    let _lock = runtime::runtime_lock(&paths).unwrap();
    assert!(Engine::load(&paths).unwrap().state.idle());
    assert_eq!(Engine::load(&paths).unwrap().state.tasks.len(), 1);
}

#[test]
fn changing_modes_discards_review_and_never_launches_implicitly() {
    let (_dir, paths, _runtime, _root, project) = setup();
    let mut d = draft(project, [Scenario::Complete]);
    let token = ask(&paths, Action::Preview(d.clone())).review_id.unwrap();
    ask(&paths, Action::DiscardReview(token));
    assert!(
        runtime::send(&paths, &Action::LaunchReviewed(token))
            .unwrap()
            .error
            .is_some()
    );
    assert!(
        runtime::send(&paths, &Action::ReadOnly(d.clone()))
            .unwrap()
            .error
            .is_some()
    );
    assert!(
        ask(&paths, Action::Get)
            .view
            .unwrap()
            .state
            .tasks
            .is_empty()
    );
    for mode in [RunMode::Ask, RunMode::Plan] {
        d.mode = mode;
        let result = ask(&paths, Action::ReadOnly(d.clone()));
        let state = result.view.unwrap().state;
        assert_eq!(state.tasks[&result.saved.unwrap()].mode, mode);
        assert!(
            state
                .workers
                .values()
                .all(|w| w.config.writes == mandoor::config::Policy::Deny)
        );
    }
    assert_eq!(ask(&paths, Action::Get).view.unwrap().state.tasks.len(), 2);
}

#[test]
fn a_moved_coordinator_can_be_located_after_a_cold_start() {
    let (dir, paths, first, root, _) = setup();
    let original = fs::read_to_string(paths.settings()).unwrap();
    let old = dir.path().join("coordinator");
    let moved = dir.path().join("relocated");
    fs::create_dir_all(old.join("workers")).unwrap();
    for file in ["agent.md", "coordinator.yaml", "workers/demo.md"] {
        fs::copy(root.join(file), old.join(file)).unwrap();
    }
    ask(&paths, Action::Select(old.clone()));
    let saved = fs::read_to_string(paths.settings()).unwrap();
    assert_ne!(saved, original);
    fs::rename(&old, &moved).unwrap();
    drop(first);
    let _second = start(&paths);
    let view = ask(&paths, Action::Get).view.unwrap();
    assert!(view.coordinator.is_none() && view.warning.is_some());
    let old = moved
        .parent()
        .unwrap()
        .canonicalize()
        .unwrap()
        .join("coordinator");
    assert_eq!(view.selection.as_ref(), Some(&old));
    assert_eq!(view.state.projects.len(), 1);
    // A failed choice keeps the saved path for another attempt.
    let wrong = Action::Select(dir.path().join("missing"));
    assert!(runtime::send(&paths, &wrong).unwrap().error.is_some());
    assert_eq!(fs::read_to_string(paths.settings()).unwrap(), saved);
    let view = ask(&paths, Action::Get).view.unwrap();
    assert_eq!(view.selection, Some(old));
    let view = ask(&paths, Action::Select(moved.clone())).view.unwrap();
    assert!(view.warning.is_none());
    assert_eq!(view.coordinator.unwrap().name, "Test");
    assert_eq!(view.selection, Some(moved.canonicalize().unwrap()));
}

#[test]
fn history_is_opt_in_retries_and_never_reaches_the_coordinator() {
    let git = |root: &std::path::Path, args: &[&str]| {
        let status = Command::new("git").arg("-C").arg(root).args(args).status();
        assert!(status.unwrap().success());
    };
    let (dir, paths, first, root, id) = setup();
    // Keep the coordinator and the project apart, as in normal use.
    let base = dir.path().canonicalize().unwrap();
    let work = base.join("private-work");
    let notes = base.join("notes");
    let clone = base.join("clone");
    for path in [&work, &notes, &clone] {
        fs::create_dir(path).unwrap();
    }
    for (repo, url) in [
        (&root, "https://example.invalid/team/rules.git"),
        (&clone, "git@example.invalid:team/rules.git"),
        (&notes, "git@example.invalid:team/notes.git"),
    ] {
        git(repo, &["init", "-q"]);
        git(repo, &["remote", "add", "origin", url]);
    }
    let mut p = ask(&paths, Action::Get).view.unwrap().state.projects[&id].clone();
    p.root = work.clone();
    p.context = "private-context".into();
    fs::write(root.join("workers/demo.md"), "# QA\nprivate-role").unwrap();
    ask(&paths, Action::Reload);
    ask(&paths, Action::Save(p.clone()));
    let finish = |expected: Option<&str>| {
        let task = ask(&paths, Action::Launch(draft(id, [Scenario::Flood])))
            .saved
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let reply = ask(&paths, Action::Get);
            let state = reply.view.unwrap().state;
            let record = &state.tasks[&task];
            if state.idle() {
                match expected {
                    None if record.history.is_none() => break task,
                    Some("saved") if record.history_saved => break task,
                    Some(text) if reply.history.get(&id).is_some_and(|e| e.contains(text)) => {
                        assert!(!record.history_saved);
                        break task;
                    }
                    _ => {}
                }
            }
            assert!(Instant::now() < deadline, "{:?}", reply.history);
            thread::sleep(Duration::from_millis(50));
        }
    };
    let files = |path: &std::path::Path| {
        let mut names: Vec<_> = fs::read_dir(path)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.file_name().unwrap() != ".git")
            .collect();
        names.sort();
        names
    };
    // Off by default, and later consent does not include earlier tasks.
    finish(None);
    for (folder, reason) in [
        (root.join("workers"), "coordinator"),
        (clone.clone(), "coordinator's repository"),
        (work.clone(), "outside the project"),
        (paths.0.join("history"), "own data"),
        (base.join("absent"), "unavailable"),
    ] {
        p.history = Some(folder);
        let error = runtime::send(&paths, &Action::Save(p.clone()))
            .unwrap()
            .error
            .unwrap();
        assert!(error.contains(reason), "{error}");
    }
    p.history = Some(notes.clone());
    ask(&paths, Action::Save(p.clone()));
    let task = finish(Some("saved"));
    let written = files(&notes);
    assert_eq!(written.len(), 1);
    let text = fs::read_to_string(&written[0]).unwrap();
    for part in [
        "schema_version: 1",
        "outcome: Finished",
        "Test persistence",
        "stdout 9998",
        "## Timeline",
        "delegated by you",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    let header = text.split("---\n").nth(1).unwrap();
    let header: serde_json::Value = serde_saphyr::from_str(header).unwrap();
    assert_eq!(header["task"], task);
    assert_eq!(header["workers"][0]["role"], "demo");
    for private in ["private-context", "private-work", "private-role"] {
        assert!(!text.contains(private), "{text}");
    }
    // The task keeps its result while the folder is away, then saves once.
    let away = base.join("notes-offline");
    fs::rename(&notes, &away).unwrap();
    finish(Some("unavailable"));
    drop(first);
    fs::rename(&away, &notes).unwrap();
    let _second = start(&paths);
    let deadline = Instant::now() + Duration::from_secs(5);
    while files(&notes).len() < 2 {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(50));
    }
    thread::sleep(Duration::from_millis(500));
    assert_eq!(files(&notes).len(), 2);
    assert_eq!(fs::read_to_string(&written[0]).unwrap(), text);
    let reply = ask(&paths, Action::Get);
    assert!(reply.history.is_empty());
    let saved = reply.view.unwrap().state;
    assert_eq!(saved.tasks.values().filter(|t| t.history_saved).count(), 2);
    // Commits are a second choice. They include only the new summary.
    let read = |args: &[&str]| {
        let output = Command::new("git")
            .arg("-C")
            .arg(&notes)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    p.history_commit = true;
    let plain = base.join("plain");
    fs::create_dir(&plain).unwrap();
    let mut wrong = p.clone();
    wrong.history = Some(plain);
    let error = runtime::send(&paths, &Action::Save(wrong)).unwrap().error;
    assert!(error.unwrap().contains("own Git repository"));
    git(&work, &["init", "-q"]);
    git(
        &work,
        &[
            "remote",
            "add",
            "origin",
            "https://example.invalid/team/notes",
        ],
    );
    let error = runtime::send(&paths, &Action::Save(p.clone()))
        .unwrap()
        .error;
    assert!(error.unwrap().contains("shares a repository"));
    git(&work, &["remote", "remove", "origin"]);
    ask(&paths, Action::Save(p.clone()));
    git(&notes, &["config", "user.name", "Mandoor Test"]);
    git(&notes, &["config", "user.email", "fixture@example.invalid"]);
    git(&notes, &["config", "commit.gpgsign", "true"]);
    let hooks = notes.join(".git/hooks");
    fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("post-commit");
    fs::write(&hook, "#!/bin/sh\ntouch hook-ran\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fs::write(notes.join("mine.txt"), "staged by the user").unwrap();
    git(&notes, &["add", "mine.txt"]);
    let task = finish(Some("saved"));
    assert_eq!(read(&["rev-list", "--count", "HEAD"]).trim(), "1");
    let committed = read(&["show", "--name-only", "--format=%s", "HEAD"]);
    assert!(committed.contains(&format!("-task-{task}-")), "{committed}");
    assert!(!committed.contains("mine.txt") && !committed.contains("Example"));
    assert!(read(&["status", "--porcelain"]).contains("A  mine.txt"));
    assert!(!notes.join("hook-ran").exists());
    // A blocked commit keeps the file and finishes later without a duplicate.
    let lock = notes.join(".git/index.lock");
    fs::write(&lock, "").unwrap();
    let task = finish(Some("history repository"));
    fs::remove_file(&lock).unwrap();
    let deadline = Instant::now() + Duration::from_secs(9);
    while !ask(&paths, Action::Get).view.unwrap().state.tasks[&task].history_saved {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(read(&["rev-list", "--count", "HEAD"]).trim(), "2");
    fs::remove_file(notes.join("mine.txt")).unwrap();
    assert_eq!(files(&notes).len(), 4);
    // Withdrawing consent stops later summaries.
    p.history = None;
    ask(&paths, Action::Save(p));
    finish(None);
    assert_eq!(files(&notes).len(), 4);
    assert_eq!(files(&clone).len(), 0);
    assert_eq!(files(&root.join("workers")).len(), 1);
}

#[test]
fn attachments_are_private_verified_and_removed_after_use() {
    use mandoor::attachments::{self, MAX_BYTES};
    let (dir, paths, mut runtime, _root, id) = setup();
    let source = dir.path().join("limits.csv");
    fs::write(&source, "limit,3").unwrap();
    let item = attachments::import(&paths, &source).unwrap();
    let image = attachments::store(&paths, "Pasted image.png", &[137, 80, 78, 71]).unwrap();
    assert_eq!(item.name, "limits.csv");
    assert!(attachments::import(&paths, dir.path()).is_err());
    assert!(attachments::store(&paths, "empty", &[]).is_err());
    assert!(attachments::store(&paths, "big", &vec![0; MAX_BYTES as usize + 1]).is_err());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &std::path::Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(item.path(&paths).parent().unwrap()), 0o700);
        assert_eq!(mode(&item.path(&paths)), 0o600);
    }
    let error = |action: Action| runtime::send(&paths, &action).unwrap().error.unwrap();
    let mut d = draft(id, [Scenario::Pause]);
    d.attachments = vec![item.clone(), image.clone()];
    let review = ask(&paths, Action::Preview(d.clone()));
    assert!(
        review
            .checks
            .iter()
            .any(|c| c.name == "Attachments" && c.reason.contains("limits.csv (7 B)"))
    );
    // A different original is irrelevant. A different copy blocks the launch.
    fs::write(&source, "limit,9").unwrap();
    fs::write(item.path(&paths), "limit,9").unwrap();
    assert!(error(Action::LaunchReviewed(review.review_id.unwrap())).contains("Attach it again"));
    assert!(error(Action::Preview(d.clone())).contains("limits.csv"));
    fs::write(&source, "limit,3").unwrap();
    attachments::import(&paths, &source).unwrap();

    let mut codex = d.clone();
    codex.mode = RunMode::Ask;
    codex.work[0].scenario = Scenario::Complete;
    codex.work[0].assignment.agent = Some("codex".into());
    let refused = runtime::send(&paths, &Action::Preview(codex)).unwrap();
    assert!(refused.review_id.is_none());
    assert!(
        refused
            .checks
            .iter()
            .any(|c| c.name == "Attachments" && c.reason.contains("cannot receive"))
    );
    let mut escape = d.clone();
    escape.attachments[0].sha256 = "../settings.yaml".into();
    assert!(error(Action::Preview(escape)).contains("Invalid attachment"));
    let mut many = d.clone();
    many.attachments = vec![item.clone(); 11];
    assert!(error(Action::Preview(many)).contains("up to 10"));

    let task = ask(&paths, Action::Launch(d.clone())).saved.unwrap();
    let stray = attachments::store(&paths, "stray.txt", b"unused").unwrap();
    let recent = attachments::store(&paths, "recent.txt", b"draft").unwrap();
    let age = |file: &std::path::Path| {
        let old = std::time::SystemTime::now() - Duration::from_secs(25 * 60 * 60);
        let file = fs::File::options().write(true).open(file).unwrap();
        file.set_modified(old).unwrap();
    };
    for file in [&item, &image, &stray] {
        age(&file.path(&paths));
    }
    drop(runtime);
    runtime = start(&paths);
    let state = ask(&paths, Action::Get).view.unwrap().state;
    assert_eq!(state.tasks[&task].attachments, d.attachments);
    assert!(item.path(&paths).is_file() && image.path(&paths).is_file());
    assert!(recent.path(&paths).is_file());
    assert!(!stray.path(&paths).exists());

    ask(&paths, Action::Cancel(task));
    drop(runtime);
    let _runtime = start(&paths);
    assert!(!item.path(&paths).exists() && !image.path(&paths).exists());
    assert!(recent.path(&paths).is_file());
}
#[test]
fn preflight_reports_every_problem_and_blocks_launch() {
    use mandoor::preflight::Outcome;
    let (_dir, paths, _runtime, root, id) = setup();
    let mut p = ask(&paths, Action::Get).view.unwrap().state.projects[&id].clone();
    p.max_workers = Some(1);
    ask(&paths, Action::Save(p));
    let mut d = draft(id, [Scenario::Complete; 4]);
    let good = ask(&paths, Action::Preview(d.clone()));
    assert!(good.checks.iter().all(|c| c.outcome == Outcome::Passed));
    let capacity = &good.checks.last().unwrap().reason;
    assert!(capacity.contains("1 can start now. 3 will wait"));

    d.work[0].assignment.agent = Some("absent".into());
    d.work[1].assignment.role = "removed".into();
    d.work[2].assignment.agent = Some("codex".into());
    let manifest = root.join("coordinator.yaml");
    let original = fs::read_to_string(&manifest).unwrap();
    fs::write(&manifest, original.replace("name: Test", "name: Edited")).unwrap();
    let bad = runtime::send(&paths, &Action::Preview(d.clone())).unwrap();
    assert!(bad.error.unwrap().contains("more failed"));
    assert!(bad.review_id.is_none() && bad.preview.is_none());
    let failed: Vec<_> = bad
        .checks
        .iter()
        .filter(|c| c.outcome == Outcome::Failed)
        .map(|c| (c.name.as_str(), c.reason.as_str()))
        .collect();
    for (name, reason) in [
        ("Coordinator", "changed"),
        ("Worker 1", "Missing agent absent"),
        ("Worker 2", "Missing inherited role removed"),
        ("Worker 3", "read-only"),
        ("Workspace", "Isolation"),
        ("Codex CLI", "Settings"),
    ] {
        assert!(
            failed
                .iter()
                .any(|(n, r)| n.starts_with(name) && r.contains(reason)),
            "{name}: {failed:?}"
        );
    }
    assert!(bad.checks.iter().any(|c| c.outcome == Outcome::Unverified));
    // A failed review also retires the earlier token.
    let stale = Action::LaunchReviewed(good.review_id.unwrap());
    assert!(runtime::send(&paths, &stale).unwrap().error.is_some());
    d.mode = RunMode::Ask;
    let ask_mode = runtime::send(&paths, &Action::ReadOnly(d)).unwrap();
    assert!(ask_mode.error.is_some() && ask_mode.saved.is_none());
    assert!(ask_mode.checks.len() > 4);
    let state = ask(&paths, Action::Get).view.unwrap().state;
    assert!(state.tasks.is_empty());
}

#[cfg(all(feature = "desktop", debug_assertions))]
#[test]
#[ignore = "requires a native display and three simulated runs"]
fn desktop_keyboard_and_carry_forward() {
    let (dir, paths, _runtime, root, id) = setup();
    let _cli = fixture_cli(&dir);
    let rules = dir.path().join("rules");
    fs::create_dir_all(rules.join("workers")).unwrap();
    for file in ["agent.md", "coordinator.yaml", "workers/demo.md"] {
        let text = fs::read_to_string(root.join(file)).unwrap();
        fs::write(
            rules.join(file),
            text.replace("name: Test", "name: Fetched"),
        )
        .unwrap();
    }
    for args in [
        &["init", "-q"][..],
        &["add", "."],
        &[
            "-c",
            "user.name=Mandoor Test",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "fixture",
        ],
    ] {
        let status = Command::new("git")
            .arg("-C")
            .arg(&rules)
            .args(args)
            .status();
        assert!(status.unwrap().success());
    }
    let mut project = ask(&paths, Action::Get).view.unwrap().state.projects[&id].clone();
    project.context = "Scoped context".into();
    project.references.push("notes.md".into());
    fs::write(root.join("notes.md"), "Reference example").unwrap();
    ask(&paths, Action::Save(project));
    fs::write(root.join("workers/writer.md"), "# Writer").unwrap();
    ask(&paths, Action::Reload);
    let result = Command::new(test_executable(&paths))
        .arg("--smoke")
        .env("MANDOOR_DATA_DIR", dir.path())
        .env("MANDOOR_SMOKE_FLOW", &root)
        .env_remove("MANDOOR_SMOKE_HOLD")
        .status()
        .unwrap();
    assert!(result.success());
    let state = ask(&paths, Action::Get).view.unwrap().state;
    assert!(state.tasks.values().map(|t| t.mode).eq([
        RunMode::Ask,
        RunMode::Plan,
        RunMode::Task,
        RunMode::Ask
    ]));
    assert!(state.idle());
}

fn fixture_cli(dir: &tempfile::TempDir) -> std::path::PathBuf {
    let exe = dir
        .path()
        .join(format!("codex{}", std::env::consts::EXE_SUFFIX));
    let status = Command::new("rustc")
        .args([
            "--edition=2024",
            "--crate-name",
            "codex",
            "tests/fixtures/codex.rs",
            "-o",
        ])
        .arg(&exe)
        .status()
        .unwrap();
    assert!(status.success());
    exe
}

#[test]
fn codex_cli_requires_review_and_keeps_the_runtime_responsive() {
    use mandoor::config::{CODEX, Policy};
    let (dir, paths, service, root, project) = setup();
    let exe = fixture_cli(&dir);
    let mut p = ask(&paths, Action::Get).view.unwrap().state.projects[&project].clone();
    p.max_workers = Some(1);
    p.context = "Scoped context".into();
    p.references.push("notes.md".into());
    fs::write(root.join("notes.md"), "Reference example").unwrap();
    ask(&paths, Action::Save(p));
    let make = |mode, text: &str| {
        let mut d = draft(project, [Scenario::Complete]);
        d.mode = mode;
        d.description = text.into();
        d.work[0].assignment.agent = Some(CODEX.into());
        d.work[0].assignment.model = Some("fixture".into());
        d
    };
    let refused = |action| {
        runtime::send(&paths, &action)
            .unwrap()
            .error
            .expect("must be blocked")
    };
    let request = make(RunMode::Ask, "test");
    assert!(refused(Action::ReadOnly(request.clone())).contains("Settings"));
    let original = fs::read_to_string(paths.settings()).unwrap();
    fs::write(
        paths.settings(),
        format!("{original}\nidle_warning_seconds: 0\n"),
    )
    .unwrap();
    assert!(ask(&paths, Action::Reload).view.unwrap().warning.is_some());
    fs::write(
        paths.settings(),
        format!("{original}\nidle_warning_seconds: 1\n"),
    )
    .unwrap();
    assert!(ask(&paths, Action::Reload).view.unwrap().warning.is_none());
    ask(&paths, Action::ConfigureCodex(Some(exe.clone())));
    assert!(
        fs::read_to_string(paths.settings())
            .unwrap()
            .contains("codex_cli:")
    );
    assert!(refused(Action::Launch(request.clone())).contains("Review"));
    assert!(refused(Action::Preview(make(RunMode::Task, "write"))).contains("read-only"));
    let mut invalid = request.clone();
    invalid.work[0].assignment.model = Some("--bad".into());
    assert!(refused(Action::ReadOnly(invalid)).contains("model"));
    let review = ask(&paths, Action::ReadOnly(request.clone()));
    assert_eq!(review.preview.unwrap()[0].writes, Policy::Deny);
    assert!(review.saved.is_none() && !exe.with_extension("runs").exists());
    fs::write(root.join("notes.md"), "Reference example changed").unwrap();
    assert!(refused(Action::LaunchReviewed(review.review_id.unwrap())).contains("changed"));
    let review = ask(&paths, Action::ReadOnly(request.clone()));
    let mut renamed = review.view.unwrap().state.projects[&project].clone();
    renamed.name = "Renamed project".into();
    ask(&paths, Action::Save(renamed));
    assert!(refused(Action::LaunchReviewed(review.review_id.unwrap())).contains("Project changed"));
    assert!(!exe.with_extension("runs").exists());
    let launch = |d| {
        let token = ask(&paths, Action::ReadOnly(d)).review_id.unwrap();
        let result = ask(&paths, Action::LaunchReviewed(token));
        assert!(refused(Action::LaunchReviewed(token)).contains("expired"));
        let task = result.saved.unwrap();
        let worker = result.view.unwrap().state.tasks[&task].workers[0];
        (task, worker)
    };
    let wait = |id, expected| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let state = ask(&paths, Action::Get).view.unwrap().state;
            let w = &state.workers[&id];
            if w.status() == expected {
                break w.clone();
            }
            assert!(
                !w.status().terminal() && Instant::now() < deadline,
                "Expected {expected:?} but got {:?}",
                w.progress
            );
            thread::sleep(Duration::from_millis(55));
        }
    };
    let (_, id) = launch(request);
    let active = wait(id, Status::Running);
    assert!(active.backend_session.is_some());
    assert_eq!(active.progress.message, "Interim result");
    assert!(refused(Action::ConfigureCodex(None)).contains("active"));
    assert!(refused(Action::ExitIfIdle).contains("outstanding"));
    let response = ask(&paths, Action::Get);
    let view = response.view.unwrap();
    let poll = Action::Poll(view.generation, view.state.revision);
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        let update = ask(&paths, poll.clone());
        assert!(update.view.is_none(), "Quiet worker changed the journal");
        let health = &update.health[&id];
        if health.warning {
            assert!(health.process_live && health.quiet_seconds >= 1);
            assert!(update.heartbeat_ms > response.heartbeat_ms);
            break;
        }
        assert!(Instant::now() < deadline, "Expected an idle warning");
        thread::sleep(Duration::from_millis(80));
    }
    let done = wait(id, Status::Completed);
    assert!(ask(&paths, Action::Get).health.is_empty());
    assert_eq!(done.progress.message, "Final result");
    let usage = done.token_usage.as_ref().unwrap();
    assert_eq!((usage.input_tokens, usage.output_tokens), (12, 5));
    assert!(usage.cached_input_tokens.is_none());
    assert_eq!(done.backend_session, active.backend_session);
    let (_, id) = launch(make(RunMode::Ask, "duplicate"));
    let duplicate = wait(id, Status::Failed);
    assert!(duplicate.progress.message.contains("reused"));
    assert!(duplicate.backend_session.is_none());
    assert_eq!(
        wait(done.id, Status::Completed).progress.message,
        "Final result"
    );
    let mut mixed = make(RunMode::Plan, "cancel");
    mixed
        .work
        .push(draft(project, [Scenario::Pause]).work.remove(0));
    let (task, id) = launch(mixed);
    let session = wait(id, Status::Running).session;
    let stop = Action::CancelWorker {
        worker: id,
        session,
    };
    let state = ask(&paths, stop.clone()).view.unwrap().state;
    let sibling = state.tasks[&task].workers[1];
    assert_eq!(state.workers[&id].status(), Status::Stopping);
    assert_eq!(state.workers[&sibling].status(), Status::Queued);
    assert!(refused(stop).contains("cannot be cancelled"));
    wait(id, Status::Cancelled);
    wait(sibling, Status::Running);
    ask(&paths, Action::Cancel(task));
    wait(sibling, Status::Cancelled);
    let (_, id) = launch(make(RunMode::Ask, "malformed"));
    wait(id, Status::Failed);
    fs::write(exe.with_extension("offline"), "test").unwrap();
    let (_, id) = launch(make(RunMode::Ask, "lost login"));
    assert!(wait(id, Status::Failed).progress.message.contains("login"));
    fs::remove_file(exe.with_extension("offline")).unwrap();
    let mut cold = make(RunMode::Ask, "cold restart");
    cold.work.push(cold.work[0].clone());
    let (cold_task, id) = launch(cold);
    wait(id, Status::Running);
    let queued = ask(&paths, Action::Get).view.unwrap().state.tasks[&cold_task].workers[1];
    wait(queued, Status::Queued);
    drop(service);
    let _second = start(&paths);
    let interrupted = wait(id, Status::Interrupted);
    assert_eq!(
        wait(done.id, Status::Completed)
            .token_usage
            .unwrap()
            .output_tokens,
        5
    );
    assert!(interrupted.backend_session.is_some());
    assert!(interrupted.backend_pid.is_some());
    #[cfg(unix)]
    assert!(refused(Action::CloseInterrupted(id)).contains("still be active"));
    assert!(refused(Action::Resume(id)).contains("cannot resume"));
    thread::sleep(Duration::from_millis(1400));
    let state = ask(&paths, Action::Get).view.unwrap().state;
    assert_eq!(state.usage(project), (1, 1));
    assert_eq!(state.workers[&queued].status(), Status::Queued);
    assert_eq!(
        fs::read_to_string(exe.with_extension("runs"))
            .unwrap()
            .lines()
            .count(),
        5
    );
    let journal = fs::read_to_string(paths.state()).unwrap();
    for hidden in ["private-stderr", "private-data", "private-reasoning"] {
        assert!(!journal.contains(hidden));
    }
    assert!(!exe.with_extension("escaped").exists());
    let closed = ask(&paths, Action::CloseInterrupted(id))
        .view
        .unwrap()
        .state;
    assert_eq!(closed.workers[&id].status(), Status::Failed);
    assert_eq!(closed.usage(project), (1, 0));
    wait(queued, Status::Completed);
    assert_eq!(
        fs::read_to_string(exe.with_extension("runs"))
            .unwrap()
            .lines()
            .count(),
        6
    );
    assert_eq!(
        ask(&paths, Action::Get).view.unwrap().state.usage(project),
        (0, 0)
    );
    assert!(refused(Action::CloseInterrupted(id)).contains("interrupted"));
}
