//! Role hierarchies: one parent each, from the broadest role to the chosen one.
use mandoor::config::*;
use std::{fs, path::Path};

const ROLES: [(&str, &str); 6] = [
    ("developer", "# Developer\nWrite unit tests"),
    ("mobile", "# Mobile Developer\nCheck the lifecycle"),
    ("flutter", "# Flutter Developer\nWrite widget tests"),
    ("game", "# Game Developer\nCheck the frame rate"),
    ("godot", "# Godot Developer\nUse signals"),
    ("tester", "# Tester\nTry to break it"),
];
const TREE: &str = "
  mobile: {parent: developer}
  flutter: {parent: mobile, files: [pubspec.yaml]}
  game: {parent: developer}
  godot: {parent: game, files: [project.godot]}
";

fn coordinator(root: &Path, tree: &str) -> anyhow::Result<Coordinator> {
    fs::create_dir_all(root.join("workers"))?;
    for (id, text) in ROLES {
        fs::write(root.join(format!("workers/{id}.md")), text)?;
    }
    fs::write(root.join("agent.md"), "Shared rules")?;
    fs::write(
        root.join("coordinator.yaml"),
        format!(
            "schema_version: 1\nname: Lab\ninstructions: agent.md\nworkers_dir: workers\nrules: []\nagents: []\nspecializations:{tree}"
        ),
    )?;
    Coordinator::load(root)
}
fn project(root: &Path) -> Project {
    Project {
        name: "Example".into(),
        root: root.canonicalize().unwrap(),
        agent: Some(MOCK.into()),
        context: "Project architecture".into(),
        ..Default::default()
    }
}
fn resolve(p: &Project, c: &Coordinator, role: &str) -> anyhow::Result<Resolved> {
    p.resolve(
        c,
        &Assignment {
            role: role.into(),
            instructions: "Task details".into(),
            ..Default::default()
        },
    )
}

#[test]
fn instructions_run_once_from_the_broadest_role_to_the_task() {
    let dir = tempfile::tempdir().unwrap();
    let c = coordinator(dir.path(), TREE).unwrap();
    let mut p = project(dir.path());
    fs::write(dir.path().join("style.md"), "House style").unwrap();
    let mut settings = WorkerSettings {
        instructions: "Developer rule of this project".into(),
        references: vec!["style.md".into()],
        writes: Policy::Ask,
        agent: Some("unused".into()),
        disabled: true,
        ..Default::default()
    };
    p.overrides.insert("developer".into(), settings.clone());
    settings = WorkerSettings {
        instructions: "Flutter rule of this project".into(),
        ..Default::default()
    };
    p.overrides.insert("flutter".into(), settings);
    let r = resolve(&p, &c, "flutter").unwrap();
    assert_eq!(r.name, "Flutter Developer");
    assert_eq!(r.parents, ["Developer", "Mobile Developer"]);
    let mut from = 0;
    for part in [
        "Shared rules",
        "Write unit tests",
        "Check the lifecycle",
        "Write widget tests",
        "Project architecture",
        "Developer rule of this project",
        "House style",
        "Flutter rule of this project",
        "Task details",
    ] {
        assert_eq!(r.context.matches(part).count(), 1, "{part}");
        let at = r.context.find(part).unwrap();
        assert!(at >= from, "{part} comes too early");
        from = at;
    }
    assert!(!r.context.contains("frame rate"));
    // A restriction on the broader role holds. Its agent and its switch are
    // its own, so a project can enable only the specialization it needs.
    assert_eq!(
        (r.writes, r.sources.writes),
        (Policy::Ask, Origin::ParentRole)
    );
    assert_eq!(r.agent, MOCK);
    assert!(resolve(&p, &c, "developer").is_err());

    // A role without a parent works as before.
    let alone = resolve(&p, &c, "tester").unwrap();
    assert!(alone.parents.is_empty());
    assert!(!alone.context.contains("Write unit tests"));
    assert_eq!(alone.writes, Policy::Allow);

    // A copy has everything but follows nobody.
    let copy = p.flattened(&c, "flutter").unwrap();
    for part in ["Write unit tests", "Check the lifecycle", "Flutter rule"] {
        assert!(copy.instructions.contains(part), "{part}");
    }
    assert_eq!(copy.writes, Policy::Ask);
    assert!(!copy.disabled);
}

#[test]
fn a_project_extends_shared_roles_privately() {
    let dir = tempfile::tempdir().unwrap();
    let c = coordinator(dir.path(), TREE).unwrap();
    let mut p = project(dir.path());
    let role = |name: &str, parent: &str| LocalRole {
        name: name.into(),
        special: Specialization {
            parent: Some(parent.into()),
            ..Default::default()
        },
        ..Default::default()
    };
    p.local
        .insert("shader".into(), role("Shader Developer", "godot"));
    p.local.insert(
        "water".into(),
        role("Water Shader Developer", "local:shader"),
    );
    p.validate().unwrap();
    let r = resolve(&p, &c, "local:water").unwrap();
    assert_eq!(
        r.parents,
        [
            "Developer",
            "Game Developer",
            "Godot Developer",
            "Shader Developer"
        ]
    );
    assert_eq!(
        p.descendants(&c, "game"),
        ["godot", "local:shader", "local:water"]
    );
    // An edit to a parent reaches the next run, not the one that was resolved.
    let mut edited = c.clone();
    edited.roles.get_mut("game").unwrap().instructions = "# Game Developer\nNew rule".into();
    assert!(!r.context.contains("New rule"));
    assert!(
        resolve(&p, &edited, "local:water")
            .unwrap()
            .context
            .contains("New rule")
    );

    // A parent that disappears stops its specializations and nothing else.
    edited.roles.remove("godot");
    let error = resolve(&p, &edited, "local:water").unwrap_err().to_string();
    assert!(
        error.contains("specializes godot, which is missing"),
        "{error}"
    );
    let missing: Vec<_> = p.missing(&edited).iter().map(Missing::label).collect();
    assert_eq!(missing.len(), 2, "{missing:?}");
    assert!(missing[0].contains("local:shader") && missing[0].contains("missing"));
    assert!(resolve(&p, &edited, "flutter").is_ok());

    p.local.get_mut("shader").unwrap().special.parent = Some("local:water".into());
    assert!(p.validate().unwrap_err().to_string().contains("itself"));
    assert!(resolve(&p, &c, "local:water").is_err());
}

#[test]
fn a_coordinator_with_an_unusable_hierarchy_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    for (tree, reason) in [
        (
            "\n  game: {parent: godot}\n  godot: {parent: game}\n",
            "itself",
        ),
        ("\n  game: {parent: game}\n", "itself"),
        ("\n  game: {parent: engine}\n", "missing"),
        ("\n  unity: {parent: game}\n", "no worker file"),
        ("\n  godot: {files: [../project.godot]}\n", "relative paths"),
        ("\n  godot: {files: [/etc/hosts]}\n", "relative paths"),
        ("\n  godot: {parents: game}\n", "Invalid YAML"),
    ] {
        let error = format!("{:#}", coordinator(dir.path(), tree).unwrap_err());
        assert!(error.contains(reason), "{tree}: {error}");
    }
    assert!(coordinator(dir.path(), " {}").is_ok());
}

#[test]
fn target_platforms_reach_every_worker_apart_from_the_engine() {
    let dir = tempfile::tempdir().unwrap();
    let c = coordinator(dir.path(), TREE).unwrap();
    let mut p = project(dir.path());
    assert!(
        !resolve(&p, &c, "godot")
            .unwrap()
            .context
            .contains("Target platforms")
    );
    p.platforms = vec!["Web".into(), "Android".into(), "Web".into()];
    p.validate().unwrap();
    assert_eq!(p.platforms, ["Android", "Web"]);
    for role in ["godot", "tester"] {
        let r = resolve(&p, &c, role).unwrap();
        assert_eq!(r.platforms, p.platforms);
        assert!(r.context.contains("## Target platforms\nAndroid, Web\n"));
    }
    p.platforms.push("Console".into());
    assert!(p.validate().is_err());
}
