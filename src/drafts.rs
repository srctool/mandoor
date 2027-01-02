//! Versioned, project-private task drafts. The journal publishes a version
//! only after its YAML has been written. A task claims that version in Created.
use crate::attachments::digest;
use crate::{
    config::{Coordinator, Project},
    engine::{Change, Draft, Engine, Id, RunMode, State},
    paths::{Paths, write_yaml},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Revision {
    pub project: Id,
    pub title: String,
    pub at: u64,
    pub(crate) digest: String,
    pub(crate) attachments: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Opened {
    pub draft: Draft,
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema_version: u32,
    draft: Draft,
    settings: String,
    workers: Vec<Option<String>>,
    notes: Option<String>,
}

fn fingerprint(value: &impl Serialize) -> Result<String> {
    Ok(digest(&serde_json::to_vec(value)?))
}

impl Document {
    fn capture(
        paths: &Paths,
        project: &Project,
        c: &Coordinator,
        draft: Draft,
        at: u64,
    ) -> Result<Self> {
        let workers = draft
            .work
            .iter()
            .map(|job| {
                project
                    .resolve(c, &job.assignment)
                    .ok()
                    .map(|a| fingerprint(&a))
                    .transpose()
            })
            .collect::<Result<Vec<_>>>()?;
        let notes = crate::memory::recall(paths, project, &draft, at)
            .ok()
            .map(|m| fingerprint(&m))
            .transpose()?;
        Ok(Self {
            schema_version: 1,
            draft,
            settings: fingerprint(project)?,
            workers,
            notes,
        })
    }
}

fn directory(paths: &Paths, project: Id) -> Result<PathBuf> {
    let root = paths.0.join("drafts");
    crate::platform::private_directory(&root)?;
    let folder = root.join(project.to_string());
    crate::platform::private_directory(&folder)?;
    Ok(folder)
}

fn file(paths: &Paths, project: Id, version: Id) -> Result<PathBuf> {
    Ok(directory(paths, project)?.join(format!("{version}.yaml")))
}

fn read(paths: &Paths, info: &Revision, version: Id) -> Result<Document> {
    let name = file(paths, info.project, version)?;
    let meta = name.symlink_metadata().context("Saved draft unavailable")?;
    ensure!(
        meta.is_file() && meta.len() <= 8 * 1024 * 1024,
        "Invalid saved draft file"
    );
    let bytes = fs::read(name)?;
    ensure!(
        digest(&bytes) == info.digest,
        "Saved draft changed on disk. Open another version."
    );
    let options = serde_saphyr::options! {strict_booleans:true,with_snippet:false};
    let doc: Document = serde_saphyr::from_reader_with_options(bytes.as_slice(), options)?;
    ensure!(
        doc.schema_version == 1
            && doc.draft.project == info.project
            && doc.draft.saved_version == Some(version),
        "Invalid draft version"
    );
    Ok(doc)
}

impl State {
    pub fn launched_draft(&self, version: Id) -> Option<Id> {
        self.tasks
            .values()
            .find(|t| t.saved_version == Some(version))
            .map(|t| t.id)
    }
    pub(crate) fn check_version_owner(&self, project: Id, version: Id) -> Result<&Revision> {
        self.drafts
            .get(&version)
            .filter(|info| info.project == project)
            .context("Draft not found in this project")
    }
    pub(crate) fn check_draft(&self, paths: &Paths, draft: &Draft) -> Result<()> {
        if let Some(version) = draft.saved_version {
            let info = self.check_version_owner(draft.project, version)?;
            ensure!(
                self.launched_draft(version).is_none(),
                "This draft already started. Open its task or use Run again."
            );
            ensure!(
                read(paths, info, version)?.draft == *draft,
                "The saved draft has edits. Save a new version before reviewing it."
            );
        }
        Ok(())
    }
    pub(crate) fn open_draft(
        &self,
        paths: &Paths,
        c: &Coordinator,
        project: Id,
        version: Id,
        at: u64,
    ) -> Result<Opened> {
        let info = self.check_version_owner(project, version)?;
        let saved = read(paths, info, version)?;
        let project = self.project(project)?;
        let now = Document::capture(paths, project, c, saved.draft, at)?;
        let mut warnings = vec![];
        if saved.settings != now.settings {
            warnings.push("Project settings changed since this version.".into());
        }
        if saved.notes != now.notes || now.notes.is_none() {
            warnings.push("Project memory changed or is unavailable.".into());
        }
        for (n, item) in now.workers.iter().enumerate() {
            if item.is_none() || saved.workers.get(n) != Some(item) {
                warnings.push(format!(
                    "Item {} has changed or missing worker settings, instructions or references.",
                    n + 1
                ));
            }
        }
        if let Some(stamp) = &now.draft.workflow
            && let Err(error) = stamp.check(project, c)
        {
            warnings.push(error.to_string());
        }
        if let Err(error) = crate::attachments::verify(paths, &now.draft.attachments) {
            warnings.push(error.to_string());
        }
        Ok(Opened {
            draft: now.draft,
            warnings,
        })
    }
}

impl Engine {
    pub(crate) fn save_draft(
        &mut self,
        paths: &Paths,
        c: &Coordinator,
        mut draft: Draft,
        at: u64,
    ) -> Result<Id> {
        ensure!(
            draft.mode == RunMode::Task,
            "Only Task plans can be saved as drafts"
        );
        let project = self.state.project(draft.project)?;
        if let Some(version) = draft.saved_version {
            self.state.check_version_owner(project.id, version)?;
        }
        // Missing owners, checks and decisions can be resolved after reopening.
        ensure!(
            !draft.description.trim().is_empty() || !draft.work.is_empty(),
            "Write a brief or assign a worker before saving"
        );
        draft.validate_editor()?;
        crate::attachments::verify(paths, &draft.attachments)?;
        let version = self.state.revision + 1;
        draft.saved_version = Some(version);
        draft.repository = None;
        draft.memory = None;
        let document = Document::capture(paths, project, c, draft, at)?;
        let draft = &document.draft;
        let name = file(paths, project.id, version)?;
        write_yaml(&name, &document)?;
        let info = Revision {
            project: project.id,
            at,
            title: draft
                .description
                .trim()
                .lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(80)
                .collect(),
            digest: digest(&fs::read(&name)?),
            attachments: draft.attachments.iter().map(|a| a.sha256.clone()).collect(),
        };
        ensure!(
            read(paths, &info, version)?.draft == *draft,
            "Saved draft did not round-trip"
        );
        self.commit(paths, |engine| engine.record(at, Change::DraftSaved(info)))?;
        Ok(version)
    }
}

/// Only unlink a registered private copy if it still matches the journal.
/// No recursive removal, even when someone put other files in this folder.
pub(crate) fn forget(paths: &Paths, version: Id, info: &Revision) -> Result<()> {
    let path = file(paths, info.project, version)?;
    if path.try_exists()? {
        read(paths, info, version)?;
        fs::remove_file(path)?;
    }
    Ok(())
}
