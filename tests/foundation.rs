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
        release: false,
        attachments: vec![],
        repository: None,
        mode: Default::default(),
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
    assert_eq!(find("Tester #$00 failed").kind, Kind::Problem);
    assert_eq!(find("Tester #$02 needs your answer").kind, Kind::Decision);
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
        (900, "0 s"),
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
            .decide_release(task, early.clone(), true, 1)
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
            .decide_release(task, stale, true, 40_001)
            .unwrap_err();
        assert!(error.to_string().contains("candidate changed"));
    }
    engine
        .commit(&f.paths, |e| {
            e.decide_release(task, candidate.clone(), true, 40_002)?;
            e.decide_release(other, foreign, false, 40_003)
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
                .decide_release(id, candidate, !approved, 40_005)
                .is_err()
        );
        let timeline = mandoor::timeline::build(&engine.journal.events, id);
        let file = mandoor::history::save(&engine.state, &record, &timeline, &history).unwrap();
        let text = fs::read_to_string(file).unwrap();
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
            .decide_release(failed, candidate, true, 60_000)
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
fn unavailable_adapter_cannot_silently_ignore_an_approval_rule() {
    let mut f = setup();
    f.coord.agents.insert(
        "offline".into(),
        Profile {
            id: "offline".into(),
            name: "Offline".into(),
            adapter: "offline".into(),
            model: None,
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
    let v2: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(v2["schema_version"], 2);
    assert_eq!(Engine::load(&f.paths).unwrap().state.tasks.len(), 1);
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
        project
            .local
            .insert(id.into(), LocalRole { name, settings });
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
    assert!(
        entry
            .reason
            .as_ref()
            .unwrap()
            .text
            .contains("You chose second")
    );
}
