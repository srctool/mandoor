//! Work worth doing later that a task turned up. The user confirms each item.
//! It stays in this flavor's private data, never in the project, and changes
//! nothing about the task that it came from.
use crate::{
    criteria::Criterion,
    engine::{Draft, Id, State},
    memory::secret,
    paths::{Paths, write_yaml},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

const MAX_TEXT: usize = 2000;
const MAX_ITEMS: usize = 500;
const MAX_SOURCES: usize = 50;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Bug,
    Optimization,
    Debt,
}
impl Kind {
    pub const ALL: [Self; 3] = [Self::Bug, Self::Optimization, Self::Debt];
    pub fn label(self) -> &'static str {
        match self {
            Self::Bug => "Bug",
            Self::Optimization => "Optimization",
            Self::Debt => "Technical debt",
        }
    }
}
/// The attempt that showed it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub task: Id,
    pub worker: Id,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
}
impl State {
    pub fn follow_up_source(&self, worker: Id) -> Option<Source> {
        let w = self.workers.get(&worker)?;
        let base = || Some(&self.tasks.get(&w.task)?.combined.as_ref()?.tip);
        let workspace = w.workspace.as_ref();
        Some(Source {
            task: w.task,
            worker,
            commit: (workspace.map(|found| found.head.as_ref().unwrap_or(&found.base)))
                .or_else(base)
                .cloned(),
        })
    }
}
/// What the user typed. An ID corrects an existing item.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: Option<Id>,
    pub kind: Kind,
    pub text: String,
    pub impact: String,
    /// The module or repository that it affects.
    pub part: String,
    /// What would prove that it is done.
    pub check: String,
    pub source: Option<Source>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub id: Id,
    pub kind: Kind,
    pub text: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub impact: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub part: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub check: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<Source>,
    pub saved: u64,
    #[serde(default)]
    pub done: bool,
    /// The newest saved draft that started from this item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<Id>,
}
impl Item {
    /// Nobody is assigned yet, and the usual review decides what starts.
    pub fn task(&self, project: Id) -> Draft {
        let mut lines = vec![self.text.clone()];
        for (label, text) in [("Impact", &self.impact), ("Affected part", &self.part)] {
            if !text.is_empty() {
                lines.push(format!("{label}: {text}"));
            }
        }
        for from in &self.sources {
            let commit =
                (from.commit.as_ref()).map_or_else(String::new, |c| format!(", commit {c}"));
            lines.push(format!(
                "Found in task #{}, worker #{}{commit}",
                from.task, from.worker
            ));
        }
        let criteria = (!self.check.is_empty()).then(|| Criterion {
            text: self.text.lines().next().unwrap_or_default().into(),
            check: self.check.clone(),
            owner: None,
            verifier: None,
            output: None,
        });
        Draft {
            project,
            description: lines.join("\n\n"),
            criteria: criteria.into_iter().collect(),
            ..Default::default()
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Store {
    schema_version: u32,
    /// Never reused.
    next: Id,
    items: Vec<Item>,
}
impl Store {
    fn item(&mut self, id: Id) -> Result<&mut Item> {
        (self.items.iter_mut().find(|i| i.id == id)).context("This follow-up was deleted")
    }
}

fn path(paths: &Paths, project: Id) -> PathBuf {
    paths.0.join("followups").join(format!("{project}.yaml"))
}
fn load(paths: &Paths, project: Id) -> Result<Store> {
    let path = path(paths, project);
    if !path.try_exists()? {
        return Ok(Store {
            schema_version: 1,
            next: 1,
            items: vec![],
        });
    }
    let read = || {
        let store: Store = serde_saphyr::from_str(&fs::read_to_string(&path)?)?;
        ensure!(store.schema_version == 1, "Unsupported version");
        Ok(store)
    };
    read().with_context(|| format!("Cannot read the follow-ups in {}", path.display()))
}
fn change<T>(paths: &Paths, project: Id, edit: impl FnOnce(&mut Store) -> Result<T>) -> Result<T> {
    let mut store = load(paths, project)?;
    let found = edit(&mut store)?;
    let path = path(paths, project);
    crate::platform::private_directory(path.parent().context("No parent directory")?)?;
    write_yaml(&path, &store)?;
    Ok(found)
}

/// Newest first.
pub fn list(paths: &Paths, project: Id) -> Result<Vec<Item>> {
    let mut items = load(paths, project)?.items;
    items.sort_by_key(|i| std::cmp::Reverse((i.saved, i.id)));
    Ok(items)
}
pub fn save(paths: &Paths, project: Id, note: Note, now: u64) -> Result<Id> {
    let [text, impact, part, check] =
        [&note.text, &note.impact, &note.part, &note.check].map(|t| t.trim().to_owned());
    ensure!(!text.is_empty(), "Describe what you noticed");
    for text in [&text, &impact, &part, &check] {
        ensure!(
            text.len() <= MAX_TEXT,
            "Keep each field below {MAX_TEXT} characters"
        );
        ensure!(
            !secret(text),
            "This looks like a key or password. A follow-up can become a prompt, so leave it out"
        );
    }
    change(paths, project, |store| {
        let Some(id) = note.id else {
            ensure!(
                store.items.len() < MAX_ITEMS,
                "This project has {MAX_ITEMS} follow-ups. Delete some first"
            );
            let id = store.next;
            store.next += 1;
            store.items.push(Item {
                id,
                kind: note.kind,
                text,
                impact,
                part,
                check,
                sources: note.source.into_iter().collect(),
                saved: now,
                done: false,
                draft: None,
            });
            return Ok(id);
        };
        let item = store.item(id)?;
        // Its sources and its draft stay as they are.
        (item.kind, item.text, item.impact) = (note.kind, text, impact);
        (item.part, item.check, item.saved) = (part, check, now);
        Ok(id)
    })
}
/// The user confirmed that another attempt showed the same thing.
pub fn same(paths: &Paths, project: Id, id: Id, source: Source) -> Result<()> {
    change(paths, project, |store| {
        let item = store.item(id)?;
        ensure!(!item.done, "This follow-up is done. Reopen it first");
        if !item.sources.contains(&source) {
            ensure!(
                item.sources.len() < MAX_SOURCES,
                "This follow-up has {MAX_SOURCES} sources"
            );
            item.sources.push(source);
        }
        Ok(())
    })
}
pub fn finish(paths: &Paths, project: Id, id: Id, done: bool) -> Result<()> {
    change(paths, project, |store| {
        store.item(id)?.done = done;
        Ok(())
    })
}
pub fn delete(paths: &Paths, project: Id, id: Id) -> Result<()> {
    change(paths, project, |store| {
        store.item(id)?;
        store.items.retain(|i| i.id != id);
        Ok(())
    })
}
/// The saved draft of an item, or a new one.
pub(crate) fn draft(
    paths: &Paths,
    project: Id,
    id: Id,
    save: impl FnOnce(Draft) -> Result<Id>,
) -> Result<Id> {
    change(paths, project, |store| {
        let item = store.item(id)?;
        if item.draft.is_none() {
            item.draft = Some(save(item.task(project))?);
        }
        item.draft.context("Missing draft")
    })
}
/// A new version of a linked draft takes over the link.
pub(crate) fn follow(paths: &Paths, project: Id, old: Id, new: Id) -> Result<()> {
    if load(paths, project)?
        .items
        .iter()
        .all(|i| i.draft != Some(old))
    {
        return Ok(());
    }
    change(paths, project, |store| {
        for item in store.items.iter_mut().filter(|i| i.draft == Some(old)) {
            item.draft = Some(new);
        }
        Ok(())
    })
}
/// Removing a project removes its private follow-ups.
pub(crate) fn remove(paths: &Paths, project: Id) -> Result<()> {
    match fs::remove_file(path(paths, project)) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_keep_their_sources_and_one_linked_draft() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths(dir.path().join("data"));
        fs::create_dir(&paths.0).unwrap();
        let source = |worker| Source {
            task: 7,
            worker,
            commit: Some("a".repeat(40)),
        };
        let note = Note {
            text: " Export skips archived orders ".into(),
            impact: "Monthly totals are too low".into(),
            check: "Export 25 orders with 3 archived".into(),
            source: Some(source(700)),
            ..Default::default()
        };
        let id = save(&paths, 1, note.clone(), 10).unwrap();
        same(&paths, 1, id, source(701)).unwrap();
        same(&paths, 1, id, source(701)).unwrap();
        let fixed = Note {
            id: Some(id),
            kind: Kind::Debt,
            source: None,
            ..note.clone()
        };
        save(&paths, 1, fixed, 20).unwrap();
        let item = &list(&paths, 1).unwrap()[0];
        assert_eq!(
            (item.sources.len(), item.kind, item.saved),
            (2, Kind::Debt, 20)
        );
        let task = item.task(1);
        assert!(
            task.description
                .starts_with("Export skips archived orders\n\nImpact: ")
        );
        assert!(
            task.description
                .contains("Found in task #7, worker #701, commit aaaa")
        );
        assert_eq!(task.criteria[0].check, "Export 25 orders with 3 archived");
        assert!(task.work.is_empty());

        // A second request returns the same draft, also after it was edited.
        assert_eq!(draft(&paths, 1, id, |_| Ok(31)).unwrap(), 31);
        follow(&paths, 1, 31, 35).unwrap();
        follow(&paths, 1, 30, 99).unwrap();
        let again = draft(&paths, 1, id, |_| panic!("One draft is enough"));
        assert_eq!(again.unwrap(), 35);

        finish(&paths, 1, id, true).unwrap();
        assert!(same(&paths, 1, id, source(702)).is_err());
        delete(&paths, 1, id).unwrap();
        assert!(finish(&paths, 1, id, false).is_err());
        assert_eq!(save(&paths, 1, note, 30).unwrap(), id + 1);
        let key = Note {
            text: "Rotate sk-1234567890abcdef".into(),
            ..Default::default()
        };
        assert!(save(&paths, 1, key, 40).is_err());
        assert!(save(&paths, 1, Note::default(), 40).is_err());
        assert!(list(&paths, 2).unwrap().is_empty());
        remove(&paths, 1).unwrap();
        assert!(list(&paths, 1).unwrap().is_empty());
    }
}
