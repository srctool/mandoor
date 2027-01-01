use mandoor::{config::*, engine::*, paths::Paths, timeline};
use std::fs;
use tempfile::TempDir;

struct Fixture {
    dir: TempDir,
    paths: Paths,
    coord: Coordinator,
    engine: Engine,
    web: Id,
    api: Id,
}
fn setup() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for sub in ["roles", "web", "api"] {
        fs::create_dir(root.join(sub)).unwrap();
    }
    fs::write(root.join("roles/qa.md"), "# Tester\nCheck the change").unwrap();
    fs::write(root.join("agent.md"), "Check scope").unwrap();
    fs::write(root.join("rules.md"), "Ask before deleting").unwrap();
    fs::write(
        root.join("coordinator.yaml"),
        "\
schema_version: 1
name: Lab
instructions: agent.md
rules:
  - rules.md
workers_dir: roles
agents: []
",
    )
    .unwrap();
    let paths = Paths(root.join("data"));
    paths.prepare().unwrap();
    let coord = Coordinator::select(&paths, &root).unwrap();
    let mut engine = Engine::default();
    let mut save = |name: &str| {
        engine
            .save_project(
                Project {
                    name: name.into(),
                    root: root.join(name),
                    agent: Some(MOCK.into()),
                    max_workers: Some(2),
                    ..Default::default()
                },
                0,
            )
            .unwrap()
    };
    let web = save("web");
    let api = save("api");
    Fixture {
        dir,
        paths,
        coord,
        engine,
        web,
        api,
    }
}
fn draft(project: Id, jobs: &[Scenario]) -> Draft {
    Draft {
        project,
        description: "Exercise the mock".into(),
        work: jobs
            .iter()
            .map(|scenario| Work {
                assignment: Assignment {
                    role: "qa".into(),
                    ..Default::default()
                },
                scenario: *scenario,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}
fn reply(w: &Worker, answer: Answer) -> Reply {
    Reply {
        worker: w.id,
        session: w.session,
        request: w.progress.request.as_ref().unwrap().id,
        answer,
    }
}
fn run(e: &mut Engine) {
    e.tick(1).unwrap();
    e.tick(1500).unwrap();
}
#[test]
fn invalid_config_is_never_selected() {
    let f = setup();
    let original = fs::read(f.paths.settings()).unwrap();
    assert!(Coordinator::select(&f.paths, &f.paths.0).is_err());
    assert_eq!(original, fs::read(f.paths.settings()).unwrap());
    assert_eq!(
        Coordinator::selected(&f.paths).unwrap().unwrap().roles["qa"].name,
        "Tester"
    );
    let file = f.dir.path().join("coordinator.yaml");
    fs::write(
        &file,
        fs::read_to_string(&file)
            .unwrap()
            .replace("schema_version: 1", "schema_version: 9"),
    )
    .unwrap();
    assert!(
        Coordinator::selected(&f.paths)
            .unwrap_err()
            .to_string()
            .contains("migrate")
    );
}
#[test]
fn project_inheritance_references_and_policy() {
    let mut f = setup();
    let mut p = f.engine.state.projects[&f.web].clone();
    p.writes = Policy::Deny;
    p.context = "Web only".into();
    p.overrides.insert(
        "qa".into(),
        WorkerSettings {
            instructions: "Firefox".into(),
            writes: Policy::Ask,
            ..Default::default()
        },
    );
    p.local.insert(
        "qa".into(),
        LocalRole {
            name: "Tester".into(),
            ..Default::default()
        },
    );
    let a = Assignment {
        role: "qa".into(),
        ..Default::default()
    };
    let resolved = p.resolve(&f.coord, &a).unwrap();
    assert_eq!(resolved.writes, Policy::Deny);
    assert!(resolved.context.contains("Firefox"));
    assert!(
        !f.engine.state.projects[&f.api]
            .resolve(&f.coord, &a)
            .unwrap()
            .context
            .contains("Firefox")
    );
    assert_eq!(p.role_ids(&f.coord).len(), 2);
    #[cfg(unix)]
    std::os::unix::fs::symlink(f.dir.path().join("agent.md"), p.root.join("bad")).unwrap();
    for file in ["../agent.md", "bad", "missing"] {
        p.references = vec![file.into()];
        assert!(p.resolve(&f.coord, &a).is_err());
    }
    p.references.clear();
    p.overrides.get_mut("qa").unwrap().disabled = true;
    assert!(p.resolve(&f.coord, &a).is_err());
    p.max_workers = Some(0);
    assert!(f.engine.save_project(p, 0).is_err());
}
#[test]
fn reply_deadlines_keep_their_original_scope_across_recovery() {
    use Scenario::*;
    use Status::*;
    let mut f = setup();
    let (task, other) = f
        .engine
        .commit(&f.paths, |e| {
            let mut p = e.state.projects[&f.web].clone();
            p.mock_reply_timeout_seconds = std::num::NonZeroU32::new(5);
            e.save_project(p.clone(), 0)?;
            let mut job = draft(f.web, &[Approval, Input, Flood, Complete]);
            job.work[3].after = vec![0];
            let task = e.submit(&f.coord, job, 0)?;
            let other = e.submit(&f.coord, draft(f.api, &[Approval, Input]), 0)?;
            // Editing the project before these workers ask must not affect them.
            p.mock_reply_timeout_seconds = None;
            e.save_project(p, 1)?;
            run(e);
            Ok((task, other))
        })
        .unwrap();
    let first = task * 100;
    let pending = &f.engine.state.workers[&first];
    let approval = reply(pending, Answer::Decision(true));
    let answer = reply(
        &f.engine.state.workers[&(first + 1)],
        Answer::Text("yes".into()),
    );
    assert_eq!(
        pending.progress.request.as_ref().unwrap().expires,
        Some(6500)
    );
    let (mut e, _) = Engine::recover(&f.paths, 6499).unwrap();
    assert_eq!(
        statuses(&e, task),
        [WaitingApproval, WaitingInput, Queued, Queued]
    );
    let answered = answer.request;
    e.reply(&f.paths, answer, 6499).unwrap();
    assert!(e.reply(&f.paths, approval.clone(), 6500).is_err());
    let (mut e, _) = Engine::recover(&f.paths, 6500).unwrap();
    assert_eq!(statuses(&e, task), [Failed, Running, Queued, Queued]);
    let receipts = timeline::build(&e.journal.events, task).receipts;
    assert_eq!(receipts.len(), 2);
    assert_eq!(
        receipts[&answered].outcome,
        timeline::Outcome::Reply(ReplyResult::Answered)
    );
    assert_eq!(receipts[&answered].at, 6499);
    assert_eq!(
        receipts[&approval.request].outcome,
        timeline::Outcome::Reply(ReplyResult::Expired)
    );
    assert_eq!(receipts[&approval.request].at, 6500);
    assert!(
        timeline::build(&e.journal.events, other)
            .receipts
            .is_empty()
    );
    assert_eq!(statuses(&e, other), [WaitingApproval, WaitingInput]);
    assert!(e.state.unconfirmed.is_empty());
    assert!(e.state.workers[&first].progress.request.is_none());
    assert!(e.state.held(&e.state.workers[&(first + 3)]));
    assert_eq!(
        Engine::load(&f.paths).unwrap().state.revision,
        e.state.revision
    );
    let reason = e.state.workers[&first].progress.reason.as_ref().unwrap();
    assert_eq!(reason.source, Author::Rule);
    assert!(reason.text.contains("expired"));
    // Only the freed slot goes to independent work.
    e.tick(6501).unwrap();
    assert_eq!(statuses(&e, task), [Failed, Running, Starting, Queued]);
    e.tick(6600).unwrap();
    e.tick(8200).unwrap();
    e.retry(first, 8400).unwrap();
    e.tick(8500).unwrap();
    e.tick(9800).unwrap();
    let replacement = first + 4;
    let current = &e.state.workers[&replacement];
    assert_eq!(current.status(), WaitingApproval);
    let request = current.progress.request.as_ref().unwrap();
    assert_ne!(request.id, approval.request);
    assert_eq!(request.expires, Some(14800));
    assert!(e.reply(&f.paths, approval, 10_000).is_err());
    // Live tick and offline recovery must yield the same failure once.
    e.tick(14800).unwrap();
    assert_eq!(
        statuses(&e, task),
        [Failed, Completed, Completed, Queued, Failed]
    );
    assert!(e.state.held(&e.state.workers[&(first + 3)]));
    let end = e.state.revision;
    e.tick(20000).unwrap();
    assert_eq!(e.state.revision, end);
    assert_eq!(statuses(&e, other), [WaitingApproval, WaitingInput]);
    assert!(
        !e.journal
            .events
            .iter()
            .any(|e| matches!(e.change, Change::ApprovalIntent(_)))
    );
}

#[test]
fn declined_requests_need_a_fresh_response_on_retry() {
    let mut f = setup();
    let task = f
        .engine
        .commit(&f.paths, |e| {
            let task = e.submit(
                &f.coord,
                draft(f.web, &[Scenario::Approval, Scenario::Confirmation]),
                0,
            )?;
            run(e);
            Ok(task)
        })
        .unwrap();
    let e = &mut f.engine;
    for id in [task * 100, task * 100 + 1] {
        let rejected = reply(&e.state.workers[&id], Answer::Decision(false));
        e.reply(&f.paths, rejected, 2000).unwrap();
    }
    e.retry(task * 100, 2100).unwrap();
    e.retry(task * 100 + 1, 2100).unwrap();
    e.tick(2200).unwrap();
    e.tick(4000).unwrap();
    e.tick(100_000).unwrap();
    assert_eq!(
        statuses(e, task),
        [
            Status::Cancelled,
            Status::Cancelled,
            Status::WaitingApproval,
            Status::WaitingInput
        ]
    );
    let t = timeline::build(&e.journal.events, task);
    assert_eq!(
        t.receipts.values().map(|r| r.outcome).collect::<Vec<_>>(),
        [
            timeline::Outcome::Reply(ReplyResult::Rejected),
            timeline::Outcome::Reply(ReplyResult::Declined),
        ]
    );
    let new = &e.state.workers[&(task * 100 + 3)];
    assert_eq!(
        new.progress.request.as_ref().unwrap().kind,
        Kind::Confirmation
    );
}

#[test]
fn reply_receipts_bind_to_the_request_and_preserve_older_history() {
    use timeline::Outcome;
    let mut f = setup();
    let e = &mut f.engine;
    let task = e
        .commit(&f.paths, |e| {
            let task = e.submit(
                &f.coord,
                draft(f.web, &[Scenario::Confirmation, Scenario::Approval]),
                0,
            )?;
            run(e);
            Ok(task)
        })
        .unwrap();
    let id = task * 100;
    let confirm = reply(&e.state.workers[&id], Answer::Decision(true));
    let approve = reply(&e.state.workers[&(id + 1)], Answer::Decision(true));
    let pending = e.state.clone();
    for w in [id, id + 1] {
        assert!(
            e.transition(w, 1999, Status::Running, "continued", None)
                .is_err()
        );
    }
    assert_eq!(e.state.revision, pending.revision);
    e.reply(&f.paths, confirm.clone(), 2000).unwrap();
    let mut old = e.journal.events.clone();
    let event = old.last_mut().unwrap();
    let Change::Progress(_, p) = &mut event.change else {
        panic!()
    };
    let valid = p.response.take().unwrap();
    let mut legacy = pending.clone();
    legacy.apply(event).unwrap();
    for invalid in [
        ReplyRecord {
            session: valid.session + 1,
            ..valid
        },
        ReplyRecord {
            request: approve.request,
            ..valid
        },
        ReplyRecord {
            result: ReplyResult::Answered,
            ..valid
        },
        ReplyRecord {
            result: ReplyResult::Expired,
            ..valid
        },
    ] {
        let mut event = event.clone();
        let Change::Progress(_, p) = &mut event.change else {
            panic!()
        };
        p.response = Some(invalid);
        assert!(pending.clone().apply(&event).is_err());
    }
    assert_eq!(
        timeline::build(&old, task).receipts[&confirm.request].outcome,
        Outcome::Closed
    );
    e.reply(&f.paths, approve.clone(), 2100).unwrap();
    let events = Engine::load(&f.paths).unwrap().journal.events;
    let t = timeline::build(&events, task);
    assert_eq!(t.receipts.len(), 2);
    assert_eq!(
        t.receipts[&confirm.request].outcome,
        Outcome::Reply(ReplyResult::Confirmed)
    );
    let delivered = t.receipts[&approve.request];
    assert_eq!(delivered.outcome, Outcome::ApprovalConfirmed);
    assert_eq!(delivered.at, 2100);
    assert!(
        t.entries
            .iter()
            .any(|e| e.event == delivered.event && e.worker == Some(id + 1))
    );
    let recorded = timeline::build(&events[..events.len() - 1], task);
    assert_eq!(
        recorded.receipts[&approve.request].outcome,
        Outcome::ApprovalRecorded
    );
    assert!(t.entries.starts_with(&recorded.entries));
}

#[test]
fn replay_and_scoped_responses() {
    use Scenario::*;
    let mut f = setup();
    let id = f
        .engine
        .commit(&f.paths, |e| {
            let id = e.submit(&f.coord, draft(f.web, &[Approval, Input]), 0)?;
            run(e);
            Ok(id)
        })
        .unwrap();
    let mut engine = Engine::load(&f.paths).unwrap();
    let task = engine.state.tasks[&id].clone();
    let has = |e: &Engine, s| e.state.matches(&task, s);
    assert!(has(&engine, Status::WaitingInput) && has(&engine, Status::WaitingApproval));
    let mut ans = reply(
        &engine.state.workers[&task.workers[0]],
        Answer::Decision(false),
    );
    ans.session += 1;
    assert!(engine.reply(&f.paths, ans.clone(), 2000).is_err());
    ans.session -= 1;
    engine.reply(&f.paths, ans.clone(), 2000).unwrap();
    assert!(engine.reply(&f.paths, ans, 2000).is_err());
    assert!(!has(&engine, Status::WaitingApproval) && has(&engine, Status::WaitingInput));
    engine.cancel(id, 2100).unwrap();
    assert_eq!(engine.state.usage(f.web), (0, 0));
    let last = engine.journal.events.last().unwrap();
    engine.state.apply(last).unwrap();
    assert!(has(&engine, Status::Cancelled));
    assert!(
        engine
            .transition(task.workers[0], 3000, Status::Running, "invalid", None)
            .is_err()
    );
}
#[test]
fn cancelling_one_instance_invalidates_only_its_request_and_admits_one_worker() {
    use Scenario::*;
    let mut f = setup();
    let e = &mut f.engine;
    let task = e
        .submit(&f.coord, draft(f.web, &[Approval, Input, Pause, Pause]), 0)
        .unwrap();
    run(e);
    let ids = e.state.tasks[&task].workers.clone();
    let approval = reply(&e.state.workers[&ids[0]], Answer::Decision(true));
    let input = reply(&e.state.workers[&ids[1]], Answer::Text("Continue".into()));
    assert!(e.cancel_worker(ids[0], input.session, 1600).is_err());
    e.commit(&f.paths, |e| {
        e.cancel_worker(ids[0], approval.session, 1700)
    })
    .unwrap();
    assert!(e.cancel_worker(ids[0], approval.session, 1701).is_err());
    let mut restored = Engine::load(&f.paths).unwrap();
    assert_eq!(restored.state.usage(f.web), (2, 1));
    assert_eq!(restored.state.workers[&ids[0]].status(), Status::Cancelled);
    assert_eq!(restored.state.workers[&ids[2]].status(), Status::Starting);
    assert_eq!(restored.state.workers[&ids[3]].status(), Status::Queued);
    assert!(restored.reply(&f.paths, approval, 1800).is_err());
    restored.reply(&f.paths, input, 1801).unwrap();
    assert_eq!(restored.state.workers[&ids[1]].status(), Status::Running);
}

#[test]
fn slot_accounting_and_queue_fairness() {
    use Scenario::*;
    let mut f = setup();
    let e = &mut f.engine;
    let id = e
        .submit(&f.coord, draft(f.web, &[Pause, Approval, Complete]), 0)
        .unwrap();
    e.submit(&f.coord, draft(f.api, &[Crash]), 0).unwrap();
    run(e);
    assert_eq!(e.state.usage(f.web), (2, 1));
    assert_eq!(e.state.usage(f.api), (1, 0));
    let mut p = e.state.projects[&f.web].clone();
    p.max_workers = Some(1);
    e.save_project(p.clone(), 1600).unwrap();
    e.tick(1600).unwrap();
    assert_eq!(e.state.usage(f.web), (2, 1));
    p.max_workers = Some(3);
    e.save_project(p, 1700).unwrap();
    e.tick(1700).unwrap();
    assert_eq!(e.state.usage(f.web), (3, 0));
    e.cancel(id, 1800).unwrap();
    assert_eq!(e.state.usage(f.api), (1, 0));
    assert!(
        e.state
            .workers
            .values()
            .all(|w| w.progress.request.is_none())
    );
}
#[test]
fn mixed_requests_drain_across_projects_with_restarts_at_capacity() {
    use Scenario::*;
    let mut f = setup();
    let projects = [(f.web, 6), (f.api, 9)];
    let pattern = [
        Approval,
        Approval,
        Input,
        Confirmation,
        Single,
        Multiple,
        Clarification,
    ];
    let jobs = pattern.repeat(3);
    f.engine
        .commit(&f.paths, |e| {
            for (id, limit) in projects {
                let mut p = e.state.projects[&id].clone();
                p.max_workers = Some(limit);
                e.save_project(p, 0)?;
                e.submit(&f.coord, draft(id, &jobs), 0)?;
            }
            run(e);
            Ok(())
        })
        .unwrap();
    let mut seen = std::collections::BTreeSet::new();
    let mut rejected = None;
    let mut now = 1600;
    let mut rounds = 0;
    loop {
        let (mut e, _) = Engine::recover(&f.paths, now).unwrap();
        if e.state.idle() {
            assert_eq!(e.state.occupied(), 0);
            assert!(e.state.unconfirmed.is_empty());
            assert_eq!(seen.len(), jobs.len() * projects.len());
            for w in e.state.workers.values() {
                assert_eq!(
                    w.status(),
                    if rejected == Some(w.id) {
                        Status::Cancelled
                    } else {
                        Status::Completed
                    }
                );
            }
            break;
        }
        let count = |state: &State, status| {
            state
                .tasks
                .values()
                .filter(|t| state.matches(t, status))
                .count()
        };
        if rounds == 0 {
            assert_eq!(e.state.occupied(), GLOBAL_LIMIT as usize);
            assert_eq!(count(&e.state, Status::WaitingApproval), 2);
            assert_eq!(count(&e.state, Status::WaitingInput), 2);
            assert_eq!(e.state.usage(f.web), (6, 15));
            assert_eq!(e.state.usage(f.api), (6, 15));
        }
        let pending: Vec<_> = e
            .state
            .workers
            .values()
            .rev()
            .filter_map(|w| {
                let request = w.progress.request.as_ref()?;
                let answer = match request.kind {
                    Kind::Approval if rejected.is_none() => {
                        rejected = Some(w.id);
                        Answer::Decision(false)
                    }
                    Kind::Approval | Kind::Confirmation => Answer::Decision(true),
                    Kind::Text | Kind::Clarification => {
                        Answer::Text("Only for the receiving worker".into())
                    }
                    Kind::Single | Kind::Multiple => Answer::Choice(vec!["Tests".into()]),
                    _ => panic!("unexpected request"),
                };
                Some(reply(w, answer))
            })
            .collect();
        assert!(!pending.is_empty(), "No progress in round {rounds}");
        if rounds == 0 {
            // A valid response for another instance of the same role and
            // request type must fail even when both projects are waiting.
            let approval = |project| {
                pending
                    .iter()
                    .find(|answer| {
                        let worker = &e.state.workers[&answer.worker];
                        worker.project == project && worker.scenario == Approval
                    })
                    .unwrap()
            };
            let mut misrouted = approval(f.web).clone();
            misrouted.request = approval(f.api).request;
            assert!(e.reply(&f.paths, misrouted, now).is_err());
        }
        for answer in pending {
            assert!(seen.insert(answer.request));
            e.reply(&f.paths, answer.clone(), now).unwrap();
            assert!(e.reply(&f.paths, answer.clone(), now).is_err());
            if rejected == Some(answer.worker) {
                assert_eq!(count(&e.state, Status::WaitingApproval), 2);
            }
            assert!(e.state.occupied() <= GLOBAL_LIMIT as usize);
            for (id, limit) in projects {
                assert!(e.state.usage(id).0 <= limit as usize);
            }
        }
        e.commit(&f.paths, |e| {
            e.tick(now + 2000)?;
            e.tick(now + 2100)?;
            e.tick(now + 3600)
        })
        .unwrap();
        now += 4000;
        rounds += 1;
        assert!(rounds <= jobs.len());
    }
    assert!(rounds >= 4);
    assert!(
        !fs::read_to_string(f.paths.state())
            .unwrap()
            .contains("Only for the receiving worker")
    );
}

#[test]
fn ten_workers_reverse_answers_and_bounded_output() {
    use Scenario::*;
    let mut f = setup();
    let e = &mut f.engine;
    let mut p = e.state.projects[&f.web].clone();
    p.max_workers = Some(10);
    e.save_project(p, 0).unwrap();
    e.submit(
        &f.coord,
        draft(
            f.web,
            &[
                Input, Input, Input, Input, Input, Pause, RateLimit, Fail, Flood, Disconnect,
            ],
        ),
        0,
    )
    .unwrap();
    run(e);
    let mut replies = vec![];
    for w in e.state.workers.values() {
        if w.progress.request.is_some() {
            replies.push(reply(w, Answer::Text("ok".into())));
        }
        if w.scenario == Flood {
            assert!(w.progress.message.contains("9999") && w.progress.message.len() < 200);
        }
    }
    assert_eq!(replies.len(), 5);
    for r in replies.into_iter().rev() {
        e.reply(&f.paths, r.clone(), 2000).unwrap();
        assert_eq!(e.state.workers[&r.worker].status(), Status::Running);
        assert!(e.reply(&f.paths, r, 2000).is_err());
    }
    e.tick(5000).unwrap();
    e.tick(7000).unwrap();
    assert_eq!(e.state.usage(f.web), (2, 0));
    let failed = e
        .state
        .workers
        .values()
        .find(|w| w.scenario == Fail)
        .unwrap()
        .id;
    e.acknowledge(failed, 8000).unwrap();
    assert!(!e.state.workers[&failed].visible());
    assert_eq!(e.state.workers[&failed].status(), Status::Failed);
}

#[test]
fn approval_is_not_reissued_between_ticks() {
    let mut f = setup();
    let id = f
        .engine
        .submit(
            &f.coord,
            draft(f.web, &[Scenario::Approval, Scenario::Approval]),
            0,
        )
        .unwrap();
    run(&mut f.engine);
    let task = f.engine.state.tasks[&id].clone();
    for (i, worker) in task.workers.iter().enumerate() {
        let r = reply(&f.engine.state.workers[worker], Answer::Decision(true));
        f.engine.reply(&f.paths, r, 2000).unwrap();
        assert_eq!(
            f.engine.state.matches(&task, Status::WaitingApproval),
            i == 0
        );
    }
    f.engine.tick(3300).unwrap();
    assert!(f.engine.state.matches(&task, Status::Running));
    f.engine.tick(3500).unwrap();
    assert!(f.engine.state.matches(&task, Status::Completed));
}

#[test]
fn stale_invalid_and_unknown_requests_are_blocked() {
    let mut question = Request {
        id: 4,
        kind: Kind::Multiple,
        message: "Select".into(),
        options: vec!["a".into(), "b".into()],
        created: 1,
        expires: Some(7),
    };
    let both = Answer::Choice(question.options.clone());
    assert!(question.validate(&both, 6).is_ok());
    assert!(question.validate(&both, 7).is_err());
    assert!(
        question
            .validate(&Answer::Choice(vec!["a".into(), "a".into()]), 6)
            .is_err()
    );
    question.kind = Kind::Unknown;
    assert!(question.validate(&Answer::Decision(true), 3).is_err());
    let mut f = setup();
    let id = f
        .engine
        .submit(&f.coord, draft(f.web, &[Scenario::Input]), 0)
        .unwrap();
    run(&mut f.engine);
    let r = reply(
        f.engine.state.workers.values().next().unwrap(),
        Answer::Text("ok".into()),
    );
    f.engine.cancel(id, 1600).unwrap();
    assert!(f.engine.reply(&f.paths, r, 1700).is_err());
}

#[test]
fn project_overrides_and_snapshots_survive_replay() {
    let mut f = setup();
    let mut project = f.engine.state.projects[&f.web].clone();
    project.context = "Web only".into();
    project.overrides.insert(
        "qa".into(),
        WorkerSettings {
            instructions: "Use fixtures".into(),
            ..Default::default()
        },
    );
    project.local.insert(
        "accessibility".into(),
        LocalRole {
            name: "Accessibility Reviewer".into(),
            ..Default::default()
        },
    );
    f.engine
        .commit(&f.paths, |engine| {
            engine.save_project(project.clone(), 1)?;
            engine.submit(&f.coord, draft(f.web, &[Scenario::Pause]), 2)?;
            project.overrides.clear();
            engine.save_project(project, 3)
        })
        .unwrap();
    let state = Engine::load(&f.paths).unwrap().state;
    assert!(
        state
            .workers
            .values()
            .next()
            .unwrap()
            .config
            .context
            .contains("Use fixtures")
    );
    assert!(state.projects[&f.web].overrides.is_empty());
    assert_eq!(state.projects[&f.web].local.len(), 1);
    assert!(state.projects[&f.api].local.is_empty());
    assert_eq!(
        fs::read_to_string(f.dir.path().join("roles/qa.md")).unwrap(),
        "# Tester\nCheck the change"
    );
}

#[test]
fn coordinator_policy_is_mandatory_and_sources_follow_assignment_precedence() {
    let mut f = setup();
    let file = f.dir.path().join("coordinator.yaml");
    let manifest = fs::read_to_string(&file).unwrap();
    fs::write(&file, format!("{manifest}\npolicy:\n  writes: deny\n")).unwrap();
    let mut c = Coordinator::selected(&f.paths).unwrap().unwrap();
    let p = f.engine.state.projects.get_mut(&f.web).unwrap();
    p.writes = Policy::Ask;
    p.model = Some("project-model".into());
    p.overrides.insert(
        "qa".into(),
        WorkerSettings {
            model: Some("worker-model".into()),
            ..Default::default()
        },
    );
    let mut request = draft(f.web, &[Scenario::Approval]);
    let a = &mut request.work[0].assignment;
    let r = p.resolve(&c, a).unwrap();
    assert_eq!(r.writes, Policy::Deny);
    assert_eq!(
        r.sources,
        Sources {
            account: Origin::Adapter,
            agent: Origin::Project,
            model: Origin::Worker,
            writes: Origin::Coordinator
        }
    );
    a.model = Some("chosen".into());
    a.writes = Policy::Allow;
    let reviewed = f.engine.preview(&c, &request).unwrap();
    assert_eq!(reviewed[0].sources.model, Origin::Assignment);
    let task = f.engine.submit(&c, request, 0).unwrap();
    c.policy.writes = Policy::Allow;
    run(&mut f.engine);
    let w = &f.engine.state.workers[&f.engine.state.tasks[&task].workers[0]];
    assert_eq!(w.config, reviewed[0]);
    assert_eq!(w.status(), Status::Failed);
    assert!(w.progress.request.is_none());
    fs::write(&file, format!("{manifest}\npolicy:\n  wirtes: deny\n")).unwrap();
    assert!(Coordinator::selected(&f.paths).is_err());
}

fn statuses(e: &Engine, task: Id) -> Vec<Status> {
    let ids = e.state.tasks[&task].workers.iter();
    ids.map(|id| e.state.workers[id].status()).collect()
}
#[test]
fn work_waits_only_for_the_items_it_names() {
    use Status::*;
    let mut f = setup();
    let mut p = f.engine.state.projects[&f.web].clone();
    p.max_workers = Some(6);
    f.engine.save_project(p, 0).unwrap();
    // 0 pauses, 1 fails, 2 waits for 0, 3 for 1, 4 for 3 and 5 for nothing.
    let jobs = [
        Scenario::Pause,
        Scenario::Fail,
        Scenario::Flood,
        Scenario::Flood,
        Scenario::Flood,
        Scenario::Flood,
    ];
    let mut d = draft(f.web, &jobs);
    for (item, after) in [(2, vec![0]), (3, vec![1]), (4, vec![3])] {
        d.work[item].after = after;
    }
    assert_eq!(d.levels().unwrap(), [0, 0, 1, 1, 2, 0]);
    for (item, after) in [
        (0, vec![0]),
        (0, vec![9]),
        (0, vec![2]),
        (1, vec![4]),
        (4, vec![3, 3]),
    ] {
        let mut bad = d.clone();
        bad.work[item].after = after;
        assert!(f.engine.submit(&f.coord, bad, 0).is_err());
    }
    let mut plan = d.clone();
    plan.mode = RunMode::Plan;
    assert!(f.engine.submit(&f.coord, plan, 0).is_err());

    let task = f
        .engine
        .commit(&f.paths, |e| e.submit(&f.coord, d, 0))
        .unwrap();
    let id = |item: Id| task * 100 + item;
    assert_eq!(f.engine.state.usage(f.web), (3, 3));
    f.engine
        .commit(&f.paths, |e| {
            e.tick(1)?;
            e.tick(1500)
        })
        .unwrap();
    assert_eq!(
        statuses(&f.engine, task),
        [Running, Failed, Queued, Queued, Queued, Completed]
    );
    let held = |e: &Engine| {
        let workers = e.state.tasks[&task].workers.iter();
        workers
            .filter(|id| e.state.held(&e.state.workers[id]))
            .copied()
            .collect::<Vec<_>>()
    };
    // The failure holds its own chain. Item 2 still only waits.
    assert_eq!(held(&f.engine), [id(3), id(4)]);
    let skipped = f.engine.transition(id(4), 1600, Starting, "Skip", None);
    assert!(skipped.unwrap_err().to_string().contains("Earlier work"));
    let (mut e, _) = Engine::recover(&f.paths, 1600).unwrap();
    e.resume_mock(id(0), 1601).unwrap();
    for now in (1700..20_000).step_by(700) {
        e.tick(now).unwrap();
    }
    assert_eq!(
        statuses(&e, task),
        [Completed, Failed, Completed, Queued, Queued, Completed]
    );
    // Held work stays visible with the failure and keeps the history open.
    assert!(e.state.matches(&e.state.tasks[&task], Failed));
    assert!(!e.state.idle());
    assert!(e.retry(id(0), 20_000).is_err());
    e.commit(&f.paths, |e| e.retry(id(1), 20_000)).unwrap();
    assert!(e.retry(id(1), 20_001).is_err());
    assert!(e.transition(id(1), 20_001, Running, "Old", None).is_err());
    let (mut e, _) = Engine::recover(&f.paths, 20_001).unwrap();
    let next = &e.state.workers[&id(6)];
    assert_eq!(next.config, e.state.workers[&id(1)].config);
    assert_eq!(e.state.workers[&id(1)].replaced_by, Some(id(6)));
    assert!(held(&e).is_empty());
    for now in (20_100..50_000).step_by(700) {
        e.tick(now).unwrap();
        if statuses(&e, task)[3] != Queued {
            assert_eq!(statuses(&e, task)[6], Completed);
        }
    }
    assert!(e.state.matches(&e.state.tasks[&task], Completed));
    assert!(!e.state.matches(&e.state.tasks[&task], Failed));
    assert_eq!(e.state.handoffs(&e.state.workers[&id(3)])[0].id, id(6));
    assert_eq!(e.state.usage(f.web), (0, 0));
}
#[test]
fn a_dense_dependency_graph_shows_the_stopped_attempt_once_per_wait() {
    let mut f = setup();
    let mut draft = draft(f.web, &[Scenario::Complete; 64]);
    draft.work[0].scenario = Scenario::Fail;
    // Each pair depends on the preceding pair, all the way back to item 0.
    for (i, work) in draft.work.iter_mut().enumerate().skip(1) {
        work.after = if i <= 2 {
            vec![0]
        } else {
            let start = ((i - 1) / 2) * 2 - 1;
            vec![start, start + 1]
        };
    }
    let e = &mut f.engine;
    let first = e.submit(&f.coord, draft, 0).unwrap() * 100;
    let last = first + 63;
    assert!(!e.state.held(&e.state.workers[&last]));
    run(e);
    assert_eq!(e.state.blocker(&e.state.workers[&last]).unwrap().id, first);
    let reason = e.state.workers[&last].progress.reason.as_ref().unwrap();
    assert!(reason.text.contains(&format!("Tester #{first} stopped")));
    let revision = e.state.revision;
    e.tick(2200).unwrap();
    assert_eq!(e.state.revision, revision);
    e.retry(first, 2300).unwrap();
    assert!(!e.state.held(&e.state.workers[&last]));
    assert_eq!(e.state.workers[&last].progress.step, 0);
    let timeline = timeline::build(&e.journal.events, first / 100);
    assert_eq!(
        timeline
            .entries
            .iter()
            .filter(|e| e.worker == Some(last) && e.text.ends_with("is waiting"))
            .count(),
        3
    );
}

#[test]
fn quiet_periods_describe_recorded_activity_only() {
    let mut f = setup();
    let e = &mut f.engine;
    let task = e
        .submit(
            &f.coord,
            draft(
                f.web,
                &[Scenario::Input, Scenario::Pause, Scenario::Complete],
            ),
            0,
        )
        .unwrap();
    run(e);
    e.cancel(task, 301_500).unwrap();
    let timeline = timeline::build(&e.journal.events, task);
    assert!(timeline.quiet_period(1500, 301_499).is_none());
    assert_eq!(
        timeline.quiet_period(1500, 301_500).unwrap(),
        "5 min without events · 1 working · 1 waiting · 1 waiting for you"
    );
    assert_eq!(
        timeline.quiet_period(301_501, 601_501).unwrap(),
        "5 min without events · No worker activity recorded"
    );
}

#[test]
fn timeline_combines_resumed_work_without_counting_the_wait_twice() {
    use timeline::{Bar, Phase::*, Span};
    let mut bar = Bar {
        worker: 1,
        name: "Tester".into(),
        spans: vec![
            Span {
                phase: Waiting,
                from: 0,
                to: Some(500),
            },
            Span {
                phase: Working,
                from: 500,
                to: Some(1100),
            },
            Span {
                phase: NeedsYou,
                from: 1100,
                to: Some(61100),
            },
            Span {
                phase: Working,
                from: 61100,
                to: None,
            },
        ],
    };
    assert_eq!(bar.phase_times(61_600), [500, 1100, 60_000]);
    bar.spans.last_mut().unwrap().to = Some(61_600);
    assert_eq!(bar.phase_times(120_000), [500, 1100, 60_000]);
}

/// Check the cues used in README's one-minute reading exercise. This verifies
/// the information a reader has after reopening, not human comprehension.
#[test]
fn timeline_distinguishes_capacity_from_dependencies_in_the_reading_exercise() {
    use Scenario::{Complete, Fail};
    for limit in [3, 1] {
        let mut f = setup();
        let mut project = f.engine.state.projects[&f.web].clone();
        project.max_workers = Some(limit);
        let mut work = draft(f.web, &[Complete, Fail, Complete, Complete]);
        work.work[2].after = vec![0];
        work.work[3].after = vec![1, 2];
        let task = f
            .engine
            .commit(&f.paths, |engine| {
                engine.save_project(project, 0)?;
                engine.submit(&f.coord, work, 1)
            })
            .unwrap();
        let [a, b, c, d, replacement] = [0, 1, 2, 3, 4].map(|i| task * 100 + i);
        f.engine
            .commit(&f.paths, |e| {
                for now in (100..60_000).step_by(500) {
                    e.tick(now)?;
                    let failed = &e.state.workers[&b];
                    if failed.status() == Status::Failed && failed.replaced_by.is_none() {
                        e.retry(b, now)?;
                    }
                }
                Ok(())
            })
            .unwrap();
        let (recovered, _) = Engine::recover(&f.paths, 60_000).unwrap();
        assert!(
            recovered
                .state
                .matches(&recovered.state.tasks[&task], Status::Completed)
        );
        let timeline = timeline::build(&recovered.journal.events, task);
        let events = &timeline.entries;
        let start = |id| {
            events
                .iter()
                .find(|e| e.worker == Some(id) && e.text.ends_with(" started"))
                .unwrap()
        };
        let waiting = |id, text: &str| {
            events.iter().any(|e| {
                e.worker == Some(id)
                    && e.text.ends_with(" is waiting")
                    && e.reason
                        .as_ref()
                        .is_some_and(|r| r.source == Author::Rule && r.text.contains(text))
            })
        };
        assert_eq!(start(a).at == start(b).at, limit == 3);
        assert_eq!(waiting(b, "No free slot in this project"), limit == 1);
        assert!(waiting(c, &format!("results of Tester #{a}")));
        assert!(waiting(d, &format!("Tester #{b} stopped")));
        let failed = events
            .iter()
            .find(|e| e.worker == Some(b) && e.kind == timeline::Kind::Problem)
            .unwrap();
        let retry = events.iter().find(|e| e.replaces == Some(b)).unwrap();
        assert_eq!(retry.worker, Some(replacement));
        assert!(failed.event < retry.event && retry.event < start(d).event);
        let mut sources = start(d).reason.as_ref().unwrap().received_from.clone();
        sources.sort_unstable();
        assert_eq!(sources, [c, replacement]);
    }
}

#[test]
fn a_timeline_explains_who_did_what_and_why() {
    use timeline::{Kind, Phase};
    let mut f = setup();
    let mut p = f.engine.state.projects[&f.web].clone();
    p.max_workers = Some(4);
    f.engine.save_project(p, 0).unwrap();
    let mut d = draft(f.web, &[Scenario::Fail, Scenario::Flood, Scenario::Input]);
    d.work[1].after = vec![0];
    let other = f
        .engine
        .submit(&f.coord, draft(f.api, &[Scenario::Flood]), 0)
        .unwrap();
    let task = f.engine.submit(&f.coord, d, 1000).unwrap();
    let id = |n: Id| task * 100 + n;
    let e = &mut f.engine;
    e.tick(1001).unwrap();
    e.tick(3000).unwrap();
    e.retry(id(0), 63_000).unwrap();
    e.cancel_worker(id(2), id(2), 64_000).unwrap();
    for now in (65_000..90_000).step_by(1000) {
        e.tick(now).unwrap();
    }
    let t = timeline::build(&e.journal.events, task);
    assert_eq!(t.revision, e.state.revision);
    assert!(t.entries.is_sorted_by_key(|e| e.at));
    assert!(
        t.entries
            .iter()
            .all(|e| e.worker.is_none_or(|w| w / 100 == task))
    );
    let find = |text: &str| {
        let text = text.replace('$', &task.to_string());
        let found = t.entries.iter().find(|e| e.text == text);
        found.unwrap_or_else(|| panic!("{text}: {:#?}", t.entries))
    };
    let why = |text: &str| {
        let reason = find(text).reason.as_ref().unwrap();
        (reason.source, reason.text.replace(&task.to_string(), "$"))
    };
    let expect = |source, text: &str| (source, text.to_owned());
    assert_eq!(
        why("Tester #$01 delegated by you"),
        expect(Author::User, "It needs the results of Tester #$00")
    );
    assert_eq!(
        why("Tester #$00 failed"),
        expect(Author::Worker, "Simulated check failed")
    );
    assert_eq!(
        why("Tester #$03 delegated by you to replace Tester #$00"),
        expect(Author::User, "The earlier attempt ended as failed")
    );
    assert_eq!(
        why("Tester #$01 started"),
        expect(Author::Rule, "The results of Tester #$03 are available")
    );
    assert_eq!(
        why("Tester #$02 was cancelled"),
        expect(Author::User, "You cancelled this worker")
    );
    assert_eq!(
        find("Tester #$01 started")
            .reason
            .as_ref()
            .unwrap()
            .received_from,
        [id(3)]
    );
    let replacement = find("Tester #$03 delegated by you to replace Tester #$00");
    assert_eq!(replacement.replaces, Some(id(0)));
    assert_eq!(replacement.worker, Some(id(3)));
    assert!(
        replacement
            .reason
            .as_ref()
            .unwrap()
            .received_from
            .is_empty()
    );
    assert_eq!(find("Tester #$01 started").replaces, None);
    assert_eq!(find("Tester #$00 failed").kind, Kind::Problem);
    assert_eq!(find("Tester #$02 needs your answer").kind, Kind::Decision);
    // A closed event still points to its own question, even after cancellation.
    let past = find("Tester #$02 needs your answer");
    let Some(timeline::Target::Request(question)) = &past.target else {
        panic!()
    };
    assert_eq!(question.id, past.event);
    assert_eq!(
        t.receipts[&question.id].outcome,
        timeline::Outcome::Cancelled
    );
    assert_eq!(question.kind, mandoor::engine::Kind::Text);
    assert_eq!(past.worker, Some(id(2)));
    assert!(e.state.workers[&id(2)].progress.request.is_none());
    assert!(find("Tester #$02 was cancelled").target.is_none());
    let phases = |n: usize| t.bars[n].spans.iter().map(|s| s.phase).collect::<Vec<_>>();
    assert_eq!(phases(1), [Phase::Waiting, Phase::Working]);
    assert_eq!(phases(2), [Phase::Waiting, Phase::Working, Phase::NeedsYou]);
    assert!(
        t.bars
            .iter()
            .all(|b| b.spans.iter().all(|s| s.to.is_some()))
    );
    let state = &e.state;
    let text = timeline::summary(state, &state.tasks[&task], &t, 999_000_000);
    assert!(text.starts_with("Cancelled after 1 min."), "{text}");
    assert!(text.ends_with("One problem was recorded."), "{text}");
    let totals = |state: &State| timeline::totals(state, &state.tasks[&task], &t, 999_000_000);
    let text = totals(state);
    assert!(
        text.contains(" working · ") && !text.contains("tokens"),
        "{text}"
    );
    let mut counted = state.clone();
    let worker = counted.tasks[&task].workers[0];
    counted.workers.get_mut(&worker).unwrap().token_usage = Some(TokenUsage {
        input_tokens: 40,
        output_tokens: 2,
        cached_input_tokens: None,
    });
    let text = totals(&counted);
    assert!(text.contains("42 tokens reported by 1 of "), "{text}");

    // Settings that change later do not rewrite the account.
    let mut renamed = e.state.projects[&f.web].clone();
    renamed.name = "Renamed".into();
    e.save_project(renamed, 91_000).unwrap();
    assert_eq!(timeline::build(&e.journal.events, task).entries, t.entries);

    // Records from before reasons existed stay readable without invented ones.
    let mut old = e.journal.events.clone();
    for event in &mut old {
        match &mut event.change {
            Change::Created(_, workers) => workers.iter_mut().for_each(|w| w.delegated = None),
            Change::Progress(_, p) => p.reason = None,
            _ => {}
        }
    }
    let older = timeline::build(&old, task);
    assert_eq!(older.entries.len(), t.entries.len());
    assert!(older.entries[0].reason.is_none());
    assert_eq!(timeline::build(&old, other).bars.len(), 1);
    for (ms, text) in [
        (0, "0 s"),
        (900, "<1 s"),
        (59_000, "59 s"),
        (720_000, "12 min"),
        (7_500_000, "2 h 5 min"),
        (180_000_000, "2 d 2 h"),
    ] {
        assert_eq!(timeline::duration(ms), text);
    }
}
#[test]
fn journals_with_stages_still_wait_for_every_earlier_stage() {
    use Status::*;
    let mut f = setup();
    let d = draft(f.web, &[Scenario::Pause, Scenario::Flood]);
    f.engine
        .commit(&f.paths, |e| e.submit(&f.coord, d, 0))
        .unwrap();
    // Rebuild the launch event the way earlier builds wrote it.
    let created = f
        .engine
        .journal
        .events
        .iter()
        .position(|e| matches!(e.change, Change::Created(..)))
        .unwrap();
    let mut old = Engine::default();
    for event in &f.engine.journal.events[..=created] {
        let mut value = serde_json::to_value(event).unwrap();
        if let Some(workers) = value["change"].get_mut("Created") {
            workers[1][1]["stage"] = 1.into();
            assert!(workers[1][1].get("after").is_none());
        }
        old.state
            .apply(&serde_json::from_value(value).unwrap())
            .unwrap();
    }
    let task = *old.state.tasks.keys().next().unwrap();
    for now in (1..9000).step_by(1000) {
        old.tick(now).unwrap();
    }
    assert_eq!(statuses(&old, task), [Running, Queued]);
    old.cancel_worker(task * 100, task * 100, 9001).unwrap();
    assert!(old.state.held(&old.state.workers[&(task * 100 + 1)]));
    old.retry(task * 100, 9002).unwrap();
    for now in (9003..30_000).step_by(1000) {
        old.tick(now).unwrap();
    }
    assert_eq!(statuses(&old, task), [Cancelled, Completed, Completed]);
}
#[test]
fn a_release_needs_independent_review_and_the_exact_candidate() {
    let mut f = setup();
    let mut d = draft(f.web, &[Scenario::Flood, Scenario::Complete]);
    d.release = true;
    let refused = |e: &mut Engine, d: &Draft| {
        let before = e.state.revision;
        let error = e.submit(&f.coord, d.clone(), 0).unwrap_err().to_string();
        assert_eq!(e.state.revision, before);
        error
    };
    // The author alone, a parallel reviewer, a reviewer that can write and a
    // later author all fail the same rule.
    for (waits, denied) in [
        (false, [false, false]),
        (false, [false, true]),
        (true, [false, false]),
        (true, [true, false]),
        (true, [true, true]),
    ] {
        d.work[1].after = if waits { vec![0] } else { vec![] };
        for (job, deny) in d.work.iter_mut().zip(denied) {
            job.assignment.writes = if deny { Policy::Deny } else { Policy::Allow };
        }
        assert!(refused(&mut f.engine, &d).contains("release decision needs"));
    }
    d.work[0].assignment.writes = Policy::Allow;
    let mut plan = d.clone();
    plan.mode = RunMode::Plan;
    plan.work[1].after.clear();
    assert!(refused(&mut f.engine, &plan).contains("Task only"));

    let history = f.dir.path().join("summaries");
    fs::create_dir(&history).unwrap();
    let mut project = f.engine.state.projects[&f.web].clone();
    project.history = Some(history.clone());
    f.engine.save_project(project, 0).unwrap();
    let (task, other) = f
        .engine
        .commit(&f.paths, |e| {
            Ok((
                e.submit(&f.coord, d.clone(), 0)?,
                e.submit(&f.coord, d.clone(), 0)?,
            ))
        })
        .unwrap();
    let early = f
        .engine
        .state
        .candidate(&f.engine.state.tasks[&task])
        .unwrap();
    assert!(
        f.engine
            .decide_release(&f.paths, task, early.clone(), true, 1)
            .is_err()
    );
    for now in (1..40_000).step_by(700) {
        f.engine.commit(&f.paths, |e| e.tick(now)).unwrap();
    }
    let (mut engine, _) = Engine::recover(&f.paths, 40_000).unwrap();
    let record = engine.state.tasks[&task].clone();
    let [author, reviewer] = [0, 1].map(|i| &engine.state.workers[&record.workers[i]]);
    assert_ne!(author.session, reviewer.session);
    assert_eq!(engine.state.handoffs(reviewer)[0].id, author.id);
    assert!(engine.state.handoffs(author).is_empty());
    assert!(
        reviewer
            .progress
            .message
            .contains(&format!("#{}", author.id))
    );
    assert!(engine.state.awaiting_release(&record));
    assert!(engine.state.matches(&record, Status::WaitingApproval));
    assert!(!engine.state.matches(&record, Status::Completed));
    // No summary is due, so none can omit the decision.
    assert!(engine.state.unsaved_history().is_empty());
    assert!(engine.record(40_000, Change::HistorySaved(task)).is_err());

    let candidate = engine.state.candidate(&record).unwrap();
    let foreign = engine.state.candidate(&engine.state.tasks[&other]).unwrap();
    for stale in [early, foreign.clone(), String::new()] {
        let error = engine
            .decide_release(&f.paths, task, stale, true, 40_001)
            .unwrap_err();
        assert!(error.to_string().contains("candidate changed"));
    }
    engine
        .commit(&f.paths, |e| {
            e.decide_release(&f.paths, task, candidate.clone(), true, 40_002)?;
            e.decide_release(&f.paths, other, foreign, false, 40_003)
        })
        .unwrap();
    let (mut engine, _) = Engine::recover(&f.paths, 40_004).unwrap();
    for (id, approved) in [(task, true), (other, false)] {
        let record = engine.state.tasks[&id].clone();
        assert_eq!(record.decision.as_ref().unwrap().approved, approved);
        assert!(engine.state.matches(&record, Status::Completed));
        // One decision is final.
        let candidate = engine.state.candidate(&record).unwrap();
        assert!(
            engine
                .decide_release(&f.paths, id, candidate, !approved, 40_005)
                .is_err()
        );
        let timeline = mandoor::timeline::build(&engine.journal.events, id);
        let file = mandoor::history::save(&engine.state, &record, &timeline, &history).unwrap();
        let text = fs::read_to_string(file).unwrap();
        let last = record.decision.as_ref().unwrap().at;
        assert_eq!(timeline.last_activity(), Some(last));
        let summary = mandoor::timeline::summary(&engine.state, &record, &timeline, last + 100_000);
        assert_eq!(summary.contains("rejected the release"), !approved);
        let header: serde_json::Value =
            serde_saphyr::from_str(text.split("---").nth(1).unwrap()).unwrap();
        assert_eq!(header["finished_at"], header["release"]["decided_at"]);
        assert!(header["release"].get("combined_commit").is_none());
        assert!(record.decision.as_ref().unwrap().combined_commit.is_none());
        let word = if approved { "Approved" } else { "Rejected" };
        assert!(text.contains(&format!("decision: {word}")));
        assert!(text.contains(&record.decision.unwrap().candidate));
    }
    assert_eq!(engine.state.unsaved_history().len(), 2);

    // A failed review never reaches a decision.
    d.work[1].scenario = Scenario::Fail;
    let failed = engine.submit(&f.coord, d, 50_000).unwrap();
    for now in (50_001..60_000).step_by(700) {
        engine.tick(now).unwrap();
    }
    let record = engine.state.tasks[&failed].clone();
    assert!(engine.state.matches(&record, Status::Failed));
    let candidate = engine.state.candidate(&record).unwrap();
    assert!(
        engine
            .decide_release(&f.paths, failed, candidate, true, 60_000)
            .is_err()
    );
}
#[test]
fn prompt_references_reach_each_worker_and_stay_inside_the_project() {
    let mut f = setup();
    let root = f.engine.state.projects[&f.web].root.clone();
    fs::write(root.join("limits.md"), "The limit is three").unwrap();
    fs::write(f.dir.path().join("private.md"), "outside").unwrap();
    let mut d = draft(f.web, &[Scenario::Complete; 2]);
    for job in &mut d.work {
        job.assignment.references = vec!["limits.md".into()];
    }
    let reviewed = f.engine.preview(&f.coord, &d).unwrap();
    for config in &reviewed {
        assert!(
            config
                .context
                .contains("## Assignment / limits.md\nThe limit is three")
        );
    }
    fs::write(root.join("limits.md"), "The limit is four").unwrap();
    assert_ne!(f.engine.preview(&f.coord, &d).unwrap(), reviewed);
    fs::write(root.join("image.bin"), [0xff, 0xfe, 0x00]).unwrap();
    for file in ["../private.md", "gone.md", "image.bin"] {
        d.work[1].assignment.references = vec![file.into()];
        assert!(f.engine.submit(&f.coord, d.clone(), 0).is_err(), "{file}");
    }
    let escape = f.dir.path().join("private.md");
    d.work[1].assignment.references = vec![escape];
    assert!(f.engine.submit(&f.coord, d, 0).is_err());
    assert!(f.engine.state.tasks.is_empty());
}
#[test]
fn missing_references_are_listed_without_touching_running_sessions() {
    let mut f = setup();
    let id = f.web;
    let mut p = f.engine.state.projects[&id].clone();
    p.defaults = vec!["qa".into(), "local:a11y".into()];
    p.agent = Some("lab-agent".into());
    p.overrides.entry("qa".into()).or_default().instructions = "Web only".into();
    let mut local = LocalRole {
        name: "Accessibility".into(),
        ..Default::default()
    };
    local.settings.agent = Some("lab-agent".into());
    p.local.insert("a11y".into(), local);
    f.coord.agents.insert(
        "lab-agent".into(),
        Profile {
            id: "lab-agent".into(),
            name: "Lab".into(),
            adapter: MOCK.into(),
            model: None,
            models: vec![],
        },
    );
    f.engine.save_project(p.clone(), 1).unwrap();
    assert!(p.missing(&f.coord).is_empty());
    assert!(p.uses_agent("lab-agent") && !p.uses_agent(MOCK));
    let task = f
        .engine
        .submit(&f.coord, draft(id, &[Scenario::Pause]), 2)
        .unwrap();
    run(&mut f.engine);
    let before = f.engine.state.workers[&(task * 100)].config.clone();

    f.coord.agents.clear();
    f.coord.roles.clear();
    assert_eq!(
        p.missing(&f.coord),
        [
            Missing::DefaultRole("qa".into()),
            Missing::CustomizedRole("qa".into()),
            Missing::ProjectAgent("lab-agent".into()),
            Missing::WorkerAgent {
                role: "local:a11y".into(),
                agent: "lab-agent".into()
            },
        ]
    );
    assert!(
        f.engine
            .submit(&f.coord, draft(id, &[Scenario::Complete]), 3)
            .is_err()
    );
    let worker = &f.engine.state.workers[&(task * 100)];
    assert_eq!(worker.status(), Status::Running);
    assert_eq!(worker.config, before);
    // Built-in agents never depend on a shared profile.
    p.agent = Some(CODEX.into());
    p.local.clear();
    p.overrides.clear();
    p.defaults.clear();
    assert!(p.missing(&f.coord).is_empty());
}
#[test]
fn native_features_are_unavailable_without_adapter_support() {
    use mandoor::adapter::capabilities;
    for adapter in [MOCK, CODEX, "unavailable"] {
        let features = capabilities(adapter);
        assert!(!features.native_worktrees && !features.session_fork && !features.subagents);
        assert_eq!(features.resume, adapter == MOCK);
        assert_eq!(features.usage, adapter == CODEX);
        assert!(!features.models);
        assert_eq!(features.approvals, adapter == MOCK);
    }
}

#[test]
fn unavailable_adapter_cannot_silently_ignore_an_approval_rule() {
    let mut f = setup();
    f.coord.agents.insert(
        "offline".into(),
        Profile {
            id: "offline".into(),
            name: "Offline".into(),
            adapter: "offline".into(),
            model: None,
            models: vec![],
        },
    );
    let mut request = draft(f.web, &[Scenario::Approval]);
    request.work[0].assignment.agent = Some("offline".into());
    request.work[0].assignment.writes = Policy::Ask;
    assert!(
        f.engine
            .preview(&f.coord, &request)
            .unwrap_err()
            .to_string()
            .contains("cannot enforce")
    );
    assert!(f.engine.submit(&f.coord, request, 1).is_err());
    assert!(f.engine.state.workers.is_empty());
}

#[test]
fn torn_writes_and_corrupt_history_fail_closed_without_losing_evidence() {
    let mut f = setup();
    let path = f.paths.state();
    let staged = path.with_file_name(".state.json-uncommitted");
    fs::write(&staged, b"{").unwrap();
    assert!(Engine::load(&f.paths).is_err());
    let task = f
        .engine
        .commit(&f.paths, |e| {
            e.submit(&f.coord, draft(f.web, &[Scenario::Input]), 0)
        })
        .unwrap();
    let complete = fs::read(&path).unwrap();
    let recovered = Engine::recover(&f.paths, 60).unwrap().0;
    assert!(recovered.state.tasks.contains_key(&task));
    assert_eq!(fs::read(&staged).unwrap(), b"{");
    fs::remove_file(&staged).unwrap();
    let original = String::from_utf8(complete.clone()).unwrap();
    let mut bad = vec![
        original[..original.len() / 2].to_owned(),
        original.replace("Exercise the mock", "Altered task"),
        original.replace(
            &format!("\"revision\":{}", recovered.state.revision),
            "\"revision\":1",
        ),
        r#"{"schema_version":1,"events":[]}"#.into(),
    ];
    // A legacy file has no checksum. Validate sequence IDs and internal references too.
    let events = &f.engine.journal.events;
    let legacy = serde_json::json!({"schema_version": 1, "events": events});
    for (index, id) in [(1, 1), (1, 9)] {
        let mut invalid = legacy.clone();
        invalid["events"][index]["id"] = id.into();
        bad.push(invalid.to_string());
    }
    let mut invalid = legacy.clone();
    invalid["events"][2]["change"]["Created"][1][0]["session"] = 999.into();
    bad.push(invalid.to_string());
    for data in bad {
        fs::write(&path, &data).unwrap();
        let err = Engine::recover(&f.paths, 100)
            .err()
            .expect("unsafe recovery");
        assert!(err.to_string().contains("Recovery stopped"));
        assert_eq!(fs::read_to_string(&path).unwrap(), data);
    }
    fs::remove_file(&path).unwrap();
    assert!(Engine::load(&f.paths).is_err());
    fs::write(&path, legacy.to_string()).unwrap();
    let mut migrated = Engine::recover(&f.paths, 200).unwrap().0;
    assert_eq!(fs::read_to_string(&path).unwrap(), legacy.to_string());
    migrated.commit(&f.paths, |e| e.tick(201)).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["schema_version"], mandoor::journal::JOURNAL);
    assert_eq!(Engine::load(&f.paths).unwrap().state.tasks.len(), 1);
}

#[test]
fn expiry_cannot_retire_an_approval_whose_delivery_is_uncertain() {
    let mut f = setup();
    let task = f
        .engine
        .commit(&f.paths, |e| {
            let mut p = e.state.projects[&f.web].clone();
            p.mock_reply_timeout_seconds = std::num::NonZeroU32::new(1);
            e.save_project(p, 0)?;
            let task = e.submit(
                &f.coord,
                draft(
                    f.web,
                    &[Scenario::Approval, Scenario::Approval, Scenario::Pause],
                ),
                0,
            )?;
            run(e);
            let worker = &e.state.workers[&(task * 100)];
            let intent = ApprovalKey {
                worker: worker.id,
                session: worker.session,
                request: worker.progress.request.as_ref().unwrap().id,
            };
            e.record(2499, Change::ApprovalIntent(intent))?;
            Ok(task)
        })
        .unwrap();
    let (mut e, _) = Engine::recover(&f.paths, 2500).unwrap();
    let interrupted = task * 100;
    assert_eq!(
        statuses(&e, task),
        [Status::Interrupted, Status::Failed, Status::Queued]
    );
    assert!(e.state.unconfirmed.contains_key(&interrupted));
    e.commit(&f.paths, |e| e.tick(5000)).unwrap();
    assert_eq!(
        statuses(&e, task),
        [Status::Interrupted, Status::Failed, Status::Starting]
    );
    assert_eq!(e.state.usage(f.web), (2, 0));
    let (again, _) = Engine::recover(&f.paths, 100_000).unwrap();
    assert_eq!(again.state.revision, e.state.revision);
    assert!(again.state.unconfirmed.contains_key(&interrupted));
    let receipt = timeline::build(&again.journal.events, task).receipts
        [&again.state.unconfirmed[&interrupted].request];
    assert_eq!(receipt.outcome, timeline::Outcome::ApprovalRecorded);
    assert_eq!(receipt.at, 2499);
    assert!(
        !again
            .journal
            .events
            .iter()
            .any(|e| matches!(e.change, Change::ApprovalConfirmed(_)))
    );
}

#[test]
fn crash_during_approval_keeps_slot_and_prevents_replay_until_cancelled() {
    use Scenario::*;
    let mut f = setup();
    let task = f
        .engine
        .commit(&f.paths, |e| {
            let task = e.submit(&f.coord, draft(f.web, &[Approval, Input, Complete]), 0)?;
            run(e);
            Ok(task)
        })
        .unwrap();
    let worker = f.engine.state.tasks[&task].workers[0];
    let response = reply(&f.engine.state.workers[&worker], Answer::Decision(true));
    let key = ApprovalKey {
        worker,
        session: response.session,
        request: response.request,
    };
    // Simulate a crash after accepting the action, before a durable acknowledgement.
    f.engine
        .commit(&f.paths, |e| e.record(1700, Change::ApprovalIntent(key)))
        .unwrap();
    let revision = f.engine.state.revision;
    let bytes = fs::read(f.paths.state()).unwrap();
    for now in [30_000, 90_000] {
        let (mut engine, restored) = Engine::recover(&f.paths, now).unwrap();
        assert_eq!(restored.len(), 3);
        let w = &engine.state.workers[&worker];
        assert_eq!(w.status(), Status::Interrupted);
        assert!(!engine.state.can_resume(w));
        assert!(w.progress.request.is_none());
        assert_eq!(engine.state.unconfirmed[&worker], key);
        assert!(engine.reply(&f.paths, response.clone(), now).is_err());
        assert!(engine.resume_mock(worker, now).is_err());
        assert!(
            engine
                .transition(worker, now, Status::Running, "unsafe", None)
                .is_err()
        );
        engine.commit(&f.paths, |e| e.tick(now)).unwrap();
        assert_eq!(engine.state.usage(f.web), (2, 1));
        assert_eq!(engine.state.revision, revision);
        assert_eq!(fs::read(f.paths.state()).unwrap(), bytes);
    }
    let mut engine = Engine::load(&f.paths).unwrap();
    engine
        .commit(&f.paths, |e| e.cancel(task, 100_000))
        .unwrap();
    let state = Engine::load(&f.paths).unwrap().state;
    assert!(state.unconfirmed.is_empty());
    assert_eq!(state.usage(f.web), (0, 0));
}

#[test]
fn offline_time_does_not_complete_work_and_unverified_sessions_stay_reserved() {
    let mut f = setup();
    f.engine
        .submit(
            &f.coord,
            draft(
                f.web,
                &[Scenario::Complete, Scenario::Input, Scenario::Complete],
            ),
            0,
        )
        .unwrap();
    f.engine.tick(10).unwrap();
    // Simulate a legacy backend which the installed runtime cannot reach.
    let mut events = f.engine.journal.events.clone();
    let Change::Created(_, workers) = &mut events[2].change else {
        panic!()
    };
    let ids = [workers[0].id, workers[1].id];
    workers[1].config.adapter = "unavailable".into();
    fs::write(
        f.paths.state(),
        serde_json::json!({"schema_version":1,"events":events}).to_string(),
    )
    .unwrap();
    let (mut recovered, _) = Engine::recover(&f.paths, 80000).unwrap();
    recovered.tick(80001).unwrap();
    assert_eq!(recovered.state.workers[&ids[0]].status(), Status::Running);
    assert_eq!(
        recovered.state.workers[&ids[1]].status(),
        Status::Interrupted
    );
    assert!(recovered.resume_mock(ids[1], 81000).is_err());
    assert_eq!(recovered.state.usage(f.web), (2, 1));
    let (again, _) = Engine::recover(&f.paths, 90000).unwrap();
    assert_eq!(again.state.revision, recovered.state.revision);
}

#[test]
fn ask_and_plan_keep_every_worker_read_only_across_recovery() {
    for (mode, output) in [(RunMode::Ask, "Mock answer"), (RunMode::Plan, "Mock plan")] {
        let mut f = setup();
        let mut request = draft(f.web, &[Scenario::Complete, Scenario::Approval]);
        request.mode = mode;
        for job in &mut request.work {
            job.assignment.writes = Policy::Allow;
        }
        let task = f
            .engine
            .commit(&f.paths, |e| {
                let id = e.submit(&f.coord, request, 0)?;
                e.tick(1)?;
                Ok(id)
            })
            .unwrap();
        let mut restored = Engine::recover(&f.paths, 5000).unwrap().0;
        restored.commit(&f.paths, |e| e.tick(10001)).unwrap();
        let state = Engine::load(&f.paths).unwrap().state;
        let task = &state.tasks[&task];
        assert_eq!(task.mode, mode);
        for w in state.workers.values() {
            assert_eq!(w.config.writes, Policy::Deny);
            assert_eq!(w.config.sources.writes, Origin::ReadOnlyMode);
            assert!(w.progress.request.is_none());
        }
        let proposals: Vec<_> = task
            .workers
            .iter()
            .filter_map(|id| mandoor::proposal::split(&state.workers[id].progress.message).1)
            .collect();
        assert_eq!(proposals.len(), usize::from(mode == RunMode::Plan));
        for items in proposals {
            let roles = state.projects[&f.web]
                .enabled_roles(&f.coord)
                .into_iter()
                .collect();
            let work = mandoor::proposal::parse(items, &roles).unwrap();
            // The simulated plan also proposes results that are ready to use.
            let proposed = Draft {
                criteria: mandoor::proposal::results(items).unwrap(),
                work: work.clone(),
                ..Default::default()
            };
            assert_eq!(proposed.criteria.len(), work.len());
            proposed.ready().unwrap();
            assert_eq!(work.len(), 2);
            assert_eq!((work[0].after.len(), &work[1].after[..]), (0, &[0][..]));
        }
        let answer = &state.workers[&task.workers[0]];
        assert_eq!(answer.status(), Status::Completed);
        assert!(answer.progress.message.starts_with(output));
        assert_eq!(state.workers[&task.workers[1]].status(), Status::Failed);
        assert_eq!(fs::read_dir(f.dir.path().join("web")).unwrap().count(), 0);
    }
}

#[test]
fn plan_attribution_is_checked_per_item_and_saved_at_launch() {
    use mandoor::proposal::{Source, parse, split};
    let mut f = setup();
    let mut d = draft(f.web, &[Scenario::Complete; 2]);
    d.mode = RunMode::Plan;
    let e = &mut f.engine;
    let plan = e
        .commit(&f.paths, |e| {
            let plan = e.submit(&f.coord, d, 0)?;
            e.tick(1)?;
            e.tick(6000)?;
            Ok(plan)
        })
        .unwrap();
    let task = &e.state.tasks[&plan];
    let worker = task.proposer().unwrap();
    let (_, items) = split(&e.state.workers[&worker].progress.message);
    let mut follow = draft(f.web, &[]);
    follow.work = parse(items.unwrap(), &task.roles.iter().cloned().collect()).unwrap();
    for (i, job) in follow.work.iter_mut().enumerate() {
        job.proposed = Some(Source {
            plan,
            worker,
            item: i + 1,
        });
    }
    for case in 0..5 {
        let mut invalid = follow.clone();
        let source = invalid.work[1].proposed.as_mut().unwrap();
        match case {
            0 => invalid.project = f.api,
            1 => source.worker += 1,
            2 => source.item = 1,
            3 => source.item = 0,
            _ => source.plan += 1,
        }
        let revision = e.state.revision;
        assert!(e.submit(&f.coord, invalid, 6100).is_err());
        assert_eq!(revision, e.state.revision);
    }
    let mut extra = follow.work[0].clone();
    extra.proposed = None;
    follow.work.push(extra);
    let mut changed = follow.clone();
    changed.work[0].assignment.instructions = "new private text".into();
    let mut reordered = follow.clone();
    reordered.work.swap(0, 1);
    reordered.work[0].after = vec![1];
    let mut edited = follow.clone();
    edited.work[1].scope.push("src".into());
    let mut redirected = follow.clone();
    redirected.work[1].after = vec![2];
    use Author::*;
    for (draft, expected) in [
        (follow, [Plan, Plan, User]),
        (changed, [User, User, User]),
        (reordered, [Plan, Plan, User]),
        (edited, [Plan, User, User]),
        (redirected, [Plan, User, User]),
    ] {
        let id = e
            .commit(&f.paths, |e| e.submit(&f.coord, draft, 6200))
            .unwrap();
        let events = Engine::load(&f.paths).unwrap().journal.events;
        let t = timeline::build(&events, id);
        let reasons: Vec<_> = t
            .entries
            .iter()
            .filter(|entry| entry.kind == timeline::Kind::Delegation)
            .map(|entry| {
                assert_eq!(entry.event, id);
                let reason = entry.reason.as_ref().unwrap();
                assert!(!reason.text.contains("private text"));
                if reason.source == Plan {
                    assert!(reason.text.contains(&format!("Plan #{plan}")));
                    assert!(reason.text.contains(&format!("worker #{worker}")));
                }
                reason.source
            })
            .collect();
        assert_eq!(reasons, expected);
    }
}

#[test]
fn proposed_work_items_are_checked_before_they_reach_the_form() {
    use mandoor::proposal::{parse, split};
    let roles = ["developer", "tester"].map(String::from).into();
    let text = r#"Plan first.
```mandoor-work
[{"role": "developer", "instructions": "Change ```x```", "scope": ["src/api/"]},
 {"role": "tester", "instructions": "Test it", "after": [1]}]
```
Risk last."#;
    let (prose, items) = split(text);
    assert_eq!(prose, "Plan first.\nRisk last.");
    let work = parse(items.unwrap(), &roles).unwrap();
    assert_eq!(work[0].scope, ["src/api"]);
    assert_eq!(work[0].assignment.instructions, "Change ```x```");
    assert_eq!(work[1].after, [0]);
    // An unfinished block stays visible as text.
    assert!(split("Plan ```mandoor-work\n[").1.is_none());
    for (items, reason) in [
        ("[]", "between 1 and 20"),
        ("{", "cannot be read"),
        (
            r#"[{"role": "admin", "instructions": "x"}]"#,
            "unavailable role admin",
        ),
        (
            r#"[{"role": "tester", "instructions": " "}]"#,
            "needs instructions",
        ),
        (
            r#"[{"role": "tester", "instructions": "x", "writes": "allow"}]"#,
            "cannot be read",
        ),
        (
            r#"[{"role": "tester", "instructions": "x", "scope": ["../up"]}]"#,
            "Write scope",
        ),
        (
            r#"[{"role": "tester", "instructions": "x", "scope": ["a,b"]}]"#,
            "comma",
        ),
        (
            r#"[{"role": "tester", "instructions": "x", "after": [0]}]"#,
            "start at 1",
        ),
        (
            r#"[{"role": "tester", "instructions": "x", "after": [2]}]"#,
            "unknown",
        ),
        (
            r#"[{"role": "tester", "instructions": "x", "after": [1]}]"#,
            "",
        ),
    ] {
        let error = format!("{:#}", parse(items, &roles).unwrap_err());
        assert!(error.contains(reason), "{items}: {error}");
    }
}

#[test]
fn failed_work_can_move_to_another_role() {
    use Status::*;
    let mut f = setup();
    let mut project = f.engine.state.projects[&f.web].clone();
    for (id, writes) in [("second", Policy::Allow), ("reader", Policy::Deny)] {
        let settings = WorkerSettings {
            writes,
            ..Default::default()
        };
        let name = id.into();
        project.local.insert(
            id.into(),
            LocalRole {
                name,
                settings,
                ..Default::default()
            },
        );
    }
    f.engine.save_project(project, 1).unwrap();
    let mut d = draft(f.web, &[Scenario::Fail, Scenario::Complete]);
    d.work[0].assignment.instructions = "Keep these instructions".into();
    d.work[0].assignment.model = Some("only-for-qa".into());
    d.work[0].scope = vec!["src".into()];
    d.work[1].after = vec![0];
    let task = f.engine.submit(&f.coord, d, 1000).unwrap();
    let first = task * 100;
    let e = &mut f.engine;
    assert!(e.reassign(&f.coord, first, "local:second", 1001).is_err());
    for now in (1001..20_000).step_by(700) {
        e.tick(now).unwrap();
    }
    assert_eq!(e.state.workers[&first].status(), Failed);
    for (role, reason) in [
        ("qa", "already had"),
        ("local:reader", "different write policy"),
        ("local:absent", "Missing local role"),
    ] {
        let error = e.reassign(&f.coord, first, role, 20_000).unwrap_err();
        assert!(format!("{error:#}").contains(reason), "{error:#}");
    }
    e.commit(&f.paths, |e| {
        e.reassign(&f.coord, first, "local:second", 20_000)
    })
    .unwrap();
    let (mut e, _) = Engine::recover(&f.paths, 20_001).unwrap();
    let old = &e.state.workers[&first];
    let next = &e.state.workers[&old.replaced_by.unwrap()];
    assert_eq!(next.config.role, "local:second");
    assert!(next.config.context.contains("Keep these instructions"));
    assert_ne!(next.config.model, "only-for-qa");
    assert_eq!(next.scope, ["src"]);
    assert_eq!(e.state.workers[&(first + 1)].after, [next.id]);
    for now in (20_100..50_000).step_by(700) {
        e.tick(now).unwrap();
    }
    assert!(e.state.matches(&e.state.tasks[&task], Completed));
    let t = timeline::build(&e.journal.events, task);
    let entry = t
        .entries
        .iter()
        .find(|e| e.text.contains("to replace"))
        .unwrap();
    assert!(entry.text.starts_with("second #"), "{}", entry.text);
    assert_eq!(entry.replaces, Some(first));
    assert_eq!(entry.worker, e.state.workers[&first].replaced_by);
    assert_eq!(t.entries.iter().filter(|e| e.replaces.is_some()).count(), 1);
    assert!(
        entry
            .reason
            .as_ref()
            .unwrap()
            .text
            .contains("You chose second")
    );
}

#[test]
fn a_plan_can_propose_results_but_not_hide_a_gap() {
    use mandoor::proposal::{parse, results};

    let roles = ["api", "test"].map(String::from).into();
    let list = |extra: &str| {
        format!(
            r#"[{{"role":"api","instructions":"Export","results":[{extra}]}},
                {{"role":"test","instructions":"Compare","after":[1]}}]"#
        )
    };
    let good = list(r#"{"text":" All orders ","check":"Compare 25 IDs","checked_by":2}"#);
    assert_eq!(parse(&good, &roles).unwrap().len(), 2);
    let found = results(&good).unwrap();
    assert_eq!(found[0].text, "All orders");
    assert_eq!((found[0].owner, found[0].verifier), (Some(0), Some(1)));
    // Older plans have none.
    assert!(results(&list("")).unwrap().is_empty());
    // The form takes a result without a check. The start does not.
    let open = list(r#"{"text":"All orders"}"#);
    let draft = Draft {
        work: parse(&open, &roles).unwrap(),
        criteria: results(&open).unwrap(),
        ..Default::default()
    };
    assert!(draft.ready().unwrap_err().to_string().contains("no check"));
    for bad in [
        r#"{"text":" ","check":"x"}"#,
        r#"{"text":"a","check":"x","checked_by":3}"#,
        r#"{"text":"a","check":"x","checked_by":0}"#,
        r#"{"text":"a","check":"x","approved":true}"#,
    ] {
        assert!(results(&list(bad)).is_err(), "{bad}");
    }
}

#[test]
fn sounds_follow_the_task_and_play_once() {
    use mandoor::sounds::{Chooser, Event, GAP, REMIND, Sounds};

    let mut f = setup();
    let on = Sounds::default();
    let mut ears = Chooser::default();
    assert_eq!(ears.next(&f.engine.state, &on, 0), None);
    let start = |f: &mut Fixture, project, jobs: &[Scenario], now| {
        let id = f
            .engine
            .submit(&f.coord, draft(project, jobs), now)
            .unwrap();
        for step in [1, 1500, 3000, 6500] {
            f.engine.tick(now + step).unwrap();
        }
        id
    };
    // Two approvals and a finish in the same look give one approval sound.
    let (web, api) = (f.web, f.api);
    let asks = start(&mut f, web, &[Scenario::Approval, Scenario::Approval], 10);
    let done = start(&mut f, api, &[Scenario::Complete], 5_000);
    let state = &f.engine.state;
    assert!(state.matches(&state.tasks[&done], Status::Completed));
    assert_eq!(ears.next(state, &on, 12_000), Some(Event::Approval));
    assert_eq!(ears.next(state, &on, 20_000), None, "Nothing repeats");

    // Opening the app again tells only about what still waits, in one sound.
    let mut again = Chooser::default();
    assert_eq!(again.next(state, &on, 0), Some(Event::Approval));
    assert_eq!(again.next(state, &on, 9_000), None);

    // One worker fails while another still needs the user. The task goes on.
    let mixed = start(&mut f, api, &[Scenario::Fail, Scenario::Input], 30_000);
    assert_eq!(
        ears.next(&f.engine.state, &on, 40_000),
        Some(Event::Input),
        "The failure alone is silent"
    );
    // The end comes too soon after that sound, so it waits for the gap.
    f.engine.cancel(mixed, 40_100).unwrap();
    f.engine.tick(42_000).unwrap();
    f.engine.tick(44_000).unwrap();
    let state = &f.engine.state;
    assert!(state.matches(&state.tasks[&mixed], Status::Failed));
    assert_eq!(ears.next(state, &on, 40_000 + GAP - 1), None);
    assert_eq!(ears.next(state, &on, 40_000 + GAP), Some(Event::Failed));

    // A request that closed during the gap is not announced late.
    let late = start(&mut f, api, &[Scenario::Approval], 50_000);
    assert_eq!(ears.next(&f.engine.state, &on, 40_000 + GAP + 1), None);
    f.engine.cancel(late, 55_000).unwrap();
    f.engine.tick(57_000).unwrap();
    f.engine.tick(59_000).unwrap();
    assert_eq!(ears.next(&f.engine.state, &on, 90_000), None);

    // The first two approvals still wait. Reminders are a choice, and stop
    // with the last request.
    let mut nag = on.clone();
    assert_eq!(ears.next(&f.engine.state, &on, 90_000 + 2 * REMIND), None);
    nag.remind = true;
    assert!(!nag.is_default());
    let mut patient = Chooser::default();
    let state = &f.engine.state;
    assert_eq!(patient.next(state, &nag, 0), Some(Event::Approval));
    assert_eq!(patient.next(state, &nag, REMIND - 1), None);
    assert_eq!(patient.next(state, &nag, REMIND), Some(Event::Approval));
    assert_eq!(patient.next(state, &nag, REMIND + GAP), None);
    assert!(patient.is_waiting());

    // Choices. A quieter event plays when the urgent one is off.
    let mut off = on.clone();
    off.toggle(Event::Approval);
    off.toggle(Event::Changed);
    assert!(!off.plays(Event::Approval) && off.plays(Event::Changed));
    let mut picky = Chooser::default();
    assert_eq!(picky.next(&f.engine.state, &off, 0), None);
    f.engine.cancel(asks, 95_000).unwrap();
    f.engine.tick(97_000).unwrap();
    f.engine.tick(99_000).unwrap();
    assert_eq!(
        picky.next(&f.engine.state, &off, 9_000),
        Some(Event::Changed)
    );
    assert_eq!(patient.next(&f.engine.state, &nag, 9 * REMIND), None);
    assert!(!patient.is_waiting(), "Nothing waits any more");
    off.toggle(Event::Approval);
    off.toggle(Event::Changed);
    assert!(off.is_default());
    off.muted = true;
    assert!(Event::ALL.iter().all(|event| !off.plays(*event)));

    // Every sound is short, and the files are complete.
    let mut files = std::collections::BTreeSet::new();
    for event in Event::ALL {
        let wav = event.wav();
        assert_eq!((&wav[..4], &wav[8..12]), (&b"RIFF"[..], &b"WAVE"[..]));
        let size = u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize;
        assert_eq!(size + 44, wav.len());
        assert!((44..44 + 22_050 * 2).contains(&wav.len()), "{event:?}");
        files.insert(wav);
    }
    // Credit sounds like input. All others differ.
    assert_eq!(files.len(), 6);
}
