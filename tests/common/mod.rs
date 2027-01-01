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
pub struct Process(pub Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
pub fn test_executable(paths: &Paths) -> std::path::PathBuf {
    paths
        .0
        .parent()
        .unwrap()
        .join(format!("mandoor-fixture{}", std::env::consts::EXE_SUFFIX))
}
pub fn start(paths: &Paths) -> Process {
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
pub fn ask(paths: &Paths, action: Action) -> Response {
    let reply = runtime::send(paths, &action).unwrap();
    assert!(reply.error.is_none(), "{:?}", reply.error);
    reply
}
pub fn setup() -> (tempfile::TempDir, Paths, Process, std::path::PathBuf, Id) {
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
pub fn draft(id: Id, jobs: impl IntoIterator<Item = Scenario>) -> Draft {
    Draft {
        project: id,
        description: "Test persistence".into(),
        work: jobs
            .into_iter()
            .map(|scenario| Work {
                after: vec![],
                scope: vec![],
                proposed: None,
                scenario,
                assignment: Assignment {
                    role: "demo".into(),
                    ..Default::default()
                },
            })
            .collect(),
        ..Default::default()
    }
}
