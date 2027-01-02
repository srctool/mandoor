//! Offline planning uses the same loader and draft checks as launch.
#[allow(dead_code)]
mod common;
use common::{ask, setup};
use mandoor::{
    config::{Coordinator, MOCK, Policy, Project},
    engine::*,
    runtime::{self, Action},
};
use std::{
    fs,
    path::Path,
    thread,
    time::{Duration, Instant},
};

#[test]
#[ignore = "requires the starter checkout with the P0 examples, runs only the mock"]
fn starter_coordinator_simulates_then_schedules_two_at_a_time() {
    let checkout = std::path::PathBuf::from(std::env::var_os("MANDOOR_TEST_COORDINATOR").unwrap())
        .canonicalize()
        .unwrap();
    let c = Coordinator::load(&checkout).unwrap();
    assert_eq!(c.catalog.presets().count(), 10);
    assert_eq!(c.catalog.skill_count(), 9);
    let (_dir, paths, _runtime, root, _) = setup();
    let modules = root.join("example");
    let files = ["mobile/pubspec.yaml", "api/go.mod", "dart/pubspec.yaml"];
    let originals = files.map(|file| {
        let text = fs::read_to_string(checkout.join("tests/modules").join(file)).unwrap();
        let path = modules.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, &text).unwrap();
        text
    });
    ask(&paths, Action::Select(checkout));
    let mut project = Project {
        name: "P0".into(),
        agent: Some(MOCK.into()),
        root: modules.clone(),
        max_workers: Some(2),
        ..Default::default()
    };
    project.validate().unwrap();
    project.id = ask(&paths, Action::Save(project.clone())).saved.unwrap();
    #[cfg(all(debug_assertions, feature = "desktop"))]
    if std::env::var_os("MANDOOR_TEST_WINDOW").is_some() {
        let other = modules.join("admin");
        fs::create_dir(&other).unwrap();
        fs::write(
            other.join("pubspec.yaml"),
            "dependencies:\n  flutter: {sdk: flutter}\n",
        )
        .unwrap();
        let status = std::process::Command::new(common::test_executable(&paths))
            .arg("--smoke")
            .env("MANDOOR_DATA_DIR", paths.0.parent().unwrap())
            .env("MANDOOR_SMOKE_WORKFLOW", "1")
            .status()
            .unwrap();
        assert!(status.success());
        fs::remove_file(other.join("pubspec.yaml")).unwrap();
        fs::remove_dir(other).unwrap();
    }
    let brief = "Add login to a Flutter app with a Go backend.";
    for (id, _) in c.catalog.presets() {
        let result = c.simulate(&project, brief, Some(id)).unwrap();
        assert!(!result.draft.release);
        assert!(
            result
                .draft
                .work
                .iter()
                .all(|w| w.scenario == Scenario::Complete)
        );
    }
    let plan = c.simulate(&project, brief, None).unwrap();
    assert_eq!(
        plan.draft.levels().unwrap(),
        [0, 0, 1, 2, 2, 2, 3, 4, 4, 4, 5]
    );
    let roles = plan
        .draft
        .work
        .iter()
        .map(|item| item.assignment.role.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        roles,
        [
            "product-analyst",
            "architect",
            "api-designer",
            "flutter-developer",
            "go-developer",
            "api-contract-tester",
            "integration-engineer",
            "flutter-reviewer",
            "go-reviewer",
            "tester",
            "release-manager"
        ]
    );
    let screen = &plan.draft.work[3];
    assert_eq!(screen.scope, ["mobile"]);
    assert_eq!(plan.draft.work[4].scope, ["api"]);
    let instructions = &screen.assignment.instructions;
    assert_eq!(
        instructions.matches("skills/mobile/riverpod.yaml").count(),
        1
    );
    assert!(!instructions.contains("bloc.yaml") && !instructions.contains("provider.yaml"));
    let small = c.simulate(&project, "Fix a bug in one file", None).unwrap();
    assert_eq!(small.draft.work.len(), 3);
    let research = c
        .simulate(&project, "Research caching options", None)
        .unwrap()
        .draft;
    assert!(
        research
            .work
            .iter()
            .all(|w| w.assignment.writes == Policy::Deny)
    );
    let get = || ask(&paths, Action::Get).view.unwrap().state;
    assert!(get().tasks.is_empty());
    let mut invalid = plan.draft.clone();
    invalid.criteria[0].verifier = invalid.criteria[0].owner;
    assert!(
        runtime::send(&paths, &Action::Preview(invalid))
            .unwrap()
            .error
            .is_some()
    );
    let review = |job| ask(&paths, Action::Preview(job)).review_id.unwrap();
    let stale = review(plan.draft.clone());
    let file = modules.join(files[0]);
    fs::write(&file, format!("{}\nversion: 2.0.1\n", originals[0])).unwrap();
    let refused = runtime::send(&paths, &Action::LaunchReviewed(stale)).unwrap();
    assert!(refused.error.unwrap().contains("Module evidence changed"));
    assert!(get().tasks.is_empty());
    fs::write(&file, &originals[0]).unwrap();
    for draft in [plan.draft, research] {
        let gates = draft
            .work
            .iter()
            .map(|job| job.after.clone())
            .collect::<Vec<_>>();
        let task = ask(&paths, Action::LaunchReviewed(review(draft)))
            .saved
            .unwrap();
        let start = Instant::now();
        let mut peak = 0;
        loop {
            let state = get();
            let active = state.usage(project.id).0;
            assert!(active <= 2);
            peak = peak.max(active);
            let current = &state.tasks[&task];
            for (n, worker) in current.workers.iter().enumerate() {
                let w = &state.workers[worker];
                assert!(w.workspace.is_none());
                assert_ne!(w.status(), Status::Failed, "{}", w.progress.message);
                if w.status() != Status::Queued {
                    assert!(
                        gates[n]
                            .iter()
                            .all(|&before| state.workers[&current.workers[before]].status()
                                == Status::Completed)
                    );
                }
            }
            if state.matches(current, Status::Completed) {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(90));
            thread::sleep(Duration::from_millis(90));
        }
        if gates.len() == 11 {
            assert_eq!(peak, 2);
        }
    }
    for (file, old) in files.iter().zip(originals) {
        assert_eq!(fs::read_to_string(modules.join(file)).unwrap(), old);
    }
    assert_eq!(modules.read_dir().unwrap().count(), 3);
}

const CONFIG: &str = "schema_version: 1
name: Example
instructions: agent.md
workers_dir: worker
rules: []
agents: []
resources:
  workflows: [example.yaml]
  skills: [skill.yaml]
  templates: [brief.md]
  checklists: [verify.md]
  policies: [never.yaml]
";

const PLAN: &str = "schema_version: 1
name: Example
keywords: [compare, research]
template: brief
checklist: verify
plan:
  items:
    - {id: compare, role: analyst, instructions: Investigate, policy: never, skills: [skill]}
    - {id: verify, role: reviewer, instructions: Verify, policy: never, needs: [compare]}
  results:
    - {text: Alternatives, check: Evidence, owner: compare, verifier: verify}
";

fn sample(root: &Path) {
    fs::create_dir_all(root.join("worker")).unwrap();
    for (name, body) in [
        ("agent.md", "Shared"),
        ("worker/analyst.md", "# Analyst"),
        ("worker/reviewer.md", "# Reviewer"),
        ("brief.md", "Name the goal"),
        ("verify.md", "Check references"),
        ("never.yaml", "writes: deny"),
        (
            "skill.yaml",
            "applies: Research\ninstructions: Compare alternatives\nevidence: Sources",
        ),
        ("example.yaml", PLAN),
        ("coordinator.yaml", CONFIG),
    ] {
        fs::write(root.join(name), body).unwrap();
    }
}

#[test]
fn shared_input_needs_a_unique_source_check_and_explicit_consumer() {
    use mandoor::rehearsal::{Rehearsal, Trial};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("coordinator");
    sample(&root);
    let file = root.join("example.yaml");
    let yaml = PLAN.replace("  results:", "    - {id: app, role: analyst, instructions: Use the contract, policy: never, needs: [verify]}\n  results:")
        .replace("verifier: verify}", "verifier: verify, output: {id: pagination, consumers: [app]}}");
    fs::write(&file, &yaml).unwrap();
    let c = Coordinator::load(&root).unwrap();
    let p = Project {
        id: 2,
        root: tmp.path().canonicalize().unwrap(),
        name: "Trial".into(),
        max_workers: Some(2),
        agent: Some(MOCK.into()),
        ..Default::default()
    };
    let mut state = State::default();
    state.projects.insert(p.id, p.clone());
    let capacity = state.capacity(p.id).unwrap();
    let plan = c.simulate(&p, "Research CSV pagination", None).unwrap();
    assert!(plan.summary.contains("pagination → app"));
    let mut draft = plan.draft;
    assert_eq!(draft.criteria[0].output.as_ref().unwrap().consumers, [2]);
    draft.workflow = None;
    let rehearse = |d: Draft| {
        Rehearsal::prepare(d, &c, &p, capacity.clone())
            .unwrap()
            .project(Trial::default())
    };
    draft.criteria[0].owner = None;
    let problem = draft.ready().unwrap_err().to_string();
    assert!(problem.contains("pagination") && problem.contains("[3]"));
    let missing = rehearse(draft.clone());
    assert!(
        missing
            .holds
            .iter()
            .any(|(i, why)| *i == 2 && why.contains("pagination"))
    );
    draft.criteria[0].owner = Some(0);
    draft.ready().unwrap();
    assert_eq!(rehearse(draft.clone()).groups, [vec![0], vec![1], vec![2]]);
    draft.criteria[0].verifier = None;
    assert_eq!(rehearse(draft).holds[0].0, 2);
    for (before, after) in [
        ("[app]", "[unknown]"),
        ("[app]", "[]"),
        ("[app]", "[app, app]"),
        ("needs: [verify]", "needs: [compare]"),
        ("id: pagination", "id: ../invalid"),
        ("consumers:", "consume:"),
    ] {
        fs::write(&file, yaml.replace(before, after)).unwrap();
        assert!(Coordinator::load(&root).is_err(), "{after}");
    }
    fs::write(&file, format!("{yaml}{}\n", yaml.lines().last().unwrap())).unwrap();
    assert!(Coordinator::load(&root).is_err());
}

#[test]
fn edited_plan_rehearses_a_missing_check_without_reserving_any_slots() {
    use mandoor::rehearsal::{Rehearsal, Trial};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("coordinator");
    sample(&root);
    let c = Coordinator::load(&root).unwrap();
    let p = Project {
        id: 2,
        root: tmp.path().canonicalize().unwrap(),
        name: "Trial".into(),
        max_workers: Some(2),
        agent: Some(MOCK.into()),
        ..Default::default()
    };
    let mut state = State::default();
    state.projects.insert(p.id, p.clone());
    let capacity = state.capacity(p.id).unwrap();
    let mut draft = c
        .simulate(&p, "Research CSV pagination", None)
        .unwrap()
        .draft;
    draft.workflow = None;
    let mut independent = draft.work[0].clone();
    independent.assignment.instructions = "Check formatting".into();
    draft.work.push(independent);
    let mut downstream = draft.work[0].clone();
    downstream.after = vec![1];
    draft.work.push(downstream);
    let plan = Rehearsal::prepare(draft.clone(), &c, &p, capacity.clone()).unwrap();
    let initial = plan.project(Trial::default());
    assert_eq!(initial.groups, [vec![0, 2], vec![1], vec![3]]);
    assert_eq!(initial.verification.len(), 1);
    let trial = plan.project(Trial {
        one_slot: true,
        unavailable: Some(1),
        ..Default::default()
    });
    assert_eq!(trial.groups, [vec![0], vec![2]]);
    assert_eq!(trial.holds.iter().map(|h| h.0).collect::<Vec<_>>(), [1, 3]);
    assert!(
        trial
            .issues
            .iter()
            .any(|s| s.contains("cannot reach verification"))
    );
    assert!(trial.verification.is_empty());
    let failed = plan.project(Trial {
        failed: Some(0),
        ..Default::default()
    });
    assert_eq!(failed.groups, [vec![0, 2]]);
    assert!(failed.holds[0].1.contains("Failed"));
    assert_eq!(
        failed.holds.iter().map(|h| h.0).collect::<Vec<_>>(),
        [0, 1, 3]
    );
    assert!(failed.verification.is_empty());
    let mut limited = draft.clone();
    limited.attempt_limit = Some(1);
    let limited = Rehearsal::prepare(limited, &c, &p, capacity.clone()).unwrap();
    let projected = limited.project(Trial {
        failed: Some(0),
        ..Default::default()
    });
    assert_eq!(projected.groups, [vec![0]]);
    assert!(
        projected
            .holds
            .iter()
            .any(|(i, why)| *i == 2 && why.contains("Attempt limit"))
    );
    assert_eq!(
        limited
            .project(Trial {
                unavailable: Some(0),
                ..Default::default()
            })
            .groups,
        [vec![2]]
    );
    assert_eq!(plan.project(Trial::default()).groups, initial.groups);
    assert_eq!(plan.draft(), &draft);
    draft.criteria[0].verifier = None;
    let missing = Rehearsal::prepare(draft, &c, &p, capacity.clone())
        .unwrap()
        .project(Trial::default());
    let mut no_source = plan.draft().clone();
    no_source.criteria[0].owner = None;
    let stalled = Rehearsal::prepare(no_source, &c, &p, capacity.clone())
        .unwrap()
        .project(Trial::default());
    assert_eq!(
        stalled.holds.iter().map(|h| h.0).collect::<Vec<_>>(),
        [1, 3]
    );
    assert_eq!(stalled.groups, [vec![0, 2]]);
    assert!(
        missing
            .issues
            .iter()
            .any(|s| s.contains("no independent verifier"))
    );
    assert!(state.tasks.is_empty() && state.workers.is_empty());
    assert_eq!(state.capacity(p.id).unwrap(), capacity);
    assert_eq!(state.revision, 0);
}

#[test]
fn module_choices_are_scoped_to_discovered_manifests_and_the_reviewed_plan() {
    use mandoor::evidence::Technology::{Flutter, Go};
    use mandoor::workflow::{ModuleChoice, ModuleSelection};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("coordinator");
    sample(&root);
    fs::write(root.join("example.yaml"), format!("{PLAN}
variants:
  - requires: [flutter, go]
    items:
      - {{id: client, role: analyst, module: flutter, instructions: Client, policy: never}}
      - {{id: service, role: reviewer, module: go, instructions: Server, policy: never, needs: [client]}}
    results:
      - {{text: CSV, check: Match IDs, owner: client, verifier: service}}
")).unwrap();
    let c = Coordinator::load(&root).unwrap();
    let project = Project {
        id: 1,
        root: tmp.path().canonicalize().unwrap(),
        name: "Lab".into(),
        agent: Some(MOCK.into()),
        ..Default::default()
    };
    let create = |dir: &str, file: &str, text: &str| {
        let path = project.root.join(dir);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join(file), text).unwrap();
    };
    for folder in [".", "admin", "app two", "ignored", "build"] {
        create(
            folder,
            "pubspec.yaml",
            "dependencies:\n  flutter: {sdk: flutter}\n",
        );
    }
    create(".", ".gitignore", "ignored/\n");
    create("dart", "pubspec.yaml", "dependencies: {}");
    for folder in ["api", "services/export"] {
        create(folder, "go.mod", "module orders.test/api\n");
    }
    let run = |selection: &ModuleSelection| {
        c.simulate_with_modules(&project, "Research", None, selection)
    };
    let mut selection = ModuleSelection::new();
    let choices = |selection: &ModuleSelection| {
        run(selection)
            .err()
            .unwrap()
            .downcast::<ModuleChoice>()
            .unwrap()
    };
    let choices1 = choices(&selection);
    assert_eq!(choices1.technology, Flutter);
    assert_eq!(
        choices1.directories,
        [Path::new("."), Path::new("admin"), Path::new("app two")]
    );
    selection.insert(Flutter, "app two".into());
    assert_eq!(choices(&selection).technology, Go);
    selection.insert(Go, "services/export".into());
    let draft = run(&selection).unwrap().draft;
    assert_eq!(draft.work[0].scope, ["app two"]);
    assert_eq!(draft.work[1].scope, ["services/export"]);
    let mut engine = Engine::default();
    engine.state.projects.insert(project.id, project.clone());
    create("admin", "pubspec.yaml", "changed");
    assert!(engine.preview(&c, &draft).is_ok());
    create("app two", "pubspec.yaml", "changed");
    assert!(
        engine
            .preview(&c, &draft)
            .unwrap_err()
            .to_string()
            .contains("Module evidence changed")
    );
    for invalid in [
        "", "ignored", "build", "dart", "admin", "../admin", "api/..", "/",
    ] {
        selection.insert(Flutter, invalid.into());
        assert!(run(&selection).is_err(), "unexpected folder {invalid}");
    }
    selection.insert(Flutter, ".".into());
    assert!(run(&selection).unwrap().draft.work[0].scope.is_empty());
}

#[test]
fn four_manifest_types_share_one_workflow_without_running_scripts() {
    use mandoor::evidence::Technology::{Node, Rust};
    use mandoor::workflow::{ModuleChoice, ModuleSelection};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("coordinator");
    sample(&root);
    let plain = PLAN.replace(", skills: [skill]", "");
    fs::write(root.join("example.yaml"),format!("{plain}
variants:
  - requires: [flutter, go, rust, node]
    items:
      - {{id: parser, role: analyst, module: rust, instructions: Parse, policy: never, skills: [skill]}}
      - {{id: web, role: reviewer, module: node, instructions: Check, policy: never, needs: [parser], skills: [skill]}}
    results:
      - {{text: Report, check: Compare, owner: parser, verifier: web}}
")).unwrap();
    fs::write(root.join("skill.yaml"),"applies: Research\ninstructions: Compare alternatives\nevidence: Sources\npackages: [typescript]").unwrap();
    let c = Coordinator::load(&root).unwrap();
    let project = Project {
        id: 1,
        root: tmp.path().canonicalize().unwrap(),
        name: "Example".into(),
        agent: Some(MOCK.into()),
        ..Default::default()
    };
    let create = |file: &str, body: &str| {
        let file = project.root.join(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, body).unwrap();
    };
    create("pubspec.yaml", "dependencies: {flutter: {sdk: flutter}}");
    create("go.mod", "module test.example/export");
    create("Cargo.toml", "[workspace]\nmembers=['api']");
    create("api/Cargo.toml", "[package]\nname='api'");
    create("node_modules/lib/package.json", r#"{"name":"lib"}"#);
    create("build/package.json", r#"{"name":"build"}"#);
    create(
        "site/package.json",
        r#"{"name":"web","devDependencies":{"typescript":"^5"},"scripts":{"preinstall":"touch ran"}}"#,
    );
    create("ui/package.json", r#"{"name":"another"}"#);
    let mut selection = ModuleSelection::new();
    let run = |s: &ModuleSelection| c.simulate_with_modules(&project, "Research", None, s);
    let choice = run(&selection)
        .err()
        .unwrap()
        .downcast::<ModuleChoice>()
        .unwrap();
    assert_eq!(choice.technology, Node);
    assert!(choice.to_string().contains("--node"));
    assert_eq!(choice.directories, [Path::new("site"), Path::new("ui")]);
    selection.insert(Node, "site".into());
    selection.insert(Rust, "api".into());
    let draft = run(&selection).unwrap().draft;
    assert_eq!(draft.work[0].scope, ["api"]);
    assert_eq!(draft.work[1].scope, ["site"]);
    assert!(
        !draft.work[0]
            .assignment
            .instructions
            .contains("Compare alternatives")
    );
    assert!(
        draft.work[1]
            .assignment
            .instructions
            .contains("Compare alternatives")
    );
    assert!(!draft.work[1].assignment.instructions.contains("touch ran"));
    let mut engine = Engine::default();
    engine.state.projects.insert(project.id, project.clone());
    engine.preview(&c, &draft).unwrap();
    create("site/package.json", r#"{"name":"web"}"#);
    assert!(engine.preview(&c, &draft).is_err());
    let fresh = run(&selection).unwrap().draft;
    create("api/Cargo.toml", "[workspace]");
    assert!(engine.preview(&c, &fresh).is_err());
    assert!(run(&selection).is_err());
    assert!(!project.root.join("site/ran").exists());
}

#[test]
fn a_failed_selection_preserves_the_last_valid_coordinator() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = mandoor::paths::Paths(tmp.path().join("state"));
    fs::create_dir_all(&paths.0).unwrap();
    let old = tmp.path().join("old");
    sample(&old);
    fs::write(
        old.join("coordinator.yaml"),
        CONFIG.split("resources:").next().unwrap(),
    )
    .unwrap();
    let previous = Coordinator::select(&paths, &old).unwrap();
    assert_eq!(previous.catalog.presets().count(), 0);
    let root = tmp.path().join("candidate");
    sample(&root);
    let select = || Coordinator::select(&paths, &root);
    for (before, after, reason) in [
        ("schema_version: 1", "schema_version: 17", "version"),
        ("role: analyst", "role: unknown", "unknown"),
        ("policy: never", "policy: missing", "missing"),
        ("skills: [skill]", "skills: [other]", "other"),
        ("skills: [skill]", "skills: [skill, skill]", "repeats"),
        ("template: brief", "template: empty", "empty"),
        ("checklist: verify", "checklist: removed", "removed"),
        ("needs: [compare]", "needs: [verify]", "circle"),
        ("needs: [compare]", "needs: [absent]", "absent"),
        ("verifier: verify", "verifier: compare", "own author"),
        ("owner: compare", "owner: nobody", "nobody"),
    ] {
        fs::write(root.join("example.yaml"), PLAN.replace(before, after)).unwrap();
        let error = format!("{:#}", select().unwrap_err());
        assert!(
            error.contains("example.yaml") && error.contains(reason),
            "{error}"
        );
    }
    fs::write(root.join("example.yaml"), PLAN).unwrap();
    for (before, after, reason) in [
        (
            "[skill.yaml]",
            "[skill.yaml, skill.yaml]",
            "Duplicate skill",
        ),
        ("[skill.yaml]", "[../skill.yaml]", "../skill.yaml"),
        (
            "resources:",
            "specializations:\n  analyst: {parent: unknown}\nresources:",
            "analyst",
        ),
    ] {
        fs::write(root.join("coordinator.yaml"), CONFIG.replace(before, after)).unwrap();
        assert!(format!("{:#}", select().unwrap_err()).contains(reason));
    }
    assert_eq!(Coordinator::selected(&paths).unwrap(), Some(previous));
    fs::write(root.join("coordinator.yaml"), CONFIG).unwrap();
    assert_eq!(select().unwrap().catalog.skill_count(), 1);
}

#[test]
fn changed_skills_require_a_new_plan_and_running_workers_keep_their_context() {
    let (_dir, paths, _runtime, root, id) = setup();
    let folder = root.join("example rules");
    sample(&folder);
    let c = Coordinator::load(&folder).unwrap();
    let mut project = ask(&paths, Action::Get).view.unwrap().state.projects[&id].clone();
    project.defaults.clear();
    ask(&paths, Action::Save(project.clone()));
    ask(&paths, Action::Select(folder.clone()));
    let job = c
        .simulate(&project, "Research a small decision", None)
        .unwrap()
        .draft;
    // A changed contract referenced in the brief invalidates the preview
    // for all consumers, even when the dependency graph has not changed.
    let contract = root.join("contract.yaml");
    fs::write(&contract, "status: accepted").unwrap();
    let mut bound = job.clone();
    for item in &mut bound.work {
        item.assignment.references.push("contract.yaml".into());
        item.assignment.references.push("./contract.yaml".into());
    }
    let reviewed = ask(&paths, Action::Preview(bound.clone()));
    let reports = reviewed
        .checks
        .iter()
        .filter_map(|check| check.context.as_ref())
        .collect::<Vec<_>>();
    assert_eq!(reports.len(), 2);
    assert_eq!(reports[0].skills, ["skill · skill.yaml"]);
    assert!(reports[1].skills.is_empty());
    for (i, trace) in reports.iter().enumerate() {
        assert_eq!(trace.item, i);
        assert_eq!(trace.sources.iter().filter(|s| s.bytes == 0).count(), 1);
        assert_eq!(
            reviewed.preview.as_ref().unwrap()[i]
                .context
                .matches("status: accepted")
                .count(),
            1
        );
        assert_eq!(
            trace.sources.iter().map(|s| s.bytes).sum::<usize>(),
            reviewed.preview.as_ref().unwrap()[i].context.len()
        );
        assert_eq!(trace.sources[0].label, "Coordinator / agent.md");
        assert!(
            trace.sources[1].label.contains("worker/")
                || trace.sources[1].label.contains("worker\\")
        );
        assert!(
            trace
                .sources
                .iter()
                .any(|s| s.label == "Assignment / contract.yaml")
        );
    }
    let reviewed = reviewed.review_id.unwrap();
    fs::write(&contract, "status: accepted_with_warnings").unwrap();
    let rejected = runtime::send(&paths, &Action::LaunchReviewed(reviewed)).unwrap();
    assert!(rejected.error.unwrap().contains("reference files changed"));
    assert!(
        ask(&paths, Action::Get)
            .view
            .unwrap()
            .state
            .tasks
            .is_empty()
    );
    let mut edited = job.clone();
    edited.work[0].assignment.instructions = edited.work[0]
        .assignment
        .instructions
        .replace("Compare alternatives", "Review options");
    let edited = ask(&paths, Action::Preview(edited));
    assert!(
        edited
            .checks
            .iter()
            .filter_map(|c| c.context.as_ref())
            .all(|t| t.skills.is_empty())
    );
    let first = ask(&paths, Action::Preview(job.clone())).review_id.unwrap();
    let change = |word: &str| {
        fs::write(
            folder.join("skill.yaml"),
            format!("applies: Research\ninstructions: {word}\nevidence: Sources"),
        )
        .unwrap()
    };
    change("UpdatedSkill");
    assert!(
        runtime::send(&paths, &Action::LaunchReviewed(first))
            .unwrap()
            .error
            .is_some()
    );
    ask(&paths, Action::Reload);
    let old = runtime::send(&paths, &Action::Preview(job)).unwrap();
    assert!(old.error.unwrap().contains("Workflow resources changed"));
    let c = Coordinator::load(&folder).unwrap();
    let job = c.simulate(&project, "Compare choices", None).unwrap().draft;
    let review = ask(&paths, Action::Preview(job)).review_id.unwrap();
    let task = ask(&paths, Action::LaunchReviewed(review)).saved.unwrap();
    change("LaterSkill");
    ask(&paths, Action::Reload);
    let state = ask(&paths, Action::Get).view.unwrap().state;
    let worker = &state.workers[&state.tasks[&task].workers[0]];
    assert_eq!(worker.config.context.matches("UpdatedSkill").count(), 1);
    assert!(!worker.config.context.contains("LaterSkill"));

    // Ended work is measured under the preset it started from.
    assert_eq!(state.tasks[&task].workflow.as_deref(), Some("example"));
    let start = Instant::now();
    loop {
        let state = ask(&paths, Action::Get).view.unwrap().state;
        if state.matches(&state.tasks[&task], Status::Completed) {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(60));
        thread::sleep(Duration::from_millis(90));
    }
    let found = ask(&paths, Action::Performance(Some(id))).performance;
    assert_eq!(found.len(), 2);
    for (setup, record) in &found {
        assert_eq!(setup.workflow.as_deref(), Some("example"));
        assert_eq!((record.tasks, record.attempts), (1, 1));
    }
}

#[test]
fn catalog_cannot_follow_an_external_file_or_recommend_an_unavailable_role() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("coordinator");
    sample(&root);
    let c = Coordinator::load(&root).unwrap();
    let mut p = Project {
        root: tmp.path().canonicalize().unwrap(),
        name: "Example".into(),
        agent: Some(MOCK.into()),
        ..Default::default()
    };
    assert!(c.catalog.recommend("presearching").is_none());
    assert_eq!(c.catalog.recommend("Research.").unwrap().0, "example");
    assert!(c.simulate(&p, "Manual plan", None).is_err());
    assert!(c.simulate(&p, "Manual plan", Some("example")).is_ok());
    p.overrides.entry("reviewer".into()).or_default().disabled = true;
    let refusal = c.simulate(&p, "Research", None).err().unwrap();
    assert!(format!("{refusal:#}").contains("is off in"));
    #[cfg(unix)]
    {
        let external = tmp.path().join("private");
        fs::write(&external, "PRIVATE CONTENT").unwrap();
        std::os::unix::fs::symlink(external, root.join("outside.md")).unwrap();
        fs::write(
            root.join("coordinator.yaml"),
            CONFIG.replace("brief.md", "outside.md"),
        )
        .unwrap();
        let error = format!("{:#}", Coordinator::load(&root).unwrap_err());
        assert!(error.contains("outside.md") && !error.contains("PRIVATE CONTENT"));
    }
}

#[test]
fn exclusive_resource_names_in_a_yaml_preset_are_validated_and_previewed() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("coordinator");
    sample(&root);
    let file = root.join("example.yaml");
    let yaml = PLAN.replace(
        "skills: [skill]",
        "skills: [skill], exclusive: [emulator-1, port-8080]",
    );
    fs::write(&file, &yaml).unwrap();
    let c = Coordinator::load(&root).unwrap();
    let p = Project {
        id: 1,
        name: "Devices".into(),
        root: tmp.path().canonicalize().unwrap(),
        agent: Some(MOCK.into()),
        ..Default::default()
    };
    let simulated = c.simulate(&p, "Research alternatives", None).unwrap();
    assert_eq!(
        simulated.draft.work[0].assignment.exclusive,
        ["emulator-1", "port-8080"]
    );
    assert!(
        simulated
            .summary
            .contains("Exclusive use · emulator-1, port-8080")
    );
    for invalid in ["emulator-1", "../port", "Port 1", "''"] {
        fs::write(&file, yaml.replace("port-8080", invalid)).unwrap();
        assert!(Coordinator::load(&root).is_err(), "{invalid}");
    }
}

#[test]
fn planned_inputs_in_a_yaml_preset_need_an_earlier_writer() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("coordinator");
    sample(&root);
    let file = root.join("example.yaml");
    let yaml = PLAN.replace(
        "needs: [compare]",
        "needs: [compare], planned: [docs/options.md]",
    );
    fs::write(&file, &yaml).unwrap();
    let refused = |root: &Path| format!("{:#}", Coordinator::load(root).unwrap_err());
    let found = refused(&root);
    assert!(found.contains("no earlier item may write"), "{found}");
    fs::write(root.join("open.yaml"), "writes: allow").unwrap();
    let config = CONFIG.replace("[never.yaml]", "[never.yaml, open.yaml]");
    assert_ne!(config, CONFIG);
    fs::write(root.join("coordinator.yaml"), config).unwrap();
    let open = yaml.replacen("policy: never", "policy: open", 1);
    fs::write(&file, &open).unwrap();
    let c = Coordinator::load(&root).unwrap();
    let p = Project {
        id: 1,
        name: "Options".into(),
        root: tmp.path().canonicalize().unwrap(),
        agent: Some(MOCK.into()),
        ..Default::default()
    };
    let simulated = c.simulate(&p, "Research alternatives", None).unwrap();
    assert_eq!(
        simulated.draft.work[1].assignment.planned,
        ["docs/options.md"]
    );
    assert!(
        simulated
            .summary
            .contains("Planned inputs · docs/options.md")
    );
    fs::write(&file, open.replace("docs/options.md", "../options.md")).unwrap();
    assert!(Coordinator::load(&root).is_err());
}

#[test]
fn saved_plan_survives_changed_manifest_and_lost_launch_reply_exactly_once() {
    use mandoor::platform::UnixStream;
    use std::io::Write;
    let (_dir, paths, process, root, project) = setup();
    let checkout = root.join("private-coordinator");
    sample(&checkout);
    fs::write(checkout.join("example.yaml"),format!("{PLAN}
variants:
  - requires: [flutter, go]
    items:
      - {{id: client, role: analyst, module: flutter, instructions: Client, policy: never, exclusive: [emulator]}}
      - {{id: service, role: reviewer, module: go, instructions: Server, policy: never, needs: [client]}}
    results:
      - {{text: CSV, check: Match IDs, owner: client, verifier: service}}
")).unwrap();
    let service = root.join("api");
    fs::create_dir(&service).unwrap();
    let manifest = service.join("go.mod");
    fs::write(&manifest, "module example.test/api\n").unwrap();
    fs::write(
        root.join("pubspec.yaml"),
        "dependencies:\n  flutter: {sdk: flutter}\n",
    )
    .unwrap();
    let c = Coordinator::load(&checkout).unwrap();
    ask(&paths, Action::Select(checkout));
    let state = || ask(&paths, Action::Get).view.unwrap().state;
    let p = state().projects[&project].clone();
    let question = "All orders or only this page?";
    let brief = format!("Research CSV export\n{question}");
    let prepare = || c.simulate(&p, &brief, None).unwrap().draft;
    let mut original = prepare();
    original.required = vec![question.into()];
    original.work[0]
        .assignment
        .instructions
        .push_str("\nManual decision");
    original.attempt_limit = Some(1);
    let save = |d| ask(&paths, Action::SaveDraft(d)).saved.unwrap();
    let open = |version| {
        ask(&paths, Action::OpenDraft { project, version })
            .opened
            .unwrap()
    };
    let preview = |d| runtime::send(&paths, &Action::Preview(d)).unwrap();
    let first = save(original.clone());
    original.saved_version = Some(first);
    let saved = open(first);
    assert_eq!(saved.draft, original);
    assert!(saved.warnings.is_empty(), "{:?}", saved.warnings);
    assert!(preview(saved.draft).error.unwrap().contains(question));
    assert!(state().tasks.is_empty());
    assert!(
        runtime::send(
            &paths,
            &Action::OpenDraft {
                project: project + 100,
                version: first
            }
        )
        .unwrap()
        .error
        .is_some()
    );
    drop(process);
    fs::write(&manifest, "module example.test/changed\n").unwrap();
    let process = common::start(&paths);
    let old = open(first);
    assert_eq!(old.draft, original);
    assert!(
        old.warnings
            .iter()
            .any(|s| s.contains("Module evidence changed"))
    );
    assert!(preview(old.draft).review_id.is_none());
    let mut changed = prepare();
    changed.description = mandoor::interview::answer(&brief, question, "All orders");
    changed.work[0]
        .assignment
        .instructions
        .push_str("\nManual decision");
    changed.saved_version = Some(first);
    assert!(preview(changed.clone()).review_id.is_none());
    let second = save(changed.clone());
    assert_ne!(first, second);
    changed.saved_version = Some(second);
    assert_eq!(open(first).draft, original);
    assert_eq!(open(second).draft, changed);
    assert!(
        runtime::send(&paths, &Action::Launch(changed.clone()))
            .unwrap()
            .error
            .is_some()
    );
    let review = preview(changed.clone());
    assert!(review.error.is_none(), "{:?}", review.error);
    let launch = Action::LaunchReviewed(review.review_id.unwrap());
    let mut stream = UnixStream::connect(paths.socket()).unwrap();
    stream.write_all(&runtime::frame(&launch).unwrap()).unwrap();
    stream.shutdown(std::net::Shutdown::Write).unwrap();
    let since = Instant::now();
    let task = loop {
        if let Some(task) = state().launched_draft(second) {
            break task;
        }
        assert!(since.elapsed() < Duration::from_secs(10));
        thread::sleep(Duration::from_millis(40));
    };
    drop(stream);
    drop(process);
    let _again = common::start(&paths);
    let recovered = state();
    assert_eq!(recovered.launched_draft(second), Some(task));
    assert_eq!(recovered.tasks[&task].workers.len(), 2);
    assert_eq!(recovered.tasks[&task].attempts, 1);
    assert!(runtime::send(&paths, &launch).unwrap().error.is_some());
    assert!(preview(changed.clone()).review_id.is_none());
    let third = save(changed);
    assert!(preview(open(third).draft).review_id.is_some());
    assert_eq!(state().tasks.len(), 1);
    assert!(state().launched_draft(third).is_none());
    let file = paths.0.join(format!("drafts/{project}/{third}.yaml"));
    let yaml = fs::read_to_string(&file).unwrap();
    assert!(yaml.contains("Manual decision") && !yaml.contains("review_id"));
    fs::write(&file, "schema_version: 1\n").unwrap();
    assert!(
        runtime::send(
            &paths,
            &Action::OpenDraft {
                project,
                version: third
            }
        )
        .unwrap()
        .error
        .unwrap()
        .contains("changed on disk")
    );
}
