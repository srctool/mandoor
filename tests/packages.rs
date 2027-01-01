//! Run after packaging both flavors. All sockets, settings and journals are
//! children of one disposable directory, just as on a shared desktop.
use mandoor::{
    config::{Assignment, MOCK, Project},
    engine::{Answer, Draft, Reply, Scenario, Status, Work},
    paths::Paths,
    platform::UnixStream,
    runtime::{self, Action, Response, View},
};
use std::{
    fs,
    io::{BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};

struct App {
    child: Child,
    id: &'static str,
    data: Paths,
}
impl Drop for App {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn package(name: &str, slug: &str) -> PathBuf {
    let target = Path::new(env!("CARGO_BIN_EXE_mandoor"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    if cfg!(target_os = "macos") {
        target.join(format!("apps/{name}.app/Contents/MacOS/mandoor"))
    } else if cfg!(windows) {
        target.join(format!("packages/{name}.exe"))
    } else {
        target.join(format!("packages/{slug}/usr/bin/{slug}"))
    }
}

impl App {
    fn start(parent: &Path, name: &str, slug: &str, id: &'static str) -> Self {
        let bin = package(name, slug);
        let mut cmd = Command::new(&bin);
        cmd.env("MANDOOR_DATA_DIR", parent)
            .args(["--verify-desktop", id]);
        assert!(
            cmd.status()
                .unwrap_or_else(|e| panic!("{}: {e}", bin.display()))
                .success()
        );
        let mut app = Self {
            child: Command::new(bin)
                .env("MANDOOR_DATA_DIR", parent)
                .arg("--runtime")
                .spawn()
                .unwrap(),
            id,
            data: Paths(parent.join(name)),
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        while app.request(id, Action::Get).is_err() {
            assert!(
                app.child.try_wait().unwrap().is_none(),
                "Packaged runtime exited"
            );
            assert!(Instant::now() < deadline, "Missing socket for {id}");
            thread::sleep(Duration::from_millis(40));
        }
        app
    }

    fn request(&self, identity: &str, action: Action) -> anyhow::Result<Response> {
        let mut stream = UnixStream::connect(self.data.socket())?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        stream.set_write_timeout(Some(Duration::from_secs(5)))?;
        // This test talks to both flavors, so it writes the frame itself.
        let frame = serde_json::json!({
            "app": identity,
            "protocol": runtime::PROTOCOL,
            "action": action,
        });
        stream.write_all(&serde_json::to_vec(&frame)?)?;
        stream.shutdown(std::net::Shutdown::Write)?;
        let reply: serde_json::Value = serde_json::from_reader(BufReader::new(stream))?;
        anyhow::ensure!(
            reply["error"] != "Wrong application identity",
            "Refused by {}",
            self.id
        );
        Ok(serde_json::from_value(reply)?)
    }

    fn send(&self, action: Action) -> Response {
        let response = self.request(self.id, action).unwrap();
        assert!(response.error.is_none(), "{:?}", response.error);
        response
    }

    fn wait(&self, ready: impl Fn(&View) -> bool) -> View {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let view = self.send(Action::Get).view.unwrap();
            if ready(&view) {
                return view;
            }
            assert!(Instant::now() < deadline, "Timed out for {}", self.id);
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn launch(&self, parent: &Path) -> u64 {
        let lab = parent.join(format!("{} lab", self.id));
        let project = lab.join("project");
        let coordinator = lab.join("coordinator");
        let history = lab.join("history");
        for folder in [&project, &coordinator.join("workers"), &history] {
            fs::create_dir_all(folder).unwrap();
        }
        fs::write(coordinator.join("agent.md"), "Use the mock.").unwrap();
        fs::write(coordinator.join("workers/check.md"), "# Check").unwrap();
        fs::write(coordinator.join("coordinator.yaml"), format!(
            "schema_version: 1\nname: {}\ninstructions: agent.md\nworkers_dir: workers\nrules: []\nagents: []\n",self.id
        )).unwrap();
        self.send(Action::Select(coordinator));
        let id = self
            .send(Action::Save(Project {
                root: project,
                name: self.id.into(),
                agent: Some(MOCK.into()),
                history: Some(history),
                max_workers: Some(2),
                ..Default::default()
            }))
            .saved
            .unwrap();
        self.send(Action::Launch(Draft {
            description: format!("Isolated {}", self.id),
            project: id,
            work: [Scenario::Approval, Scenario::Input]
                .into_iter()
                .map(|scenario| Work {
                    scenario,
                    assignment: Assignment {
                        role: "check".into(),
                        ..Default::default()
                    },
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }))
        .saved
        .unwrap()
    }

    fn stop(mut self) {
        self.send(Action::ExitIfIdle);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert!(status.success(), "Shutdown of {} failed: {status}", self.id);
                return;
            }
            assert!(
                Instant::now() < deadline,
                "Shutdown timed out for {}",
                self.id
            );
            thread::sleep(Duration::from_millis(40));
        }
    }

    fn snapshot(&self) -> [Vec<u8>; 2] {
        [self.data.settings(), self.data.state()].map(|file| fs::read(file).unwrap())
    }
}

#[test]
#[ignore = "requires the dev and prod desktop packages"]
fn simultaneous_flavors_reject_crossed_commands_even_with_matching_ids() {
    #[cfg(target_os = "macos")]
    let dir = tempfile::tempdir_in("/private/tmp").unwrap();
    #[cfg(not(target_os = "macos"))]
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let development = || App::start(root, "Mandoor Dev", "mandoor-dev", "local.mandoor.dev");
    let production = || App::start(root, "Mandoor", "mandoor", "local.mandoor");
    let dev = development();
    let prod = production();
    let task = dev.launch(root);
    assert_eq!(task, prod.launch(root));
    let pending = |app: &App| {
        let view = app.wait(|v| {
            [Status::WaitingApproval, Status::WaitingInput]
                .into_iter()
                .all(|s| v.state.matches(&v.state.tasks[&task], s))
        });
        assert_eq!(view.coordinator.unwrap().name, app.id);
        assert_eq!(view.state.projects.len(), 1);
        assert_eq!(view.state.tasks[&task].project_name, app.id);
        let reply = |offset, answer| {
            let w = &view.state.workers[&(task * 100 + offset)];
            Reply {
                worker: w.id,
                session: w.session,
                request: w.progress.request.as_ref().unwrap().id,
                answer,
            }
        };
        (
            reply(0, Answer::Decision(true)),
            reply(1, Answer::Text(format!("private reply for {}", app.id))),
        )
    };
    let (allow, dev_input) = pending(&dev);
    let (mut deny, prod_input) = pending(&prod);
    assert_eq!(dev_input.key(), prod_input.key());
    assert_eq!(allow.key(), deny.key());
    deny.answer = Answer::Decision(false);
    let a = dev.snapshot();
    let b = prod.snapshot();
    assert_ne!(a[0], b[0]);
    assert_ne!(a[1], b[1]);
    for (client, server, reply) in [(&dev, &prod, &allow), (&prod, &dev, &deny)] {
        assert!(
            server
                .request(client.id, Action::Reply(reply.clone()))
                .is_err()
        );
        assert_eq!(pending(server).0.key(), reply.key());
    }
    assert_eq!(dev.snapshot(), a);
    assert_eq!(prod.snapshot(), b);
    // Simulate abrupt runtime loss with both prompts open. Prod must still
    // be able to finish its input worker without deciding either approval.
    drop(dev);
    prod.send(Action::Reply(prod_input));
    let answered = prod.wait(|v| v.state.workers[&(task * 100 + 1)].done());
    assert!(
        answered
            .state
            .matches(&answered.state.tasks[&task], Status::WaitingApproval)
    );
    assert_eq!(answered.state.occupied(), 1);
    let after_input = prod.snapshot();
    let dev = development();
    let (approval, input) = pending(&dev);
    assert_eq!(approval.key(), allow.key());
    assert_eq!(input.key(), dev_input.key());
    assert_eq!(dev.snapshot(), a);
    dev.send(Action::Reply(dev_input));
    dev.send(Action::Reply(allow.clone()));
    let done = |v: &View| v.state.tasks[&task].history_saved;
    let finished = dev.wait(done);
    assert!(
        finished
            .state
            .matches(&finished.state.tasks[&task], Status::Completed)
    );
    assert_eq!(prod.snapshot(), after_input);
    let saved = dev.snapshot();
    prod.send(Action::Reply(deny.clone()));
    let stopped = prod.wait(done);
    assert!(
        stopped
            .state
            .matches(&stopped.state.tasks[&task], Status::Cancelled)
    );
    assert_eq!(saved, dev.snapshot());
    let rejected = prod.snapshot();
    dev.stop();
    prod.stop();

    // Reverse startup order. An old client can still have a pending reply
    // locally after both runtimes have closed and restored their journals.
    let prod = production();
    let dev = development();
    for (app, status, old_reply, previous) in [
        (dev, Status::Completed, deny, saved),
        (prod, Status::Cancelled, allow, rejected),
    ] {
        let restored = app.send(Action::Get).view.unwrap();
        assert_eq!(restored.coordinator.as_ref().unwrap().name, app.id);
        assert_eq!(restored.state.tasks.len(), 1);
        assert_eq!(restored.state.tasks[&task].project_name, app.id);
        assert!(restored.state.matches(&restored.state.tasks[&task], status));
        assert!(done(&restored));
        let stale = app.request(app.id, Action::Reply(old_reply)).unwrap();
        assert!(stale.error.unwrap().contains("No pending request"));
        assert_eq!(app.snapshot(), previous);
        assert!(
            !std::str::from_utf8(&previous[1])
                .unwrap()
                .contains("private reply")
        );
        let history = root.join(format!("{} lab/history", app.id));
        let files = fs::read_dir(history)
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(files.len(), 1);
        let summary = fs::read_to_string(files[0].path()).unwrap();
        assert!(!summary.contains("private reply"));
        assert!(
            summary
                .lines()
                .any(|line| line == format!("# Task #{task} · {}", app.id))
        );
        app.stop();
    }
}
