use mandoor::{config::Coordinator, paths::Paths};
use serde_json::json;
use std::{fs, path::PathBuf};

const MANIFEST: &str = "\
schema_version: 1
name: 'Lab #1' # coordinator name
instructions: agent.md
rules:
  - second.md
  - first.md
workers_dir: roles
agents:
  - id: local-coding
    name: Local coding
    adapter: codex
    model: '1.0'
    models: ['1.0', '0.9', 'beta']
";

fn setup() -> (tempfile::TempDir, Paths, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths(dir.path().join("data"));
    paths.prepare().unwrap();
    let root = dir.path().canonicalize().unwrap().join("Team #1");
    fs::create_dir_all(root.join("roles")).unwrap();
    fs::write(root.join("roles/qa.md"), "# QA\nShared review").unwrap();
    for name in ["first.md", "second.md", "agent.md"] {
        fs::write(root.join(name), name).unwrap();
    }
    (dir, paths, root)
}

#[test]
fn yaml_selection_preserves_order_profiles_and_comments_on_revalidation() {
    let (_dir, paths, root) = setup();
    fs::write(root.join("coordinator.yaml"), MANIFEST).unwrap();
    let selected = Coordinator::select(&paths, &root).unwrap();
    assert_eq!(selected.name, "Lab #1");
    assert_eq!(
        selected.agents["local-coding"].models,
        ["1.0", "0.9", "beta"]
    );
    assert_eq!(
        selected.agents["local-coding"].model.as_deref(),
        Some("1.0")
    );
    assert!(selected.shared.find("second.md").unwrap() < selected.shared.find("first.md").unwrap());
    assert_eq!(selected.roles["qa"].name, "QA");
    let saved = fs::read_to_string(paths.settings()).unwrap();
    assert!(saved.contains("schema_version: 1"));
    let annotated = format!("# My local settings\n{saved}");
    fs::write(paths.settings(), &annotated).unwrap();
    assert_eq!(Coordinator::selected(&paths).unwrap(), Some(selected));
    Coordinator::select(&paths, &root).unwrap();
    assert_eq!(fs::read_to_string(paths.settings()).unwrap(), annotated);
}

#[test]
fn legacy_selection_migrates_on_save_without_editing_the_shared_checkout() {
    let (_dir, paths, root) = setup();
    let old = paths.0.join("settings.json");
    let settings = json!({
        "schema_version": 1,
        "coordinator": {"source":"local","path":root,"label":"team #1"},
        "custom": {"enabled":true,"models":["1.0","on"],"count":3}
    });
    let legacy = json!({
        "schema_version":1, "name":"Legacy", "instructions":"agent.md",
        "rules":[], "workers_dir":"roles", "agents":[]
    });
    fs::write(&old, settings.to_string()).unwrap();
    fs::write(root.join("coordinator.json"), legacy.to_string()).unwrap();
    assert_eq!(
        Coordinator::selected(&paths).unwrap().unwrap().name,
        "Legacy"
    );
    assert!(!paths.settings().exists());
    Coordinator::select(&paths, &root).unwrap();
    let yaml = fs::read_to_string(paths.settings()).unwrap();
    assert_eq!(
        serde_saphyr::from_str::<serde_json::Value>(&yaml).unwrap(),
        settings
    );
    assert_eq!(fs::read_to_string(&old).unwrap(), settings.to_string());
    assert!(!root.join("coordinator.yaml").exists());
    assert_eq!(
        fs::read_to_string(root.join("coordinator.json")).unwrap(),
        legacy.to_string()
    );
    fs::write(&old, "invalid legacy file").unwrap();
    assert_eq!(
        Coordinator::selected(&paths).unwrap().unwrap().name,
        "Legacy"
    );
}

#[test]
fn invalid_yaml_never_falls_back_or_overwrites_the_selection() {
    let (_dir, paths, root) = setup();
    fs::write(root.join("coordinator.yml"), MANIFEST).unwrap();
    Coordinator::select(&paths, &root).unwrap();
    fs::rename(paths.settings(), paths.0.join("settings.yml")).unwrap();
    assert_eq!(
        Coordinator::selected(&paths).unwrap().unwrap().name,
        "Lab #1"
    );
    let broken = "schema_version: 1\ncoordinator: [\n";
    fs::write(paths.settings(), broken).unwrap();
    assert!(
        Coordinator::selected(&paths)
            .unwrap_err()
            .to_string()
            .contains("settings.yaml")
    );
    assert!(Coordinator::select(&paths, &root).is_err());
    assert_eq!(fs::read_to_string(paths.settings()).unwrap(), broken);
    fs::write(root.parent().unwrap().join("outside.md"), "private").unwrap();
    for invalid in [
        format!("{MANIFEST}name: duplicate\n"),
        MANIFEST.replace("agent.md", "../outside.md"),
        MANIFEST.replace("'beta'", "'0.9'"),
        MANIFEST.replace("'beta'", "''"),
        MANIFEST.replace("'beta'", "' invalid '"),
        MANIFEST.replace("schema_version: 1", "schema_version: 2"),
    ] {
        fs::write(root.join("coordinator.yaml"), invalid).unwrap();
        assert!(Coordinator::load(&root).is_err());
    }
}
