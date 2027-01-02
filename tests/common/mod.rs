use mandoor::{
    config::{Assignment, MOCK, Project},
    engine::*,
    paths::{NAME, Paths},
    runtime::Action,
};
use std::fs;
mod process;
pub use process::*;
pub fn setup() -> (tempfile::TempDir, Paths, Process, std::path::PathBuf, Id) {
    #[cfg(target_os = "macos")]
    let dir = tempfile::tempdir_in("/private/tmp").unwrap();
    #[cfg(not(target_os = "macos"))]
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths(dir.path().join(NAME));
    prepare_executable(&paths);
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
