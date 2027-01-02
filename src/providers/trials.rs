//! Reviewed runs of both providers against CLI fixtures, in a real runtime
//! process. That runtime is this test binary, the only build that can send
//! them a prompt. Killing it exercises the same recovery as a crash.
#[path = "../../tests/common/cli_fixture.rs"]
mod cli_fixture;
use super::*;
use crate::{
    config::{Assignment, MOCK, Project},
    engine::*,
    paths::{NAME, Paths},
    runtime::{self, Action, Response},
};
use std::{fs, process::Child};

const DATA: &str = "MANDOOR_TRIAL_DATA";

#[test]
#[ignore = "the runtime process of the tests in this module"]
fn fixture_runtime() {
    if let Some(dir) = std::env::var_os(DATA) {
        runtime::serve(Paths(dir.into())).unwrap();
    }
}

struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Lab {
    runtime: Option<Process>,
    paths: Paths,
    root: PathBuf,
    project: Id,
    dir: tempfile::TempDir,
}

fn wait<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(Instant::now() < deadline, "Timed out: {what}");
        thread::sleep(Duration::from_millis(40));
    }
}

impl Lab {
    fn new() -> Self {
        #[cfg(target_os = "macos")]
        let dir = tempfile::tempdir_in("/private/tmp").unwrap();
        #[cfg(not(target_os = "macos"))]
        let dir = tempfile::tempdir().unwrap();
        let binary = dir
            .path()
            .join(format!("fixture{}", std::env::consts::EXE_SUFFIX));
        cli_fixture::install("providers", &binary);
        let root = dir.path().join("Example Project");
        fs::create_dir_all(root.join("workers")).unwrap();
        for (name, text) in [
            ("agent.md", "Test"),
            ("workers/demo.md", "# QA"),
            ("notes.md", "Reference example"),
            (
                "coordinator.yaml",
                "schema_version: 1\nname: Test\ninstructions: agent.md\nworkers_dir: workers\nrules: []\nagents: []\n",
            ),
        ] {
            fs::write(root.join(name), text).unwrap();
        }
        let mut lab = Self {
            runtime: None,
            paths: Paths(dir.path().join(NAME)),
            root: root.clone(),
            project: 0,
            dir,
        };
        lab.start();
        lab.ask(Action::Select(root.clone()));
        for provider in Provider::ALL {
            let path = lab.dir.path().join(provider.filename());
            fs::copy(&binary, &path).unwrap();
            let claude = provider == Provider::Claude;
            let install = Installation {
                path,
                model: Some(
                    if claude {
                        "lab-claude-1"
                    } else {
                        "lab/hermes-1"
                    }
                    .into(),
                ),
                provider: (!claude).then(|| "demo".into()),
            };
            lab.ask(Action::ConfigureProvider(provider, Some(install)));
        }
        let project = Project {
            root,
            name: "Example".into(),
            agent: Some(MOCK.into()),
            defaults: vec!["demo".into()],
            context: "Scoped context".into(),
            references: vec!["notes.md".into()],
            ..Default::default()
        };
        lab.project = lab.ask(Action::Save(project)).saved.unwrap();
        lab
    }
    fn start(&mut self) {
        let mut child = Process(
            Command::new(std::env::current_exe().unwrap())
                .args(["providers::trials::fixture_runtime", "--exact", "--ignored"])
                .env(DATA, &self.paths.0)
                .stdout(Stdio::null())
                .spawn()
                .unwrap(),
        );
        wait("runtime start", || {
            assert!(child.0.try_wait().unwrap().is_none(), "Runtime exited");
            runtime::send(&self.paths, &Action::Get).ok()
        });
        self.runtime = Some(child);
    }
    /// No cleanup runs in the old process, like a crash or a power cut.
    fn restart(&mut self) {
        self.runtime = None;
        self.start();
    }
    fn send(&self, action: Action) -> Response {
        runtime::send(&self.paths, &action).unwrap()
    }
    fn ask(&self, action: Action) -> Response {
        let out = self.send(action);
        assert!(out.error.is_none(), "{:?}", out.error);
        out
    }
    fn refuse(&self, action: Action) -> String {
        self.send(action).error.expect("must be refused")
    }
    fn state(&self) -> State {
        self.ask(Action::Get).view.unwrap().state
    }
    fn limit(&self, slots: u16) {
        let mut project = self.state().projects[&self.project].clone();
        project.max_workers = Some(slots);
        self.ask(Action::Save(project));
    }
    fn mode(&self, name: &str) {
        fs::write(self.dir.path().join("mode"), name).unwrap();
    }
    fn touch(&self, name: &str) {
        fs::write(self.dir.path().join(name), "").unwrap();
    }
    fn draft(&self, mode: RunMode, work: &[(Provider, &str)]) -> Draft {
        let item = |(provider, behavior): &(Provider, &str)| Work {
            assignment: Assignment {
                role: "demo".into(),
                agent: Some(provider.id().into()),
                instructions: format!("fixture:{behavior}"),
                ..Default::default()
            },
            ..Default::default()
        };
        Draft {
            mode,
            project: self.project,
            description: "Synthetic question".into(),
            work: work.iter().map(item).collect(),
            ..Default::default()
        }
    }
    fn launch(&self, draft: Draft) -> Vec<Id> {
        let review = self.ask(Action::ReadOnly(draft));
        assert!(review.saved.is_none() && !review.preview_only);
        let token = review.review_id.unwrap();
        let out = self.ask(Action::LaunchReviewed(token));
        assert!(
            self.refuse(Action::LaunchReviewed(token))
                .contains("expired")
        );
        let task = out.saved.unwrap();
        out.view.unwrap().state.tasks[&task].workers.clone()
    }
    fn until(&self, id: Id, expected: Status) -> Worker {
        wait(&format!("{expected:?} for {id}"), || {
            let w = self.state().workers[&id].clone();
            assert!(
                w.status() == expected || !w.status().terminal(),
                "Expected {expected:?}, got {:?}",
                w.progress
            );
            (w.status() == expected).then_some(w)
        })
    }
    /// Every prompt that reached a CLI, in any order.
    fn sent(&self) -> Vec<String> {
        let text = fs::read_to_string(self.dir.path().join("sent")).unwrap_or_default();
        let mut lines: Vec<_> = text.lines().map(str::to_owned).collect();
        lines.sort();
        lines
    }
    fn running(&self, provider: Provider, behavior: &str) -> bool {
        let name = format!("{}-{behavior}.lock", provider.id());
        fs::File::open(self.dir.path().join(name)).is_ok_and(|f| f.try_lock().is_err())
    }
    fn cancel(&self, id: Id) {
        let session = self.state().workers[&id].session;
        self.ask(Action::CancelWorker {
            worker: id,
            session,
        });
    }
}
use Provider::{Claude, Hermes};

#[test]
fn a_review_binds_the_executable_model_and_context_of_both_providers() {
    let lab = Lab::new();
    let request = |mode| lab.draft(mode, &[(Claude, "held"), (Hermes, "held")]);
    let mut exact = request(RunMode::Ask);
    exact.work[0].assignment.model = Some("lab-claude-1".into());
    exact.work[1].assignment.model = Some("lab/hermes-1".into());
    let error = lab.refuse(Action::Launch(exact));
    assert!(error.contains("Review the prompt"), "{error}");
    assert!(
        lab.refuse(Action::Preview(request(RunMode::Task)))
            .contains("read-only")
    );
    let mut vague = request(RunMode::Ask);
    vague.work[0].assignment.model = Some("default".into());
    assert!(lab.refuse(Action::ReadOnly(vague)).contains("exact"));
    let review = |lab: &Lab| {
        lab.ask(Action::ReadOnly(request(RunMode::Ask)))
            .review_id
            .unwrap()
    };
    // Anything that changes after the review needs a new one.
    let token = review(&lab);
    fs::write(lab.root.join("notes.md"), "Reference example, edited").unwrap();
    assert!(
        lab.refuse(Action::LaunchReviewed(token))
            .contains("changed")
    );
    let token = review(&lab);
    let hermes = lab.dir.path().join(Hermes.filename());
    let mut binary = fs::read(&hermes).unwrap();
    binary.push(0);
    fs::write(&hermes, &binary).unwrap();
    assert!(
        lab.refuse(Action::LaunchReviewed(token))
            .contains("Hermes Agent changed")
    );
    binary.pop();
    fs::write(&hermes, &binary).unwrap();
    let token = review(&lab);
    let settings = fs::read_to_string(lab.paths.settings()).unwrap();
    fs::write(
        lab.paths.settings(),
        settings.replace("lab-claude-1", "lab-claude-2"),
    )
    .unwrap();
    assert!(
        lab.refuse(Action::LaunchReviewed(token))
            .contains("Claude Code changed")
    );
    fs::write(lab.paths.settings(), settings).unwrap();
    assert!(lab.sent().is_empty() && lab.state().tasks.is_empty());

    // Each request uses a new connection, like a window that was reopened.
    let ids = lab.launch(request(RunMode::Plan));
    let active: Vec<_> = ids
        .iter()
        .map(|id| lab.until(*id, Status::Running))
        .collect();
    assert_eq!(lab.sent(), ["claude held", "hermes held"]);
    for w in &active {
        assert!(w.backend_pid.is_some() && w.progress.message.contains("connected"));
    }
    wait("Claude session", || {
        lab.state().workers[&ids[0]].backend_session.clone()
    });
    assert!(active[1].backend_session.is_none());
    let health = lab.ask(Action::Get).health;
    assert!(ids.iter().all(|id| health.contains_key(id)));
    lab.touch("finish");
    for (id, name) in ids.iter().zip(["claude", "hermes"]) {
        let w = lab.until(*id, Status::Completed);
        assert_eq!(w.progress.message, format!("Answer from {name}"));
        assert_eq!(w.token_usage.unwrap().input_tokens, 9);
        assert!(w.backend_session.unwrap().starts_with(name));
    }
    assert_eq!(lab.sent().len(), 2);
    let task = lab.state().workers[&ids[0]].task;
    let timeline = lab.ask(Action::Timeline(task)).timeline.unwrap();
    for name in ["Claude Code", "Hermes Agent"] {
        let end = format!("was sent to {name}");
        assert_eq!(
            timeline
                .entries
                .iter()
                .filter(|e| e.text.ends_with(&end))
                .count(),
            1
        );
    }
    let journal = fs::read_to_string(lab.paths.state()).unwrap();
    assert!(!journal.contains("PRIVATE"));
}

#[test]
fn a_rejected_stream_fails_claude_and_leaves_hermes_unconfirmed() {
    let lab = Lab::new();
    lab.limit(8);
    let bad = ["incomplete", "late-failure", "mismatch", "tool"];
    let work: Vec<_> = Provider::ALL
        .into_iter()
        .flat_map(|p| bad.map(|behavior| (p, behavior)))
        .collect();
    let ids = lab.launch(lab.draft(RunMode::Ask, &work));
    let (claude, hermes) = ids.split_at(bad.len());
    for id in claude {
        let w = lab.until(*id, Status::Failed);
        if Some(id) == claude.last() {
            assert!(w.progress.message.contains("reported tool use"));
        }
    }
    // The client has gone, but its gateway accepted the prompt.
    for id in hermes {
        let w = lab.until(*id, Status::Interrupted);
        assert!(w.progress.message.contains("gateway can still be working"));
        if Some(id) == hermes.last() {
            assert!(w.progress.message.contains("reported tool use"));
        }
    }
    assert_eq!(lab.state().usage(lab.project), (bad.len(), 0));
    for id in hermes {
        let out = lab.ask(Action::CloseInterrupted(*id)).view.unwrap();
        let w = &out.state.workers[id];
        assert_eq!(w.status(), Status::Failed);
        assert!(w.progress.message.contains("gateway may still finish"));
    }
    assert_eq!(lab.state().usage(lab.project), (0, 0));
    assert_eq!(lab.sent().len(), work.len());
    let journal = fs::read_to_string(lab.paths.state()).unwrap();
    assert!(!journal.contains("PRIVATE"));
}

#[test]
fn cancelling_after_the_answer_rejects_it_and_spares_the_other_provider() {
    let lab = Lab::new();
    lab.limit(2);
    for (target, peer) in [(Claude, Hermes), (Hermes, Claude)] {
        let _ = fs::remove_file(lab.dir.path().join("finish"));
        let work = [(target, "stall"), (peer, "held"), (peer, "answer")];
        let ids = lab.launch(lab.draft(RunMode::Ask, &work));
        let emitted = lab.dir.path().join(format!("{}-emitted", target.id()));
        wait("emitted answer", || emitted.exists().then_some(()));
        lab.until(ids[1], Status::Running);
        assert!(lab.running(target, "stall"));
        lab.cancel(ids[0]);
        if target.owns_work() {
            lab.until(ids[0], Status::Cancelled);
        } else {
            lab.until(ids[0], Status::Interrupted);
            assert_eq!(lab.state().workers[&ids[2]].status(), Status::Queued);
            lab.ask(Action::CloseInterrupted(ids[0]));
        }
        assert!(!lab.running(target, "stall"));
        // The free slot goes to the queued item while the peer still runs.
        lab.until(ids[2], Status::Completed);
        assert!(lab.running(peer, "held"));
        lab.touch("finish");
        lab.until(ids[1], Status::Completed);
    }
    // Before delivery nothing is uncertain for either provider.
    for (provider, mode) in [(Claude, "hang"), (Hermes, "hang-hermes")] {
        let before = lab.sent();
        let waiting = lab.dir.path().join("waiting");
        let _ = fs::remove_file(&waiting);
        lab.mode(mode);
        let ids = lab.launch(lab.draft(RunMode::Ask, &[(provider, "answer")]));
        wait("stalled check", || waiting.exists().then_some(()));
        lab.cancel(ids[0]);
        lab.until(ids[0], Status::Cancelled);
        lab.mode("");
        assert_eq!(lab.sent(), before);
    }
}

#[test]
fn losing_the_runtime_never_sends_a_prompt_twice() {
    let mut lab = Lab::new();
    lab.limit(1);
    for (provider, mode) in [(Claude, "hang"), (Hermes, "hang-hermes")] {
        let id = provider.id();
        // Lost during the checks: nothing was sent, so the user reviews again.
        let waiting = lab.dir.path().join("waiting");
        let _ = fs::remove_file(&waiting);
        let _ = fs::remove_file(lab.dir.path().join("finish"));
        let before = lab.sent().len();
        lab.mode(mode);
        let early = lab.launch(lab.draft(RunMode::Ask, &[(provider, "answer")]))[0];
        wait("stalled check", || waiting.exists().then_some(()));
        lab.restart();
        let w = lab.until(early, Status::Cancelled);
        assert!(w.progress.message.contains("never dispatched") && w.backend_pid.is_none());
        lab.mode("");
        assert_eq!(lab.sent().len(), before);

        // Lost after the dispatch: the result is unknown and the slot is held.
        let work = [(provider, "held"), (provider, "answer")];
        let ids = lab.launch(lab.draft(RunMode::Plan, &work));
        let w = lab.until(ids[0], Status::Running);
        lab.restart();
        lab.restart();
        let lost = lab.until(ids[0], Status::Interrupted);
        assert_eq!(lost.backend_pid, w.backend_pid);
        #[cfg(unix)]
        {
            assert!(lab.running(provider, "held"));
            let error = lab.refuse(Action::CloseInterrupted(ids[0]));
            assert!(error.contains("still be active"), "{error}");
        }
        lab.touch("finish");
        wait("client exit", || {
            (!lab.running(provider, "held")).then_some(())
        });
        assert_eq!(lab.state().workers[&ids[1]].status(), Status::Queued);
        assert!(lab.refuse(Action::Resume(ids[0])).contains("cannot resume"));
        wait("release", || {
            lab.send(Action::CloseInterrupted(ids[0]))
                .error
                .is_none()
                .then_some(())
        });
        lab.until(ids[1], Status::Completed);
        let sent = lab.sent();
        for behavior in ["held", "answer"] {
            let line = format!("{id} {behavior}");
            assert_eq!(sent.iter().filter(|s| **s == line).count(), 1, "{sent:?}");
        }
    }
}

#[test]
fn a_kill_ends_claude_with_its_children_and_never_claims_to_stop_hermes() {
    let mut lab = Lab::new();
    lab.limit(3);
    let work = [(Claude, "family"), (Hermes, "held"), (Claude, "held")];
    let ids = lab.launch(lab.draft(RunMode::Ask, &work));
    for id in &ids {
        lab.until(*id, Status::Running);
    }
    wait("the child process", || {
        lab.dir
            .path()
            .join("descendant-started")
            .exists()
            .then_some(())
    });
    assert!(lab.running(Claude, "descendant"));
    let task = lab.state().workers[&ids[0]].task;
    let kill = |worker| Action::Kill { task, worker };
    let label = |lab: &Lab, id: Id, expected: &str| {
        wait(expected, || {
            let w = lab.state().workers[&id].clone();
            (w.kill_label() == Some(expected)).then_some(w)
        })
    };
    // Every process ends before the worker counts as killed.
    lab.ask(kill(Some(ids[0])));
    label(&lab, ids[0], "Killed");
    assert!(!lab.running(Claude, "descendant") && !lab.running(Claude, "family"));
    // The gateway may go on after its client, so the slot stays taken.
    lab.ask(kill(Some(ids[1])));
    let hermes = label(&lab, ids[1], "Kill not confirmed");
    assert!(
        hermes.progress.message.contains("gateway"),
        "{:?}",
        hermes.progress
    );
    assert!(!lab.running(Hermes, "held"));
    assert_eq!(lab.state().usage(lab.project).0, 2);
    assert!(lab.state().workers[&ids[2]].killed.is_none());

    // The process outlives its runtime. The next one verifies and ends it, also
    // when the kill only comes after the loss.
    lab.restart();
    lab.until(ids[2], Status::Interrupted);
    #[cfg(unix)]
    assert!(lab.running(Claude, "held"));
    lab.ask(kill(Some(ids[2])));
    lab.restart();
    label(&lab, ids[2], "Killed");
    assert!(!lab.running(Claude, "held"));
    assert!(
        lab.refuse(Action::Retry(ids[2]))
            .contains("cannot be retried")
    );
    assert_eq!(label(&lab, ids[1], "Kill not confirmed").id, ids[1]);
    assert_eq!(lab.sent().len(), 3);

    // The same when the runtime is lost right after it saved the kill.
    let id = lab.launch(lab.draft(RunMode::Ask, &[(Claude, "held")]))[0];
    lab.until(id, Status::Running);
    let task = lab.state().workers[&id].task;
    lab.ask(Action::Kill { task, worker: None });
    lab.restart();
    label(&lab, id, "Killed");
    assert!(!lab.running(Claude, "held"));
    assert_eq!(lab.sent().len(), 4);
}

#[test]
fn claude_rejects_hooks_and_files_left_after_an_otherwise_successful_result() {
    let lab = Lab::new();
    lab.limit(5);
    fs::write(lab.root.join("CLAUDE.md"), "PRIVATE-DISCOVERY").unwrap();
    let work = [
        (Claude, "hook"),
        (Claude, "workspace-write"),
        (Claude, "home-write"),
        (Claude, "session-write"),
        (Claude, "answer"),
    ];
    let ids = lab.launch(lab.draft(RunMode::Ask, &work));
    for (id, reason) in ids
        .iter()
        .zip(["hooks", "workspace", "home", "session storage"])
    {
        let worker = lab.until(*id, Status::Failed);
        assert!(
            worker.progress.message.contains(reason),
            "{:?}",
            worker.progress
        );
        assert!(!worker.progress.message.contains("Answer from"));
    }
    let ok = lab.until(ids[4], Status::Completed);
    assert_eq!(ok.progress.message, "Answer from claude");
    assert_eq!(lab.state().usage(lab.project), (0, 0));
    assert_eq!(lab.sent().len(), work.len());
    assert!(
        !fs::read_to_string(lab.paths.state())
            .unwrap()
            .contains("PRIVATE")
    );
}

#[test]
fn claude_rechecks_the_private_login_before_sending_and_refuses_drift() {
    let lab = Lab::new();
    for (mode, reason) in [
        ("plugin", "enabled plugins"),
        ("missing-plugin-status", "plugin discovery"),
        ("plugin-error", "CLI exited unsuccessfully"),
        ("managed-hook", "settings or hooks"),
        ("pending-settings", "managed settings"),
        ("background-work", "existing work"),
        ("builtin-agent", "reported agents"),
        ("no-control-reply", "Incomplete Claude"),
        ("isolated-off", "isolated profile"),
        ("auth-write", "session storage"),
    ] {
        lab.mode(mode);
        let id = lab.launch(lab.draft(RunMode::Ask, &[(Claude, "answer")]))[0];
        let failed = lab.until(id, Status::Failed);
        assert!(
            failed.progress.message.contains(reason),
            "{:?}",
            failed.progress
        );
        assert!(failed.backend_pid.is_none());
        assert!(lab.sent().is_empty());
    }
    lab.mode("");
    for (mode, reason) in [
        ("wrong-work", "workspace"),
        ("wrong-permission", "permission mode"),
    ] {
        let id = lab.launch(lab.draft(RunMode::Plan, &[(Claude, mode)]))[0];
        let failed = lab.until(id, Status::Failed);
        assert!(
            failed.progress.message.contains(reason),
            "{:?}",
            failed.progress
        );
        assert!(failed.backend_session.is_none());
    }
    assert_eq!(lab.sent(), ["claude wrong-permission", "claude wrong-work"]);
    assert!(
        !fs::read_to_string(lab.paths.state())
            .unwrap()
            .contains("PRIVATE")
    );
}
