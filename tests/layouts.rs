//! Use real, temporary Git repositories. Never use the user's Git identity, hooks or remotes.
use mandoor::{
    config::{Assignment, Coordinator, LocalRole, MOCK, Project, WorkerSettings},
    engine::{Draft, Engine, Work},
    paths::Paths,
};
use std::{fs, path::Path, process::Command};

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .args([
            "-c",
            "user.name=Mandoor Test",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "protocol.file.allow=always",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}
fn repo(base: &Path, name: &str) -> std::path::PathBuf {
    let path = base.join(name);
    fs::create_dir(&path).unwrap();
    git(&path, &["init", "-q"]);
    fs::write(path.join("README.md"), name).unwrap();
    commit(&path);
    path
}
fn commit(path: &Path) {
    git(path, &["add", "."]);
    git(path, &["commit", "-qm", "fixture"]);
}

#[test]
fn private_project_uses_shared_roles_without_writing_to_coordinator() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let shared = repo(&root, "public-coordinator");
    fs::create_dir(shared.join("roles")).unwrap();
    fs::write(shared.join("roles/qa.md"), "# QA\nShared review").unwrap();
    fs::write(shared.join("agent.md"), "Shared rules").unwrap();
    fs::write(
        shared.join("coordinator.yaml"),
        "schema_version: 1
name: Shared
agents: []
instructions: agent.md
rules: []
workers_dir: roles
",
    )
    .unwrap();
    commit(&shared);
    let head = git(&shared, &["rev-parse", "HEAD"]);
    let check_shared = || {
        assert_eq!(git(&shared, &["rev-parse", "HEAD"]), head);
        let changes = git(&shared, &["status", "--porcelain", "--ignored", "-uall"]);
        assert!(changes.is_empty(), "{changes}");
    };

    let paths = Paths(root.join("first-profile"));
    paths.prepare().unwrap();
    let mut engine = Engine::default();
    let mut project = Project {
        name: "Private project".into(),
        root: repo(&root, "private-repo"),
        agent: Some(MOCK.into()),
        ..Default::default()
    };
    project.id = engine
        .commit(&paths, |e| e.save_project(project.clone(), 0))
        .unwrap();
    check_shared();
    let coordinator = Coordinator::select(&paths, &shared).unwrap();
    project.overrides.insert(
        "qa".into(),
        WorkerSettings {
            instructions: "Private instructions".into(),
            ..Default::default()
        },
    );
    let id = engine
        .commit(&paths, |e| e.save_project(project, 1))
        .unwrap();
    check_shared();
    let draft = Draft {
        project: id,
        description: "Private task".into(),
        work: vec![Work {
            assignment: Assignment {
                role: "qa".into(),
                ..Default::default()
            },
            ..Default::default()
        }],
        ..Default::default()
    };
    engine
        .commit(&paths, |e| {
            e.submit(&coordinator, draft, 2)?;
            e.tick(3)?;
            e.tick(6000)
        })
        .unwrap();
    let local = Engine::load(&paths).unwrap().state;
    let context = &local.workers.values().next().unwrap().config.context;
    assert!(context.contains("Shared review") && context.contains("Private instructions"));
    check_shared();

    let other = Paths(root.join("second-profile"));
    other.prepare().unwrap();
    Coordinator::select(&other, &shared).unwrap();
    let state = Engine::load(&other).unwrap().state;
    assert!(state.projects.is_empty() && state.tasks.is_empty() && state.workers.is_empty());
    engine
        .commit(&paths, |e| e.remove_project(id, 6001))
        .unwrap();
    check_shared();
}

#[test]
fn git_coordinator_updates_only_after_validation_and_exports_nothing() {
    use mandoor::{checkout, config::Settings};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let shared = repo(&root, "rules with spaces");
    fs::create_dir(shared.join("roles")).unwrap();
    fs::write(shared.join("roles/qa.md"), "# QA\nFirst version").unwrap();
    fs::write(shared.join("agent.md"), "Shared rules").unwrap();
    let manifest = "schema_version: 1
name: Shared
agents: []
instructions: agent.md
rules: []
workers_dir: roles
";
    fs::write(shared.join("coordinator.yaml"), manifest).unwrap();
    commit(&shared);
    // Canonical Windows folders have a verbatim prefix. It is not a URL
    // component. Also exercise escaping for spaces in a local checkout.
    let url = url::Url::from_file_path(&shared).unwrap().to_string();
    assert!(url.ends_with("/rules%20with%20spaces"));
    assert!(!url.contains('?'));
    let paths = Paths(root.join("profile"));
    paths.prepare().unwrap();

    let first = checkout::fetch(&paths, &url).unwrap();
    assert!(!paths.settings().exists(), "Fetching must not select");
    let selected = Coordinator::select_source(&paths, &first, Some(url.clone())).unwrap();
    assert!(selected.roles["qa"].instructions.contains("First version"));
    let saved = fs::read_to_string(paths.settings()).unwrap();
    assert!(saved.contains("source: git") && saved.contains(&url));
    assert_eq!(checkout::fetch(&paths, &url).unwrap(), first);
    let refs = git(&shared, &["for-each-ref"]);

    // Register private work, then fetch again. The source sees no change.
    let mut engine = Engine::default();
    let project = Project {
        name: "Private project".into(),
        root: repo(&root, "private-repo"),
        agent: Some(MOCK.into()),
        ..Default::default()
    };
    engine
        .commit(&paths, |e| e.save_project(project, 0))
        .unwrap();
    checkout::fetch(&paths, &url).unwrap();
    assert_eq!(git(&shared, &["for-each-ref"]), refs);
    assert!(git(&shared, &["status", "--porcelain", "--ignored"]).is_empty());
    assert!(git(&first, &["status", "--porcelain", "--ignored"]).is_empty());

    // A broken update leaves the selected copy and its settings in place.
    fs::write(shared.join("coordinator.yaml"), "schema_version: [").unwrap();
    commit(&shared);
    assert!(checkout::fetch(&paths, &url).is_err());
    assert_eq!(
        Coordinator::selected(&paths).unwrap(),
        Some(selected.clone())
    );
    fs::write(shared.join("coordinator.yaml"), manifest).unwrap();
    fs::write(shared.join("roles/qa.md"), "# QA\nSecond version").unwrap();
    commit(&shared);
    let second = checkout::fetch(&paths, &url).unwrap();
    assert_ne!(second, first);
    assert_eq!(Coordinator::selected(&paths).unwrap(), Some(selected));
    let updated = Coordinator::select_source(&paths, &second, Some(url.clone())).unwrap();
    assert!(updated.roles["qa"].instructions.contains("Second version"));

    // The copy works offline. A missing source cannot replace it.
    fs::rename(&shared, root.join("offline")).unwrap();
    assert!(checkout::fetch(&paths, &url).is_err());
    assert_eq!(Coordinator::selected(&paths).unwrap(), Some(updated));
    let folders = fs::read_dir(checkout::directory(&paths)).unwrap().count();
    assert_eq!(folders, 2, "Failed fetches must clean up");
    // A Git label cannot be attached to an arbitrary folder.
    let offline = root.join("offline");
    assert!(Coordinator::select_source(&paths, &offline, Some(url.clone())).is_err());
    // Task history can use neither the copy nor another checkout of its source.
    let clone = root.join("clone");
    git(&root, &["clone", "-q", "offline", "clone"]);
    git(&clone, &["remote", "set-url", "origin", &url]);
    let error = mandoor::history::destination(&paths, &engine.state, Some(&second), &clone);
    assert!(error.unwrap_err().to_string().contains("coordinator"));
    // Returning to a folder removes the repository from local settings.
    Coordinator::select(&paths, &offline).unwrap();
    assert!(
        !fs::read_to_string(paths.settings())
            .unwrap()
            .contains("url")
    );
    assert!(Settings::codex(&paths).unwrap().is_none());
}

#[test]
fn three_layouts_keep_independent_defaults_on_reopen() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let single = repo(root, "single");
    let mono = repo(root, "mono repo");
    let parent = repo(root, "parent");
    for name in ["app", "lib"] {
        fs::create_dir(mono.join(name)).unwrap();
        fs::write(mono.join(name).join("module.txt"), name).unwrap();
        repo(root, name);
        git(
            &parent,
            &["submodule", "add", "-q", &format!("../{name}"), name],
        );
    }
    commit(&parent);
    commit(&mono);
    assert_eq!(
        git(&parent, &["ls-files", "--stage"])
            .lines()
            .filter(|s| s.starts_with("160000 "))
            .count(),
        2
    );
    let paths = Paths(root.join("data"));
    paths.prepare().unwrap();
    let mut engine = Engine::default();
    let roots = [single, mono, parent];
    for (i, root) in roots.iter().enumerate() {
        let role = format!("custom-{i}");
        let p = Project {
            root: root.clone(),
            name: format!("Project {i}"),
            max_workers: Some(i as u16 + 1),
            agent: Some(format!("profile-{i}")),
            model: Some(format!("model-{i}")),
            local: [(
                role.clone(),
                LocalRole {
                    name: "Tester".into(),
                    settings: WorkerSettings::default(),
                    special: Default::default(),
                },
            )]
            .into(),
            defaults: vec![format!("local:{role}")],
            ..Default::default()
        };
        engine.commit(&paths, |e| e.save_project(p, 0)).unwrap();
    }
    drop(engine);
    let mut reopened = Engine::load(&paths).unwrap();
    assert_eq!(reopened.state.projects.len(), 3);
    for (i, p) in reopened.state.projects.values().enumerate() {
        assert_eq!(p.root, roots[i].canonicalize().unwrap());
        assert_eq!(p.limit() as usize, i + 1);
        assert_eq!(p.agent, Some(format!("profile-{i}")));
        assert_eq!(p.model, Some(format!("model-{i}")));
        assert_eq!(p.defaults, [format!("local:custom-{i}")]);
        assert_eq!(p.local.len(), 1);
    }
    let mut p = reopened.state.projects[&3].clone();
    p.max_workers = None;
    reopened.commit(&paths, |e| e.save_project(p, 1)).unwrap();
    assert_eq!(
        Engine::load(&paths).unwrap().state.projects[&3].limit(),
        mandoor::config::DEFAULT_LIMIT
    );
    reopened.commit(&paths, |e| e.remove_project(3, 2)).unwrap();
    assert!(roots[2].join("app/README.md").exists());
    assert!(git(&roots[2], &["status", "--porcelain"]).is_empty());
}
