//! A coordinator can propose an editable draft. Validation and simulation
//! never open the runtime, run repository commands or start an adapter.
use crate::{
    config::{Assignment, Coordinator, Policy, Project, check_version, read_reference, valid_id},
    criteria::Criterion,
    engine::{Draft, Work},
    evidence::{self, Module, Technology},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Component, Path, PathBuf},
};

#[derive(Default, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Resources {
    skills: Vec<PathBuf>,
    checklists: Vec<PathBuf>,
    templates: Vec<PathBuf>,
    policies: Vec<PathBuf>,
    workflows: Vec<PathBuf>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Catalog {
    skills: BTreeMap<String, Document<Skill>>,
    checklists: BTreeMap<String, Document<String>>,
    templates: BTreeMap<String, Document<String>>,
    policies: BTreeMap<String, Document<Restriction>>,
    workflows: BTreeMap<String, Document<Preset>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Document<T> {
    source: PathBuf,
    body: T,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Skill {
    applies: String,
    instructions: String,
    evidence: String,
    #[serde(default)]
    packages: Vec<String>,
    #[serde(default)]
    keywords: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Restriction {
    writes: Policy,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Preset {
    schema_version: u32,
    name: String,
    keywords: Vec<String>,
    template: String,
    checklist: String,
    plan: Plan,
    #[serde(default)]
    variants: Vec<Plan>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    #[serde(default)]
    requires: BTreeSet<Technology>,
    items: Vec<Item>,
    results: Vec<Outcome>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    id: String,
    role: String,
    instructions: String,
    policy: String,
    #[serde(default)]
    needs: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    exclusive: Vec<String>,
    /// Files that an earlier item creates, relative to the project.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    planned: Vec<String>,
    #[serde(default)]
    skills: Vec<String>,
    module: Option<Technology>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Outcome {
    text: String,
    check: String,
    owner: String,
    verifier: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    output: Option<crate::criteria::Output<String>>,
}

/// Reuse the editable draft and the runtime's result and dependency rules.
/// IDs are the filenames without an extension, scoped to a resource kind.
fn documents<T>(
    root: &Path,
    files: Vec<PathBuf>,
    remaining: &mut usize,
    kind: &str,
    extension: &str,
    parse: impl Fn(String) -> Result<T>,
) -> Result<BTreeMap<String, Document<T>>> {
    let mut result = BTreeMap::new();
    ensure!(files.len() <= 128, "Too many {kind} resources");
    for source in files {
        let id = source
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_owned();
        ensure!(
            valid_id(&id)
                && source.extension().is_some_and(|v| v == extension)
                && source
                    .components()
                    .all(|c| matches!(c, Component::Normal(_))),
            "Invalid {kind} path in coordinator.yaml: {}",
            source.display()
        );
        ensure!(
            !result.contains_key(&id),
            "Duplicate {kind} {id} at {}",
            source.display()
        );
        let text = read_reference(root, &source)?;
        ensure!(
            !text.trim().is_empty() && text.len() <= 64 * 1024 && text.len() <= *remaining,
            "Empty or oversized {kind} {id} at {}",
            source.display()
        );
        *remaining -= text.len();
        let body =
            parse(text).with_context(|| format!("Invalid {kind} {id} at {}", source.display()))?;
        result.insert(id, Document { source, body });
    }
    Ok(result)
}

fn yaml<T: serde::de::DeserializeOwned>(text: String) -> Result<T> {
    Ok(serde_saphyr::from_str_with_options(
        &text,
        serde_saphyr::options! {
            strict_booleans: true, with_snippet: false,
        },
    )?)
}

fn nonempty(values: &[String]) -> bool {
    values.iter().all(|s| !s.trim().is_empty())
}

impl Catalog {
    pub(crate) fn load(c: &Coordinator, refs: Resources) -> Result<Self> {
        let mut bytes = 1024 * 1024;
        let root = &c.root;
        let catalog = Self {
            skills: documents(root, refs.skills, &mut bytes, "skill", "yaml", yaml)?,
            templates: documents(root, refs.templates, &mut bytes, "template", "md", Ok)?,
            policies: documents(root, refs.policies, &mut bytes, "policy", "yaml", yaml)?,
            checklists: documents(root, refs.checklists, &mut bytes, "checklist", "md", Ok)?,
            workflows: documents(root, refs.workflows, &mut bytes, "workflow", "yaml", yaml)?,
        };
        for doc in catalog.skills.values() {
            let s = &doc.body;
            ensure!(
                [&s.applies, &s.instructions, &s.evidence]
                    .iter()
                    .all(|v| !v.trim().is_empty())
                    && nonempty(&s.keywords)
                    && nonempty(&s.packages),
                "{} needs applicability, instructions and evidence",
                doc.source.display()
            );
        }
        for doc in catalog.workflows.values() {
            catalog
                .validate(c, &doc.body)
                .with_context(|| format!("Invalid workflow {}", doc.source.display()))?;
        }
        Ok(catalog)
    }

    fn validate(&self, c: &Coordinator, preset: &Preset) -> Result<()> {
        check_version(preset.schema_version)?;
        ensure!(
            !preset.name.trim().is_empty()
                && !preset.keywords.is_empty()
                && nonempty(&preset.keywords),
            "Missing name or keywords"
        );
        ensure!(
            self.templates.contains_key(&preset.template),
            "Missing template {}",
            preset.template
        );
        ensure!(
            self.checklists.contains_key(&preset.checklist),
            "Missing checklist {}",
            preset.checklist
        );
        ensure!(
            preset.plan.requires.is_empty(),
            "The default plan must work without module evidence"
        );
        let mut variants = BTreeSet::new();
        for plan in std::iter::once(&preset.plan).chain(&preset.variants) {
            ensure!(
                variants.insert(&plan.requires),
                "Duplicate module requirements"
            );
            ensure!(
                (1..=64).contains(&plan.items.len()) && !plan.results.is_empty(),
                "Supply 1 to 64 items and a result"
            );
            let mut ids = BTreeSet::new();
            for item in &plan.items {
                let id = &item.id;
                ensure!(
                    valid_id(id) && ids.insert(id),
                    "Invalid or duplicate item {id}"
                );
                ensure!(
                    !item.instructions.trim().is_empty(),
                    "Item {id} needs instructions"
                );
                ensure!(
                    c.roles.contains_key(&item.role),
                    "Item {id} has missing role {}",
                    item.role
                );
                ensure!(
                    self.policies.contains_key(&item.policy),
                    "Item {id} has missing policy {}",
                    item.policy
                );
                ensure!(
                    item.module.is_none_or(|m| plan.requires.contains(&m)),
                    "Item {id} needs a declared module"
                );
                let mut seen = BTreeSet::new();
                for skill in &item.skills {
                    let doc = self
                        .skills
                        .get(skill)
                        .with_context(|| format!("Item {id} has missing skill {skill}"))?;
                    ensure!(seen.insert(skill), "Item {id} repeats skill {skill}");
                    ensure!(
                        doc.body.packages.is_empty() || item.module.is_some(),
                        "Item {id} needs a module for {skill}"
                    );
                }
            }
            let draft = self.skeleton(plan)?;
            for (n, item) in plan.items.iter().enumerate() {
                // A preset has no write scopes yet, so any earlier writer counts.
                let writes = |i: &usize| draft.work[*i].assignment.writes != Policy::Deny;
                ensure!(
                    item.planned.is_empty() || draft.earlier(n).iter().any(writes),
                    "Item {} has planned inputs, but no earlier item may write",
                    item.id
                );
            }
            draft.validate()?;
            draft.ready()?;
            for result in &draft.criteria {
                let index = result.verifier.context("Missing reviewer")?;
                ensure!(
                    draft.work[index].assignment.writes == Policy::Deny,
                    "Verifier {} must have writes denied",
                    plan.items[index].id
                );
            }
        }
        Ok(())
    }

    fn skeleton(&self, plan: &Plan) -> Result<Draft> {
        let index = |id: &str| {
            plan.items
                .iter()
                .position(|i| i.id == id)
                .with_context(|| format!("Missing item {id}"))
        };
        let mut draft = Draft {
            description: "Workflow validation".into(),
            ..Default::default()
        };
        for item in &plan.items {
            draft.work.push(Work {
                assignment: Assignment {
                    role: item.role.clone(),
                    exclusive: item.exclusive.clone(),
                    planned: item.planned.clone(),
                    instructions: item.instructions.clone(),
                    writes: self.policies[&item.policy].body.writes,
                    ..Default::default()
                },
                after: item
                    .needs
                    .iter()
                    .map(|n| index(n))
                    .collect::<Result<_>>()
                    .with_context(|| format!("Dependencies of item {}", item.id))?,
                ..Default::default()
            });
        }
        // The simulation must write to hand a new file over.
        for n in 0..draft.work.len() {
            if draft.work[n].assignment.planned.is_empty() {
                continue;
            }
            for i in draft.earlier(n) {
                if draft.work[i].assignment.writes != Policy::Deny {
                    draft.work[i].scenario = crate::engine::Scenario::Edit;
                }
            }
        }
        for result in &plan.results {
            draft.criteria.push(Criterion {
                text: result.text.clone(),
                check: result.check.clone(),
                owner: Some(index(&result.owner)?),
                verifier: Some(index(&result.verifier)?),
                output: result
                    .output
                    .as_ref()
                    .map(|o| o.map(|id| index(id)))
                    .transpose()?,
            });
        }
        draft.levels().with_context(|| {
            format!(
                "Check dependencies of {}",
                plan.items
                    .iter()
                    .map(|i| i.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })?;
        Ok(draft)
    }

    pub fn presets(&self) -> impl Iterator<Item = (&str, &str)> {
        self.workflows
            .iter()
            .map(|(id, doc)| (id.as_str(), doc.body.name.as_str()))
    }

    /// A user can edit a preset after applying it. Only claim a match
    /// for skill text still present verbatim, never just the heading.
    pub(crate) fn matching_skills(&self, instructions: &str) -> Vec<String> {
        self.skills
            .iter()
            .filter(|(id, doc)| instructions.contains(&doc.section(id)))
            .map(|(id, doc)| format!("{id} · {}", doc.source.display()))
            .collect()
    }
    /// Each role of the preset's usual plan once, in its order.
    pub fn roles(&self, preset: &str) -> Vec<String> {
        let mut found = vec![];
        let items = (self.workflows.get(preset)).map(|d| d.body.plan.items.iter());
        for item in items.into_iter().flatten() {
            if !found.contains(&item.role) {
                found.push(item.role.clone());
            }
        }
        found
    }
    pub fn skill_count(&self) -> usize {
        self.skills.len()
    }
}

/// Commit the selected files to the review, even if someone edits the draft.
/// A new review must regenerate the plan if one of these inputs changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    id: String,
    resources: String,
    modules: Vec<Proof>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Proof {
    technology: Technology,
    directory: PathBuf,
    digest: String,
}

impl Document<Skill> {
    fn section(&self, id: &str) -> String {
        format!(
            "\n\nSkill · {id} · {}\n{}\n{}\nEvidence · {}",
            self.source.display(),
            self.body.applies,
            self.body.instructions,
            self.body.evidence
        )
    }
}

impl Stamp {
    /// The chosen preset, also after the user edits its plan.
    pub fn id(&self) -> &str {
        &self.id
    }
    pub(crate) fn check(&self, project: &Project, c: &Coordinator) -> Result<()> {
        ensure!(
            self.modules.len() <= Technology::ALL.len()
                && c.catalog.workflows.contains_key(&self.id)
                && self.resources == c.catalog.fingerprint()?,
            "Workflow resources changed. Simulate the preset again."
        );
        for proof in &self.modules {
            ensure!(
                evidence::inspect(&project.root, &proof.directory, proof.technology)
                    .is_some_and(|m| m.digest == proof.digest),
                "Module evidence changed at {}. Simulate the preset again.",
                proof.directory.join(proof.technology.manifest()).display()
            );
        }
        Ok(())
    }
}

pub struct Simulation {
    pub draft: Draft,
    pub summary: String,
}

/// Only directories found by the project scan are selectable. A selection
/// is local to one simulation and never changes the registered project.
pub type ModuleSelection = BTreeMap<Technology, PathBuf>;

#[derive(Debug)]
pub struct ModuleChoice {
    pub technology: Technology,
    pub directories: Vec<PathBuf>,
}
impl std::error::Error for ModuleChoice {}
impl std::fmt::Display for ModuleChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let flag = self.technology.flag();
        write!(
            f,
            "Multiple {} files match. Choose a folder with {flag} from {}.",
            self.technology.manifest(),
            self.directories
                .iter()
                .map(|p| format!("{:?}", p.display().to_string()))
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}

pub(crate) fn words(s: &str) -> String {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub(crate) fn matches(brief: &str, keyword: &str) -> bool {
    let key = words(keyword);
    !key.is_empty() && format!(" {brief} ").contains(&format!(" {key} "))
}

impl Catalog {
    fn fingerprint(&self) -> Result<String> {
        Ok(Sha256::digest(serde_json::to_vec(self)?)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect())
    }

    /// A tie is a choice for the user. Never replace an explicit assignment.
    pub fn recommend(&self, description: &str) -> Option<(&str, &str)> {
        let brief = words(description);
        let mut scores = Vec::new();
        for (id, doc) in &self.workflows {
            if let Some(keyword) = doc
                .body
                .keywords
                .iter()
                .filter(|k| matches(&brief, k))
                .max_by_key(|k| k.len())
            {
                scores.push((keyword.len(), id.as_str(), keyword.as_str()));
            }
        }
        scores.sort_unstable();
        let (score, id, key) = scores.pop()?;
        scores
            .last()
            .is_none_or(|e| e.0 != score)
            .then_some((id, key))
    }
}

/// Scan only for a preset with alternatives. Avoid silently taking the first
/// module in a repository that has several of the same kind.
fn discover(project: &Project, preset: &Preset) -> Result<BTreeMap<Technology, Vec<Module>>> {
    let wanted: BTreeSet<_> = preset
        .variants
        .iter()
        .flat_map(|v| v.requires.iter().copied())
        .collect();
    let mut modules = BTreeMap::<Technology, Vec<Module>>::new();
    if wanted.is_empty() {
        return Ok(modules);
    }
    let files = evidence::walk(&project.root);
    for (count, entry) in files.enumerate() {
        ensure!(
            count < 20_000,
            "Too many paths for module discovery. Plan this task manually."
        );
        let file = entry.context("Cannot establish module evidence")?;
        if !file.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        for tech in &wanted {
            if file.file_name() != tech.manifest() {
                continue;
            }
            let dir = file
                .path()
                .strip_prefix(&project.root)?
                .parent()
                .context("Missing module directory")?;
            let found = modules.entry(*tech).or_default();
            if let Some(m) = evidence::inspect(&project.root, dir, *tech) {
                ensure!(
                    found.len() < 64,
                    "More than 64 matching {} files. Narrow the project root.",
                    tech.manifest()
                );
                found.push(m);
            }
        }
    }
    Ok(modules)
}

impl Coordinator {
    /// Build work items only. No execution, model call, write or approval.
    pub fn simulate(
        &self,
        project: &Project,
        brief: &str,
        choice: Option<&str>,
    ) -> Result<Simulation> {
        self.simulate_with_modules(project, brief, choice, &ModuleSelection::new())
    }

    pub fn simulate_with_modules(
        &self,
        project: &Project,
        brief: &str,
        choice: Option<&str>,
        selected: &ModuleSelection,
    ) -> Result<Simulation> {
        ensure!(
            !brief.trim().is_empty() && brief.len() <= 64 * 1024,
            "Supply a brief up to 64 KiB"
        );
        let (id, reason) = match choice {
            Some(id) => (id, "Selected manually".to_owned()),
            None => {
                let (id, keyword) = self
                    .catalog
                    .recommend(brief)
                    .context("No clear match. Select a workflow or plan manually.")?;
                (id, format!("Brief matches “{keyword}”"))
            }
        };
        let resource = self.catalog.workflows.get(id).context("Unknown workflow")?;
        let preset = &resource.body;
        let mut modules = discover(project, preset)?;
        for (technology, directory) in selected {
            let folder = if directory == Path::new(".") {
                Path::new("")
            } else {
                ensure!(
                    !directory.as_os_str().is_empty()
                        && directory
                            .components()
                            .all(|c| matches!(c, Component::Normal(_))),
                    "Select a project-relative module folder or . for the root"
                );
                directory.as_path()
            };
            let found = modules.entry(*technology).or_default();
            found.retain(|m| m.file.parent() == Some(folder));
            ensure!(
                found.len() == 1,
                "The selected {technology:?} module is unavailable. Simulate again."
            );
        }
        let mut choices = preset
            .variants
            .iter()
            .filter(|v| {
                selected.keys().all(|t| v.requires.contains(t))
                    && v.requires
                        .iter()
                        .all(|m| modules.get(m).is_some_and(|m| !m.is_empty()))
            })
            .collect::<Vec<_>>();
        choices.sort_by_key(|v| v.requires.len());
        let plan = choices.pop().unwrap_or(&preset.plan);
        ensure!(
            selected.keys().all(|t| plan.requires.contains(t)),
            "This workflow cannot use the selected modules"
        );
        ensure!(
            choices
                .last()
                .is_none_or(|p| p.requires.len() != plan.requires.len()),
            "Several workflow variants match. Plan this task manually."
        );
        let mut draft = self.catalog.skeleton(plan)?;
        draft.project = project.id;
        draft.description = brief.into();
        let mut summary = format!(
            "{} · {reason} · {}\n",
            preset.name,
            resource.source.display()
        );
        let mut proofs = vec![];
        for technology in &plan.requires {
            let [m] = modules[technology].as_slice() else {
                let mut directories = modules[technology]
                    .iter()
                    .map(|m| {
                        let parent = m.file.parent().expect("manifest has a parent");
                        if parent.as_os_str().is_empty() {
                            PathBuf::from(".")
                        } else {
                            parent.to_owned()
                        }
                    })
                    .collect::<Vec<_>>();
                directories.sort();
                return Err(ModuleChoice {
                    technology: *technology,
                    directories,
                }
                .into());
            };
            let directory = m
                .file
                .parent()
                .context("Missing module directory")?
                .to_owned();
            summary.push_str(&format!(
                "Confirmed {technology:?} in {}\n",
                m.file.display()
            ));
            proofs.push(Proof {
                technology: *technology,
                directory,
                digest: m.digest.clone(),
            });
        }
        draft.workflow = Some(Stamp {
            id: id.into(),
            resources: self.catalog.fingerprint()?,
            modules: proofs,
        });
        let template = &self.catalog.templates[&preset.template];
        let checklist = &self.catalog.checklists[&preset.checklist];
        summary.push_str(&format!(
            "{}\n{}\n",
            template.body.trim(),
            checklist.body.trim()
        ));
        let levels = draft.levels()?;
        let brief_words = words(brief);
        let mut lines = Vec::new();
        let criteria: Vec<_> = (0..draft.work.len())
            .map(|i| draft.criteria_for(i))
            .collect();
        for (i, (work, item)) in draft.work.iter_mut().zip(&plan.items).enumerate() {
            let job = &mut work.assignment;
            let module = item.module.map(|technology| &modules[&technology][0]);
            if let Some(m) = module {
                let dir = m.file.parent().context("Missing module directory")?;
                if !dir.as_os_str().is_empty() {
                    let path = dir
                        .to_str()
                        .context("Module folder is not UTF-8")?
                        .replace(std::path::MAIN_SEPARATOR, "/");
                    ensure!(
                        !path.contains(',')
                            && path.trim() == path
                            && !path.contains(char::is_control),
                        "Use a manual scope for this module"
                    );
                    work.scope.push(path);
                }
                job.instructions
                    .push_str(&format!("\nModule evidence · {}", m.file.display()));
            }
            let mut applied = vec![];
            for id in &item.skills {
                let doc = &self.catalog.skills[id];
                let skill = &doc.body;
                if !skill.packages.is_empty()
                    && !module
                        .is_some_and(|m| skill.packages.iter().any(|p| m.packages.contains(p)))
                {
                    continue;
                }
                if !skill.keywords.is_empty()
                    && !skill.keywords.iter().any(|k| matches(&brief_words, k))
                {
                    continue;
                }
                applied.push(format!("{id} ({})", doc.source.display()));
                job.instructions.push_str(&doc.section(id));
            }
            if i == 0 {
                job.instructions.push_str(&format!(
                    "\n\n{}\n{}",
                    template.source.display(),
                    template.body.trim()
                ));
            }
            if plan.results.iter().any(|o| o.verifier == item.id) {
                job.instructions.push_str(&format!(
                    "\n\n{}\n{}",
                    checklist.source.display(),
                    checklist.body.trim()
                ));
            }
            let mut config = project
                .resolve(self, job)
                .with_context(|| format!("Item {} needs {}", item.id, item.role))?;
            config
                .include_task("", &criteria[i])
                .with_context(|| format!("Item {}", item.id))?;
            let mut details = format!(
                "{} · {} · {} · writes {}",
                item.id,
                config.name,
                item.instructions,
                config.writes.label()
            );
            if config.writes > job.writes {
                details.push_str(" (restricted by project or role)");
            }
            details.push_str(&format!(
                "\n  {} before project memory",
                config.context_usage()
            ));
            if !item.exclusive.is_empty() {
                details.push_str(&format!(
                    "\n  Exclusive use · {}",
                    item.exclusive.join(", ")
                ));
            }
            if !item.planned.is_empty() {
                details.push_str(&format!("\n  Planned inputs · {}", item.planned.join(", ")));
            }
            if !item.needs.is_empty() {
                details.push_str(&format!("\n  Waits for {}", item.needs.join(", ")));
            }
            if !applied.is_empty() {
                details.push_str(&format!("\n  Skills · {}", applied.join(", ")));
            }
            lines.push((levels[i], i, details));
        }
        lines.sort();
        for (level, _, line) in lines {
            summary.push_str(&format!("\nGroup {} · {line}\n", level + 1));
        }
        for result in &plan.results {
            summary.push_str(&format!(
                "\n{} · {} → {}\nCheck · {}\n",
                result.text, result.owner, result.verifier, result.check
            ));
            if let Some(output) = &result.output {
                summary.push_str(&format!(
                    "Output · {} → {}\n",
                    output.id,
                    output.consumers.join(", ")
                ));
            }
        }
        summary.push_str(&format!(
            "\nUp to {} workers at once. Release requires your decision if requested.",
            project.limit()
        ));
        draft.validate()?;
        draft.ready()?;
        ensure!(
            serde_json::to_vec(&draft)?.len() < 2 * 1024 * 1024,
            "Workflow exceeds the draft budget"
        );
        Ok(Simulation { draft, summary })
    }
}
