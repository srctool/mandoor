//! Read-only coordinator data and project-specific configuration.
use crate::paths::{Paths, read_json, write_yaml};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

pub const SCHEMA: u32 = 1;
pub const DEFAULT_LIMIT: u16 = 4;
pub const GLOBAL_LIMIT: u16 = 12;
pub const MOCK: &str = "mock";
pub const CODEX: &str = "codex";
pub const IDLE_WARNING_SECONDS: u32 = 120;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    pub schema_version: u32,
    pub coordinator: Source,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_cli: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_warning_seconds: Option<std::num::NonZeroU32>,
    #[serde(flatten)]
    pub other: BTreeMap<String, serde_json::Value>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Source {
    pub source: String,
    pub path: PathBuf,
    /// Set only for `source: git`. The path is the validated local copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(flatten)]
    pub other: BTreeMap<String, serde_json::Value>,
}

// Select a file before parsing. An invalid YAML file must not activate stale JSON.
fn config_file(primary: &Path) -> Result<Option<PathBuf>> {
    for extension in ["yaml", "yml", "json"] {
        let file = primary.with_extension(extension);
        match file.symlink_metadata() {
            Ok(_) => return Ok(Some(file)),
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(err) => {
                return Err(err).with_context(|| format!("Cannot inspect {}", file.display()));
            }
        }
    }
    Ok(None)
}

fn read_config<T: DeserializeOwned>(path: &Path) -> Result<T> {
    ensure!(
        path.is_file(),
        "Expected a configuration file at {}",
        path.display()
    );
    if path.extension().is_some_and(|ext| ext == "json") {
        return read_json(path);
    }
    let input = fs::File::open(path).with_context(|| format!("Cannot open {}", path.display()))?;
    let options = serde_saphyr::options! {
        strict_booleans: true,
        with_snippet: false,
    };
    serde_saphyr::from_reader_with_options(input, options)
        .with_context(|| format!("Invalid YAML in {}", path.display()))
}

impl Settings {
    pub fn codex(paths: &Paths) -> Result<Option<PathBuf>> {
        Ok(Self::load(paths)?.and_then(|(_, s)| s.codex_cli))
    }
    pub fn configure_codex(paths: &Paths, cli: Option<PathBuf>) -> Result<()> {
        let (file, mut s) = Self::load(paths)?.context("Select a coordinator first")?;
        s.codex_cli = cli;
        let file = if file.extension().is_some_and(|e| e == "json") {
            paths.settings()
        } else {
            file
        };
        write_yaml(&file, &s)
    }
    pub(crate) fn load(paths: &Paths) -> Result<Option<(PathBuf, Self)>> {
        let Some(file) = config_file(&paths.settings())? else {
            return Ok(None);
        };
        let settings: Self = read_config(&file)?;
        check_version(settings.schema_version)?;
        Ok(Some((file, settings)))
    }
}

pub fn check_version(v: u32) -> Result<()> {
    ensure!(
        v == SCHEMA,
        "Unsupported schema version {v}. Use a v{SCHEMA} file or migrate it before continuing."
    );
    Ok(())
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 96
        && id
            .bytes()
            .all(|v| v.is_ascii_lowercase() || v.is_ascii_digit() || matches!(v, b'-' | b'_'))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub adapter: String,
    pub model: Option<String>,
}
#[derive(Debug, Deserialize)]
struct Manifest {
    schema_version: u32,
    name: String,
    instructions: PathBuf,
    rules: Vec<PathBuf>,
    workers_dir: PathBuf,
    agents: Vec<Profile>,
    #[serde(default)]
    policy: Restrictions,
}
#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Role {
    pub name: String,
    pub instructions: String,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Coordinator {
    pub root: PathBuf,
    pub name: String,
    pub shared: String,
    pub roles: BTreeMap<String, Role>,
    pub agents: BTreeMap<String, Profile>,
    #[serde(default)]
    pub policy: Restrictions,
}

fn inside(root: &Path, relative: &Path) -> Result<PathBuf> {
    ensure!(
        relative.is_relative() && !relative.as_os_str().is_empty(),
        "Expected a relative path: {}",
        relative.display()
    );
    let resolved = root
        .join(relative)
        .canonicalize()
        .with_context(|| format!("Missing {}", relative.display()))?;
    ensure!(
        resolved.starts_with(root),
        "Path escapes its root: {}",
        relative.display()
    );
    Ok(resolved)
}
pub fn read_reference(root: &Path, relative: &Path) -> Result<String> {
    let path = inside(root, relative)?;
    let info = path.metadata()?;
    ensure!(
        info.is_file() && info.len() <= 512 * 1024,
        "Expected a text file up to 512 KiB: {}",
        relative.display()
    );
    fs::read_to_string(path).with_context(|| format!("Cannot read {}", relative.display()))
}
impl Coordinator {
    pub fn selected(paths: &Paths) -> Result<Option<Self>> {
        let Some((_, settings)) = Settings::load(paths)? else {
            return Ok(None);
        };
        ensure!(
            matches!(
                (
                    settings.coordinator.source.as_str(),
                    &settings.coordinator.url
                ),
                ("local", None) | ("git", Some(_))
            ),
            "Choose a local folder or a Git coordinator"
        );
        Self::load(&settings.coordinator.path).map(Some)
    }
    pub fn select(paths: &Paths, path: &Path) -> Result<Self> {
        Self::select_source(paths, path, None)
    }
    /// A URL marks a copy made by [`crate::checkout::fetch`].
    pub fn select_source(paths: &Paths, path: &Path, url: Option<String>) -> Result<Self> {
        if let Some(url) = &url {
            crate::checkout::check_url(url)?;
            ensure!(
                path.canonicalize()?.parent()
                    == Some(crate::checkout::directory(paths).canonicalize()?.as_path()),
                "Fetch the repository before selecting it"
            );
        }
        let source = if url.is_some() { "git" } else { "local" };
        let next = Self::load(path)?;
        let (mut file, mut settings) = Settings::load(paths)?.unwrap_or_else(|| {
            (
                paths.settings(),
                Settings {
                    schema_version: SCHEMA,
                    coordinator: Source::default(),
                    codex_cli: None,
                    idle_warning_seconds: None,
                    other: BTreeMap::new(),
                },
            )
        });
        if file.extension().is_some_and(|ext| ext == "json") {
            file = paths.settings();
        } else if settings.coordinator.source == source
            && settings.coordinator.url == url
            && settings.coordinator.path == next.root
        {
            // A validation-only click should preserve comments and custom formatting.
            return Ok(next);
        }
        settings.coordinator.source = source.into();
        settings.coordinator.url = url;
        settings.coordinator.path = next.root.clone();
        write_yaml(&file, &settings)?;
        Ok(next)
    }
    pub fn load(root: &Path) -> Result<Self> {
        ensure!(root.is_absolute(), "Select an absolute coordinator path");
        let root = root
            .canonicalize()
            .with_context(|| format!("Coordinator not found: {}", root.display()))?;
        let file = config_file(&root.join("coordinator.yaml"))?
            .with_context(|| format!("Missing coordinator.yaml in {}", root.display()))?;
        let manifest: Manifest = read_config(&inside(&root, file.strip_prefix(&root)?)?)?;
        check_version(manifest.schema_version)?;
        ensure!(!manifest.name.trim().is_empty(), "Missing coordinator name");
        let mut result = Self {
            root: root.clone(),
            name: manifest.name,
            policy: manifest.policy,
            ..Self::default()
        };
        for file in manifest.rules.into_iter().chain([manifest.instructions]) {
            result.shared.push_str(&format!(
                "## {}\n{}\n",
                file.display(),
                read_reference(&root, &file)?
            ));
        }
        for profile in manifest.agents {
            ensure!(
                valid_id(&profile.id)
                    && !profile.name.trim().is_empty()
                    && valid_id(&profile.adapter),
                "Invalid agent profile: {}",
                profile.id
            );
            ensure!(
                profile.id != MOCK && !result.agents.contains_key(&profile.id),
                "Duplicate or reserved agent ID: {}",
                profile.id
            );
            ensure!(
                profile.model.as_ref().is_none_or(|s| !s.trim().is_empty()),
                "Empty model for {}",
                profile.id
            );
            result.agents.insert(profile.id.clone(), profile);
        }
        let dir = inside(&root, &manifest.workers_dir)?;
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            if path.extension().is_none_or(|ext| ext != "md") {
                continue;
            }
            let id = path
                .file_stem()
                .and_then(|v| v.to_str())
                .context("Invalid worker filename")?;
            ensure!(valid_id(id), "Invalid role ID: {id}");
            let instructions = read_reference(&root, path.strip_prefix(&root)?)?;
            let name = instructions
                .lines()
                .find_map(|line| line.strip_prefix("# "))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .with_context(|| format!("Missing level-one heading for {id}"))?;
            result.roles.insert(
                id.to_owned(),
                Role {
                    name: name.to_owned(),
                    instructions,
                },
            );
        }
        Ok(result)
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Policy {
    #[default]
    #[serde(alias = "allow")]
    Allow,
    #[serde(alias = "ask", alias = "require_approval")]
    Ask,
    #[serde(alias = "deny")]
    Deny,
}
impl Policy {
    pub fn label(self) -> &'static str {
        match self {
            Self::Allow => "Allowed",
            Self::Ask => "Approval required",
            Self::Deny => "Denied",
        }
    }
}
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Restrictions {
    pub writes: Policy,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Origin {
    #[default]
    Legacy,
    ReadOnlyMode,
    Coordinator,
    Project,
    Worker,
    Assignment,
    Profile,
    Adapter,
}
impl Origin {
    pub fn label(self) -> &'static str {
        match self {
            Self::Legacy => "Previous session",
            Self::ReadOnlyMode => "Read-only mode",
            Self::Coordinator => "Coordinator policy",
            Self::Project => "Project",
            Self::Worker => "Worker",
            Self::Assignment => "Task assignment",
            Self::Profile => "Agent profile",
            Self::Adapter => "Adapter default",
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sources {
    pub agent: Origin,
    pub model: Origin,
    pub writes: Origin,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WorkerSettings {
    pub disabled: bool,
    pub instructions: String,
    pub references: Vec<PathBuf>,
    pub agent: Option<String>,
    pub model: Option<String>,
    pub writes: Policy,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct LocalRole {
    pub name: String,
    pub settings: WorkerSettings,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Project {
    pub id: u64,
    pub name: String,
    pub root: PathBuf,
    pub max_workers: Option<u16>,
    pub context: String,
    pub agent: Option<String>,
    pub model: Option<String>,
    pub writes: Policy,
    pub references: Vec<PathBuf>,
    pub overrides: BTreeMap<String, WorkerSettings>,
    pub local: BTreeMap<String, LocalRole>,
    pub defaults: Vec<String>,
    /// Save summaries of finished tasks here. None keeps them in the journal only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history: Option<PathBuf>,
    /// Also commit each summary in the folder's own repository. Never pushes.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub history_commit: bool,
    /// Command that must pass in the combined worktree after each merge.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<String>,
}
#[derive(PartialEq, Eq, Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Assignment {
    pub role: String,
    pub agent: Option<String>,
    pub model: Option<String>,
    pub instructions: String,
    /// Project files named in the prompt.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<PathBuf>,
    pub writes: Policy,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resolved {
    pub role: String,
    pub name: String,
    pub agent: String,
    pub adapter: String,
    pub model: String,
    pub context: String,
    pub writes: Policy,
    #[serde(default)]
    pub sources: Sources,
}

/// A saved project setting that no longer exists in the coordinator.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Missing {
    DefaultRole(String),
    CustomizedRole(String),
    ProjectAgent(String),
    WorkerAgent { role: String, agent: String },
}
impl Missing {
    pub fn label(&self) -> String {
        match self {
            Self::DefaultRole(role) => format!("Default worker {role} is missing"),
            Self::CustomizedRole(role) => format!("Customized worker {role} is missing"),
            Self::ProjectAgent(agent) => format!("Default agent {agent} is missing"),
            Self::WorkerAgent { role, agent } => {
                format!("Agent {agent} for worker {role} is missing")
            }
        }
    }
}

impl Project {
    /// Running sessions keep their snapshot. These block only new launches.
    pub fn missing(&self, c: &Coordinator) -> Vec<Missing> {
        let agent =
            |id: &String| !matches!(id.as_str(), MOCK | CODEX) && !c.agents.contains_key(id);
        let mut found = BTreeSet::new();
        for id in &self.defaults {
            if self.role(c, id).is_err() {
                found.insert(Missing::DefaultRole(id.clone()));
            }
        }
        for id in self.overrides.keys() {
            if !c.roles.contains_key(id) {
                found.insert(Missing::CustomizedRole(id.clone()));
            }
        }
        if let Some(id) = self.agent.as_ref().filter(|id| agent(id)) {
            found.insert(Missing::ProjectAgent(id.clone()));
        }
        let shared = self.overrides.iter().map(|(id, w)| (id.clone(), w));
        let local = self
            .local
            .iter()
            .map(|(id, role)| (format!("local:{id}"), &role.settings));
        for (role, settings) in shared.chain(local) {
            if let Some(id) = settings.agent.as_ref().filter(|id| agent(id)) {
                found.insert(Missing::WorkerAgent {
                    role,
                    agent: id.clone(),
                });
            }
        }
        found.into_iter().collect()
    }
    /// An agent applies to a worker unless its own settings replace it.
    pub fn uses_agent(&self, id: &str) -> bool {
        self.agent.as_deref() == Some(id)
            || self
                .overrides
                .values()
                .chain(self.local.values().map(|role| &role.settings))
                .any(|w| w.agent.as_deref() == Some(id))
    }
    pub fn limit(&self) -> u16 {
        self.max_workers.unwrap_or(DEFAULT_LIMIT)
    }
    pub fn validate(&mut self) -> Result<()> {
        ensure!(self.limit() > 0, "Max Workers must be positive");
        ensure!(!self.name.trim().is_empty(), "Project name required");
        ensure!(
            self.root.is_absolute() && self.root.is_dir(),
            "Select an existing project directory"
        );
        self.root = self.root.canonicalize()?;
        ensure!(
            self.check.as_ref().is_none_or(|c| {
                !c.trim().is_empty() && c.len() <= 1000 && !c.chars().any(char::is_control)
            }),
            "Enter the check as one command line"
        );
        for (id, role) in &self.local {
            ensure!(
                valid_id(id) && !role.name.trim().is_empty(),
                "Invalid project role {id}"
            );
        }
        ensure!(
            self.overrides.keys().all(|id| valid_id(id)),
            "Invalid override ID"
        );
        Ok(())
    }
    pub fn role_ids(&self, c: &Coordinator) -> BTreeSet<String> {
        c.roles
            .keys()
            .cloned()
            .chain(self.local.keys().map(|id| format!("local:{id}")))
            .collect()
    }
    pub fn enabled_roles(&self, c: &Coordinator) -> Vec<String> {
        self.role_ids(c)
            .into_iter()
            .filter(|id| self.role(c, id).is_ok_and(|(_, w)| !w.disabled))
            .collect()
    }
    pub fn role(&self, c: &Coordinator, id: &str) -> Result<(Role, WorkerSettings)> {
        if let Some(key) = id.strip_prefix("local:") {
            let item = self
                .local
                .get(key)
                .with_context(|| format!("Missing local role {key}"))?;
            Ok((
                Role {
                    name: item.name.clone(),
                    instructions: String::new(),
                },
                item.settings.clone(),
            ))
        } else {
            Ok((
                c.roles
                    .get(id)
                    .with_context(|| {
                        format!("Missing inherited role {id}. Reassign or create a local role.")
                    })?
                    .clone(),
                self.overrides.get(id).cloned().unwrap_or_default(),
            ))
        }
    }
    pub fn resolve(&self, c: &Coordinator, a: &Assignment) -> Result<Resolved> {
        let (role, w) = self.role(c, &a.role)?;
        ensure!(!w.disabled, "{} is disabled in {}", role.name, self.name);
        let (agent, agent_source) = [
            (a.agent.as_ref(), Origin::Assignment),
            (w.agent.as_ref(), Origin::Worker),
            (self.agent.as_ref(), Origin::Project),
        ]
        .into_iter()
        .find_map(|(v, origin)| v.map(|id| (id.clone(), origin)))
        .context("Select an agent profile or Mock (simulation)")?;
        let (adapter, profile_model) =
            if agent == MOCK || (agent == CODEX && !c.agents.contains_key(CODEX)) {
                (agent.clone(), None)
            } else {
                let profile = c
                    .agents
                    .get(&agent)
                    .with_context(|| format!("Missing agent {agent}"))?;
                (profile.adapter.clone(), profile.model.as_ref())
            };
        let (model, model_source) = [
            (a.model.as_ref(), Origin::Assignment),
            (w.model.as_ref(), Origin::Worker),
            (self.model.as_ref(), Origin::Project),
            (profile_model, Origin::Profile),
        ]
        .into_iter()
        .find_map(|(v, origin)| v.map(|id| (id.clone(), origin)))
        .unwrap_or_else(|| {
            (
                (if adapter == MOCK {
                    "simulation"
                } else {
                    "default"
                })
                .into(),
                Origin::Adapter,
            )
        });
        let mut writes = Policy::Allow;
        let mut write_source = Origin::Adapter;
        for (rule, origin) in [
            (c.policy.writes, Origin::Coordinator),
            (self.writes, Origin::Project),
            (w.writes, Origin::Worker),
            (a.writes, Origin::Assignment),
        ] {
            if rule > writes {
                writes = rule;
                write_source = origin;
            }
        }
        if model.trim().is_empty() {
            bail!("Model cannot be blank")
        }
        let root = self.root.canonicalize()?;
        ensure!(
            root == self.root && root.is_dir(),
            "Project path changed. Review project settings."
        );
        let mut context = c.shared.clone();
        for (label, body, refs) in [
            ("Coordinator role", role.instructions.as_str(), &[][..]),
            ("Project", self.context.as_str(), self.references.as_slice()),
            (
                "Project worker",
                w.instructions.as_str(),
                w.references.as_slice(),
            ),
            (
                "Assignment",
                a.instructions.as_str(),
                a.references.as_slice(),
            ),
        ] {
            if !body.is_empty() {
                context.push_str(&format!("\n## {label}\n{body}\n"));
            }
            for file in refs {
                context.push_str(&format!(
                    "\n## {label} / {}\n{}\n",
                    file.display(),
                    read_reference(&root, file)?
                ));
            }
            ensure!(
                context.len() <= 1024 * 1024,
                "Combined context exceeds 1 MiB"
            );
        }
        Ok(Resolved {
            role: a.role.clone(),
            name: role.name,
            agent,
            adapter,
            model,
            context,
            writes,
            sources: Sources {
                agent: agent_source,
                model: model_source,
                writes: write_source,
            },
        })
    }
}
