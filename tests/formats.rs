//! The window, the runtime and the saved journal can come from different
//! builds. These checks make a change of their formats a deliberate step.
use mandoor::{
    engine::*,
    journal::JOURNAL,
    paths::Paths,
    runtime::{Action, PROTOCOL},
};
use serde::de::DeserializeOwned;
use std::{collections::BTreeMap, fs};

/// serde names every variant when it meets an unknown one.
fn variants<T: DeserializeOwned>() -> String {
    let err = serde_json::from_str::<T>("\"?\"")
        .err()
        .unwrap()
        .to_string();
    let (_, names) = err.split_once("expected one of ").unwrap();
    let names = names.split(" at line").next().unwrap();
    names.replace('`', "").replace(", ", "\n")
}

/// This sees added, removed and renamed kinds. It cannot see a changed field,
/// so raise the version by hand for a field that an older build misreads.
#[test]
fn a_changed_format_needs_a_new_version() {
    let found = format!(
        "protocol {PROTOCOL}\n{}\n\njournal {JOURNAL}\n{}\n",
        variants::<Action>(),
        variants::<Change>()
    );
    let path = "tests/fixtures/formats.txt";
    let saved = fs::read_to_string(path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        found == saved,
        "Commands or saved events changed. Raise PROTOCOL or JOURNAL, keep a sample journal of the last version in tests/fixtures/journals, then save this as {path}:\n{found}"
    );
}

fn open(name: &str) -> (tempfile::TempDir, Paths) {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths(dir.path().join("data"));
    paths.prepare().unwrap();
    let sample = fs::read(format!("tests/fixtures/journals/{name}.json")).unwrap();
    fs::write(paths.state(), sample).unwrap();
    (dir, paths)
}
fn version(paths: &Paths) -> u64 {
    let file: serde_json::Value =
        serde_json::from_slice(&fs::read(paths.state()).unwrap()).unwrap();
    file["schema_version"].as_u64().unwrap()
}

/// Written by real runtimes of earlier commits: the first release of the
/// coordinator, and the last ones before journal versions 3 through 9.
#[test]
fn journals_of_earlier_builds_open_and_upgrade_on_the_next_save() {
    use Status::*;
    for (name, revision, expected) in [
        (
            "v2-first",
            48,
            BTreeMap::from([("Completed", 6), ("Cancelled", 2), ("Failed", 1)]),
        ),
        (
            "v2-steering",
            89,
            BTreeMap::from([
                ("Completed", 8),
                ("Cancelled", 5),
                ("Failed", 1),
                ("WaitingInput", 1),
            ]),
        ),
        (
            "v3",
            89,
            BTreeMap::from([
                ("Completed", 8),
                ("Cancelled", 5),
                ("Failed", 1),
                ("WaitingInput", 1),
            ]),
        ),
        (
            "v4",
            90,
            BTreeMap::from([
                ("Completed", 8),
                ("Cancelled", 5),
                ("Failed", 1),
                ("WaitingInput", 1),
            ]),
        ),
        (
            "v5",
            91,
            BTreeMap::from([
                ("Completed", 8),
                ("Cancelled", 5),
                ("Failed", 1),
                ("WaitingInput", 1),
            ]),
        ),
        (
            "v6",
            92,
            BTreeMap::from([
                ("Completed", 8),
                ("Cancelled", 5),
                ("Failed", 1),
                ("WaitingInput", 1),
            ]),
        ),
        (
            "v7",
            93,
            BTreeMap::from([
                ("Completed", 8),
                ("Cancelled", 5),
                ("Failed", 1),
                ("WaitingInput", 1),
            ]),
        ),
        (
            "v8",
            94,
            BTreeMap::from([
                ("Completed", 8),
                ("Cancelled", 5),
                ("Failed", 1),
                ("WaitingInput", 1),
            ]),
        ),
    ] {
        let (_dir, paths) = open(name);
        let before = fs::read(paths.state()).unwrap();
        let mut engine = Engine::load(&paths).unwrap();
        assert_eq!(engine.state.revision, revision, "{name}");
        let mut found = BTreeMap::new();
        for w in engine.state.workers.values() {
            let status = match w.status() {
                Completed => "Completed",
                Cancelled => "Cancelled",
                Failed => "Failed",
                WaitingInput => "WaitingInput",
                other => panic!("{name}: {other:?}"),
            };
            *found.entry(status).or_default() += 1;
        }
        assert_eq!(found, expected, "{name}");
        assert!(
            engine.state.tasks.values().any(|t| {
                t.decision.as_ref().is_some_and(|d| d.approved) && t.combined.is_some()
            })
        );
        for task in engine.state.tasks.keys() {
            mandoor::timeline::build(&engine.journal.events, *task);
        }
        // Reading alone must leave the file to the build that wrote it.
        assert_eq!(fs::read(paths.state()).unwrap(), before);
        assert!(version(&paths) < u64::from(JOURNAL));

        let project = engine.state.projects.values().next().unwrap().clone();
        engine
            .commit(&paths, |e| {
                e.record(
                    1,
                    Change::Project(mandoor::config::Project {
                        name: "Renamed".into(),
                        ..project
                    }),
                )
            })
            .unwrap();
        assert_eq!(version(&paths), u64::from(JOURNAL));
        let again = Engine::load(&paths).unwrap();
        assert_eq!(
            serde_json::to_value(&again.state).unwrap(),
            serde_json::to_value(&engine.state).unwrap()
        );
    }
}

#[test]
fn a_journal_of_a_newer_build_is_named_and_left_alone() {
    let (_dir, paths) = open("v2-first");
    for data in [
        r#"{"schema_version":99,"build":"9.0.0","revision":1,"crc32":1,"events":[{"new":1}]}"#,
        r#"{"schema_version":99,"build":"9.0.0","segments":["a.json"]}"#,
    ] {
        fs::write(paths.state(), data).unwrap();
        let err = format!("{:#}", Engine::recover(&paths, 1).err().unwrap());
        assert!(err.contains("newer Mandoor (9.0.0)"), "{err}");
        assert!(!err.contains("Recovery stopped"), "{err}");
        assert_eq!(fs::read_to_string(paths.state()).unwrap(), data);
    }
}
