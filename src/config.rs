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
const MAX_DEPTH: usize = 8;
/// Offered as targets. An engine or framework says nothing about them.
pub const PLATFORMS: [&str; 6] = ["Android", "iOS", "Linux", "macOS", "Web", "Windows"];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    pub schema_version: u32,
    pub coordinator: Source,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub provider_clis: crate::providers::Installations,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_cli: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub codex_accounts: Vec<crate::accounts::Account>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_warning_seconds: Option<std::num::NonZeroU32>,
    #[serde(default, skip_serializing_if = "crate::sounds::Sounds::is_default")]
    pub sounds: crate::sounds::Sounds,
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
    pub fn configure_provider(
        paths: &Paths,
        provider: crate::providers::Provider,
        installation: Option<crate::providers::Installation>,
    ) -> Result<()> {
        let (file, mut s) = Self::load(paths)?.context("Select a coordinator first")?;
        if let Some(install) = installation {
            provider.validate(&install)?;
            s.provider_clis.insert(provider, install);
        } else {
            s.provider_clis.remove(&provider);
        }
        s.save(paths, file)
    }

    pub fn configure_codex(paths: &Paths, cli: Option<PathBuf>) -> Result<()> {
        let (file, mut s) = Self::load(paths)?.context("Select a coordinator first")?;
        s.codex_cli = cli;
        s.save(paths, file)
    }

    pub(crate) fn save(&self, paths: &Paths, file: PathBuf) -> Result<()> {
        let file = if file.extension().is_some_and(|e| e == "json") {
            paths.settings()
        } else {
            file
        };
        write_yaml(&file, self)
    }
    pub(crate) fn load(paths: &Paths) -> Result<Option<(PathBuf, Self)>> {
        let Some(file) = config_file(&paths.settings())? else {
            return Ok(None);
        };
        let settings: Self = read_config(&file)?;
        check_version(settings.schema_version)?;
        crate::accounts::validate(&settings.codex_accounts)?;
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
    /// Optional suggestions, in display order. Access is verified separately.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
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
    /// By role ID. Older versions ignore it and use each role on its own.
    #[serde(default)]
    specializations: BTreeMap<String, Specialization>,
    #[serde(default)]
    resources: crate::workflow::Resources,
}
/// What makes a role a narrower form of another one.
#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Specialization {
    /// The broader role. Its instructions and restrictions come first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Files such as `project.godot` that suggest this role for their folder.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<PathBuf>,
    /// Only suggest the role when the manifest confirms this technology.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requires: Option<crate::evidence::Technology>,
}
impl Specialization {
    fn validate(&self, id: &str) -> Result<()> {
        ensure!(
            self.requires.is_none() || self.files.is_empty(),
            "Choose either files or requires for {id}"
        );
        ensure!(
            self.files.len() <= 16
                && self.files.iter().all(|file| {
                    !file.as_os_str().is_empty()
                        && file
                            .components()
                            .all(|part| matches!(part, std::path::Component::Normal(_)))
                }),
            "Files that suggest {id} must be up to 16 relative paths inside a module"
        );
        Ok(())
    }
}
#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Role {
    pub name: String,
    pub instructions: String,
    #[serde(default)]
    pub special: Specialization,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Coordinator {
    pub root: PathBuf,
    pub name: String,
    pub shared: String,
    #[serde(default)]
    shared_sources: Vec<ContextSource>,
    #[serde(default)]
    workers_dir: PathBuf,
    pub roles: BTreeMap<String, Role>,
    pub agents: BTreeMap<String, Profile>,
    #[serde(default)]
    pub catalog: crate::workflow::Catalog,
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
    read_text(&path, relative)
}
fn read_text(path: &Path, relative: &Path) -> Result<String> {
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
                    provider_clis: Default::default(),
                    codex_cli: None,
                    codex_accounts: vec![],
                    idle_warning_seconds: None,
                    sounds: Default::default(),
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
            workers_dir: manifest.workers_dir.clone(),
            ..Self::default()
        };
        for file in manifest.rules.into_iter().chain([manifest.instructions]) {
            let start = result.shared.len();
            result.shared.push_str(&format!(
                "## {}\n{}\n",
                file.display(),
                read_reference(&root, &file)?
            ));
            result.shared_sources.push(ContextSource {
                label: format!("Coordinator / {}", file.display()),
                bytes: result.shared.len() - start,
            });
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
            let mut ids = std::collections::BTreeSet::new();
            ensure!(
                profile.models.iter().all(|id| !id.is_empty()
                    && id.trim() == id
                    && !id.chars().any(char::is_control)
                    && ids.insert(id)),
                "Model suggestions for {} must be distinct, nonempty IDs",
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
                    special: Specialization::default(),
                },
            );
        }
        for (id, special) in manifest.specializations {
            special.validate(&id)?;
            result
                .roles
                .get_mut(&id)
                .with_context(|| format!("Specialization {id} has no worker file"))?
                .special = special;
        }
        let project = Project::default();
        for id in result.roles.keys() {
            project
                .lineage(&result, id)
                .map_err(|e| anyhow::anyhow!("coordinator.yaml · {id}: {e:#}"))?;
        }
        result.catalog = crate::workflow::Catalog::load(&result, manifest.resources)?;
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
    /// A broader role of the selected one.
    ParentRole,
    Assignment,
    Profile,
    Settings,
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
            Self::ParentRole => "Parent role",
            Self::Assignment => "Task assignment",
            Self::Profile => "Agent profile",
            Self::Settings => "Local CLI settings",
            Self::Adapter => "Adapter default",
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sources {
    #[serde(default)]
    pub account: Origin,
    pub agent: Origin,
    pub model: Origin,
    pub writes: Origin,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WorkerSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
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
    #[serde(default)]
    pub special: Specialization,
    pub settings: WorkerSettings,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Project {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    pub id: u64,
    pub name: String,
    pub root: PathBuf,
    pub max_workers: Option<u16>,
    /// Only newly launched simulations inherit this optional deadline.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mock_reply_timeout_seconds: Option<std::num::NonZeroU32>,
    /// Prefills the token budget of a new Task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token_budget: Option<u64>,
    /// Short hashes of the coordinator's rules when this was saved, by role. The
    /// empty name stands for the rules of every worker.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub rules: BTreeMap<String, String>,
    /// The highest level a task may choose. None keeps the usual behavior.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub autonomy: Option<crate::autonomy::Level>,
    pub context: String,
    pub agent: Option<String>,
    pub model: Option<String>,
    pub writes: Policy,
    pub references: Vec<PathBuf>,
    pub overrides: BTreeMap<String, WorkerSettings>,
    /// The coordinator's roles this project uses. None is a project from an
    /// earlier version, where each role is on until it is turned off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<BTreeSet<String>>,
    pub local: BTreeMap<String, LocalRole>,
    pub defaults: Vec<String>,
    /// Where the result must run.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub platforms: Vec<String>,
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
    /// Runtime-wide names, not paths or commands. Acquire all or none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub exclusive: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    pub role: String,
    pub agent: Option<String>,
    pub model: Option<String>,
    pub instructions: String,
    /// Project files named in the prompt.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<PathBuf>,
    /// Files that earlier work creates. They cannot be read before the start.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub planned: Vec<String>,
    pub writes: Policy,
}
/// A contribution measured when the instruction text is assembled. A
/// zero-byte entry is a duplicate reference already included above.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextSource {
    pub label: String,
    pub bytes: usize,
}

#[derive(Default)]
pub(crate) struct Trace {
    pub sources: Vec<ContextSource>,
}

impl Trace {
    pub fn add(&mut self, label: impl Into<String>, bytes: usize) {
        if bytes > 0 {
            self.sources.push(ContextSource {
                label: label.into(),
                bytes,
            });
        }
    }
}

/// The setting that was being resolved when a worker failed preflight.
/// Keep routing independent of the human-readable reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssignmentField {
    Role,
    Agent,
    Model,
    Account,
    Context,
    Reference,
    Scope,
    Resources,
    Planned,
    Scenario,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resolved {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    pub role: String,
    pub name: String,
    /// The names of the broader roles, from the root. Empty for a standalone role.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parents: Vec<String>,
    /// The target platforms of the project at launch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub platforms: Vec<String>,
    pub agent: String,
    pub adapter: String,
    pub model: String,
    #[serde(with = "crate::texts")]
    pub context: String,
    pub writes: Policy,
    #[serde(default)]
    pub sources: Sources,
}

pub(crate) const CONTEXT_LIMIT: usize = 1024 * 1024;

fn check_context(bytes: usize) -> Result<()> {
    ensure!(
        bytes <= CONTEXT_LIMIT,
        "Combined context exceeds 1 MiB by {} bytes. Shorten the instructions or remove optional references.",
        bytes.saturating_sub(CONTEXT_LIMIT)
    );
    Ok(())
}

impl Resolved {
    /// Budget the exact UTF-8 text. Never trim instructions to make it fit.
    pub(crate) fn include_task(&mut self, memory: &str, criteria: &str) -> Result<()> {
        check_context(self.context.len() + memory.len() + criteria.len())?;
        self.context.push_str(memory);
        self.context.push_str(criteria);
        Ok(())
    }

    pub fn context_usage(&self) -> String {
        format!("Context · {} of {CONTEXT_LIMIT} bytes", self.context.len())
    }

    pub fn with_local_model(mut self, installations: &crate::providers::Installations) -> Self {
        if self.sources.model == Origin::Adapter
            && let Some(provider) = crate::providers::Provider::from_adapter(&self.adapter)
            && let Some(model) = installations.get(&provider).and_then(|s| s.model.as_ref())
        {
            self.model.clone_from(model);
            self.sources.model = Origin::Settings;
        }
        self
    }
}

/// A saved project setting that no longer exists in the coordinator.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Missing {
    DefaultRole(String),
    CustomizedRole(String),
    ProjectAgent(String),
    WorkerAgent {
        role: String,
        agent: String,
    },
    /// With the reason, since a cycle is possible too.
    Parent {
        role: String,
        reason: String,
    },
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
            Self::Parent { role, reason } => format!("Worker {role} cannot be used. {reason}"),
        }
    }
}

impl Project {
    /// Running sessions keep their snapshot. These block only new launches.
    pub fn missing(&self, c: &Coordinator) -> Vec<Missing> {
        let agent = |id: &String| {
            !matches!(id.as_str(), MOCK | CODEX)
                && crate::providers::Provider::from_adapter(id).is_none()
                && !c.agents.contains_key(id)
        };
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
        for id in self.local.keys().map(|id| format!("local:{id}")) {
            if let Err(err) = self.lineage(c, &id) {
                found.insert(Missing::Parent {
                    role: id,
                    reason: format!("{err:#}"),
                });
            }
        }
        found.into_iter().collect()
    }
    /// Role IDs from the broadest one to the selected one.
    pub fn lineage(&self, c: &Coordinator, id: &str) -> Result<Vec<String>> {
        let mut path = vec![id.to_owned()];
        let mut role = self.role(c, id)?.0;
        while let Some(parent) = role.special.parent.take() {
            ensure!(
                !path.contains(&parent),
                "{id} specializes itself through {parent}"
            );
            ensure!(
                path.len() < MAX_DEPTH,
                "{id} has more than {MAX_DEPTH} levels of specialization"
            );
            let last = path.last().cloned().unwrap_or_default();
            role = self
                .role(c, &parent)
                .map_err(|_| anyhow::anyhow!("{last} specializes {parent}, which is missing"))?
                .0;
            path.push(parent);
        }
        path.reverse();
        Ok(path)
    }
    /// Everything a role inherits as settings of its own, for a copy that no
    /// longer follows the original.
    pub fn flattened(&self, c: &Coordinator, id: &str) -> Result<WorkerSettings> {
        let (_, mut own) = self.role(c, id)?;
        let mut text = vec![];
        let mut references = vec![];
        for id in self.lineage(c, id)? {
            let (role, settings) = self.role(c, &id)?;
            text.extend([role.instructions, settings.instructions]);
            for file in settings.references {
                if !references.contains(&file) {
                    references.push(file);
                }
            }
            own.writes = own.writes.max(settings.writes);
        }
        text.retain(|part| !part.trim().is_empty());
        own.instructions = text.join("\n");
        own.references = references;
        own.disabled = false;
        Ok(own)
    }
    /// Roles that build on this one, at any depth.
    pub fn descendants(&self, c: &Coordinator, id: &str) -> Vec<String> {
        self.role_ids(c)
            .into_iter()
            .filter(|other| {
                other != id
                    && self
                        .lineage(c, other)
                        .is_ok_and(|path| path.iter().any(|step| step == id))
            })
            .collect()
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
        crate::accounts::validate_choice(self.account.as_deref())?;
        for worker in self
            .overrides
            .values()
            .chain(self.local.values().map(|r| &r.settings))
        {
            crate::accounts::validate_choice(worker.account.as_deref())?;
        }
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
        self.platforms.sort();
        self.platforms.dedup();
        ensure!(
            self.platforms
                .iter()
                .all(|name| PLATFORMS.contains(&name.as_str())),
            "Unknown target platform"
        );
        for (id, role) in &self.local {
            ensure!(
                valid_id(id) && !role.name.trim().is_empty(),
                "Invalid project role {id}"
            );
            role.special.validate(id)?;
            // Shared parents are checked against the coordinator at launch.
            let mut seen = vec![id.as_str()];
            let mut next = role.special.parent.as_deref();
            while let Some(key) = next.and_then(|id| id.strip_prefix("local:")) {
                ensure!(!seen.contains(&key), "{} specializes itself", role.name);
                seen.push(key);
                next = self
                    .local
                    .get(key)
                    .and_then(|r| r.special.parent.as_deref());
            }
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
                    special: item.special.clone(),
                },
                item.settings.clone(),
            ))
        } else {
            let mut settings = self.overrides.get(id).cloned().unwrap_or_default();
            settings.disabled |= (self.selected.as_ref()).is_some_and(|on| !on.contains(id));
            Ok((
                c.roles
                    .get(id)
                    .with_context(|| {
                        format!("Missing inherited role {id}. Reassign or create a local role.")
                    })?
                    .clone(),
                settings,
            ))
        }
    }
    pub fn resolve(&self, c: &Coordinator, a: &Assignment) -> Result<Resolved> {
        self.resolve_at(c, a, &mut AssignmentField::Role, None)
    }
    pub(crate) fn resolve_at(
        &self,
        c: &Coordinator,
        a: &Assignment,
        field: &mut AssignmentField,
        mut trace: Option<&mut Trace>,
    ) -> Result<Resolved> {
        *field = AssignmentField::Account;
        crate::accounts::validate_choice(a.account.as_deref())?;
        *field = AssignmentField::Role;
        let (role, w) = self.role(c, &a.role)?;
        let mut parents = self.lineage(c, &a.role)?;
        parents.pop();
        let broader = parents
            .iter()
            .map(|id| self.role(c, id))
            .collect::<Result<Vec<_>>>()?;
        ensure!(
            !w.disabled,
            "{} is off in {}. Turn it on under Workers in the project settings.",
            role.name,
            self.name
        );
        *field = AssignmentField::Agent;
        let (agent, agent_source) = [
            (a.agent.as_ref(), Origin::Assignment),
            (w.agent.as_ref(), Origin::Worker),
            (self.agent.as_ref(), Origin::Project),
        ]
        .into_iter()
        .find_map(|(v, origin)| v.map(|id| (id.clone(), origin)))
        .context("Select an agent profile or Mock (simulation)")?;
        let (adapter, profile_model) = if agent == MOCK
            || ((agent == CODEX || crate::providers::Provider::from_adapter(&agent).is_some())
                && !c.agents.contains_key(&agent))
        {
            (agent.clone(), None)
        } else {
            let profile = c
                .agents
                .get(&agent)
                .with_context(|| format!("Missing agent {agent}"))?;
            (profile.adapter.clone(), profile.model.as_ref())
        };
        let (account, account_source) = if adapter == CODEX {
            [
                (a.account.as_ref(), Origin::Assignment),
                (w.account.as_ref(), Origin::Worker),
                (self.account.as_ref(), Origin::Project),
            ]
            .into_iter()
            .find_map(|(id, source)| {
                id.map(|id| ((id != crate::accounts::DEFAULT).then(|| id.clone()), source))
            })
            .unwrap_or((None, Origin::Adapter))
        } else {
            (None, Origin::Adapter)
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
        let inherited = broader.iter().map(|(_, w)| (w.writes, Origin::ParentRole));
        for (rule, origin) in [
            (c.policy.writes, Origin::Coordinator),
            (self.writes, Origin::Project),
            (w.writes, Origin::Worker),
            (a.writes, Origin::Assignment),
        ]
        .into_iter()
        .chain(inherited)
        {
            if rule > writes {
                writes = rule;
                write_source = origin;
            }
        }
        *field = AssignmentField::Model;
        if model.trim().is_empty() {
            bail!("Model cannot be blank")
        }
        *field = AssignmentField::Reference;
        let root = self.root.canonicalize()?;
        ensure!(
            root == self.root && root.is_dir(),
            "Project path changed. Review project settings."
        );
        let mut context = c.shared.clone();
        if let Some(t) = trace.as_deref_mut() {
            t.sources.clone_from(&c.shared_sources);
        }
        let mut included = BTreeSet::new();
        // Record origin at assembly time. A heading inside a file is
        // content, never evidence of where that file came from.
        let mut append =
            |label: &str, body: &str, refs: &[PathBuf], role_id: Option<&str>| -> Result<()> {
                *field = AssignmentField::Context;
                if !body.is_empty() {
                    let start = context.len();
                    context.push_str(&format!("\n## {label}\n{body}\n"));
                    if let Some(t) = trace.as_deref_mut() {
                        let source = match role_id {
                            Some(id) => format!(
                                "{label} · {}",
                                c.workers_dir.join(format!("{id}.md")).display()
                            ),
                            None => label.to_string(),
                        };
                        t.add(source, context.len() - start);
                    }
                }
                check_context(context.len())?;
                for file in refs {
                    *field = AssignmentField::Reference;
                    let path = inside(&root, file)?;
                    let start = context.len();
                    if included.insert(path.clone()) {
                        context.push_str(&format!(
                            "\n## {label} / {}\n{}\n",
                            file.display(),
                            read_text(&path, file)?
                        ));
                    }
                    if let Some(t) = trace.as_deref_mut() {
                        t.sources.push(ContextSource {
                            label: format!("{label} / {}", file.display()),
                            bytes: context.len() - start,
                        });
                    }
                    *field = AssignmentField::Context;
                    check_context(context.len())?;
                }
                Ok(())
            };
        // Preserve precedence and byte-for-byte compatibility with old reviews.
        for (id, (r, _)) in parents.iter().zip(&broader) {
            append(
                &format!("Coordinator role / {}", r.name),
                &r.instructions,
                &[],
                Some(id),
            )?;
        }
        append("Coordinator role", &role.instructions, &[], Some(&a.role))?;
        append("Project", &self.context, &self.references, None)?;
        append("Target platforms", &self.platforms.join(", "), &[], None)?;
        for (r, w) in &broader {
            append(
                &format!("Project worker / {}", r.name),
                &w.instructions,
                &w.references,
                None,
            )?;
        }
        append("Project worker", &w.instructions, &w.references, None)?;
        append("Assignment", &a.instructions, &a.references, None)?;
        if !a.planned.is_empty() {
            let text = format!(
                "Earlier work in this task creates these files. Read them in your workspace before you start: {}",
                a.planned.join(", ")
            );
            append("Planned inputs", &text, &[], None)?;
        }
        Ok(Resolved {
            account,
            role: a.role.clone(),
            platforms: self.platforms.clone(),
            parents: broader.into_iter().map(|(r, _)| r.name).collect(),
            name: role.name,
            agent,
            adapter,
            model,
            context,
            writes,
            sources: Sources {
                account: account_source,
                agent: agent_source,
                model: model_source,
                writes: write_source,
            },
        })
    }
}
