#[path = "common/cli_fixture.rs"]
mod cli_fixture;
mod common;
use common::*;
use mandoor::{
    engine::*,
    runtime::{self, Action},
};
use std::{
    fs,
    process::Command,
    thread,
    time::{Duration, Instant},
};
#[test]
fn reviewed_reply_deadline_expires_without_clients_and_unblocks_the_queue() {
    let (_dir, paths, _runtime, _root, id) = setup();
    let mut project = ask(&paths, Action::Get).view.unwrap().state.projects[&id].clone();
    project.max_workers = Some(1);
    let jobs = draft(id, [Scenario::Input, Scenario::Approval]);
    let old = ask(&paths, Action::Preview(jobs.clone()))
        .review_id
        .unwrap();
    project.mock_reply_timeout_seconds = std::num::NonZeroU32::new(1);
    ask(&paths, Action::Save(project));
    assert!(
        runtime::send(&paths, &Action::LaunchReviewed(old))
            .unwrap()
            .error
            .is_some()
    );
    let review = ask(&paths, Action::Preview(jobs));
    assert!(
        review
            .checks
            .iter()
            .any(|c| c.name == "Simulation reply timeout")
    );
    let task = ask(&paths, Action::LaunchReviewed(review.review_id.unwrap()))
        .saved
        .unwrap();
    thread::sleep(Duration::from_secs(5));
    let start = Instant::now();
    loop {
        let state = ask(&paths, Action::Get).view.unwrap().state;
        assert!(state.unconfirmed.is_empty());
        if state.idle() {
            assert_eq!(state.usage(id), (0, 0));
            assert!(
                state
                    .workers
                    .values()
                    .all(|w| w.status() == Status::Failed && w.progress.request.is_none())
            );
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(12));
        thread::sleep(Duration::from_millis(100));
    }
    let timeline = ask(&paths, Action::Timeline(task)).timeline.unwrap();
    assert_eq!(
        timeline
            .entries
            .iter()
            .filter(|e| e.kind == mandoor::timeline::Kind::Problem
                && e.reason
                    .as_ref()
                    .is_some_and(|r| r.source == Author::Rule && r.text.contains("expired")))
            .count(),
        2
    );
}

#[test]
fn timeline_keeps_both_attempts_after_restart_and_role_rename() {
    use mandoor::timeline::Kind as EventKind;

    let (_dir, paths, runtime, root, project) = setup();
    let task = ask(&paths, Action::Launch(draft(project, [Scenario::Fail])))
        .saved
        .unwrap();
    let wait = |worker, status| {
        let start = Instant::now();
        while ask(&paths, Action::Get).view.unwrap().state.workers[&worker].status() != status {
            assert!(
                start.elapsed() < Duration::from_secs(15),
                "Waiting for {status:?}"
            );
            thread::sleep(Duration::from_millis(120));
        }
    };
    let first = task * 100;
    wait(first, Status::Failed);
    ask(&paths, Action::Retry(first));
    wait(first + 1, Status::Completed);
    let read = || ask(&paths, Action::Timeline(task)).timeline.unwrap();
    let original = read();
    let attempts: Vec<_> = original
        .entries
        .iter()
        .filter(|e| e.kind == EventKind::Delegation)
        .collect();
    assert_eq!(attempts.len(), 2);
    for (index, event) in attempts.iter().enumerate() {
        assert_eq!(event.worker, Some(first + index as Id));
        assert!(event.text.starts_with("QA #"));
        assert!(
            event
                .detail
                .as_ref()
                .unwrap()
                .starts_with("Role demo · Agent ")
        );
        assert!(event.reason.is_some());
    }
    assert!(attempts[1].at > attempts[0].at);
    assert_eq!(attempts[0].detail, attempts[1].detail);
    assert!(
        original
            .entries
            .iter()
            .any(|e| e.worker == Some(first) && e.kind == EventKind::Problem && e.reason.is_some())
    );
    drop(runtime);
    let _restarted = start(&paths);
    fs::write(root.join("workers/demo.md"), "# Renamed role").unwrap();
    let current = ask(&paths, Action::Reload).view.unwrap();
    assert_eq!(
        current.coordinator.unwrap().roles["demo"].name,
        "Renamed role"
    );
    assert_eq!(read(), original);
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
        Scenario::Approval,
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
            == 8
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
    // One approval closes while another stays live for the same role.
    let closed = &state.workers[&state.tasks[&task].workers[3]];
    ask(
        &paths,
        Action::CancelWorker {
            worker: closed.id,
            session: closed.session,
        },
    );
    let late = Action::Reply(Reply {
        worker: closed.id,
        session: closed.session,
        request: closed.progress.request.as_ref().unwrap().id,
        answer: Answer::Decision(true),
    });
    assert!(runtime::send(&paths, &late).unwrap().error.is_some());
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
        let mut delivery = common::draft(
            id,
            [Scenario::Input, Scenario::Approval, Scenario::Approval],
        );
        delivery.description = "Mandoor isolated delivery fixture".into();
        let keyboard = ask(&paths, Action::Launch(delivery)).saved.unwrap();
        let result = Command::new(test_executable(&paths))
            .arg("--smoke")
            .env("MANDOOR_SMOKE_ANSWERS", "1")
            .env("MANDOOR_SMOKE_REPLY_TASK", keyboard.to_string())
            .env("MANDOOR_DATA_DIR", _dir.path())
            .status()
            .unwrap();
        assert!(result.success(), "GPUI smoke flow failed");
        let snapshot = ask(&paths, Action::Get).view.unwrap().state;
        assert!(
            !fs::read_to_string(paths.state())
                .unwrap()
                .contains("temporary local draft")
        );
        let timeline = ask(&paths, Action::Timeline(keyboard)).timeline.unwrap();
        use mandoor::timeline::Outcome;
        assert_eq!(
            timeline
                .receipts
                .values()
                .map(|r| r.outcome)
                .collect::<Vec<_>>(),
            [
                Outcome::Reply(ReplyResult::Answered),
                Outcome::ApprovalConfirmed,
                Outcome::Reply(ReplyResult::Rejected),
            ]
        );
        assert!(
            !fs::read_to_string(paths.state())
                .unwrap()
                .contains("isolated delivery answer")
        );
        assert_eq!(
            snapshot.tasks[&task]
                .workers
                .iter()
                .filter(|id| snapshot.workers[id].progress.request.is_some())
                .count(),
            7
        );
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
        "## Outcomes",
        "It waits for no other work",
        "## Timeline",
        "delegated by you",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    let header = text.split("---\n").nth(1).unwrap();
    let header: serde_json::Value = serde_saphyr::from_str(header).unwrap();
    assert_eq!(header["task"], task);
    assert_eq!(header["workers"][0]["role"], "demo");
    for private in [
        "private-context",
        "private-work",
        "private-role",
        "Test persistence",
        "stdout",
        "stderr",
        "## Prompt",
    ] {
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
    use mandoor::{config::AssignmentField, preflight::Repair};
    for target in [
        Repair::Worker(0, AssignmentField::Agent),
        Repair::Worker(1, AssignmentField::Role),
        Repair::Worker(2, AssignmentField::Agent),
        Repair::Codex,
    ] {
        assert!(
            bad.checks
                .iter()
                .any(|c| c.repair == Some(target) && c.outcome == Outcome::Failed),
            "{target:?}"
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
fn desktop_git(root: &std::path::Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(root)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgSign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[cfg(all(feature = "desktop", debug_assertions))]
#[test]
#[ignore = "requires a native display and a temporary Git repository"]
fn desktop_timeline_handoffs_and_revisions() {
    let (dir, paths, first, root, project) = setup();
    let git = |args: &[&str]| desktop_git(&root, args);
    git(&["init", "-q"]);
    git(&["add", "."]);
    git(&["commit", "-qm", "baseline"]);
    let before = git(&["rev-parse", "HEAD"]);
    let mut job = draft(project, [Scenario::Fail, Scenario::Edit, Scenario::Edit]);
    job.work[1].after = vec![0];
    job.work[2].after = vec![1];
    let review = ask(&paths, Action::Preview(job));
    let task = ask(&paths, Action::LaunchReviewed(review.review_id.unwrap()))
        .saved
        .unwrap();
    let wait = |ready: &dyn Fn(&State) -> bool| {
        let since = Instant::now();
        loop {
            let state = ask(&paths, Action::Get).view.unwrap().state;
            if ready(&state) {
                break state;
            }
            assert!(
                since.elapsed() < Duration::from_secs(35),
                "Statuses: {:?}",
                state
                    .workers
                    .values()
                    .map(Worker::status)
                    .collect::<Vec<_>>()
            );
            thread::sleep(Duration::from_millis(120));
        }
    };
    wait(&|s| s.workers[&(task * 100)].status() == Status::Failed);
    ask(&paths, Action::Retry(task * 100));
    let state = wait(&State::idle);
    assert!(state.matches(&state.tasks[&task], Status::Completed));
    let branch = format!("mandoor/{task}/combined");
    let latest = git(&["rev-parse", &branch]);
    let previous = git(&["rev-parse", &format!("{branch}^1")]);
    assert_ne!(previous, before);
    drop(first);
    let _restarted = start(&paths);
    let result = Command::new(test_executable(&paths))
        .arg("--smoke")
        .env("MANDOOR_DATA_DIR", dir.path())
        .env("MANDOOR_SMOKE_PREVIOUS", previous)
        .env_remove("MANDOOR_SMOKE_HOLD")
        .status()
        .unwrap();
    assert!(result.success(), "Timeline interaction failed");
    let after = ask(&paths, Action::Get).view.unwrap().state;
    assert_eq!(after.revision, state.revision);
    assert_eq!(git(&["rev-parse", &branch]), latest);
    assert_eq!(git(&["rev-parse", "HEAD"]), before);
    assert!(git(&["status", "--porcelain"]).is_empty());
}

#[cfg(all(feature = "desktop", debug_assertions))]
#[test]
#[ignore = "requires a native display and a disposable repository"]
fn desktop_checkpoint_handoff() {
    let (dir, paths, _runtime, root, project) = setup();
    fs::write(
        root.join("workers/writer.md"),
        "# Writer\nExisting parser example",
    )
    .unwrap();
    let manifest = root.join("coordinator.yaml");
    let text = fs::read_to_string(&manifest).unwrap().replace(
        "agents: []",
        "agents:\n  - {id: lab, name: Lab, adapter: mock, model: null}",
    );
    fs::write(&manifest, text).unwrap();
    ask(&paths, Action::Reload);
    desktop_git(&root, &["init", "-q"]);
    desktop_git(&root, &["add", "."]);
    desktop_git(&root, &["commit", "-qm", "baseline"]);
    let mut job = draft(project, [Scenario::Steps, Scenario::Edit]);
    job.work[0].assignment.agent = Some("lab".into());
    job.work[1].scope = vec!["elsewhere".into()];
    let review = ask(&paths, Action::Preview(job));
    ask(&paths, Action::LaunchReviewed(review.review_id.unwrap()));
    let since = Instant::now();
    let state = || ask(&paths, Action::Get).view.unwrap().state;
    let ready = |s: State| {
        s.workers.values().any(|w| s.can_hand_off(w))
            && s.workers.values().any(Worker::needs_consent)
    };
    while !ready(state()) {
        assert!(since.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_millis(80));
    }
    let result = Command::new(test_executable(&paths))
        .arg("--smoke")
        .env("MANDOOR_DATA_DIR", dir.path())
        .env("MANDOOR_SMOKE_HANDOFF", "1")
        .env_remove("MANDOOR_SMOKE_HOLD")
        .status()
        .unwrap();
    assert!(result.success(), "Handoff interaction failed");
    let workers: Vec<_> = state().workers.into_values().collect();
    // Two more ran for the updates, four for a rejected result and three for
    // a changed plan. Two share a token budget, one needs approval to start,
    // one fails its check, four repeat that failure and two are killed after
    // an approval.
    assert_eq!(workers.len(), 23);
    assert!(
        workers[3]
            .config
            .context
            .contains("Stop after the first check")
    );
    assert_eq!(workers[1].kill_label(), Some("Killed"));
    let place = &workers[1].workspace.as_ref().unwrap().place;
    assert_eq!(*place, Place::Removed);
    assert_eq!(workers[2].config.agent, "mock");
    assert_eq!(workers[2].checkpoint.as_ref().unwrap().agent, "lab");
}

#[cfg(all(feature = "desktop", debug_assertions))]
#[test]
#[ignore = "requires a native display and three simulated runs"]
fn desktop_keyboard_and_carry_forward() {
    let (dir, paths, _runtime, root, id) = setup();
    let _cli = fixture_cli(&dir);
    let _providers = provider_fixtures(&dir);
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
    let manifest = root.join("coordinator.yaml");
    fs::write(&manifest, fs::read_to_string(&manifest).unwrap().replace("agents: []", "agents:\n  - id: lab\n    name: Test profile\n    adapter: mock\n    models: [first-model, second-model]")).unwrap();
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
    cli_fixture::install("codex", &exe);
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
    let steer = mandoor::steer::Draft {
        task: active.task,
        workers: vec![id],
        text: "Look at the limit first".into(),
        ..Default::default()
    };
    assert!(refused(Action::ReviewUpdate(steer)).contains("has no live input"));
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
    // A kill reaches the process and its child the same way.
    let (task, id) = launch(make(RunMode::Ask, "kill then cancel"));
    wait(id, Status::Running);
    ask(&paths, Action::Kill { task, worker: None });
    assert_eq!(wait(id, Status::Cancelled).kill_label(), Some("Killed"));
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
        6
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
        7
    );
    assert_eq!(
        ask(&paths, Action::Get).view.unwrap().state.usage(project),
        (0, 0)
    );
    assert!(refused(Action::CloseInterrupted(id)).contains("interrupted"));
}

#[test]
fn account_quota_restart_and_reviewed_switch_are_isolated() {
    use mandoor::accounts::Account;
    use mandoor::config::{CODEX, Origin};
    let (dir, paths, first, root, id) = setup();
    let exe = fixture_cli(&dir);
    ask(&paths, Action::ConfigureCodex(Some(exe.clone())));
    let rejected = |action| {
        runtime::send(&paths, &action)
            .unwrap()
            .error
            .expect("must refuse")
    };
    let register = |n: u8| {
        let home = dir.path().join(format!("fake-home-{n}"));
        fs::create_dir(&home).unwrap();
        let account = Account::new(&format!("private-profile-{n}"), &home).unwrap();
        ask(&paths, Action::AddAccount(account.clone()));
        account
    };
    let a = register(1);
    let b = register(2);
    assert!(rejected(Action::AddAccount(a.clone())).contains("unique"));
    let mut alias = a.clone();
    alias.label = "other".into();
    assert!(rejected(Action::AddAccount(alias)).contains("own Codex home"));
    let mut project = ask(&paths, Action::Get).view.unwrap().state.projects[&id].clone();
    project.max_workers = Some(1);
    project.agent = Some(CODEX.into());
    project.model = Some("fixture".into());
    project.context = "Scoped context".into();
    project.references.push("notes.md".into());
    fs::write(root.join("notes.md"), "Reference example").unwrap();
    let history = dir.path().join("sample-history");
    fs::create_dir(&history).unwrap();
    project.history = Some(history.clone());
    project.account = Some(a.label.clone());
    assert!(rejected(Action::Save(project.clone())).contains("registered account"));
    project.account = Some(b.id());
    project.overrides.entry("demo".into()).or_default().account = Some(a.id());
    ask(&paths, Action::Save(project));
    assert!(rejected(Action::RemoveAccount(a.id())).contains("defaults"));
    fs::write(a.home.join("exhausted"), "").unwrap();
    let mut d = draft(id, [Scenario::Complete; 3]);
    d.description = "profile isolation".into();
    d.mode = RunMode::Ask;
    d.work[2].assignment.account = Some(b.id());
    let preview = ask(&paths, Action::ReadOnly(d.clone()));
    let configs = preview.preview.unwrap();
    assert_eq!(configs[0].sources.account, Origin::Worker);
    assert_eq!(configs[2].sources.account, Origin::Assignment);
    assert_eq!(configs[0].account, Some(a.id()));
    assert_eq!(configs[2].account, Some(b.id()));
    let launch = ask(&paths, Action::LaunchReviewed(preview.review_id.unwrap()));
    let task = launch.saved.unwrap();
    let ids = launch.view.unwrap().state.tasks[&task].workers.clone();
    let wait = |worker, status| {
        let until = Instant::now() + Duration::from_secs(12);
        loop {
            let state = ask(&paths, Action::Get).view.unwrap().state;
            let w = &state.workers[&worker];
            if w.status() == status {
                break state;
            }
            assert!(
                !w.status().terminal() && Instant::now() < until,
                "Expected {status:?}, got {:?}",
                w.progress
            );
            thread::sleep(Duration::from_millis(80));
        }
    };
    let state = wait(ids[2], Status::Completed);
    assert!(state.workers[&ids[0]].quota_blocked());
    assert!(state.workers[&ids[1]].quota_blocked());
    assert!(state.workers[&ids[1]].backend_pid.is_none());
    assert!(state.matches(&state.tasks[&task], Status::WaitingInput));
    assert_eq!(state.usage(id), (0, 0));
    assert!(rejected(Action::Remove(id)).contains("active"));
    assert!(rejected(Action::Retry(ids[0])).contains("retried"));
    let sent = |a: &Account| fs::read(a.home.join("sent")).unwrap().len();
    assert_eq!((sent(&a), sent(&b)), (1, 1));
    drop(first);
    let second = start(&paths);
    let after = ask(&paths, Action::Get).view.unwrap().state;
    assert!(after.workers[&ids[0]].quota_blocked());
    assert_eq!(
        after.workers[&ids[0]].backend_session,
        state.workers[&ids[0]].backend_session
    );
    fs::write(a.home.join("signed-out"), "").unwrap();
    assert!(mandoor::codex::inspect_account(&exe, Some(&a)).is_err());
    mandoor::codex::inspect_account(&exe, Some(&b)).unwrap();
    let switch = |worker| Action::ReviewAccount {
        worker,
        account: Some(b.id()),
    };
    assert!(
        rejected(Action::ReviewAccount {
            worker: ids[0],
            account: Some(a.id())
        })
        .contains("another")
    );
    let review = ask(&paths, switch(ids[0]));
    let stale = review.review_id.unwrap();
    assert_eq!(review.preview.unwrap()[0].account, Some(b.id()));
    fs::write(root.join("notes.md"), "Reference example changed").unwrap();
    assert!(rejected(Action::LaunchReviewed(stale)).contains("changed"));
    fs::write(root.join("notes.md"), "Reference example").unwrap();
    assert_eq!((sent(&a), sent(&b)), (1, 1));
    for &old in &ids[..2] {
        let reviewed = ask(&paths, switch(old)).review_id.unwrap();
        let result = ask(&paths, Action::LaunchReviewed(reviewed));
        assert_eq!(result.saved, Some(task));
        assert!(rejected(Action::LaunchReviewed(reviewed)).contains("expired"));
        let current = result.view.unwrap().state.workers[&old]
            .replaced_by
            .unwrap();
        let finished = wait(current, Status::Completed);
        assert_eq!(finished.workers[&old].config.account, Some(a.id()));
        assert_eq!(finished.workers[&current].config.account, Some(b.id()));
        assert!(rejected(switch(old)).contains("quota-blocked"));
    }
    let deadline = Instant::now() + Duration::from_secs(8);
    while !ask(&paths, Action::Get).view.unwrap().state.tasks[&task].history_saved {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(100));
    }
    drop(second);
    let _third = start(&paths);
    let final_state = ask(&paths, Action::Get).view.unwrap().state;
    assert!(final_state.matches(&final_state.tasks[&task], Status::Completed));
    assert_eq!(final_state.workers.len(), 5);
    assert_eq!((sent(&a), sent(&b)), (1, 3));
    let timeline = ask(&paths, Action::Timeline(task)).timeline.unwrap();
    assert_eq!(timeline.receipts.len(), 2);
    for &old in &ids[..2] {
        let replacement = final_state.workers[&old].replaced_by.unwrap();
        let mut links = timeline.entries.iter().filter(|e| e.replaces == Some(old));
        let delegation = links.next().unwrap();
        assert_eq!(delegation.kind, mandoor::timeline::Kind::Delegation);
        assert_eq!(delegation.worker, Some(replacement));
        assert!(links.next().is_none());
    }
    assert!(
        timeline
            .receipts
            .values()
            .all(|r| r.outcome == mandoor::timeline::Outcome::AccountSwitched)
    );
    assert_eq!(
        timeline
            .entries
            .iter()
            .filter(|e| e.text.contains("changed the account"))
            .count(),
        2
    );
    let summary = fs::read_to_string(
        fs::read_dir(history)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path(),
    )
    .unwrap();
    for text in [
        &summary,
        &fs::read_to_string(paths.state()).unwrap(),
        &fs::read_to_string(root.join("coordinator.yaml")).unwrap(),
    ] {
        for hidden in ["private-profile-", "fake-home-", "private-provider-data"] {
            assert!(!text.contains(hidden));
        }
    }
    assert!(!summary.contains(&a.id()) && !summary.contains(&b.id()));
    for private in [
        "Test persistence",
        "Final result",
        "Interim result",
        "Reference example",
    ] {
        assert!(!summary.contains(private));
    }
}

#[test]
fn queued_plan_keeps_one_proposer_across_review_switch_and_restart() {
    use mandoor::{
        accounts::{Account, DEFAULT},
        config::{CODEX, Origin},
    };
    let (dir, paths, first, root, id) = setup();
    let exe = fixture_cli(&dir);
    ask(&paths, Action::ConfigureCodex(Some(exe.clone())));
    let home = dir.path().join("fake-home-plan");
    fs::create_dir(&home).unwrap();
    let profile = Account::new("Planning", &home).unwrap();
    ask(&paths, Action::AddAccount(profile.clone()));
    let mut project = ask(&paths, Action::Get).view.unwrap().state.projects[&id].clone();
    project.max_workers = Some(1);
    project.account = Some(profile.id());
    project.context = "Scoped context".into();
    project.references.push("notes.md".into());
    fs::write(root.join("notes.md"), "Reference example").unwrap();
    ask(&paths, Action::Save(project));
    let blocker = ask(&paths, Action::Launch(draft(id, [Scenario::Input])))
        .saved
        .unwrap();
    let mut plan = draft(id, [Scenario::Complete]);
    plan.mode = RunMode::Plan;
    plan.description = "Prepare a proposal".into();
    plan.work[0].assignment.agent = Some(CODEX.into());
    plan.work[0].assignment.model = Some("fixture".into());
    let review = ask(&paths, Action::ReadOnly(plan));
    let config = &review.preview.unwrap()[0];
    assert_eq!(config.account, Some(profile.id()));
    assert_eq!(config.sources.account, Origin::Project);
    let task = ask(&paths, Action::LaunchReviewed(review.review_id.unwrap()))
        .saved
        .unwrap();
    let old = task * 100;
    let review = ask(
        &paths,
        Action::ReviewAccount {
            worker: old,
            account: None,
        },
    );
    assert_eq!(review.preview.unwrap()[0].account, None);
    let request = Action::LaunchReviewed(review.review_id.unwrap());
    let view = ask(&paths, request).view.unwrap();
    let current = view.state.workers[&old].replaced_by.unwrap();
    assert_eq!(view.state.tasks[&task].proposer(), Some(current));
    let next = &view.state.workers[&current];
    assert_eq!(next.status(), Status::Queued);
    assert_eq!(
        next.assignment.as_ref().unwrap().account.as_deref(),
        Some(DEFAULT)
    );
    assert_eq!(next.config.account, None);
    assert!(!exe.with_extension("runs").exists());
    drop(first);
    let _second = start(&paths);
    let state = ask(&paths, Action::Get).view.unwrap().state;
    assert_eq!(state.tasks[&task].proposer(), Some(current));
    assert_eq!(state.workers[&current].status(), Status::Queued);
    ask(&paths, Action::Cancel(blocker));
    let until = Instant::now() + Duration::from_secs(12);
    loop {
        let state = ask(&paths, Action::Get).view.unwrap().state;
        let worker = &state.workers[&current];
        if worker.status().terminal() {
            assert_eq!(worker.status(), Status::Completed, "{:?}", worker.progress);
            assert!(state.matches(&state.tasks[&task], Status::Completed));
            break;
        }
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(60));
    }
    assert!(!home.join("sent").exists());
    assert_eq!(
        fs::read_to_string(exe.with_extension("runs")).unwrap(),
        "run\n"
    );
}

#[test]
fn incomplete_clients_and_lost_acknowledgements_do_not_stall_workers() {
    use mandoor::{platform::UnixStream, timeline::Outcome};
    use std::io::Write;
    let (_dir, paths, first, _root, id) = setup();
    let task = ask(
        &paths,
        Action::Launch(draft(
            id,
            [Scenario::Input, Scenario::Approval, Scenario::Approval],
        )),
    )
    .saved
    .unwrap();

    // Leave two requests mid-frame. Worker ticks and independent clients
    // must continue before either three-second socket timeout elapses.
    let since = Instant::now();
    let stalled = [0, 1].map(|_| {
        let mut socket = UnixStream::connect(paths.socket()).unwrap();
        socket.write_all(b"[").unwrap();
        socket
    });
    let state = loop {
        let state = ask(&paths, Action::Get).view.unwrap().state;
        assert!(
            since.elapsed() < Duration::from_secs(3),
            "A partial command blocked worker polling"
        );
        if state.workers.values().all(|w| w.progress.request.is_some()) {
            break state;
        }
        thread::sleep(Duration::from_millis(50));
    };
    let reply = |index: usize, answer| {
        let w = &state.workers[&state.tasks[&task].workers[index]];
        Reply {
            worker: w.id,
            session: w.session,
            request: w.progress.request.as_ref().unwrap().id,
            answer,
        }
    };
    let text = reply(0, Answer::Text("private dropped response".into()));
    let approval = reply(1, Answer::Decision(true));
    let other = reply(2, Answer::Decision(false));
    // A partial approval is never a decision, even when a client disconnects.
    let mut partial = UnixStream::connect(paths.socket()).unwrap();
    let frame = runtime::frame(&Action::Reply(other.clone())).unwrap();
    partial.write_all(&frame[..frame.len() - 1]).unwrap();
    partial.shutdown(std::net::Shutdown::Write).unwrap();
    // Keep the read halves alive until the server has accepted both writes.
    // Neither client reads its response. Only the journal establishes delivery.
    let unread = [&text, &approval].map(|r| {
        let mut socket = UnixStream::connect(paths.socket()).unwrap();
        let frame = runtime::frame(&Action::Reply(r.clone())).unwrap();
        socket.write_all(&frame).unwrap();
        socket.shutdown(std::net::Shutdown::Write).unwrap();
        socket
    });
    let deadline = Instant::now() + Duration::from_secs(6);
    let recorded = loop {
        let view = ask(&paths, Action::Timeline(task)).timeline.unwrap();
        if view.receipts.len() == 2 {
            break view;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(30));
    };
    assert_eq!(
        recorded.receipts[&text.request].outcome,
        Outcome::Reply(ReplyResult::Answered)
    );
    assert_eq!(
        recorded.receipts[&approval.request].outcome,
        Outcome::ApprovalConfirmed
    );
    drop((stalled, partial, unread));
    drop(first);
    let _second = start(&paths);
    for r in [text, approval] {
        assert!(
            runtime::send(&paths, &Action::Reply(r))
                .unwrap()
                .error
                .is_some()
        );
    }
    let after = ask(&paths, Action::Timeline(task)).timeline.unwrap();
    assert_eq!(recorded.receipts, after.receipts);
    let state = ask(&paths, Action::Reply(other.clone()))
        .view
        .unwrap()
        .state;
    assert_eq!(state.workers[&other.worker].status(), Status::Cancelled);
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
    assert!(
        !fs::read_to_string(paths.state())
            .unwrap()
            .contains("private dropped response")
    );
}

#[cfg(feature = "desktop")]
#[test]
#[ignore = "requires a native display and two isolated mock releases"]
fn desktop_release_queues_keep_both_candidates_distinct() {
    use mandoor::config::Policy;
    let (dir, paths, service, root, project) = setup();
    let git = |args: &[&str]| desktop_git(&root, args);
    git(&["init", "-q"]);
    git(&["add", "."]);
    git(&["commit", "-qm", "baseline"]);
    let before = git(&["rev-parse", "HEAD"]);
    let tasks = [Scenario::Edit, Scenario::Flood].map(|author| {
        let mut d = draft(project, [author, Scenario::Flood]);
        d.description = "Isolated keyboard release".into();
        d.release = true;
        d.work[1].after = vec![0];
        d.work[1].assignment.writes = Policy::Deny;
        ask(&paths, Action::Launch(d)).saved.unwrap()
    });
    let deadline = Instant::now() + Duration::from_secs(15);
    let state = loop {
        let state = ask(&paths, Action::Get).view.unwrap().state;
        if tasks
            .iter()
            .all(|id| state.awaiting_release(&state.tasks[id]))
        {
            break state;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(80));
    };
    let candidates = tasks.map(|id| state.candidate(&state.tasks[&id]).unwrap());
    let tip = git(&["rev-parse", &format!("mandoor/{}/combined", tasks[0])]);
    assert_eq!(
        state.workers[&(tasks[0] * 100 + 1)]
            .review
            .as_ref()
            .unwrap()
            .commit,
        tip
    );
    assert!(
        Command::new(test_executable(&paths))
            .arg("--smoke")
            .env("MANDOOR_DATA_DIR", dir.path())
            .env("MANDOOR_SMOKE_RELEASES", "1")
            .status()
            .unwrap()
            .success()
    );
    drop(service);
    let _again = start(&paths);
    let state = ask(&paths, Action::Get).view.unwrap().state;
    assert!(state.idle());
    for (index, id) in tasks.into_iter().enumerate() {
        let task = &state.tasks[&id];
        let decision = task.decision.as_ref().unwrap();
        assert_eq!(decision.candidate, candidates[index]);
        assert_eq!(
            decision.combined_commit.as_ref(),
            (index == 0).then_some(&tip)
        );
        assert_eq!(decision.approved, index == 0);
        assert!(!state.awaiting_release(task));
        let duplicate = Action::Release {
            task: id,
            candidate: candidates[index].clone(),
            approved: index != 0,
        };
        assert!(runtime::send(&paths, &duplicate).unwrap().error.is_some());
    }
    assert_eq!(git(&["rev-parse", "HEAD"]), before);
    assert!(git(&["status", "--porcelain"]).is_empty());
    let events = Engine::load(&paths).unwrap().journal.events;
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e.change, Change::Release(..)))
            .count(),
        2
    );
}

fn provider_fixtures(dir: &tempfile::TempDir) -> mandoor::providers::Installations {
    use mandoor::providers::{Installation, Provider};
    let suffix = std::env::consts::EXE_SUFFIX;
    let binary = dir.path().join(format!("provider-fixture{suffix}"));
    cli_fixture::install("providers", &binary);
    Provider::ALL
        .into_iter()
        .map(|provider| {
            let path = dir.path().join(format!("{}{suffix}", provider.id()));
            fs::copy(&binary, &path).unwrap();
            let install = Installation {
                path,
                model: Some(if provider == Provider::Claude {
                    "sonnet".into()
                } else {
                    "demo/test-model".into()
                }),
                provider: (provider == Provider::Hermes).then(|| "demo".into()),
            };
            (provider, install)
        })
        .collect()
}

#[test]
fn stalled_provider_check_can_be_cancelled_or_time_out_without_blocking_others() {
    use mandoor::providers::Provider;
    use std::sync::atomic::{AtomicBool, Ordering};
    let (dir, paths, _runtime, _root, _id) = setup();
    let installations = provider_fixtures(&dir);
    let mode = dir.path().join("mode");
    let ready = dir.path().join("waiting");
    fs::write(&mode, "hang").unwrap();
    let claude = &installations[&Provider::Claude];
    for cancel in [true, false] {
        let stop = AtomicBool::default();
        thread::scope(|scope| {
            let handle = scope.spawn(|| {
                if cancel {
                    Provider::Claude
                        .signed_in_until(claude, &stop)
                        .map(|_| String::new())
                } else {
                    Provider::Claude.inspect(claude)
                }
            });
            let deadline = Instant::now() + Duration::from_secs(5);
            while !ready.is_file() {
                assert!(Instant::now() < deadline);
                thread::sleep(Duration::from_millis(20));
            }
            let lock = fs::File::open(dir.path().join("checking")).unwrap();
            assert!(matches!(lock.try_lock(), Err(fs::TryLockError::WouldBlock)));
            assert!(
                ask(&paths, Action::Get)
                    .view
                    .unwrap()
                    .state
                    .tasks
                    .is_empty()
            );
            assert!(
                Provider::Hermes
                    .inspect(&installations[&Provider::Hermes])
                    .is_ok()
            );
            assert!(!handle.is_finished());
            if cancel {
                stop.store(true, Ordering::Relaxed);
            }
            let error = handle.join().unwrap().unwrap_err();
            let reason = if cancel { "cancelled" } else { "timed out" };
            assert!(format!("{error:#}").contains(reason));
            lock.try_lock().unwrap();
        });
        fs::remove_file(&ready).unwrap();
    }
    fs::write(mode, "").unwrap();
    assert!(Provider::Claude.inspect(claude).is_ok());
    assert!(!dir.path().join("status-ran").exists());
    assert!(!dir.path().join("unexpected-command").exists());
}

#[test]
fn provider_setup_is_explicit_private_and_never_dispatches_tasks() {
    use mandoor::providers::Provider;
    let (dir, paths, service, root, _project) = setup();
    let manifest = fs::read(root.join("coordinator.yaml")).unwrap();
    let installations = provider_fixtures(&dir);
    let mode = |value: &str| fs::write(dir.path().join("mode"), value).unwrap();
    assert!(
        ask(&paths, Action::Get)
            .view
            .unwrap()
            .provider_clis
            .is_empty()
    );
    for (&provider, install) in &installations {
        mode("");
        let version = provider.inspect(install).unwrap();
        assert_eq!(
            version,
            if provider == Provider::Claude {
                "2.1.358"
            } else {
                "1.1.1"
            }
        );
        let status = dir.path().join("status-ran");
        assert!(!status.exists());
        ask(
            &paths,
            Action::ConfigureProvider(provider, Some(install.clone())),
        );
        assert!(!status.exists());
        assert!(provider.signed_in(install).unwrap());
        assert!(status.exists());
        mode("off");
        assert!(!provider.signed_in(install).unwrap());
        mode("signed-out");
        let result = provider.signed_in(install);
        if provider == Provider::Claude {
            assert!(!result.unwrap());
            for failure in ["false-positive", "status-error"] {
                mode(failure);
                let err = provider.signed_in(install).unwrap_err();
                assert!(!format!("{err:#}").contains("PRIVATE"));
            }
        } else {
            assert!(result.is_err());
        }
        mode("ambiguous");
        assert!(provider.signed_in(install).is_err());
        fs::remove_file(status).unwrap();
        for invalid in ["missing", "wrong", "excess", "failed"] {
            mode(invalid);
            let e = provider.inspect(install).unwrap_err();
            assert!(!format!("{e:#}").contains("PRIVATE-DIAGNOSTIC-DETAIL"));
        }
        for model in ["--settings", "bad\nname", "https://example.invalid"] {
            let mut bad = install.clone();
            bad.model = Some(model.into());
            assert!(
                runtime::send(&paths, &Action::ConfigureProvider(provider, Some(bad)))
                    .unwrap()
                    .error
                    .is_some()
            );
        }
        assert!(!dir.path().join("unexpected-command").exists());
    }
    drop(service);
    let settings = fs::read_to_string(paths.settings()).unwrap();
    assert!(!settings.contains("PRIVATE-DIAGNOSTIC-DETAIL"));
    assert!(!settings.contains("loggedIn"));
    assert!(settings.contains("provider_clis:"));
    assert!(!paths.0.join("settings.json").exists());
    let _again = start(&paths);
    let view = ask(&paths, Action::Get).view.unwrap();
    assert_eq!(view.provider_clis, installations);
    assert!(view.codex_cli.is_none() && view.state.tasks.is_empty());
    ask(&paths, Action::ConfigureProvider(Provider::Claude, None));
    let view = ask(&paths, Action::Get).view.unwrap();
    assert_eq!(view.provider_clis.len(), 1);
    assert_eq!(
        view.provider_clis[&Provider::Hermes],
        installations[&Provider::Hermes]
    );
    ask(&paths, Action::ConfigureProvider(Provider::Hermes, None));
    assert!(
        !fs::read_to_string(paths.settings())
            .unwrap()
            .contains("provider_clis")
    );
    assert_eq!(fs::read(root.join("coordinator.yaml")).unwrap(), manifest);
    assert!(!dir.path().join("status-ran").exists());
}

#[test]
fn local_provider_previews_resolve_context_without_granting_a_launch() {
    use mandoor::config::{Origin, Policy};
    let (dir, paths, _runtime, root, id) = setup();
    let providers = provider_fixtures(&dir);
    let manifest = root.join("coordinator.yaml");
    let source = fs::read_to_string(&manifest).unwrap().replace("agents: []",
        "agents:\n  - id: local-review\n    name: Private review\n    adapter: hermes\n    model: inherited/model");
    fs::write(&manifest, &source).unwrap();
    fs::write(root.join("private.md"), "project-only synthetic context").unwrap();
    ask(&paths, Action::Reload);
    for (&provider, install) in &providers {
        ask(
            &paths,
            Action::ConfigureProvider(provider, Some(install.clone())),
        );
    }
    let initial = ask(&paths, Action::Get).view.unwrap();
    let revision = initial.state.revision;
    let journal = fs::read(paths.state()).unwrap();
    let original = draft(id, [Scenario::Complete]);
    let old = ask(&paths, Action::Preview(original.clone()))
        .review_id
        .unwrap();
    let refuse = |action| {
        let out = runtime::send(&paths, &action).unwrap();
        assert!(out.error.is_some() && out.saved.is_none() && out.review_id.is_none());
    };
    for mode in [RunMode::Ask, RunMode::Plan] {
        for (&provider, install) in &providers {
            let mut job = original.clone();
            job.mode = mode;
            job.work[0].assignment.agent = Some(provider.id().into());
            job.work[0].assignment.references.push("private.md".into());
            job.work[0].assignment.instructions = "check locally".into();
            let out = ask(&paths, Action::ReadOnly(job.clone()));
            assert!(out.preview_only && out.review_id.is_none() && out.saved.is_none());
            let resolved = &out.preview.unwrap()[0];
            assert_eq!(resolved.adapter, provider.id());
            assert_eq!(resolved.writes, Policy::Deny);
            assert_eq!(Some(&resolved.model), install.model.as_ref());
            assert_eq!(resolved.sources.model, Origin::Settings);
            assert!(resolved.context.contains("project-only synthetic context"));
            assert!(resolved.context.contains("check locally"));
            assert!(out.checks.iter().any(|c| c.reason.contains("Preview only")));
            refuse(Action::LaunchReviewed(old));
            refuse(Action::LaunchReviewed(0));
            refuse(Action::Launch(job.clone()));
            job.work[0].assignment.model = Some("override-1".into());
            let custom = ask(&paths, Action::Preview(job.clone()));
            let selected = &custom.preview.unwrap()[0];
            assert_eq!(selected.model, "override-1");
            assert_eq!(selected.sources.model, Origin::Assignment);
            job.work[0].assignment.model = Some("--bad".into());
            refuse(Action::Preview(job.clone()));
            job.work[0].assignment.model = None;
            job.mode = RunMode::Task;
            refuse(Action::Launch(job.clone()));
            refuse(Action::Preview(job));
        }
    }
    let mut mixed = draft(id, [Scenario::Complete; 3]);
    mixed.mode = RunMode::Plan;
    mixed.work[0].assignment.agent = Some("claude".into());
    mixed.work[1].assignment.agent = Some("local-review".into());
    let result = ask(&paths, Action::ReadOnly(mixed.clone()));
    assert!(result.preview_only && result.saved.is_none());
    let resolved = result.preview.unwrap();
    assert_eq!(resolved[1].model, "inherited/model");
    assert_eq!(resolved[1].sources.model, Origin::Profile);
    mixed.work[2].assignment.agent = Some("codex".into());
    refuse(Action::ReadOnly(mixed));
    let end = ask(&paths, Action::Get).view.unwrap().state;
    assert!(end.tasks.is_empty() && end.workers.is_empty());
    assert_eq!(end.revision, revision);
    assert_eq!(fs::read(paths.state()).unwrap(), journal);
    assert_eq!(fs::read_to_string(manifest).unwrap(), source);
    assert!(!dir.path().join("status-ran").exists());
    assert!(!dir.path().join("unexpected-command").exists());
}

#[test]
fn project_memory_is_private_reviewed_and_checked_against_files() {
    use mandoor::{
        config::{MOCK, Project},
        memory::{Kind, Note},
    };
    let (dir, paths, service, root, id) = setup();
    fs::write(root.join("billing.md"), "version one").unwrap();
    let coordinator = fs::read(root.join("coordinator.yaml")).unwrap();
    let revision = ask(&paths, Action::Get).view.unwrap().state.revision;
    let refuse = |action| {
        runtime::send(&paths, &action)
            .unwrap()
            .error
            .expect("must be refused")
    };
    let note = |text: &str, files: &[&str]| Note {
        text: text.into(),
        files: files.iter().map(Into::into).collect(),
        ..Default::default()
    };
    let save = |note| ask(&paths, Action::Remember(id, note)).saved.unwrap();
    let invoices = save(Note {
        why: "Finance confirmed it".into(),
        ..note("Invoices keep their original currency", &["billing.md"])
    });
    let login = save(Note {
        kind: Kind::Constraint,
        ..note("Login codes expire after ten minutes", &[])
    });
    for bad in [
        note("  ", &[]),
        note("token ghp_0123456789abcdefghij", &[]),
        note("outside", &["../secret.txt"]),
        note("missing", &["nowhere.md"]),
    ] {
        refuse(Action::Remember(id, bad));
    }
    refuse(Action::Remember(id + 1, note("other project", &[])));
    // Notes are not events, so they can really be forgotten.
    assert_eq!(
        ask(&paths, Action::Get).view.unwrap().state.revision,
        revision
    );
    let file = paths.0.join(format!("memory/{id}.yaml"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &std::path::Path| p.metadata().unwrap().permissions().mode() & 0o77;
        assert_eq!(mode(file.parent().unwrap()), 0);
        assert_eq!(mode(&file), 0);
    }
    drop(service);
    let _again = start(&paths);

    let mut job = draft(id, [Scenario::Complete, Scenario::Complete]);
    job.description = "Sort the invoices".into();
    let review = |job: &Draft| ask(&paths, Action::Preview(job.clone()));
    let found = review(&job);
    assert_eq!(found.memory.len(), 1, "Unrelated notes stay out");
    assert!(found.memory[0].used && found.memory[0].stale.is_empty());
    for config in found.preview.unwrap() {
        assert!(
            config
                .context
                .contains("Invoices keep their original currency")
        );
        assert!(config.context.contains("Finance confirmed it"));
        assert!(config.context.contains("They approve nothing"));
        assert!(!config.context.contains("Login codes"));
    }
    // A changed file makes the note doubtful and the open review invalid.
    fs::write(root.join("billing.md"), "version two").unwrap();
    assert!(refuse(Action::LaunchReviewed(found.review_id.unwrap())).contains("changed"));
    let found = review(&job);
    assert_eq!(
        found.memory[0].stale,
        [std::path::PathBuf::from("billing.md")]
    );
    let check = found.checks.iter().find(|c| c.name == "Project memory");
    assert_eq!(check.unwrap().outcome, mandoor::preflight::Outcome::Warning);
    assert!(
        found.preview.unwrap()[0]
            .context
            .contains("check them first: billing.md")
    );
    // Leaving a note out, or all of them, is part of the reviewed prompt.
    job.without = vec![invoices];
    let found = review(&job);
    assert!(!found.memory[0].used);
    assert!(!found.preview.unwrap()[0].context.contains("Project memory"));
    job.without.clear();
    job.no_memory = true;
    let found = review(&job);
    assert!(found.memory.is_empty());
    assert!(!found.preview.unwrap()[0].context.contains("Project memory"));
    job.no_memory = false;

    // A correction replaces the text and the file version. Its ID stays.
    let corrected = save(Note {
        id: Some(invoices),
        ..note("Invoices use the customer currency", &["billing.md"])
    });
    assert_eq!(corrected, invoices);
    let found = review(&job);
    assert!(found.memory[0].stale.is_empty());
    // Relinking to a new version of the same file may leave the visible
    // prompt identical, but the pinned evidence must be reviewed again.
    fs::write(root.join("billing.md"), "version three").unwrap();
    save(Note {
        id: Some(invoices),
        ..note("Invoices use the customer currency", &["billing.md"])
    });
    assert!(
        refuse(Action::LaunchReviewed(found.review_id.unwrap())).contains("Project Memory changed")
    );
    assert!(
        ask(&paths, Action::Get)
            .view
            .unwrap()
            .state
            .tasks
            .is_empty()
    );
    let found = review(&job);
    let out = ask(&paths, Action::LaunchReviewed(found.review_id.unwrap()));
    let state = out.view.unwrap().state;
    let task = &state.tasks[&out.saved.unwrap()];
    assert!(task.memory.contains("customer currency") && !task.memory.contains("original"));
    for worker in &task.workers {
        assert!(state.workers[worker].config.context.ends_with(&task.memory));
    }
    ask(&paths, Action::Cancel(task.id));

    // An unreadable store stops the launch until the user decides.
    let stored = fs::read_to_string(&file).unwrap();
    fs::write(&file, "broken: [").unwrap();
    assert!(refuse(Action::Preview(job.clone())).contains("Project Memory"));
    refuse(Action::Remember(id, note("must not replace the file", &[])));
    assert_eq!(fs::read_to_string(&file).unwrap(), "broken: [");
    job.no_memory = true;
    assert!(review(&job).review_id.is_some());
    job.no_memory = false;
    fs::write(&file, stored).unwrap();

    let left = ask(
        &paths,
        Action::Forget {
            project: id,
            note: invoices,
        },
    );
    assert_eq!(left.memory.len(), 1);
    assert!(!fs::read_to_string(&file).unwrap().contains("Invoices"));
    assert!(review(&job).memory.is_empty());
    let next = save(note("Invoices are archived monthly", &[]));
    assert!(next > login, "An old ID must not return");

    // Another project never sees these notes. Removal deletes them.
    let second = dir.path().join("Second");
    fs::create_dir(&second).unwrap();
    let other = Project {
        root: second.canonicalize().unwrap(),
        name: "Second".into(),
        agent: Some(MOCK.into()),
        ..Default::default()
    };
    let other = ask(&paths, Action::Save(other)).saved.unwrap();
    let mut elsewhere = job.clone();
    elsewhere.project = other;
    assert!(review(&elsewhere).memory.is_empty());
    ask(&paths, Action::Remove(id));
    assert!(!file.exists());
    assert_eq!(
        fs::read(root.join("coordinator.yaml")).unwrap(),
        coordinator
    );
}

#[test]
fn interview_asks_only_about_gaps_and_keeps_confirmed_answers() {
    use mandoor::{
        memory::{Kind, Note},
        preflight::Outcome,
    };
    let (_dir, paths, service, root, id) = setup();
    fs::write(root.join("billing.md"), "version one").unwrap();
    let preview = |job: &Draft| ask(&paths, Action::Preview(job.clone()));
    let outcome = |out: &runtime::Response| {
        let check = out.checks.iter().find(|c| c.name == "Open questions");
        check.map(|c| c.outcome)
    };
    let tasks = || ask(&paths, Action::Get).view.unwrap().state.tasks.len();
    let mut job = draft(id, [Scenario::Complete]);

    // A clear brief has no interview, and a mock Plan starts at once.
    job.description = "Add refunds\nAccept: totals match the ledger".into();
    let clear = preview(&job);
    assert!(clear.questions.is_empty() && outcome(&clear).is_none());
    job.mode = RunMode::Plan;
    let plan = ask(&paths, Action::ReadOnly(job.clone()));
    assert!(plan.saved.is_some() && plan.review_id.is_none());

    // One open criterion holds the Plan for a review. Ask has no interview.
    job.description = "Add refunds\nAccept: TBD".into();
    let held = ask(&paths, Action::ReadOnly(job.clone()));
    assert!(held.saved.is_none() && held.review_id.is_some());
    assert_eq!(held.questions.len(), 1);
    assert_eq!(held.questions[0].text, "Accept: TBD");
    assert_eq!(outcome(&held), Some(Outcome::Warning));
    assert_eq!(tasks(), 1);
    job.mode = RunMode::Ask;
    assert!(ask(&paths, Action::ReadOnly(job.clone())).saved.is_some());
    job.mode = RunMode::Plan;
    let held = ask(&paths, Action::ReadOnly(job.clone()));
    let open = Action::LaunchReviewed(held.review_id.unwrap());
    assert!(ask(&paths, open).saved.is_some(), "The user may go ahead");

    // A related open note is asked as well. Answering saves nothing yet.
    let question = Note {
        kind: Kind::Question,
        text: "Who signs refunds?".into(),
        files: vec!["billing.md".into()],
        ..Default::default()
    };
    let question = ask(&paths, Action::Remember(id, question)).saved.unwrap();
    job.mode = RunMode::Task;
    let asked = preview(&job);
    assert_eq!(asked.questions.len(), 2);
    for (q, a) in asked.questions.iter().zip(["Totals match", "Finance"]) {
        job.description = mandoor::interview::answer(&job.description, &q.text, a);
    }
    job.remember = true;
    let ready = preview(&job);
    assert_eq!(outcome(&ready), Some(Outcome::Passed));
    let notes = || ask(&paths, Action::Memory(id)).memory;
    assert_eq!(notes().len(), 1);
    assert_eq!(notes()[0].entry.kind, Kind::Question);
    // A key never becomes a note, and the launch waits.
    let mut leak = job.clone();
    leak.description = mandoor::interview::answer(
        "Add refunds\nWhich login?",
        "Which login?",
        "ghp_0123456789abcdefghij",
    );
    let refused = runtime::send(&paths, &Action::Preview(leak)).unwrap();
    assert!(refused.error.unwrap().contains("Save answers"));

    let ready = preview(&job);
    let out = ask(&paths, Action::LaunchReviewed(ready.review_id.unwrap()));
    let task = out.saved.unwrap();
    let state = out.view.unwrap().state;
    assert!(state.tasks[&task].description.contains("Answer: Finance"));
    let saved = notes();
    assert_eq!(saved.len(), 2);
    for note in &saved {
        assert_eq!(note.entry.kind, Kind::Decision);
        assert_eq!(note.entry.task, Some(task));
    }
    let finance = saved.iter().find(|n| n.entry.text == "Finance").unwrap();
    assert_eq!(finance.entry.id, question, "It replaces the open question");
    assert_eq!(finance.entry.files.len(), 1, "The linked file stays");

    // The next related brief reuses both answers, also after a restart.
    drop(service);
    let _again = start(&paths);
    job.remember = false;
    job.description = "Change refunds\nAccept: TBD\nWho signs refunds?".into();
    let reused = preview(&job);
    assert!(reused.questions.is_empty());
    let context = &reused.preview.unwrap()[0].context;
    assert!(context.contains("Totals match") && context.contains("Finance"));
    // A changed file, a left out note or a forgotten one opens it again.
    fs::write(root.join("billing.md"), "version two").unwrap();
    assert_eq!(preview(&job).questions[0].text, "Who signs refunds?");
    fs::write(root.join("billing.md"), "version one").unwrap();
    job.without = vec![question];
    assert_eq!(preview(&job).questions.len(), 1);
    job.without.clear();
    job.no_memory = true;
    assert_eq!(preview(&job).questions.len(), 2);
    job.no_memory = false;
    ask(
        &paths,
        Action::Forget {
            project: id,
            note: question,
        },
    );
    assert_eq!(preview(&job).questions.len(), 1);
}

#[test]
fn a_kill_covers_every_open_state_and_spares_other_work() {
    let (_dir, paths, service, _root, id) = setup();
    let mut project = ask(&paths, Action::Get).view.unwrap().state.projects[&id].clone();
    project.max_workers = Some(7);
    ask(&paths, Action::Save(project));
    let mut job = draft(
        id,
        [
            Scenario::Pause,
            Scenario::Approval,
            Scenario::Input,
            Scenario::Disconnect,
            Scenario::Pause,
            Scenario::Complete,
        ],
    );
    job.work[5].after = vec![0];
    let task = ask(&paths, Action::Launch(job)).saved.unwrap();
    let spare = ask(&paths, Action::Launch(draft(id, [Scenario::Pause])))
        .saved
        .unwrap();
    let worker = |n: Id| task * 100 + n;
    let state = || ask(&paths, Action::Get).view.unwrap().state;
    let wait = |ready: &dyn Fn(&State) -> bool| {
        let since = Instant::now();
        loop {
            let now = state();
            if ready(&now) {
                return now;
            }
            assert!(since.elapsed() < Duration::from_secs(12));
            thread::sleep(Duration::from_millis(50));
        }
    };
    let before = wait(&|s| {
        let is = |n, status| s.workers[&worker(n)].status() == status;
        is(0, Status::Running)
            && is(1, Status::WaitingApproval)
            && is(2, Status::WaitingInput)
            && is(3, Status::Interrupted)
    });
    assert_eq!(before.usage(id).0, 6);
    let kill = |worker| Action::Kill { task, worker };
    let refuse = |action| {
        runtime::send(&paths, &action)
            .unwrap()
            .error
            .expect("must be refused")
    };
    refuse(kill(Some(spare * 100)));
    // One worker. Only the item behind it is held.
    ask(&paths, kill(Some(worker(0))));
    let now = wait(&|s| s.workers[&worker(0)].kill_label() == Some("Killed"));
    assert!(now.held(&now.workers[&worker(5)]));
    assert_eq!(now.workers[&worker(1)].status(), Status::WaitingApproval);
    assert_eq!(now.workers[&worker(4)].status(), Status::Running);
    assert_eq!(now.usage(id).0, 5);
    refuse(kill(Some(worker(0))));
    refuse(Action::Retry(worker(0)));
    // Then everything that is left, with a restart in between.
    ask(&paths, kill(None));
    drop(service);
    let _again = start(&paths);
    let now = wait(&|s| {
        (0..6).all(|n| {
            let w = &s.workers[&worker(n)];
            w.kill_label() == Some("Killed") && w.progress.request.is_none()
        })
    });
    assert!(now.matches(&now.tasks[&task], Status::Cancelled));
    assert_eq!(now.workers[&(spare * 100)].status(), Status::Running);
    assert_eq!(now.usage(id).0, 1);
    assert!(refuse(kill(None)).contains("Nothing is left"));
}

#[test]
fn a_module_suggests_its_specialization_and_the_user_decides() {
    let (_dir, paths, _service, root, id) = setup();
    for (role, name) in [
        ("developer", "Developer"),
        ("backend", "Backend Developer"),
        ("rust", "Rust Developer"),
        ("game", "Game Developer"),
        ("godot", "Godot Developer"),
    ] {
        fs::write(root.join(format!("workers/{role}.md")), format!("# {name}")).unwrap();
    }
    let manifest = root.join("coordinator.yaml");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(
        &manifest,
        text + "specializations:
  backend: {parent: developer, files: [Cargo.toml]}
  rust: {parent: backend, files: [Cargo.toml]}
  game: {parent: developer}
  godot: {parent: game, files: [project.godot]}
",
    )
    .unwrap();
    ask(&paths, Action::Reload);
    for folder in ["game/scenes", "server/src", "docs"] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    fs::write(root.join("game/project.godot"), "").unwrap();
    fs::write(root.join("server/Cargo.toml"), "").unwrap();
    let plan = |items: &[(&str, &[&str])]| {
        let mut job = draft(id, vec![Scenario::Complete; items.len()]);
        for (work, (role, scope)) in job.work.iter_mut().zip(items) {
            work.assignment.role = (*role).into();
            work.scope = scope.iter().map(|s| (*s).into()).collect();
        }
        job
    };
    let suggest = |job: Draft| {
        let found = ask(&paths, Action::Preview(job)).suggestions;
        found
            .into_iter()
            .map(|s| {
                (
                    s.work,
                    s.role,
                    s.evidence.to_str().unwrap().replace('\\', "/"),
                )
            })
            .collect::<Vec<_>>()
    };
    let game = |work| (work, "godot".to_owned(), "game/project.godot".to_owned());
    let mixed = plan(&[
        ("developer", &["game/scenes"]),
        // The most specific of two roles that name the same file.
        ("developer", &["server/src/main.rs"]),
        // Another branch of the same family.
        ("backend", &["game"]),
        // No answer: two modules, no scope, no manifest, another family, and
        // a role that already fits.
        ("developer", &["game", "server"]),
        ("developer", &[]),
        ("developer", &["docs"]),
        ("demo", &["game"]),
        ("godot", &["game"]),
    ]);
    let server = (1, "rust".to_owned(), "server/Cargo.toml".to_owned());
    assert_eq!(suggest(mixed.clone()), [game(0), server, game(2)]);

    // A disabled role is never offered, and never enabled.
    let saved = ask(&paths, Action::Get).view.unwrap().state.projects[&id].clone();
    let mut without = saved.clone();
    without.overrides.insert(
        "godot".into(),
        mandoor::config::WorkerSettings {
            disabled: true,
            ..Default::default()
        },
    );
    ask(&paths, Action::Save(without));
    assert!(suggest(plan(&[("developer", &["game"])])).is_empty());
    ask(&paths, Action::Save(saved));

    // Starting without the suggestion keeps the assignment of the user.
    let launch = |job| {
        let task = ask(&paths, Action::Launch(job)).saved.unwrap();
        let state = ask(&paths, Action::Get).view.unwrap().state;
        state.workers[&(task * 100)].config.clone()
    };
    let kept = launch(plan(&[("developer", &["game"])]));
    assert_eq!((kept.role.as_str(), kept.parents.len()), ("developer", 0));
    let taken = launch(plan(&[("godot", &["game"])]));
    assert_eq!(taken.parents, ["Developer", "Game Developer"]);
    for name in ["# Developer", "# Game Developer", "# Godot Developer"] {
        assert_eq!(taken.context.matches(name).count(), 1, "{name}");
    }

    // Failed work can move to another specialization.
    let mut job = plan(&[("developer", &["game"])]);
    job.work[0].scenario = Scenario::Fail;
    let task = ask(&paths, Action::Launch(job)).saved.unwrap();
    let worker = task * 100;
    let since = Instant::now();
    let state = || ask(&paths, Action::Get).view.unwrap().state;
    while state().workers[&worker].status() != Status::Failed {
        assert!(since.elapsed() < Duration::from_secs(12));
        thread::sleep(Duration::from_millis(50));
    }
    ask(&paths, Action::Reassign(worker, "godot".into()));
    let next = state().workers[&worker].replaced_by.unwrap();
    assert_eq!(state().workers[&next].config.parents, taken.parents);
}

#[test]
fn updates_reach_only_their_recipients_once_and_survive_a_restart() {
    use mandoor::steer::{self, Receipt};

    let (_dir, paths, runtime, root, project) = setup();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/auth.rs"), "fn parse_token() {}").unwrap();
    let mut job = draft(
        project,
        [Scenario::Complete, Scenario::Pause, Scenario::Complete],
    );
    job.work[2].after = vec![0];
    let task = ask(&paths, Action::Launch(job)).saved.unwrap();
    let (api, page, tester) = (task * 100, task * 100 + 1, task * 100 + 2);
    let state = || ask(&paths, Action::Get).view.unwrap().state;
    let wait = |what: &str, done: &dyn Fn(&State) -> bool| {
        let since = Instant::now();
        while !done(&state()) {
            assert!(since.elapsed() < Duration::from_secs(20), "Waiting: {what}");
            thread::sleep(Duration::from_millis(20));
        }
    };
    let receipts = |state: &State, task: Id, update: usize| -> Vec<(Id, Receipt)> {
        state.tasks[&task].updates[update]
            .deliveries
            .iter()
            .map(|d| (d.to.worker, d.receipt))
            .collect()
    };
    let review = |draft: &steer::Draft| ask(&paths, Action::ReviewUpdate(draft.clone())).update;
    let refused = |action: Action| runtime::send(&paths, &action).unwrap().error.unwrap();

    // One of two workers with the same role. The file counts as it was shown.
    let mut add = steer::Draft {
        task,
        workers: vec![page],
        text: "Reuse the existing token parser".into(),
        references: vec!["src/auth.rs".into()],
        ..Default::default()
    };
    let shown = review(&add).unwrap();
    assert!(shown.message.contains("fn parse_token() {}"));
    assert!(
        state().tasks[&task].updates.is_empty(),
        "A review sends nothing"
    );
    fs::write(root.join("src/auth.rs"), "fn parse_token_v2() {}").unwrap();
    assert!(refused(Action::SendUpdate(shown)).contains("Review the update again"));
    assert!(state().tasks[&task].updates.is_empty());
    let once = review(&add).unwrap();
    ask(&paths, Action::SendUpdate(once.clone()));
    assert!(refused(Action::SendUpdate(once)).contains("Review the update again"));
    assert_eq!(state().tasks[&task].updates.len(), 1);
    wait("the first receipt", &|s| {
        receipts(s, task, 0) == [(page, Receipt::Acknowledged)]
    });

    // A correction for everybody. Queued work holds it until it starts.
    add.references.clear();
    add.workers = vec![api, page, tester];
    add.replaces = "Reuse the existing token parser".into();
    add.text = "Write a PRIVATE-PARSER".into();
    ask(&paths, Action::SendUpdate(review(&add).unwrap()));
    wait("a sent update", &|s| {
        receipts(s, task, 1)[1].1 == Receipt::Sent
    });
    drop(runtime);
    let _restarted = start(&paths);
    let after = state();
    let found = receipts(&after, task, 1);
    assert_eq!(found[1], (page, Receipt::Unconfirmed));
    assert_eq!(found[2], (tester, Receipt::Queued));
    assert_eq!(receipts(&after, task, 0), [(page, Receipt::Acknowledged)]);
    wait("the tester", &|s| {
        let w = &s.workers[&tester];
        let got = receipts(s, task, 1)[2].1 == Receipt::Acknowledged;
        assert!(got || matches!(w.status(), Status::Queued | Status::Starting));
        got && w.status() == Status::Completed
    });
    // Nothing was sent again, and no other worker was told.
    let end = state();
    assert_eq!(receipts(&end, task, 1)[1].1, Receipt::Unconfirmed);
    assert_eq!(end.tasks[&task].updates.len(), 2);
    let told = ask(&paths, Action::Timeline(task)).timeline.unwrap();
    let text = serde_json::to_string(&told).unwrap();
    assert!(text.contains("You sent a correction to"));
    assert!(text.contains("It was not sent again"));
    assert!(!text.contains("PRIVATE-PARSER") && !text.contains("token parser"));

    // Finished work, strangers and repeated names are refused.
    for (workers, why) in [
        (vec![api], "can no longer receive"),
        (vec![page, page], "once"),
        (vec![page, 7], "not in this task"),
        (vec![], "Choose who"),
    ] {
        add.workers = workers;
        assert!(
            refused(Action::ReviewUpdate(add.clone())).contains(why),
            "{why}"
        );
    }

    // A kill closes what was still queued. The review goes stale with it.
    let mut job = draft(project, [Scenario::Pause, Scenario::Complete]);
    job.work[1].after = vec![0];
    let second = ask(&paths, Action::Launch(job)).saved.unwrap();
    let queued = second * 100 + 1;
    add.task = second;
    add.workers = vec![queued];
    let shown = review(&add).unwrap();
    ask(&paths, Action::SendUpdate(shown.clone()));
    ask(
        &paths,
        Action::Kill {
            task: second,
            worker: Some(queued),
        },
    );
    assert_eq!(receipts(&state(), second, 0), [(queued, Receipt::Failed)]);
    assert!(refused(Action::SendUpdate(shown)).contains("can no longer receive"));
    thread::sleep(Duration::from_millis(900));
    assert_eq!(receipts(&state(), second, 0), [(queued, Receipt::Failed)]);
}

#[test]
fn update_attachments_are_bound_to_the_review_and_the_queued_recipient() {
    use mandoor::{
        attachments,
        steer::{self, Receipt},
    };
    let (_dir, paths, runtime, _root, project) = setup();
    let task = ask(
        &paths,
        Action::Launch(draft(project, [Scenario::Pause, Scenario::Pause])),
    )
    .saved
    .unwrap();
    let first = task * 100;
    let peer = first + 1;
    let state = || ask(&paths, Action::Get).view.unwrap().state;
    let wait = |ready: &dyn Fn(&State) -> bool| {
        let since = Instant::now();
        while !ready(&state()) {
            assert!(since.elapsed() < Duration::from_secs(15));
            thread::sleep(Duration::from_millis(25));
        }
    };
    wait(&|s| {
        [first, peer]
            .iter()
            .all(|id| s.workers[id].status() == Status::Running)
    });
    ask(
        &paths,
        Action::Pause {
            task,
            worker: Some(first),
        },
    );
    wait(&|s| s.workers[&first].hold_label() == Some("Paused"));
    let copy = || {
        attachments::store(
            &paths,
            "PRIVATE-picture.png",
            include_bytes!("../assets/icon-dev.png"),
        )
        .unwrap()
    };
    let image = copy();
    let mut draft = steer::Draft {
        task,
        workers: vec![first],
        text: "See the attached example".into(),
        attachments: vec![image.clone()],
        ..Default::default()
    };
    let refuse = |action: Action| runtime::send(&paths, &action).unwrap().error.unwrap();
    let review = |d: &steer::Draft| ask(&paths, Action::ReviewUpdate(d.clone())).update.unwrap();
    let mut invalid = draft.clone();
    invalid.attachments.push(image.clone());
    assert!(refuse(Action::ReviewUpdate(invalid)).contains("Duplicate"));
    let mut invalid = draft.clone();
    invalid.attachments[0].bytes += 1;
    assert!(refuse(Action::ReviewUpdate(invalid)).contains("Attach it again"));

    let shown = review(&draft);
    fs::write(image.path(&paths), "changed").unwrap();
    assert!(refuse(Action::SendUpdate(shown)).contains("Attach it again"));
    assert!(state().tasks[&task].updates.is_empty());
    copy();
    let shown = review(&draft);
    ask(&paths, Action::SendUpdate(shown.clone()));
    let held = &state().tasks[&task].updates[0];
    assert_eq!(held.attachments, std::slice::from_ref(&image));
    assert_eq!(held.deliveries.len(), 1);
    assert_eq!(held.deliveries[0].to.worker, first);
    assert_eq!(held.deliveries[0].receipt, Receipt::Queued);

    // Startup cleanup must keep copies needed by an unfinished update.
    let old = std::time::SystemTime::now() - Duration::from_secs(25 * 3600);
    fs::File::options()
        .write(true)
        .open(image.path(&paths))
        .unwrap()
        .set_modified(old)
        .unwrap();
    drop(runtime);
    let _restarted = start(&paths);
    assert!(image.path(&paths).exists());
    assert!(refuse(Action::SendUpdate(shown)).contains("Review the update again"));
    draft.workers = vec![peer];
    ask(&paths, Action::SendUpdate(review(&draft)));
    wait(&|s| s.tasks[&task].updates[1].deliveries[0].receipt == Receipt::Acknowledged);
    fs::remove_file(image.path(&paths)).unwrap();
    ask(
        &paths,
        Action::Continue {
            task,
            worker: Some(first),
        },
    );
    wait(&|s| s.tasks[&task].updates[0].deliveries[0].receipt == Receipt::AttachmentUnavailable);
    let timeline = ask(&paths, Action::Timeline(task)).timeline.unwrap();
    let text = serde_json::to_string(&timeline).unwrap();
    assert!(text.contains("attachment was missing"));
    assert!(!text.contains("PRIVATE") && !text.contains(&image.sha256));
    ask(&paths, Action::Cancel(task));
}

#[test]
fn paused_work_keeps_its_place_and_resumes_with_the_correction() {
    use mandoor::steer::{self, Receipt};

    let (_dir, paths, runtime, _root, project) = setup();
    let mut job = draft(
        project,
        [Scenario::Complete, Scenario::Complete, Scenario::Input],
    );
    job.work[1].after = vec![0];
    let task = ask(&paths, Action::Launch(job)).saved.unwrap();
    let (first, next, asking) = (task * 100, task * 100 + 1, task * 100 + 2);
    let state = || ask(&paths, Action::Get).view.unwrap().state;
    let wait = |what: &str, done: &dyn Fn(&State) -> bool| {
        let since = Instant::now();
        while !done(&state()) {
            assert!(since.elapsed() < Duration::from_secs(20), "Waiting: {what}");
            thread::sleep(Duration::from_millis(40));
        }
    };
    let refused = |action: Action| runtime::send(&paths, &action).unwrap().error.unwrap();
    let one = Some(first);
    wait("a running worker", &|s| {
        s.workers[&first].status() == Status::Running
    });
    ask(&paths, Action::Pause { task, worker: one });
    assert!(refused(Action::Pause { task, worker: one }).contains("can pause"));
    wait("the pause", &|s| {
        s.workers[&first].hold_label() == Some("Paused")
    });

    // An update waits for the worker. The pause itself survives a restart.
    let correction = steer::Draft {
        task,
        workers: vec![first],
        replaces: "Write a parser".into(),
        text: "Reuse the parser".into(),
        ..Default::default()
    };
    let shown = ask(&paths, Action::ReviewUpdate(correction))
        .update
        .unwrap();
    ask(&paths, Action::SendUpdate(shown));
    drop(runtime);
    let _restarted = start(&paths);
    // Longer than the worker needs to finish. Unrelated work goes on.
    wait("the other worker", &|s| {
        s.workers[&asking].status() == Status::WaitingInput
    });
    thread::sleep(Duration::from_millis(5500));
    let held = state();
    let w = &held.workers[&first];
    assert_eq!(
        (w.status(), w.hold_label()),
        (Status::Running, Some("Paused"))
    );
    assert!(w.occupies_slot());
    assert_eq!(held.workers[&next].status(), Status::Queued);
    let receipt = |s: &State| s.tasks[&task].updates[0].deliveries[0].receipt;
    assert_eq!(receipt(&held), Receipt::Queued);

    ask(&paths, Action::Continue { task, worker: one });
    wait("the corrected result", &|s| {
        let done = s.workers[&first].status() == Status::Completed;
        assert!(!done || receipt(s) == Receipt::Acknowledged);
        done
    });
    assert!(refused(Action::Continue { task, worker: None }).contains("Nothing is paused"));

    // The whole task: queued work never starts, and a kill takes precedence.
    ask(&paths, Action::Pause { task, worker: None });
    wait("all pauses", &|s| {
        s.workers[&asking].hold_label() == Some("Paused")
    });
    ask(
        &paths,
        Action::Kill {
            task,
            worker: Some(asking),
        },
    );
    wait("the kill", &|s| {
        s.workers[&asking].kill_label() == Some("Killed")
    });
    assert!(state().workers[&asking].hold.is_none());
    let told = ask(&paths, Action::Timeline(task)).timeline.unwrap();
    let text = serde_json::to_string(&told).unwrap();
    assert!(text.contains("You paused QA") && text.contains("You resumed QA"));
}

#[test]
fn a_task_starts_only_when_its_decisions_and_checks_are_settled() {
    use mandoor::criteria::{Criterion, Progress};

    let (_dir, paths, _service, root, project) = setup();
    fs::write(root.join("workers/tester.md"), "# Tester").unwrap();
    fs::write(root.join("workers/other.md"), "# Other").unwrap();
    ask(&paths, Action::Reload);
    let mut job = draft(project, vec![Scenario::Complete; 3]);
    job.description =
        "Export filtered orders as CSV.\nAll matching orders or only this page?".into();
    job.work[2].assignment.role = "tester".into();
    job.work[2].after = vec![0];
    let criterion = |text: &str, owner, verifier| Criterion {
        output: None,
        text: text.into(),
        check: format!("Run the {text} check"),
        owner,
        verifier,
    };
    job.criteria = vec![
        criterion("export", Some(0), Some(2)),
        criterion("button", Some(1), None),
    ];
    job.required = vec!["All matching orders or only this page?".into()];
    let look = |job: &Draft| runtime::send(&paths, &Action::Preview(job.clone())).unwrap();
    let blocked = |job: &Draft, why: &str| {
        let seen = look(job);
        let error = seen.error.unwrap();
        assert!(error.contains(why), "{error}");
        assert!(seen.review_id.is_none());
    };

    // Plan may leave the decision open. Task may not.
    let mut plan = job.clone();
    plan.mode = RunMode::Plan;
    plan.criteria.clear();
    plan.work.truncate(1);
    assert!(look(&plan).error.is_none());
    blocked(&job, "Need input · All matching orders");
    let mut edited = job.clone();
    edited.description = "Export filtered orders as CSV.".into();
    let held = look(&edited);
    assert!(held.review_id.is_none() && held.error.is_some());
    assert_eq!(held.questions[0].text, job.required[0]);
    edited.description += "\nall matching orders or only this page?\nAnswer: Everything";
    assert!(look(&edited).error.is_none());
    let mut later = job.clone();
    later.required.clear();
    assert!(look(&later).error.is_none());
    job.description += "\nAnswer: All matching orders";
    assert!(look(&job).error.is_none());

    // Every gap is refused, in a review and in a direct launch.
    let change = |edit: &dyn Fn(&mut Draft)| {
        let mut job = job.clone();
        edit(&mut job);
        job
    };
    for (bad, why) in [
        (
            change(&|d| d.criteria[0].check = " ".into()),
            "1 has no check",
        ),
        (change(&|d| d.criteria[1].owner = None), "2 has no owner"),
        (
            change(&|d| d.criteria[0].verifier = Some(0)),
            "its own author",
        ),
        (
            change(&|d| d.criteria[1].verifier = Some(2)),
            "must wait for worker 2",
        ),
        (change(&|d| d.criteria[0].owner = Some(9)), "missing worker"),
        (
            change(&|d| d.criteria[0].text.clear()),
            "Describe criterion 1",
        ),
    ] {
        blocked(&bad, why);
        let direct = runtime::send(&paths, &Action::Launch(bad)).unwrap();
        assert!(direct.error.unwrap().contains(why), "{why}");
    }
    assert!(
        ask(&paths, Action::Get)
            .view
            .unwrap()
            .state
            .tasks
            .is_empty()
    );

    // Each worker gets its own part, and a new attempt gets it again.
    job.work[0].scenario = Scenario::Fail;
    let review = look(&job).review_id.unwrap();
    let task = ask(&paths, Action::LaunchReviewed(review)).saved.unwrap();
    let state = || ask(&paths, Action::Get).view.unwrap().state;
    let wait = |what: &str, done: &dyn Fn(&State) -> bool| {
        let since = Instant::now();
        while !done(&state()) {
            assert!(since.elapsed() < Duration::from_secs(20), "Waiting: {what}");
            thread::sleep(Duration::from_millis(50));
        }
    };
    let (export, button, tester) = (task * 100, task * 100 + 1, task * 100 + 2);
    let now = state();
    let context = |id: Id| now.workers[&id].config.context.clone();
    assert!(context(export).contains("You deliver") && context(export).contains("export check"));
    assert!(!context(export).contains("button check"));
    assert!(context(button).contains("button check") && !context(button).contains("export check"));
    assert!(context(tester).contains("You check independently"));
    assert!(!context(tester).contains("You deliver"));
    let at = |s: &State, n: usize| s.progress(&s.tasks[&task], n);
    wait("the failure", &|s| at(s, 0) == Progress::Stopped);
    ask(&paths, Action::Reassign(export, "other".into()));
    let next = state().workers[&export].replaced_by.unwrap();
    assert!(
        state().workers[&next]
            .config
            .context
            .contains("export check")
    );
    // A finished owner is a report. Only the later reviewer changes that.
    wait("the button", &|s| at(s, 1) == Progress::Reported);
    wait("the review", &|s| {
        let looked = s.workers[&tester].status() == Status::Completed;
        assert!(looked || at(s, 0) != Progress::Passed);
        at(s, 0) == Progress::Passed
    });
}

#[test]
fn replacing_a_shared_output_keeps_queued_recipients_and_respects_running_ones() {
    use mandoor::criteria::{Criterion, Output, Progress};
    let (_dir, paths, _runtime, _root, project) = setup();
    let mut job = draft(
        project,
        [
            Scenario::Complete,
            Scenario::Complete,
            Scenario::Pause,
            Scenario::Complete,
            Scenario::Pause,
        ],
    );
    job.work[1].after = vec![0];
    job.work[2].after = vec![1];
    job.work[3].after = vec![1, 4];
    job.work[4].after = vec![1];
    job.criteria.push(Criterion {
        text: "API contract".into(),
        check: "Check pagination".into(),
        owner: Some(0),
        verifier: Some(1),
        output: Some(Output {
            id: "pagination".into(),
            consumers: vec![2, 3],
        }),
    });
    let task = ask(&paths, Action::Launch(job)).saved.unwrap();
    let id = |n: Id| task * 100 + n;
    let wait = |done: &dyn Fn(&State) -> bool| {
        let since = Instant::now();
        loop {
            let state = ask(&paths, Action::Get).view.unwrap().state;
            if done(&state) {
                return state;
            }
            assert!(
                since.elapsed() < Duration::from_secs(35),
                "Timed out waiting for the contract"
            );
            thread::sleep(Duration::from_millis(70));
        }
    };
    let state = wait(&|s| {
        s.workers[&id(2)].status() == Status::Running
            && s.workers[&id(4)].status() == Status::Running
    });
    assert_eq!(state.workers[&id(2)].inputs[0].producer, id(0));
    assert!(state.workers[&id(4)].inputs.is_empty());
    let offer = || Action::OfferRevision {
        task,
        criterion: 0,
        correction: "Switch to cursors".into(),
    };
    assert!(
        runtime::send(&paths, &offer())
            .unwrap()
            .error
            .unwrap()
            .contains("has not ended")
    );
    ask(&paths, Action::Resume(id(2)));
    wait(&|s| s.workers[&id(2)].done());
    let review = ask(&paths, offer()).returning.unwrap();
    assert_eq!(
        review.revision.as_ref().unwrap().direct,
        [id(1), id(2), id(3)]
    );
    assert_eq!(review.items.len(), 3);
    ask(&paths, Action::Return(review));
    let revised = wait(&|s| {
        s.progress(&s.tasks[&task], 0) == Progress::Passed && s.latest(id(2)).unwrap().done()
    });
    assert_eq!(revised.workers[&id(4)].status(), Status::Running);
    assert_eq!(revised.latest(id(2)).unwrap().inputs[0].producer, id(5));
    assert_eq!(revised.workers[&id(3)].status(), Status::Queued);
    assert!(revised.workers[&id(3)].inputs.is_empty());
    assert!(revised.workers[&id(3)].after.contains(&id(6)));
    ask(&paths, Action::Resume(id(4)));
    let done = wait(&|s| s.workers[&id(3)].done());
    assert_eq!(done.workers[&id(3)].inputs[0].producer, id(5));
    assert_eq!(done.tasks[&task].workers.len(), 8);
}

#[test]
fn a_running_plan_changes_only_where_work_has_not_started() {
    use mandoor::{criteria::Criterion, replan::Plan};

    let (_dir, paths, runtime, _root, project) = setup();
    let mut job = draft(
        project,
        [
            Scenario::Pause,
            Scenario::Complete,
            Scenario::Complete,
            Scenario::Complete,
        ],
    );
    for n in [1, 2, 3] {
        job.work[n].after = vec![0];
    }
    let result = |text: &str, owner, verifier| Criterion {
        output: None,
        text: text.into(),
        check: format!("Look at the {text}"),
        owner: Some(owner),
        verifier,
    };
    job.work[2].after = vec![1];
    job.criteria = vec![result("parser", 0, None), result("export", 1, Some(2))];
    let task = ask(&paths, Action::Launch(job)).saved.unwrap();
    let id = |n: Id| task * 100 + n;
    let state = || ask(&paths, Action::Get).view.unwrap().state;
    let wait = |what: &str, done: &dyn Fn(&State) -> bool| {
        let since = Instant::now();
        while !done(&state()) {
            assert!(since.elapsed() < Duration::from_secs(20), "Waiting: {what}");
            thread::sleep(Duration::from_millis(40));
        }
    };
    let refused = |action: Action| runtime::send(&paths, &action).unwrap().error.unwrap();
    wait("the first worker", &|s| {
        s.workers[&id(0)].status() == Status::Running
    });
    let now = state();
    let plan = now.plan(&now.tasks[&task]);
    let queued: Vec<_> = plan.steps.iter().map(|s| s.worker).collect();
    assert_eq!(queued, [id(1), id(2), id(3)]);
    assert!(refused(Action::ReviewPlan(plan.clone())).contains("Nothing changes"));

    // Rules of a new task hold, and started work is out of reach.
    let edit = |change: &dyn Fn(&mut Plan)| {
        let mut plan = plan.clone();
        change(&mut plan);
        Action::ReviewPlan(plan)
    };
    for (bad, why) in [
        (edit(&|p| p.steps[0].worker = id(0)), "already started"),
        (edit(&|p| p.steps[0].after = vec![id(2)]), "circle"),
        (edit(&|p| p.steps[1].after = vec![id(0)]), "must wait for"),
        (
            edit(&|p| p.steps[0].after = vec![7]),
            "not part of this plan",
        ),
        (
            edit(&|p| p.steps[0].scope = vec!["../other".into()]),
            "Write scope",
        ),
        (
            edit(&|p| p.criteria[0].check = "Other".into()),
            "already started",
        ),
        (edit(&|p| p.criteria[1].check.clear()), "no check"),
    ] {
        let error = refused(bad).to_lowercase();
        assert!(error.contains(&why.to_lowercase()), "{why}: {error}");
    }

    // The last worker no longer waits for the one that is running.
    let Action::ReviewPlan(wanted) = edit(&|p| {
        p.steps[0].instructions = "Read every page".into();
        p.steps[0].scope = vec!["src/api".into()];
        p.steps[2].after.clear();
        p.criteria[1].check = "Compare 25 order IDs".into();
    }) else {
        panic!()
    };
    let review = || ask(&paths, Action::ReviewPlan(wanted.clone())).replan;
    let shown = review().unwrap();
    assert_eq!(shown.differences.len(), 4, "{:?}", shown.differences);
    let changed: Vec<_> = shown.items.iter().map(|item| item.step.worker).collect();
    // The reviewer hears about the new check as well.
    assert_eq!(changed, [id(1), id(2), id(3)]);
    assert_eq!(state().workers[&id(1)].scope, Vec::<String>::new());
    let mut forged = shown.clone();
    forged.items[0].config.context = "Something else".into();
    assert!(refused(Action::Replan(forged)).contains("Review the plan again"));
    ask(&paths, Action::Replan(shown.clone()));
    drop(runtime);
    let _again = start(&paths);
    wait("the independent work", &|s| {
        s.workers[&id(3)].status() == Status::Completed
    });
    let now = state();
    assert_eq!(now.workers[&id(0)].status(), Status::Running);
    let w = &now.workers[&id(1)];
    assert_eq!(
        (w.status(), &w.scope[..]),
        (Status::Queued, &["src/api".to_owned()][..])
    );
    assert!(w.config.context.contains("Read every page"));
    for n in [1, 2] {
        let context = &now.workers[&id(n)].config.context;
        assert_eq!(context.matches("Compare 25 order IDs").count(), 1);
        assert!(!context.contains("Look at the export"));
    }
    // An old review does not come back, and the timeline keeps no text.
    assert!(
        runtime::send(&paths, &Action::Replan(shown))
            .unwrap()
            .error
            .is_some()
    );
    let told = ask(&paths, Action::Timeline(task)).timeline.unwrap();
    let text = serde_json::to_string(&told).unwrap();
    assert!(text.contains("You changed the plan") && !text.contains("25 order IDs"));
}

#[test]
fn recipients_are_suggested_from_the_plan_and_never_selected() {
    use mandoor::steer::Draft as Update;

    let (_dir, paths, _runtime, _root, project) = setup();
    let mut job = draft(
        project,
        [
            Scenario::Pause,
            Scenario::Pause,
            Scenario::Complete,
            Scenario::Complete,
        ],
    );
    job.work[0].scope = vec!["src/api".into()];
    job.work[1].scope = vec!["src/page".into()];
    job.work[2].after = vec![0];
    job.work[3].after = vec![2];
    let task = ask(&paths, Action::Launch(job)).saved.unwrap();
    let id = |n: Id| task * 100 + n;
    let state = ask(&paths, Action::Get).view.unwrap().state;
    let suggest = |text: &str, files: &[&str]| -> Vec<(Id, String)> {
        state.suggest_recipients(&Update {
            task,
            text: text.into(),
            references: files.iter().map(|f| f.into()).collect(),
            ..Default::default()
        })
    };
    let who = |text: &str, files: &[&str]| -> Vec<Id> {
        suggest(text, files).into_iter().map(|(id, _)| id).collect()
    };
    // The owner of the folder, and everyone who builds on that work.
    let api = suggest("Change the format", &["src/api/export.rs"]);
    assert_eq!(api[0], (id(0), "changes src/api".into()));
    assert_eq!(api[1], (id(2), format!("uses the result of QA #{}", id(0))));
    assert_eq!(api[2], (id(3), format!("uses the result of QA #{}", id(2))));
    assert_eq!(api.len(), 3);
    assert_eq!(who("Fix `src/page/list.rs`, please", &[]), [id(1)]);
    assert_eq!(who(&format!("Tell #{}.", id(1)), &[]), [id(1)]);
    assert_eq!(who("Ask QA to wait", &[]).len(), 4);
    // No hint, no guess. Similar names do not count.
    for text in ["", "Use the new format", "Read src/api2/x.rs", "Use QAT"] {
        assert!(who(text, &[]).is_empty(), "{text}");
    }
    let unchanged = ask(&paths, Action::Get).view.unwrap().state;
    assert!(unchanged.tasks[&task].updates.is_empty());
}

#[test]
fn work_joins_and_leaves_a_running_plan_without_reusing_numbers() {
    use mandoor::{
        criteria::Criterion,
        replan::{Plan, Step},
    };

    let (_dir, paths, runtime, _root, project) = setup();
    let mut job = draft(
        project,
        [Scenario::Pause, Scenario::Complete, Scenario::Complete],
    );
    job.work[1].after = vec![0];
    job.work[2].after = vec![1];
    job.criteria = vec![Criterion {
        output: None,
        text: "An export".into(),
        check: "Open it".into(),
        owner: Some(1),
        verifier: Some(2),
    }];
    let task = ask(&paths, Action::Launch(job)).saved.unwrap();
    let id = |n: Id| task * 100 + n;
    let state = || ask(&paths, Action::Get).view.unwrap().state;
    let wait = |what: &str, done: &dyn Fn(&State) -> bool| {
        let since = Instant::now();
        while !done(&state()) {
            assert!(since.elapsed() < Duration::from_secs(20), "Waiting: {what}");
            thread::sleep(Duration::from_millis(40));
        }
    };
    let refused = |plan: &Plan| {
        let reply = runtime::send(&paths, &Action::ReviewPlan(plan.clone())).unwrap();
        reply.error.unwrap()
    };
    wait("the first worker", &|s| {
        s.workers[&id(0)].status() == Status::Running
    });
    // An update that still waits for a worker closes when that worker leaves.
    let update = mandoor::steer::Draft {
        task,
        workers: vec![id(2)],
        text: "Keep the old name".into(),
        ..Default::default()
    };
    let shown = ask(&paths, Action::ReviewUpdate(update)).update.unwrap();
    ask(&paths, Action::SendUpdate(shown));

    let now = state();
    let mut plan = now.plan(&now.tasks[&task]);
    let new = |n: Id, role: &str, text: &str, after: Vec<Id>| Step {
        worker: id(n),
        role: Some(role.into()),
        instructions: text.into(),
        scope: vec![],
        after,
    };
    // The reviewer leaves, but the result still names it.
    plan.steps.remove(1);
    plan.drop = vec![id(2)];
    assert!(refused(&plan).contains("still needed"));
    for (step, why) in [
        (new(3, "nobody", "Look", vec![]), "not available"),
        (new(3, "demo", " ", vec![]), "Write what"),
        (new(4, "demo", "Look", vec![]), "task changed"),
        (new(3, "demo", "Look", vec![id(2)]), "still needed"),
        (new(3, "demo", "Look", vec![id(3)]), "circle"),
    ] {
        let mut bad = plan.clone();
        bad.criteria.clear();
        bad.steps.push(step);
        let error = refused(&bad);
        assert!(error.contains(why), "{why}: {error}");
    }
    let mut bad = plan.clone();
    bad.criteria.clear();
    bad.drop = vec![id(0)];
    assert!(refused(&bad).contains("already started"));

    // A new result needs an owner that has not started.
    let extra = |owner| Criterion {
        output: None,
        text: "A summary".into(),
        check: "Read it".into(),
        owner,
        verifier: None,
    };
    for (owner, why) in [(None, "owner"), (Some(id(0)), "already started")] {
        let mut bad = plan.clone();
        bad.criteria = vec![extra(owner)];
        let error = refused(&bad);
        assert!(error.contains(why), "{why}: {error}");
    }

    // One new worker runs now. Another takes over the check.
    plan.steps
        .push(new(3, "demo", "Write PRIVATE-NOTES", vec![]));
    plan.steps
        .push(new(4, "demo", "Check the export", vec![id(1)]));
    plan.criteria[0].verifier = Some(id(4));
    plan.criteria.push(extra(Some(id(4))));
    let shown = ask(&paths, Action::ReviewPlan(plan)).replan.unwrap();
    assert_eq!(shown.differences.len(), 5, "{:?}", shown.differences);
    let text = shown.differences.join("\n");
    assert!(text.contains("may change the whole project"), "{text}");
    assert_eq!(state().tasks[&task].workers.len(), 3);
    ask(&paths, Action::Replan(shown.clone()));
    assert!(
        runtime::send(&paths, &Action::Replan(shown))
            .unwrap()
            .error
            .is_some()
    );
    wait("the new work", &|s| {
        s.workers[&id(3)].status() == Status::Completed
    });
    drop(runtime);
    let _again = start(&paths);
    let now = state();
    assert_eq!(now.tasks[&task].workers, (0..5).map(id).collect::<Vec<_>>());
    let gone = &now.workers[&id(2)];
    assert!(gone.dropped && gone.status() == Status::Cancelled);
    assert!(!gone.can_steer() && !now.can_retry(gone));
    assert_eq!(
        now.tasks[&task].updates[0].deliveries[0].receipt,
        mandoor::steer::Receipt::Failed
    );
    assert!(now.workers[&id(4)].config.context.contains("An export"));
    assert_eq!(now.workers[&id(4)].status(), Status::Queued);
    assert!(!now.matches(&now.tasks[&task], Status::Completed));

    // The review says so when new work may not write.
    let mut settings = now.projects[&project].clone();
    settings.writes = mandoor::config::Policy::Deny;
    ask(&paths, Action::Save(settings));
    let mut more = now.plan(&now.tasks[&task]);
    more.steps.push(new(5, "demo", "Look", vec![]));
    let shown = ask(&paths, Action::ReviewPlan(more)).replan.unwrap();
    assert!(shown.differences[0].ends_with("changes no files"));

    // Without the removed worker, the task can finish.
    ask(&paths, Action::Resume(id(0)));
    wait("the end", &|s| {
        s.matches(&s.tasks[&task], Status::Completed)
    });
    let now = state();
    let done = &now.tasks[&task];
    assert_eq!(now.progress(done, 0), mandoor::criteria::Progress::Passed);
    assert_eq!(now.progress(done, 1), mandoor::criteria::Progress::Reported);
    assert!(!now.can_change_plan(done));
    let told = ask(&paths, Action::Timeline(task)).timeline.unwrap();
    let text = serde_json::to_string(&told).unwrap();
    for part in ["You removed QA", "You added this work", &id(4).to_string()] {
        assert!(text.contains(part), "{part}");
    }
}

#[test]
fn sound_choices_survive_a_restart_and_leave_other_settings_alone() {
    use mandoor::sounds::{Event, Sounds};

    let (_dir, paths, runtime, _root, _project) = setup();
    let sounds = || ask(&paths, Action::Get).view.unwrap().sounds;
    assert!(sounds().is_default());
    let file = fs::read_to_string(paths.settings()).unwrap();
    fs::write(
        paths.settings(),
        format!("{file}\nidle_warning_seconds: 77\n"),
    )
    .unwrap();
    let mut mine = Sounds {
        volume: 40,
        ..Default::default()
    };
    mine.toggle(Event::Finished);
    mine.toggle(Event::Changed);
    ask(&paths, Action::SetSounds(mine.clone()));
    let loud = Sounds {
        volume: 101,
        ..Default::default()
    };
    let refused = runtime::send(&paths, &Action::SetSounds(loud)).unwrap();
    assert!(refused.error.unwrap().contains("0 to 100"));
    drop(runtime);
    let _again = start(&paths);
    assert_eq!(sounds(), mine);
    assert!(!sounds().plays(Event::Finished) && sounds().plays(Event::Changed));
    let text = fs::read_to_string(paths.settings()).unwrap();
    assert!(text.contains("idle_warning_seconds: 77") && text.contains("finished: false"));
    // The defaults leave no trace in the file.
    ask(&paths, Action::SetSounds(Sounds::default()));
    assert!(
        !fs::read_to_string(paths.settings())
            .unwrap()
            .contains("sounds")
    );
}

#[test]
fn another_build_gets_a_clear_answer_and_may_only_replace_an_idle_runtime() {
    use mandoor::platform::UnixStream;
    use std::io::{Read, Write};
    let (_dir, paths, mut service, _, project) = setup();
    let exchange = |bytes: &[u8]| -> serde_json::Value {
        let mut socket = UnixStream::connect(paths.socket()).unwrap();
        socket.write_all(bytes).unwrap();
        socket.shutdown(std::net::Shutdown::Write).unwrap();
        let mut reply = vec![];
        socket.read_to_end(&mut reply).unwrap();
        serde_json::from_slice(&reply).unwrap()
    };
    let app = mandoor::paths::APP_ID;
    let other = |action: &str| {
        let text = format!(r#"{{"app":"{app}","protocol":999,"action":{action},"later":1}}"#);
        exchange(text.as_bytes())
    };
    let refused = |reply: &serde_json::Value, why: &str| {
        assert_eq!(reply["protocol"], runtime::PROTOCOL);
        assert_eq!(reply["build"], env!("CARGO_PKG_VERSION"));
        let error = reply["error"].as_str().unwrap();
        assert!(error.contains(why), "{error}");
        assert!(reply["view"].is_null());
    };
    refused(&other("\"Get\""), "another version");
    refused(&other(r#"{"Cancel":1}"#), "another version");
    // The frame of the first builds, a command nobody knows, and another app.
    refused(
        &exchange(format!(r#"["{app}","Get"]"#).as_bytes()),
        "did not understand",
    );
    let protocol = runtime::PROTOCOL;
    let same = |app: &str| {
        let text = format!(r#"{{"app":"{app}","protocol":{protocol},"action":"Later"}}"#);
        exchange(text.as_bytes())
    };
    refused(&same(app), "did not understand");
    refused(&same("other"), "identity");

    let task = ask(&paths, Action::Launch(draft(project, [Scenario::Input])))
        .saved
        .unwrap();
    assert!(
        other("\"ExitIfIdle\"")["error"]
            .as_str()
            .unwrap()
            .contains("outstanding")
    );
    assert!(service.0.try_wait().unwrap().is_none());
    ask(&paths, Action::Cancel(task));
    assert!(other("\"ExitIfIdle\"")["error"].is_null());
    let deadline = Instant::now() + Duration::from_secs(5);
    while service.0.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(25));
    }
}

/// A stand-in for a runtime of another version.
#[test]
fn a_window_never_takes_over_busy_or_newer_runtimes() {
    use mandoor::platform::UnixListener;
    use std::io::{Read, Write};
    #[cfg(target_os = "macos")]
    let dir = tempfile::tempdir_in("/private/tmp").unwrap();
    #[cfg(not(target_os = "macos"))]
    let dir = tempfile::tempdir().unwrap();
    for (protocol, busy, commands, message) in [
        (0, true, vec!["Get", "ExitIfIdle"], "open work"),
        (999, false, vec!["Get"], "newer than this window"),
    ] {
        let paths = mandoor::paths::Paths(dir.path().join(protocol.to_string()));
        paths.prepare().unwrap();
        let _lock = runtime::runtime_lock(&paths).unwrap();
        let listener = UnixListener::bind(paths.socket()).unwrap();
        let expected = commands.len();
        let served = thread::spawn(move || {
            (0..expected)
                .map(|_| {
                    let (mut client, _) = listener.accept().unwrap();
                    let mut text = String::new();
                    client.read_to_string(&mut text).unwrap();
                    let frame: serde_json::Value = serde_json::from_str(&text).unwrap();
                    let action = frame["action"].as_str().unwrap().to_owned();
                    let error = if busy || action == "Get" {
                        r#""No""#
                    } else {
                        "null"
                    };
                    let reply =
                        format!(r#"{{"protocol":{protocol},"build":"7.7.7","error":{error}}}"#);
                    client.write_all(reply.as_bytes()).unwrap();
                    action
                })
                .collect::<Vec<_>>()
        });
        let err = runtime::connect(&paths).unwrap_err().to_string();
        assert!(err.contains("7.7.7") && err.contains(message), "{err}");
        assert_eq!(served.join().unwrap(), commands);
    }
}

#[cfg(unix)]
#[test]
fn a_full_disk_keeps_the_runtime_and_the_answer_of_a_finished_agent() {
    use mandoor::config::{CODEX, Policy};
    use std::os::unix::fs::PermissionsExt;
    let (dir, paths, mut service, root, project) = setup();
    let exe = fixture_cli(&dir);
    fs::write(root.join("notes.md"), "Reference example").unwrap();
    let mut p = ask(&paths, Action::Get).view.unwrap().state.projects[&project].clone();
    p.context = "Scoped context".into();
    p.references.push("notes.md".into());
    ask(&paths, Action::Save(p));
    ask(&paths, Action::ConfigureCodex(Some(exe.clone())));
    let waiting = ask(&paths, Action::Launch(draft(project, [Scenario::Input])))
        .saved
        .unwrap();
    let mut d = draft(project, [Scenario::Complete]);
    d.mode = RunMode::Ask;
    d.work[0].assignment.agent = Some(CODEX.into());
    d.work[0].assignment.model = Some("fixture".into());
    d.work[0].assignment.writes = Policy::Deny;
    let token = ask(&paths, Action::ReadOnly(d)).review_id.unwrap();
    let asked = ask(&paths, Action::LaunchReviewed(token)).saved.unwrap();
    let until = |what: &str, ready: &dyn Fn(&runtime::Response, &State) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(12);
        loop {
            let mut reply = ask(&paths, Action::Get);
            let state = reply.view.take().unwrap().state;
            if ready(&reply, &state) {
                return state;
            }
            assert!(Instant::now() < deadline, "Timed out: {what}");
            thread::sleep(Duration::from_millis(50));
        }
    };
    let worker = |s: &State, task: Id| s.workers[&s.tasks[&task].workers[0]].clone();
    let before = until("both started", &|_, s| {
        worker(s, asked).backend_session.is_some()
            && worker(s, asked).progress.message == "Interim result"
            && worker(s, waiting).status() == Status::WaitingInput
    });
    let folder = paths.state().parent().unwrap().to_owned();
    let access = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
    let saved = fs::read(paths.state()).unwrap();
    access(0o500);
    let during = until("the problem is shown", &|r, _| r.storage.is_some());
    // The agent ends meanwhile. Nothing unsaved is shown as finished.
    thread::sleep(Duration::from_secs(2));
    assert!(service.0.try_wait().unwrap().is_none());
    assert_eq!(during.revision, before.revision);
    for action in [Action::Cancel(waiting), Action::ExitIfIdle] {
        assert!(runtime::send(&paths, &action).unwrap().error.is_some());
    }
    assert_eq!(fs::read(paths.state()).unwrap(), saved);
    access(0o700);
    let after = until("the answer arrives", &|r, s| {
        r.storage.is_none() && worker(s, asked).status() == Status::Completed
    });
    assert_eq!(worker(&after, asked).progress.message, "Final result");
    let question = worker(&after, waiting);
    assert_eq!(question.status(), Status::WaitingInput);
    assert_eq!(
        question.progress.request,
        worker(&before, waiting).progress.request
    );
    assert_eq!(
        fs::read_to_string(exe.with_extension("runs")).unwrap(),
        "run\n"
    );
    ask(&paths, Action::Cancel(waiting));
    let journal = Engine::load(&paths).unwrap();
    assert!(journal.state.idle());
}

#[test]
fn reviewed_continuations_bind_one_completed_answer_and_never_resend_on_restart() {
    use mandoor::{config::CODEX, continuation::Request};
    let (dir, paths, mut service, root, project) = setup();
    let exe = fixture_cli(&dir);
    let mut p = ask(&paths, Action::Get).view.unwrap().state.projects[&project].clone();
    p.max_workers = Some(1);
    p.context = "Scoped context".into();
    p.references.push("notes.md".into());
    fs::write(root.join("notes.md"), "Reference example").unwrap();
    fs::write(root.join("extra.md"), "PRIVATE-REFERENCE").unwrap();
    ask(&paths, Action::Save(p));
    ask(&paths, Action::ConfigureCodex(Some(exe.clone())));
    let reject = |action| {
        runtime::send(&paths, &action)
            .unwrap()
            .error
            .expect("must refuse")
    };
    let state = || ask(&paths, Action::Get).view.unwrap().state;
    let sent = || {
        fs::read_to_string(exe.with_extension("runs"))
            .unwrap_or_default()
            .lines()
            .count()
    };
    let wait = |id| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let w = state().workers[&id].clone();
            if w.status() == Status::Completed {
                break w;
            }
            assert!(
                !w.status().terminal() && Instant::now() < deadline,
                "{:?}",
                w.progress
            );
            thread::sleep(Duration::from_millis(60));
        }
    };
    for (index, mode) in [RunMode::Ask, RunMode::Plan].into_iter().enumerate() {
        let mut job = draft(project, [Scenario::Complete]);
        job.mode = mode;
        job.description = format!("original {index}");
        job.work[0].assignment.agent = Some(CODEX.into());
        job.work[0].assignment.model = Some("fixture".into());
        let token = ask(&paths, Action::ReadOnly(job)).review_id.unwrap();
        let task = ask(&paths, Action::LaunchReviewed(token)).saved.unwrap();
        let id = state().tasks[&task].workers[0];
        let input = Request {
            worker: id,
            session: id,
            text: "PRIVATE-CORRECTION".into(),
            replaces: "initial example".into(),
            references: vec!["extra.md".into()],
        };
        let review = || Action::ReviewContinuation(input.clone());
        assert!(reject(review()).contains("completed"));
        let original = wait(id);
        assert!(state().can_follow_up(&original));
        for bad in [
            Request {
                session: id + 1,
                ..input.clone()
            },
            Request {
                text: " ".into(),
                ..input.clone()
            },
            Request {
                references: vec!["../outside".into()],
                ..input.clone()
            },
        ] {
            reject(Action::ReviewContinuation(bad));
        }
        let discarded = ask(&paths, review()).review_id.unwrap();
        ask(&paths, Action::DiscardReview(discarded));
        reject(Action::LaunchReviewed(discarded));
        let stale = ask(&paths, review()).review_id.unwrap();
        fs::write(root.join("extra.md"), "changed since review").unwrap();
        assert!(reject(Action::LaunchReviewed(stale)).contains("changed"));
        fs::write(root.join("extra.md"), "PRIVATE-REFERENCE").unwrap();
        fs::write(root.join("notes.md"), "new original").unwrap();
        assert!(reject(review()).contains("earlier references changed"));
        fs::write(root.join("notes.md"), "Reference example").unwrap();
        let expired = ask(&paths, review()).review_id.unwrap();
        drop(service);
        service = start(&paths);
        reject(Action::LaunchReviewed(expired));
        let offer = ask(&paths, review());
        let config = &offer.preview.as_ref().unwrap()[0];
        for part in ["PRIVATE-REFERENCE", "PRIVATE-CORRECTION", "Final result"] {
            assert!(config.context.contains(part));
        }
        assert!(!config.context.contains("Interim result"));
        assert_eq!(sent(), 2 * index + 1);
        let token = offer.review_id.unwrap();
        assert_eq!(ask(&paths, Action::LaunchReviewed(token)).saved, Some(task));
        reject(Action::LaunchReviewed(token));
        reject(review());
        let next = state().workers[&id].replaced_by.unwrap();
        let completed = wait(next);
        assert_eq!(&completed.config, config);
        assert_ne!(original.backend_session, completed.backend_session);
        assert_ne!(original.session, completed.session);
        assert_eq!(original.status(), Status::Completed);
        if mode == RunMode::Plan {
            assert_eq!(state().tasks[&task].proposer(), Some(next));
        }
        drop(service);
        service = start(&paths);
        let after = state();
        assert_eq!(after.tasks[&task].workers, [id, next]);
        assert_eq!(after.workers[&id].progress.message, "Final result");
        assert_eq!(
            after.workers[&next].backend_session,
            completed.backend_session
        );
        assert_eq!(sent(), 2 * index + 2);
        let timeline = ask(&paths, Action::Timeline(task)).timeline.unwrap();
        let text = serde_json::to_string(&timeline).unwrap();
        assert!(text.contains("continues from the completed answer"));
        assert!(!text.contains("PRIVATE-"));
    }
}

// The listener backlog should hold the next client until one of the eight
// incomplete frames expires. Losing it is unsafe for non-repeatable commands.
#[test]
fn a_full_ipc_pool_accepts_one_waiting_launch_without_replay() {
    use mandoor::platform::UnixStream;
    use std::io::Write;

    let (_dir, paths, _service, _root, project) = setup();
    let mut partial = Vec::new();
    for _ in 0..8 {
        let mut stream = UnixStream::connect(paths.socket()).unwrap();
        stream.write_all(b"{").unwrap();
        partial.push(stream);
    }
    let launch = Action::Launch(draft(project, [Scenario::Input]));
    let saved = ask(&paths, launch).saved.unwrap();
    drop(partial);
    let state = ask(&paths, Action::Get).view.unwrap().state;
    assert_eq!(state.tasks.len(), 1);
    assert!(state.tasks.contains_key(&saved));
    assert_eq!(state.workers.len(), 1);
}

#[test]
fn a_full_ipc_request_can_wait_for_a_slow_reply_without_being_sent_twice() {
    use mandoor::{paths::Paths, platform::UnixListener};
    use std::io::{Read, Write};

    #[cfg(target_os = "macos")]
    let dir = tempfile::tempdir_in("/private/tmp").unwrap();
    #[cfg(not(target_os = "macos"))]
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths(dir.path().join("slow"));
    paths.prepare().unwrap();
    let listener = UnixListener::bind(paths.socket()).unwrap();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut request = Vec::new();
        socket.read_to_end(&mut request).unwrap();
        assert_eq!(
            request,
            runtime::frame(&Action::LaunchReviewed(77)).unwrap()
        );
        // Longer than the deadline for an incomplete incoming frame.
        thread::sleep(Duration::from_millis(3400));
        let reply = runtime::Response {
            protocol: runtime::PROTOCOL,
            saved: Some(42),
            ..Default::default()
        };
        socket
            .write_all(&serde_json::to_vec(&reply).unwrap())
            .unwrap();
        socket.shutdown(std::net::Shutdown::Write).unwrap();
        listener.set_nonblocking(true).unwrap();
        assert!(matches!(listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock));
    });
    let reply = runtime::send(&paths, &Action::LaunchReviewed(77)).unwrap();
    server.join().unwrap();
    assert_eq!(reply.saved, Some(42));
}

#[test]
fn approval_raises_the_task_limit_only_once_across_reconnects() {
    let (_dir, paths, _runtime, _root, project) = setup();
    let mut job = draft(project, [Scenario::Pause; 3]);
    job.attempt_limit = Some(1);
    let task = ask(&paths, Action::Launch(job)).saved.unwrap();
    let approve = || Action::ApproveAttempt { task, limit: 1 };
    let first = ask(&paths, Action::Get).view.unwrap().state;
    assert!(first.awaiting_attempt(&first.tasks[&task]));
    let mut plan = first.plan(&first.tasks[&task]);
    plan.steps[0].instructions = "Inspect the test report".into();
    let review = ask(&paths, Action::ReviewPlan(plan)).replan.unwrap();
    assert!(
        review
            .differences
            .iter()
            .any(|text| text.contains("Only 0 attempts left for 2 queued items"))
    );
    ask(&paths, approve());
    assert!(runtime::send(&paths, &approve()).unwrap().error.is_some());
    let after = ask(&paths, Action::Get).view.unwrap().state;
    assert_eq!(after.tasks[&task].attempt_limit, Some(2));
    assert_eq!(after.tasks[&task].attempts, 2);
    assert!(after.needs_attempt(&after.workers[&(task * 100 + 2)]));
    let timeline = ask(&paths, Action::Timeline(task)).timeline.unwrap();
    assert!(
        serde_json::to_string(&timeline)
            .unwrap()
            .contains("raised the task attempt limit from 1 to 2")
    );
}

#[test]
fn saved_draft_is_private_and_holds_files_without_keeping_a_review() {
    use mandoor::attachments;
    let (_dir, paths, runtime, root, project) = setup();
    let brief = Draft {
        project,
        description: "Plan export before choosing workers".into(),
        ..Default::default()
    };
    let save = |d| ask(&paths, Action::SaveDraft(d)).saved.unwrap();
    let open = |version| {
        ask(&paths, Action::OpenDraft { project, version })
            .opened
            .unwrap()
    };
    let incomplete = open(save(brief)).draft;
    assert!(incomplete.work.is_empty());
    assert!(
        runtime::send(&paths, &Action::Preview(incomplete))
            .unwrap()
            .error
            .is_some()
    );
    let reference = root.join("schema.md");
    fs::write(&reference, "Private context v1").unwrap();
    let item = attachments::store(&paths, "codes.csv", b"test CSV").unwrap();
    let mut job = draft(project, [Scenario::Complete]);
    job.work[0].assignment.references.push("schema.md".into());
    job.work[0].assignment.model = Some("custom-model".into());
    job.attachments.push(item.clone());
    let version = save(job.clone());
    job.saved_version = Some(version);
    assert_eq!(open(version).draft, job);
    let preview = ask(&paths, Action::Preview(job.clone()));
    let token = preview.review_id.unwrap();
    let saved =
        fs::read_to_string(paths.0.join(format!("drafts/{project}/{version}.yaml"))).unwrap();
    assert!(!saved.contains("Private context v1") && !root.join("drafts").exists());
    assert!(open(version).warnings.is_empty());
    assert!(
        runtime::send(&paths, &Action::LaunchReviewed(token))
            .unwrap()
            .error
            .is_some()
    );
    fs::write(reference, "Private context v2").unwrap();
    let old = std::time::SystemTime::now() - Duration::from_secs(90_000);
    fs::File::options()
        .write(true)
        .open(item.path(&paths))
        .unwrap()
        .set_modified(old)
        .unwrap();
    drop(runtime);
    let _runtime = start(&paths);
    let changed = open(version);
    assert_eq!(changed.draft, job);
    assert!(changed.warnings.iter().any(|s| s.contains("Item 1")));
    assert!(item.path(&paths).is_file());
    let current = ask(&paths, Action::Preview(job));
    assert!(
        current.preview.unwrap()[0]
            .context
            .contains("Private context v2")
    );
    assert!(
        ask(&paths, Action::Get)
            .view
            .unwrap()
            .state
            .tasks
            .is_empty()
    );
    let drafts = paths.0.join(format!("drafts/{project}"));
    fs::write(drafts.join("unrelated.txt"), "keep").unwrap();
    let removed = ask(&paths, Action::Remove(project)).view.unwrap().state;
    assert!(removed.drafts.is_empty());
    assert!(!drafts.join(format!("{version}.yaml")).exists());
    assert_eq!(
        fs::read_to_string(drafts.join("unrelated.txt")).unwrap(),
        "keep"
    );
}

#[test]
fn pagination_answer_and_missing_contract_producer_are_reviewed_before_dispatch() {
    use mandoor::{
        criteria::{Criterion, Output},
        memory::{Kind, Note},
    };
    let (_dir, paths, _process, _root, project) = setup();
    let state = || ask(&paths, Action::Get).view.unwrap().state;
    let mut p = state().projects[&project].clone();
    p.max_workers = Some(2);
    ask(&paths, Action::Save(p));
    ask(
        &paths,
        Action::Remember(
            project,
            Note {
                kind: Kind::Decision,
                text: "Pagination: current page".into(),
                why: "Existing CSV behavior".into(),
                ..Default::default()
            },
        ),
    );
    let notes = || ask(&paths, Action::Memory(project)).memory;
    let original = notes();
    let mut job = draft(
        project,
        [
            Scenario::Complete,
            Scenario::Input,
            Scenario::Complete,
            Scenario::Complete,
        ],
    );
    job.description =
        "Export orders as CSV for Flutter and Go\nPagination: all matching orders".into();
    for (i, what) in [
        "Go contract",
        "Independent review",
        "Flutter client",
        "CSV tests",
    ]
    .into_iter()
    .enumerate()
    {
        job.work[i].assignment.instructions = what.into();
        job.work[i].after = match i {
            0 => vec![],
            1 => vec![0],
            _ => vec![1],
        };
    }
    job.criteria.push(Criterion {
        text: "Two pages of matching orders".into(),
        check: "No missing or duplicated order IDs".into(),
        owner: Some(0),
        verifier: Some(1),
        output: Some(Output {
            id: "export-contract".into(),
            consumers: vec![2, 3],
        }),
    });
    let preview = |d: &Draft| runtime::send(&paths, &Action::Preview(d.clone())).unwrap();
    let first = preview(&job);
    assert_eq!(first.questions.len(), 1);
    let question = first.questions[0].text.clone();
    assert!(question.contains("Pagination"));
    job.required.push(question.clone());
    assert!(preview(&job).review_id.is_none());
    job.description =
        mandoor::interview::answer(&job.description, &question, "All matches across pages");
    job.criteria[0].owner = None;
    let blocked = preview(&job);
    let reason = blocked.error.unwrap();
    assert!(
        reason.contains("export-contract") && reason.contains("[3, 4]"),
        "{reason}"
    );
    assert!(state().tasks.is_empty());
    job.criteria[0].owner = Some(0);
    let ready = preview(&job);
    assert_eq!(ready.questions.len(), 1);
    assert_eq!(
        ready.questions[0].answer.as_deref(),
        Some("All matches across pages")
    );
    let task = ask(&paths, Action::LaunchReviewed(ready.review_id.unwrap()))
        .saved
        .unwrap();
    let id = |n: Id| task * 100 + n;
    let since = Instant::now();
    let waiting = loop {
        let s = state();
        if s.workers[&id(1)].status() == Status::WaitingInput {
            break s;
        }
        assert!(since.elapsed() < Duration::from_secs(30));
        thread::sleep(Duration::from_millis(70));
    };
    assert_eq!(
        waiting.tasks[&task]
            .description
            .matches("All matches across pages")
            .count(),
        1
    );
    for n in [2, 3] {
        assert_eq!(waiting.workers[&id(n)].status(), Status::Queued);
    }
    let checker = &waiting.workers[&id(1)];
    ask(
        &paths,
        Action::Reply(Reply {
            worker: checker.id,
            session: checker.session,
            request: checker.progress.request.as_ref().unwrap().id,
            answer: Answer::Text("IDs agree".into()),
        }),
    );
    loop {
        let s = state();
        if [2, 3].iter().all(|&n| !s.workers[&id(n)].inputs.is_empty()) {
            assert!(s.verdict(&s.tasks[&task], 0).unwrap().passed);
            for n in [2, 3] {
                assert_eq!(s.workers[&id(n)].inputs[0].producer, id(0));
            }
            break;
        }
        assert!(since.elapsed() < Duration::from_secs(40));
        thread::sleep(Duration::from_millis(70));
    }
    assert_eq!(original, notes());
}
