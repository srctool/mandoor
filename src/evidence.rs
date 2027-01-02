//! Only read declared module manifests. No build tool or project code runs.
use ignore::gitignore::GitignoreBuilder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::{Component, Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Technology {
    Flutter,
    Go,
    Rust,
    Node,
}

impl Technology {
    pub const ALL: [Self; 4] = [Self::Flutter, Self::Go, Self::Rust, Self::Node];

    pub fn flag(self) -> &'static str {
        match self {
            Self::Flutter => "--flutter",
            Self::Go => "--go",
            Self::Rust => "--rust",
            Self::Node => "--node",
        }
    }

    pub fn manifest(self) -> &'static str {
        match self {
            Self::Flutter => "pubspec.yaml",
            Self::Go => "go.mod",
            Self::Rust => "Cargo.toml",
            Self::Node => "package.json",
        }
    }
}

/// The digest is local review evidence. Never forward the raw manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    pub technology: Technology,
    pub file: PathBuf,
    pub digest: String,
    pub packages: Vec<String>,
}

pub(crate) fn walk(root: &Path) -> ignore::Walk {
    ignore::WalkBuilder::new(root)
        .require_git(false)
        .parents(false)
        .git_global(false)
        .follow_links(false)
        .filter_entry(|entry| {
            !matches!(
                entry.file_name().to_str(),
                Some("node_modules" | "target" | "vendor" | "build")
            )
        })
        .build()
}

pub(crate) fn visible(root: &Path, relative: &Path) -> bool {
    fn check(root: &Path, relative: &Path) -> Option<()> {
        let mut base = root.to_owned();
        let mut parts = relative.components().peekable();
        while let Some(part) = parts.next() {
            let Component::Normal(name) = part else {
                return None;
            };
            let path = base.join(name);
            let info = path.symlink_metadata().ok()?;
            if info.is_symlink()
                || if parts.peek().is_some() {
                    !info.is_dir()
                } else {
                    !info.is_file()
                }
            {
                return None;
            }
            for name in [".gitignore", ".ignore"] {
                let rules = base.join(name);
                match rules.symlink_metadata() {
                    Ok(m) if m.is_file() && m.len() <= 512 * 1024 => {
                        let mut builder = GitignoreBuilder::new(&base);
                        if builder.add(&rules).is_some() {
                            return None;
                        }
                        let rules = builder.build().ok()?;
                        if rules.matched(root.join(relative), false).is_ignore()
                            || rules.matched(&path, info.is_dir()).is_ignore()
                        {
                            return None;
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    _ => return None,
                }
            }
            base = path;
        }
        (!relative.as_os_str().is_empty()).then_some(())
    }
    check(root, relative).is_some()
}

// Inspect top-level declarations only. A virtual Cargo workspace has no
// package of its own. Do not resolve workspaces, paths, URLs or scripts.
fn rust_packages(text: &str) -> Option<Vec<String>> {
    let manifest: toml::Table = toml::from_str(text).ok()?;
    let name = manifest.get("package")?.get("name")?.as_str()?;
    let valid = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
    };
    if !valid(name) {
        return None;
    }
    let mut packages = std::collections::BTreeSet::new();
    for field in ["dependencies", "dev-dependencies", "build-dependencies"] {
        let Some(group) = manifest.get(field) else {
            continue;
        };
        for (key, decl) in group.as_table()? {
            let package = match decl {
                toml::Value::String(v) if !v.trim().is_empty() => key,
                toml::Value::Table(spec) if !spec.is_empty() => match spec.get("package") {
                    Some(alias) => alias.as_str()?,
                    None => key,
                },
                _ => return None,
            };
            if !valid(package) {
                return None;
            }
            packages.insert(package.to_owned());
        }
    }
    Some(packages.into_iter().collect())
}

// A package.json does not establish the programming language or prove
// that any dependency is installed. Read only the declared package names.
fn node_packages(text: &str) -> Option<Vec<String>> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Package {
        name: String,
        #[serde(default)]
        dependencies: BTreeMap<String, String>,
        #[serde(default)]
        dev_dependencies: BTreeMap<String, String>,
        #[serde(default)]
        peer_dependencies: BTreeMap<String, String>,
        #[serde(default)]
        optional_dependencies: BTreeMap<String, String>,
    }
    fn valid(name: &str) -> bool {
        let part = |s: &str| {
            !s.is_empty()
                && !s.starts_with(['.', '_'])
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._~-".contains(&b))
        };
        if let Some(scoped) = name.strip_prefix('@') {
            scoped
                .split_once('/')
                .is_some_and(|(scope, local)| part(scope) && part(local))
        } else {
            part(name)
        }
    }
    let package: Package = serde_json::from_str(text).ok()?;
    if !valid(&package.name) {
        return None;
    }
    let mut packages = std::collections::BTreeSet::new();
    for (key, spec) in [
        package.dependencies,
        package.dev_dependencies,
        package.peer_dependencies,
        package.optional_dependencies,
    ]
    .into_iter()
    .flatten()
    {
        if !valid(&key) || spec.trim().is_empty() {
            return None;
        }
        packages.insert(key);
    }
    Some(packages.into_iter().collect())
}

pub(crate) fn inspect(root: &Path, dir: &Path, technology: Technology) -> Option<Module> {
    let file = dir.join(technology.manifest());
    if !visible(root, &file) {
        return None;
    }
    let text = crate::config::read_reference(root, &file).ok()?;
    parse(file, technology, &text)
}

pub(crate) fn parse(file: PathBuf, technology: Technology, text: &str) -> Option<Module> {
    let packages = match technology {
        Technology::Rust => rust_packages(text)?,
        Technology::Node => node_packages(text)?,
        Technology::Flutter => {
            #[derive(Deserialize)]
            struct Pubspec {
                dependencies: BTreeMap<String, serde_json::Value>,
            }
            let spec: Pubspec = serde_saphyr::from_str(text).ok()?;
            if spec.dependencies.get("flutter")?.get("sdk")?.as_str()? != "flutter" {
                return None;
            }
            spec.dependencies.into_keys().collect()
        }
        Technology::Go => {
            let mut modules = text.lines().filter_map(|line| {
                let mut parts = line.split("//").next()?.split_whitespace();
                (parts.next()? == "module").then_some(parts)
            });
            let mut declaration = modules.next()?;
            let name = declaration.next()?;
            if declaration.next().is_some()
                || modules.next().is_some()
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._~/-".contains(&b))
                || !name.starts_with(|c: char| c.is_ascii_alphanumeric())
            {
                return None;
            }
            vec![]
        }
    };
    Some(Module {
        technology,
        file,
        packages,
        digest: Sha256::digest(text)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::*, engine::Work, suggest::suggest};
    use std::fs;
    #[test]
    fn top_level_packages_are_declarations_and_never_commands() {
        assert_eq!(
            rust_packages(
                r#"
[package]
name = "reader"
[dependencies]
json = { package = "serde_json", version = "1" }
[dev-dependencies]
tempfile = { workspace = true }
[build-dependencies]
serde_json = "1"
"#
            )
            .unwrap(),
            ["serde_json", "tempfile"]
        );
        for invalid in [
            r#"[workspace]
members = ["core"]"#,
            r#"[package]
name = 2"#,
            "[broken",
            "[package]\nname='a b'",
            "[package]\nname='a'\n[dependencies]\ninvalid=false",
        ] {
            assert!(rust_packages(invalid).is_none(), "{invalid}");
        }
        assert_eq!(node_packages(r#"{"name":"@team/app","scripts":{"postinstall":"exit 1"},"dependencies":{"react":"19"},"devDependencies":{"typescript":"5"},"peerDependencies":{"react":"19"},"optionalDependencies":{"@team/icons":"*"}} "#).unwrap(),["@team/icons","react","typescript"]);
        for invalid in [
            "{}",
            r#"{"name":"../test"}"#,
            r#"{"name":"a","name":"b"}"#,
            r#"{"name":"ok","dependencies":{"react":false}}"#,
            r#"{"name":"ok","dependencies":null}"#,
        ] {
            assert!(node_packages(invalid).is_none(), "{invalid}");
        }
    }

    #[test]
    fn suggestions_need_local_manifest_evidence_in_the_owned_module() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let mut project = Project {
            root: root.clone(),
            ..Default::default()
        };
        let mut coordinator = Coordinator::default();
        for (key, parent, requires) in [
            ("builder", None, None),
            ("app", Some("builder"), Some(Technology::Flutter)),
            ("service", Some("builder"), Some(Technology::Go)),
        ] {
            coordinator.roles.insert(
                key.into(),
                Role {
                    name: key.into(),
                    special: Specialization {
                        parent: parent.map(Into::into),
                        requires,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        }
        let work = |dir: &str| Work {
            scope: vec![format!("{dir}/src")],
            assignment: Assignment {
                role: "builder".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        for name in ["app", "lib", "server", "ignored"] {
            fs::create_dir(root.join(name)).unwrap();
        }
        let yaml = "dependencies:\n  flutter: {sdk: flutter}\n  flutter_riverpod: ^2.0\n";
        fs::write(root.join("app/pubspec.yaml"), yaml).unwrap();
        fs::write(
            root.join("lib/pubspec.yaml"),
            "# flutter\ndependencies: {flutter: ^1.0}",
        )
        .unwrap();
        fs::write(
            root.join("server/go.mod"),
            "// module other\nmodule example.org/api\n",
        )
        .unwrap();
        fs::write(root.join(".gitignore"), "ignored/\n").unwrap();
        fs::write(root.join("ignored/pubspec.yaml"), yaml).unwrap();
        let jobs = ["app", "lib", "server", "ignored"].map(work);
        let found = suggest(&project, &coordinator, &jobs);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].work, found[0].role.as_str()), (0, "app"));
        assert_eq!((found[1].work, found[1].role.as_str()), (2, "service"));
        assert_eq!(found[1].evidence, Path::new("server/go.mod"));
        project.overrides.entry("app".into()).or_default().disabled = true;
        fs::write(
            root.join("server/go.mod"),
            "// module example.org/missing\n",
        )
        .unwrap();
        assert!(suggest(&project, &coordinator, &jobs).is_empty());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("app"), root.join("alias")).unwrap();
            assert!(inspect(&root, Path::new("alias"), Technology::Flutter).is_none());
        }
    }
}
