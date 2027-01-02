//! Local project discovery. No launch, project mutation or provider access.
use crate::{
    config::{self, Coordinator, Project},
    evidence::{self, Technology},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Finding {
    pub file: PathBuf,
    pub technology: Technology,
    digest: String,
}
impl Finding {
    pub fn directory(&self) -> &Path {
        self.file
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
    }
    /// Constant command text. Never interpolate a folder name or a project script.
    pub fn command(&self) -> Option<&'static str> {
        match self.technology {
            Technology::Flutter => Some("flutter test"),
            Technology::Go => Some("go test ./..."),
            Technology::Rust => Some("cargo test"),
            Technology::Node => None,
        }
    }
    pub fn roles(&self, p: &Project, c: &Coordinator) -> Vec<String> {
        p.enabled_roles(c)
            .into_iter()
            .filter(|id| {
                p.role(c, id)
                    .is_ok_and(|(role, _)| role.special.requires == Some(self.technology))
            })
            .collect()
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Change {
    Added,
    Modified,
    Missing,
}

#[derive(Debug, Default, Clone)]
pub struct Report {
    root: PathBuf,
    pub findings: Vec<Finding>,
    pub issues: Vec<String>,
    pub unconfirmed: Vec<PathBuf>,
    pub changes: BTreeMap<PathBuf, Change>,
    pub compared: bool,
}
impl Report {
    pub fn other_manifests(&self, selected: &Finding) -> Vec<&'static str> {
        self.findings
            .iter()
            .filter(|other| {
                other.directory() == selected.directory() && other.technology != selected.technology
            })
            .map(|f| f.technology.manifest())
            .collect()
    }
    pub fn complete(&self) -> bool {
        self.issues.is_empty()
    }

    /// Compare only with a complete scan of the same saved directory.
    /// A manifest that has become invisible is not evidence of deletion.
    pub fn scan(root: &Path, previous: Option<&Self>) -> Self {
        let mut result = Self {
            root: root.to_owned(),
            ..Self::default()
        };
        if !root.is_absolute()
            || root.canonicalize().as_deref().ok() != Some(root)
            || !root.is_dir()
        {
            result
                .issues
                .push("The saved project folder is unavailable or has moved.".into());
            return result;
        }
        let mut seen = BTreeSet::new();
        for (n, entry) in evidence::walk(root).enumerate() {
            if n >= 20_000 || seen.len() >= 256 || result.issues.len() >= 32 {
                result
                    .issues
                    .push("Scan limit reached. Choose a smaller project folder.".into());
                break;
            }
            let Ok(entry) = entry else {
                result
                    .issues
                    .push("A project path could not be read.".into());
                continue;
            };
            let Ok(file) = entry.path().strip_prefix(root) else {
                continue;
            };
            if entry.error().is_some() {
                result
                    .issues
                    .push(format!("Cannot read exclusions in {}", file.display()));
                continue;
            }
            let Some(technology) = Technology::ALL
                .into_iter()
                .find(|t| entry.file_name() == t.manifest())
            else {
                continue;
            };
            seen.insert(file.to_owned());
            if !evidence::visible(root, file) {
                result.issues.push(format!(
                    "Excluded, linked or inaccessible · {}",
                    file.display()
                ));
                continue;
            }
            let Ok(text) = config::read_reference(root, file) else {
                result
                    .issues
                    .push(format!("Unreadable or too large · {}", file.display()));
                continue;
            };
            if let Some(module) = evidence::parse(file.to_owned(), technology, &text) {
                result.findings.push(Finding {
                    file: module.file,
                    technology,
                    digest: module.digest,
                });
            } else if non_module(&text, technology) {
                result.unconfirmed.push(file.to_owned());
            } else {
                result.issues.push(format!(
                    "Cannot confirm a valid declaration in {}",
                    file.display()
                ));
            }
        }
        result.findings.sort_by(|a, b| a.file.cmp(&b.file));
        result.unconfirmed.sort();
        let Some(previous) = previous.filter(|r| r.root == root && r.complete()) else {
            return result;
        };
        for prior in &previous.findings {
            if !seen.contains(&prior.file) && !definitely_missing(root, &prior.file) {
                result.issues.push(format!(
                    "Previously visible, now excluded or inaccessible · {}",
                    prior.file.display()
                ));
            }
        }
        if !result.complete() {
            return result;
        }
        result.compared = true;
        let mut old: BTreeMap<_, _> = previous
            .findings
            .iter()
            .map(|f| (&f.file, &f.digest))
            .collect();
        for current in &result.findings {
            let change = match old.remove(&current.file) {
                Some(digest) if digest == &current.digest => continue,
                Some(_) => Change::Modified,
                None => Change::Added,
            };
            result.changes.insert(current.file.clone(), change);
        }
        for file in old.keys() {
            result.changes.insert((*file).clone(), Change::Missing);
        }
        result
    }
}

fn definitely_missing(root: &Path, file: &Path) -> bool {
    let mut path = root.to_owned();
    for part in file {
        path.push(part);
        match path.symlink_metadata() {
            Err(e) => return e.kind() == std::io::ErrorKind::NotFound,
            Ok(info) if info.is_symlink() => return false,
            Ok(_) => {}
        }
    }
    false
}

// A Dart package without the Flutter SDK, a virtual workspace and
// unnamed package metadata are common in a healthy monorepo.
fn non_module(text: &str, technology: Technology) -> bool {
    match technology {
        Technology::Flutter => serde_saphyr::from_str::<serde_json::Value>(text)
            .ok()
            .is_some_and(|v| {
                v.is_object()
                    && v.get("dependencies")
                        .is_none_or(|d| d.is_object() && d.get("flutter").is_none())
            }),
        Technology::Rust => toml::from_str::<toml::Table>(text).ok().is_some_and(|v| {
            v.get("workspace").is_some_and(toml::Value::is_table) && !v.contains_key("package")
        }),
        Technology::Node => serde_json::from_str::<serde_json::Value>(text)
            .ok()
            .is_some_and(|v| v.is_object() && v.get("name").is_none()),
        Technology::Go => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Role, Specialization};
    use std::fs;

    #[test]
    fn check_is_local_and_only_complete_results_can_be_compared() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let create = |file: &str, body: &str| {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, body).unwrap();
        };
        let flutter = "dependencies:\n  flutter: { sdk: flutter }\n";
        create("client/pubspec.yaml", flutter);
        create("api/go.mod", "module example.com/api");
        create("dart/pubspec.yaml", "name: plain");
        create("Cargo.toml", "[workspace]\nmembers=[]");
        create("target/other/go.mod", "module hidden");
        create("excluded/go.mod", "module private");
        create(".gitignore", "excluded/\n");
        create(
            "ui/package.json",
            r#"{"name":"app","scripts":{"test":"private-script"}}"#,
        );
        let base = Report::scan(&root, None);
        assert!(base.complete() && !base.compared);
        assert_eq!(base.findings.len(), 3);
        assert_eq!(base.unconfirmed.len(), 2);
        assert_eq!(base.findings[0].command(), Some("go test ./..."));
        assert_eq!(base.findings[0].directory(), Path::new("api"));
        assert_eq!(base.findings[1].command(), Some("flutter test"));
        assert_eq!(base.findings[2].command(), None);
        assert!(!format!("{base:?}").contains("private-script"));
        let mut c = Coordinator::default();
        let mut p = Project {
            root: root.clone(),
            defaults: vec!["baseline".into()],
            ..Default::default()
        };
        for id in ["enabled", "disabled"] {
            c.roles.insert(
                id.into(),
                Role {
                    special: Specialization {
                        requires: Some(Technology::Flutter),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        }
        p.overrides.entry("disabled".into()).or_default().disabled = true;
        assert_eq!(base.findings[1].roles(&p, &c), ["enabled"]);
        assert_eq!(p.defaults, ["baseline"]);
        assert!(base.findings[0].roles(&p, &c).is_empty());

        create(".gitignore", "excluded/\napi/\n");
        let excluded = Report::scan(&root, Some(&base));
        assert!(!excluded.complete() && !excluded.compared && excluded.changes.is_empty());
        assert!(excluded.issues.iter().any(|s| s.contains("excluded")));
        create(".gitignore", "excluded/\n");
        create("api/go.mod", "malformed");
        let invalid = Report::scan(&root, Some(&base));
        assert!(!invalid.complete() && invalid.changes.is_empty());
        fs::remove_file(root.join("api/go.mod")).unwrap();
        create("client/pubspec.yaml", &format!("name: changed\n{flutter}"));
        create("service/Cargo.toml", "[package]\nname='service'");
        let changed = Report::scan(&root, Some(&base));
        assert!(changed.compared && changed.complete());
        assert_eq!(changed.changes[Path::new("api/go.mod")], Change::Missing);
        assert_eq!(
            changed.changes[Path::new("client/pubspec.yaml")],
            Change::Modified
        );
        assert_eq!(
            changed.changes[Path::new("service/Cargo.toml")],
            Change::Added
        );
        assert!(!Report::scan(&root, Some(&invalid)).compared);
        assert!(!Report::scan(&root.join("client"), Some(&base)).compared);
        assert!(Report::scan(&root, Some(&changed)).changes.is_empty());
    }

    #[test]
    fn one_directory_can_have_two_different_checks() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::write(root.join("go.mod"), "module test.example").unwrap();
        fs::write(root.join("Cargo.toml"), "[package]\nname='parser'").unwrap();
        let report = Report::scan(&root, None);
        assert!(report.complete());
        assert_eq!(report.other_manifests(&report.findings[0]), ["go.mod"]);
        assert_eq!(report.other_manifests(&report.findings[1]), ["Cargo.toml"]);
        assert_eq!(report.findings[0].command(), Some("cargo test"));
        assert_eq!(report.findings[1].command(), Some("go test ./..."));
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_manifest_is_not_a_removed_module_or_an_external_input() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap().join("inside");
        fs::create_dir(&root).unwrap();
        let file = root.join("go.mod");
        fs::write(&file, "module example.com").unwrap();
        let prior = Report::scan(&root, None);
        let outside = tmp.path().join("private");
        fs::write(&outside, "module other").unwrap();
        fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink(outside, &file).unwrap();
        let linked = Report::scan(&root, Some(&prior));
        assert!(!linked.complete());
        assert!(linked.changes.is_empty() && linked.findings.is_empty());
    }
}
