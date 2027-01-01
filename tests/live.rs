//! Explicit opt-in only. Unlike the IPC fixtures, this test uses real model quota.
#![cfg(feature = "desktop")]
mod common;
use common::*;
use mandoor::{
    config::{CODEX, Policy},
    engine::*,
    runtime::{self, Action},
};
use std::{
    fs,
    io::{BufRead, BufReader},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

#[test]
#[ignore = "requires explicit permission, a signed-in CLI and a desktop display"]
fn synthetic_ask_and_plan() {
    let cli = std::env::var_os("MANDOOR_LIVE_CODEX_CLI").expect("Provide the approved CLI path");
    let (dir, paths, service, root, id) = setup();
    let mut project = ask(&paths, Action::Get).view.unwrap().state.projects[&id].clone();
    project.agent = Some(CODEX.into());
    project.max_workers = Some(1);
    project.references.push("limits.md".into());
    let sample = "The example retry limit is three.";
    fs::write(root.join("limits.md"), sample).unwrap();
    ask(&paths, Action::Save(project));
    ask(&paths, Action::ConfigureCodex(Some(cli.into())));
    let mut window = Process(
        Command::new(test_executable(&paths))
            .arg("--smoke")
            .env("MANDOOR_DATA_DIR", dir.path())
            .env("MANDOOR_SMOKE_HOLD", "1")
            .env_remove("MANDOOR_SMOKE_FLOW")
            .env_remove("MANDOOR_SMOKE_ANSWERS")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let stdout = window.0.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if line.contains("window and IPC ready") {
                let _ = tx.send(());
                break;
            }
        }
    });
    rx.recv_timeout(Duration::from_secs(30))
        .expect("GPUI client");
    let mut previous = None;
    for (mode, description) in [
        (
            RunMode::Ask,
            "State the example retry limit and cite the source filename. Reply in one short sentence.",
        ),
        (
            RunMode::Plan,
            "The confirmed retry limit is three. Propose a short read-only test plan with one work item for the retry boundary. Do not execute it.",
        ),
    ] {
        let mut d = draft(id, [Scenario::Complete]);
        d.mode = mode;
        d.description = description.into();
        if mode == RunMode::Ask {
            let old = ask(&paths, Action::ReadOnly(d.clone())).review_id.unwrap();
            fs::write(root.join("limits.md"), "Changed").unwrap();
            assert!(
                runtime::send(&paths, &Action::LaunchReviewed(old))
                    .unwrap()
                    .error
                    .is_some()
            );
            fs::write(root.join("limits.md"), sample).unwrap();
        }
        let review = ask(&paths, Action::ReadOnly(d));
        let configs = review.preview.unwrap();
        assert_eq!(configs.len(), 1);
        let config = &configs[0];
        assert_eq!(config.adapter, CODEX);
        assert_eq!(config.writes, Policy::Deny);
        assert_eq!(config.name, "QA");
        assert_eq!(
            config.context,
            format!(
                "## agent.md\nTest\n\n## Coordinator role\n# QA\n\n## Project / limits.md\n{sample}\n"
            )
        );
        let result = ask(&paths, Action::LaunchReviewed(review.review_id.unwrap()));
        let task = result.saved.unwrap();
        let worker = result.view.unwrap().state.tasks[&task].workers[0];
        let deadline = Instant::now() + Duration::from_secs(150);
        let mut connected = None;
        loop {
            let view = ask(&paths, Action::Get).view.unwrap();
            let w = &view.state.workers[&worker];
            if w.status() == Status::Running && connected.is_none() {
                connected = w.backend_session.clone();
                if mode == RunMode::Plan {
                    window.0.kill().unwrap();
                    window.0.wait().unwrap();
                    println!("Closed the isolated UI during the live Plan");
                    thread::sleep(Duration::from_secs(3));
                }
            }
            if w.status() == Status::Completed {
                assert!(w.backend_session.is_some());
                if connected.is_some() {
                    assert_eq!(connected, w.backend_session);
                }
                let output = w.progress.message.to_lowercase();
                let usage = w.token_usage.as_ref().unwrap();
                println!(
                    "{mode:?} completed with {} input and {} output tokens",
                    usage.input_tokens, usage.output_tokens
                );
                assert!(usage.output_tokens > 0);
                if mode == RunMode::Ask {
                    assert!(
                        (output.contains("three") || output.contains('3'))
                            && output.contains("limits.md")
                    );
                } else {
                    assert!(
                        connected.is_some(),
                        "Plan finished before the UI could be closed"
                    );
                    let (_, items) = mandoor::proposal::split(&w.progress.message);
                    let jobs = mandoor::proposal::parse(
                        items.expect("No work items"),
                        &["demo".to_string()].into(),
                    )
                    .expect("Invalid proposal");
                    println!(
                        "Validated {} proposed work item(s) without launching Task",
                        jobs.len()
                    );
                }
                previous = Some((worker, w.backend_session.clone()));
                break;
            }
            if Instant::now() > deadline {
                ask(&paths, Action::Cancel(task));
                panic!("Timed out");
            }
            if !matches!(
                w.status(),
                Status::Starting | Status::Queued | Status::Running
            ) {
                panic!(
                    "{mode:?} stopped in {:?} with session present = {} and reason {}",
                    w.status(),
                    w.backend_session.is_some(),
                    w.progress.message
                );
            }
            thread::sleep(Duration::from_millis(75));
        }
    }
    drop(service);
    let _restarted = start(&paths);
    let state = ask(&paths, Action::Get).view.unwrap().state;
    let (worker, session) = previous.unwrap();
    assert_eq!(state.workers[&worker].backend_session, session);
    assert_eq!(state.workers.len(), 2);
    assert!(state.idle());
    assert_eq!(fs::read_to_string(root.join("limits.md")).unwrap(), sample);
    assert_eq!(fs::read_dir(&root).unwrap().count(), 4);
}
