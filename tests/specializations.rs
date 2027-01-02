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
fn budget_counts_each_file_once_and_includes_memory_and_criteria() {
    use mandoor::{
        criteria::Criterion,
        engine::{Draft, Engine, Work},
    };
    let dir = tempfile::tempdir().unwrap();
    let c = coordinator(dir.path(), TREE).unwrap();
    let mut p = project(dir.path());
    p.id = 1;
    fs::write(p.root.join("style.md"), "Retain this rule").unwrap();
    p.references = vec!["style.md".into()];
    for role in ["developer", "flutter"] {
        p.overrides
            .entry(role.into())
            .or_default()
            .references
            .push("./style.md".into());
    }
    let assignment = Assignment {
        role: "flutter".into(),
        references: vec!["style.md".into()],
        ..Default::default()
    };
    let mut engine = Engine::default();
    engine.state.projects.insert(p.id, p.clone());
    let mut draft = Draft {
        description: "Exercise the worker context limit".into(),
        project: p.id,
        work: vec![Work {
            assignment,
            ..Default::default()
        }],
        criteria: vec![Criterion {
            output: None,
            text: "Result".into(),
            check: "Keep the rule".into(),
            owner: Some(0),
            verifier: None,
        }],
        ..Default::default()
    };
    let first = engine.preview(&c, &draft).unwrap().remove(0);
    assert_eq!(first.context.matches("Retain this rule").count(), 1);
    assert!(first.context.contains("Keep the rule"));
    let spare = 1024 * 1024 - first.context.len();
    draft.memory = Some("x".repeat(spare));
    let full = engine.preview(&c, &draft).unwrap().remove(0);
    assert_eq!(full.context.len(), 1024 * 1024);
    assert!(full.context_usage().contains("1048576 of 1048576 bytes"));
    draft.memory.as_mut().unwrap().push('é');
    assert!(
        engine
            .preview(&c, &draft)
            .unwrap_err()
            .to_string()
            .contains("by 2 bytes")
    );
    draft.memory = Some("x".repeat(spare));
    draft.criteria[0].check.push('!');
    assert!(
        engine
            .preview(&c, &draft)
            .unwrap_err()
            .to_string()
            .contains("by 1 bytes")
    );
    fs::remove_file(p.root.join("style.md")).unwrap();
    assert!(engine.preview(&c, &draft).is_err());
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

#[test]
fn a_project_uses_only_the_roles_it_turned_on() {
    use mandoor::project_check::Report;
    let dir = tempfile::tempdir().unwrap();
    let c = coordinator(&dir.path().join("rules"), TREE).unwrap();
    let root = dir.path().join("app");
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("pubspec.yaml"),
        "dependencies:\n  flutter:\n    sdk: flutter\n",
    )
    .unwrap();

    // A project of an earlier version keeps every role until it is saved again.
    let mut old = project(&root);
    assert_eq!(old.enabled_roles(&c).len(), 6);
    old.enable("tester", false);
    old.pin_roles(&c);
    assert!(!old.enabled_roles(&c).contains(&"tester".into()));
    assert_eq!(old.enabled_roles(&c).len(), 5);
    let mut more = c.clone();
    let role = more.roles["tester"].clone();
    more.roles.insert("newcomer".into(), role);
    assert_eq!(old.enabled_roles(&more).len(), 5);
    assert!(resolve(&old, &more, "newcomer").is_err());
    let text = serde_json::to_string(&old).unwrap();
    let mut saved: Project = serde_json::from_str(&text).unwrap();
    saved.pin_roles(&more);
    assert_eq!(saved.enabled_roles(&more).len(), 5);

    // A new project starts empty and only hears about roles that fit.
    let mut new = Project {
        selected: Some(Default::default()),
        ..project(&root)
    };
    assert!(new.enabled_roles(&c).is_empty());
    assert!(new.fitting_roles(&c, None).is_empty());
    let report = Report::scan(&new.root, None);
    new.context = "A shop app. The Tester tries the checkout.".into();
    let fits = new.fitting_roles(&c, Some(&report));
    let found: Vec<_> = fits.iter().map(|f| f.role.as_str()).collect();
    assert_eq!(found, ["flutter", "tester"]);
    assert!(fits[0].reason.contains("pubspec.yaml"));
    assert!(new.enabled_roles(&c).is_empty());
    new.enable("flutter", true);
    new.defaults.push("flutter".into());
    // The roles it builds on give their rules without being available.
    let used = resolve(&new, &c, "flutter").unwrap();
    assert_eq!(used.parents, ["Developer", "Mobile Developer"]);
    assert!(resolve(&new, &c, "mobile").is_err());
    assert_eq!(new.fitting_roles(&c, Some(&report)).len(), 1);
    new.enable("flutter", false);
    assert!(new.defaults.is_empty() && new.enabled_roles(&c).is_empty());
}

#[test]
fn a_moved_role_shows_who_and_what_changes() {
    let dir = tempfile::tempdir().unwrap();
    let c = coordinator(&dir.path().join("rules"), TREE).unwrap();
    let mut before = project(dir.path());
    let local = |parent: &str| LocalRole {
        name: format!("Below {parent}"),
        special: Specialization {
            parent: Some(parent.into()),
            ..Default::default()
        },
        ..Default::default()
    };
    before.local.insert("pages".into(), local("flutter"));
    before.local.insert("forms".into(), local("local:pages"));
    before.defaults.push("local:pages".into());
    let found = |next: &Project, id: &str| before.role_change(next, &c, id);
    assert!(found(&before, "local:pages").is_empty());

    let mut after = before.clone();
    let moved = after.local.get_mut("pages").unwrap();
    moved.special.parent = Some("tester".into());
    moved.settings.writes = Policy::Deny;
    let lines = found(&after, "local:pages");
    let line = |label: &str| {
        let line = lines.iter().find(|(name, _)| *name == label);
        line.unwrap_or_else(|| panic!("{label}")).1.as_str()
    };
    assert!(line("Path now").starts_with("Developer → Mobile Developer → Flutter"));
    assert!(line("New path").starts_with("Tester → "));
    assert_eq!(line("Adds the rules of"), "Tester");
    assert!(line("Drops the rules of").contains("Flutter Developer"));
    assert_eq!(line("Also changes"), "Below local:pages");
    assert!(line("Write access").contains("→"));
    assert!(lines.iter().any(|(name, _)| *name == "Default worker"));

    // A new text reaches the roles below it, but it moves nobody.
    let mut text = before.clone();
    text.local.get_mut("pages").unwrap().settings.instructions = "Short pages".into();
    let lines = found(&text, "local:pages");
    assert_eq!(lines[0].0, "Also changes");
    assert!(lines.iter().all(|(name, _)| !name.contains("path")));
    assert!(found(&text, "flutter").is_empty());
}
