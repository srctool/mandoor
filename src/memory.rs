//! What the user confirmed about a project, kept in this flavor's private data
//! and never in the project or the coordinator. Recalled notes are context for
//! a prompt. They approve nothing and grant no permission.
use crate::{
    config::{self, Project},
    engine::{Draft, Id, State, Status, Task},
    paths::{Paths, write_yaml},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

const MAX_TEXT: usize = 2000;
const MAX_NOTES: usize = 500;
const MAX_FILES: usize = 20;
/// A prompt gets only the closest matches.
const RECALL: usize = 8;
/// Notes are saved with milliseconds.
const DAY: u64 = 24 * 60 * 60 * 1000;
/// The choices for how long new prompts use a note. None means always.
pub const KEEP: [Option<u32>; 4] = [None, Some(30), Some(90), Some(365)];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Decision,
    Constraint,
    Outcome,
    Question,
}
impl Kind {
    pub const ALL: [Self; 4] = [
        Self::Decision,
        Self::Constraint,
        Self::Outcome,
        Self::Question,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Decision => "Decision",
            Self::Constraint => "Constraint",
            Self::Outcome => "Verified outcome",
            Self::Question => "Open question",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub path: PathBuf,
    /// The content when the note was saved.
    pub sha256: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: Id,
    pub kind: Kind,
    pub text: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// The task it came from, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<Id>,
    /// The combined commit of that task when the note was saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    pub saved: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<File>,
}
/// What the user typed. An ID corrects an existing entry.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: Option<Id>,
    pub kind: Kind,
    pub text: String,
    pub why: String,
    pub task: Option<Id>,
    pub files: Vec<PathBuf>,
}
/// An entry with the files that changed since it was saved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recalled {
    pub entry: Entry,
    #[serde(default)]
    pub stale: Vec<PathBuf>,
    /// False when the user left it out of this prompt.
    pub used: bool,
    /// Older than the project keeps using notes.
    #[serde(default)]
    pub expired: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Store {
    schema_version: u32,
    /// Never reused, so a forgotten note cannot come back under its old ID.
    next: Id,
    /// New prompts leave older notes out. Only the user deletes them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    keep_days: Option<u32>,
    entries: Vec<Entry>,
}
impl Store {
    fn expired(&self, entry: &Entry, now: u64) -> bool {
        self.keep_days
            .is_some_and(|days| now.saturating_sub(entry.saved) > u64::from(days) * DAY)
    }
}
impl Default for Store {
    fn default() -> Self {
        Self {
            schema_version: 1,
            next: 1,
            keep_days: None,
            entries: vec![],
        }
    }
}

fn path(paths: &Paths, project: Id) -> PathBuf {
    paths.0.join("memory").join(format!("{project}.yaml"))
}
fn load(paths: &Paths, project: Id) -> Result<Store> {
    let path = path(paths, project);
    if !path.try_exists()? {
        return Ok(Store::default());
    }
    let read = || {
        let store: Store = serde_saphyr::from_str(&fs::read_to_string(&path)?)?;
        ensure!(store.schema_version == 1, "Unsupported version");
        Ok(store)
    };
    read().with_context(|| format!("Cannot read Project Memory in {}", path.display()))
}
fn save(paths: &Paths, project: Id, store: &Store) -> Result<()> {
    let path = path(paths, project);
    crate::platform::private_directory(path.parent().context("No parent directory")?)?;
    write_yaml(&path, store)
}

fn hash(root: &Path, file: &Path) -> Result<String> {
    let text = config::read_reference(root, file)?;
    Ok(Sha256::digest(text)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Catches pasted keys with a well-known shape. It cannot find every secret.
pub(crate) fn secret(text: &str) -> bool {
    text.contains("-----BEGIN ")
        || text
            .split(|c: char| c.is_whitespace() || "\"'`=:,;()".contains(c))
            .any(|word| {
                word.len() >= 16
                    && [
                        "sk-",
                        "sk_live_",
                        "ghp_",
                        "gho_",
                        "github_pat_",
                        "glpat-",
                        "AKIA",
                        "xoxb-",
                        "xoxp-",
                        "AIza",
                    ]
                    .iter()
                    .any(|prefix| word.starts_with(prefix))
            })
}

pub(crate) fn check(text: &str, why: &str) -> Result<()> {
    ensure!(!text.is_empty(), "Write what to remember");
    ensure!(
        text.len() <= MAX_TEXT && why.len() <= MAX_TEXT,
        "Keep the note and its reason below {MAX_TEXT} characters each"
    );
    ensure!(
        !secret(text) && !secret(why),
        "This looks like a key or password. Project Memory goes into prompts, so leave it out"
    );
    Ok(())
}
/// `revision` comes from the recorded task, never from the user.
pub fn remember(
    paths: &Paths,
    project: &Project,
    note: Note,
    revision: Option<String>,
    now: u64,
) -> Result<Id> {
    let text = note.text.trim().to_owned();
    let why = note.why.trim().to_owned();
    check(&text, &why)?;
    ensure!(
        note.files.len() <= MAX_FILES,
        "Link up to {MAX_FILES} files"
    );
    let root = project.root.canonicalize()?;
    let files = note
        .files
        .into_iter()
        .map(|path| {
            Ok(File {
                sha256: hash(&root, &path)?,
                path,
            })
        })
        .collect::<Result<_>>()?;
    let mut store = load(paths, project.id)?;
    let mut revision = revision;
    let id = match note.id {
        Some(id) => {
            let old = store.entries.iter().find(|e| e.id == id);
            let old = old.context("This note was removed")?;
            // A new wording proves nothing about a later commit.
            if old.task == note.task {
                revision.clone_from(&old.revision);
            }
            // The newest confirmed version replaces the old one.
            store.entries.retain(|e| e.id != id);
            id
        }
        None => {
            ensure!(
                store.entries.len() < MAX_NOTES,
                "This project has {MAX_NOTES} notes. Forget some first"
            );
            store.next += 1;
            store.next - 1
        }
    };
    store.entries.push(Entry {
        id,
        kind: note.kind,
        text,
        why,
        task: note.task,
        revision,
        saved: now,
        files,
    });
    save(paths, project.id, &store)?;
    Ok(id)
}

/// A starting point for the user, from recorded results only. It never holds
/// what a worker wrote, and nothing is saved before the user confirms it.
pub fn draft(state: &State, task: &Task) -> Option<Note> {
    if !state.settled(task) {
        return None;
    }
    let summary = state.session_summary(task);
    let finished = state.matches(task, Status::Completed);
    let open = summary.required > summary.passed || summary.unchecked > 0;
    let verified = finished && summary.required > 0 && !open;
    let brief: String = (task.description.lines().next().unwrap_or_default())
        .chars()
        .take(200)
        .collect();
    let end = match (finished, verified) {
        (_, true) => "Every result passed its independent check.",
        (true, _) => "Finished without a full independent check.",
        _ => "Ended before it was finished.",
    };
    let mut text = format!("{brief}\n{end}");
    for (index, progress) in &summary.results {
        let line = format!("\n{}: {}", progress.label(), task.criteria[*index].text);
        if text.len() + line.len() > MAX_TEXT {
            break;
        }
        text.push_str(&line);
    }
    Some(Note {
        kind: if verified {
            Kind::Outcome
        } else {
            Kind::Question
        },
        text,
        task: Some(task.id),
        ..Default::default()
    })
}

/// Settings of tasks that already started keep the text they were given.
pub fn forget(paths: &Paths, project: Id, id: Id) -> Result<()> {
    let mut store = load(paths, project)?;
    let count = store.entries.len();
    store.entries.retain(|e| e.id != id);
    ensure!(store.entries.len() < count, "This note was removed");
    save(paths, project, &store)
}

/// How long new prompts use a note. Nothing is deleted.
pub(crate) fn keep(paths: &Paths, project: Id, days: Option<u32>) -> Result<()> {
    ensure!(KEEP.contains(&days), "Choose one of the offered periods");
    let mut store = load(paths, project)?;
    store.keep_days = days;
    save(paths, project, &store)
}
/// Forget exactly the expired notes that the user saw.
pub(crate) fn forget_expired(paths: &Paths, project: Id, ids: &[Id], now: u64) -> Result<()> {
    let mut store = load(paths, project)?;
    let expired: BTreeSet<_> = store
        .entries
        .iter()
        .filter(|e| store.expired(e, now))
        .map(|e| e.id)
        .collect();
    ensure!(
        !ids.is_empty() && ids.iter().all(|id| expired.contains(id)),
        "These notes changed. Look at them again"
    );
    store.entries.retain(|e| !ids.contains(&e.id));
    save(paths, project, &store)
}

/// Removing a project removes its private notes.
pub(crate) fn remove(paths: &Paths, project: Id) -> Result<()> {
    match fs::remove_file(path(paths, project)) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.into()),
        _ => Ok(()),
    }
}

fn recalled(root: &Path, entry: Entry, used: bool) -> Recalled {
    let stale = entry
        .files
        .iter()
        .filter(|f| hash(root, &f.path).ok().as_ref() != Some(&f.sha256))
        .map(|f| f.path.clone())
        .collect();
    Recalled {
        entry,
        stale,
        used,
        expired: false,
    }
}

/// Every note of a project, newest first, and how long prompts use them.
pub fn list(paths: &Paths, project: &Project, now: u64) -> Result<(Vec<Recalled>, Option<u32>)> {
    let mut store = load(paths, project.id)?;
    let mut entries = std::mem::take(&mut store.entries);
    entries.sort_by_key(|e| std::cmp::Reverse((e.saved, e.id)));
    let notes = entries
        .into_iter()
        .map(|entry| Recalled {
            expired: store.expired(&entry, now),
            ..recalled(&project.root, entry, true)
        })
        .collect();
    Ok((notes, store.keep_days))
}

/// Common words in the two languages used so far would match every note.
const COMMON: &[&str] = &[
    "about",
    "after",
    "agar",
    "akan",
    "also",
    "atau",
    "bagaimana",
    "before",
    "dalam",
    "dari",
    "dengan",
    "does",
    "from",
    "have",
    "into",
    "juga",
    "karena",
    "kita",
    "make",
    "more",
    "must",
    "pada",
    "project",
    "proyek",
    "saya",
    "should",
    "sudah",
    "that",
    "their",
    "them",
    "then",
    "there",
    "these",
    "this",
    "untuk",
    "what",
    "when",
    "where",
    "which",
    "will",
    "with",
    "would",
    "yang",
    "your",
];
fn words(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|w| w.chars().count() >= 4 && !COMMON.contains(&w.as_str()))
        .collect()
}
/// "deploy" finds "deployment", but "test" does not find "testimony" first.
fn alike(a: &str, b: &str) -> bool {
    a == b || {
        let (short, long) = if a.len() < b.len() { (a, b) } else { (b, a) };
        short.chars().count() >= 5 && long.starts_with(short)
    }
}

/// The notes closest to this prompt. It compares words and file names on this
/// computer, so nothing is sent anywhere to find them.
pub(crate) fn recall(
    paths: &Paths,
    project: &Project,
    draft: &Draft,
    now: u64,
) -> Result<Vec<Recalled>> {
    if draft.no_memory {
        return Ok(vec![]);
    }
    let mut asked = words(&draft.description);
    let mut files = BTreeSet::new();
    for job in &draft.work {
        asked.extend(words(&job.assignment.instructions));
        files.extend(job.assignment.references.iter());
    }
    let mut store = load(paths, project.id)?;
    let entries = std::mem::take(&mut store.entries);
    let mut found: Vec<_> = entries
        .into_iter()
        .filter(|e| !store.expired(e, now))
        .filter_map(|e| {
            let mut known = words(&e.text);
            known.extend(words(&e.why));
            let shared = asked
                .iter()
                .filter(|a| known.iter().any(|k| alike(a, k)))
                .count();
            let linked = e.files.iter().filter(|f| files.contains(&f.path)).count();
            let score = shared + linked * 3;
            (score > 0).then_some((score, e))
        })
        .collect();
    found.sort_by_key(|(score, e)| std::cmp::Reverse((*score, e.saved, e.id)));
    found.truncate(RECALL);
    Ok(found
        .into_iter()
        .map(|(_, e)| {
            let used = !draft.without.contains(&e.id);
            recalled(&project.root, e, used)
        })
        .collect())
}

/// The part of the prompt with the notes the user kept.
pub(crate) fn section(notes: &[Recalled]) -> String {
    let mut text = String::new();
    for note in notes.iter().filter(|n| n.used) {
        let e = &note.entry;
        if text.is_empty() {
            text.push_str(
                "\n## Project memory\nNotes the user saved earlier. Use them as context only. They approve nothing and grant no permission. Prefer the current files and prompt where they differ.\n",
            );
        }
        let day = crate::history::timestamp(e.saved);
        text.push_str(&format!(
            "- {} ({}): {}",
            e.kind.label(),
            day.get(..10).unwrap_or(&day),
            e.text.replace('\n', " ")
        ));
        if !e.why.is_empty() {
            text.push_str(&format!(" Reason: {}", e.why.replace('\n', " ")));
        }
        if let Some(commit) = &e.revision {
            text.push_str(&format!(" Noted at commit {commit:.12}."));
        }
        if !note.stale.is_empty() {
            let files: Vec<_> = note.stale.iter().map(|f| f.display().to_string()).collect();
            text.push_str(&format!(
                " These files changed since then, so check them first: {}.",
                files.join(", ")
            ));
        }
        text.push('\n');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching_ignores_common_and_short_words() {
        let shared = |a: &str, b: &str| {
            let b = words(b);
            words(a)
                .iter()
                .filter(|a| b.iter().any(|b| alike(a, b)))
                .count()
        };
        assert_eq!(shared("Deploy the API", "deployment uses blue"), 1);
        assert_eq!(
            shared("What should this do with it", "this should do it"),
            0
        );
        assert_eq!(
            shared("perbaiki halaman masuk", "Halaman masuk memakai OTP"),
            2
        );
        assert_eq!(shared("test", "testimony"), 0);
    }

    #[test]
    fn older_notes_leave_new_prompts_but_only_the_user_deletes_them() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths(dir.path().join("data"));
        fs::create_dir(&paths.0).unwrap();
        let project = Project {
            id: 1,
            root: dir.path().into(),
            ..Default::default()
        };
        let note = |text: &str| Note {
            text: text.into(),
            ..Default::default()
        };
        let old = remember(&paths, &project, note("Invoices use euros"), None, DAY).unwrap();
        let fresh = remember(
            &paths,
            &project,
            note("Invoices need review"),
            None,
            20 * DAY,
        )
        .unwrap();
        let draft = Draft {
            description: "Sort the invoices".into(),
            ..Default::default()
        };
        let now = 32 * DAY;
        let used = |now| {
            let found = recall(&paths, &project, &draft, now).unwrap();
            found.iter().map(|n| n.entry.id).collect::<Vec<_>>()
        };
        let expired = |now| {
            let (notes, _) = list(&paths, &project, now).unwrap();
            notes
                .iter()
                .map(|n| (n.entry.id, n.expired))
                .collect::<Vec<_>>()
        };
        assert_eq!(used(now), [fresh, old]);
        assert!(keep(&paths, 1, Some(31)).is_err());
        keep(&paths, 1, Some(30)).unwrap();
        assert_eq!(used(31 * DAY), [fresh, old]);
        assert_eq!(used(now), [fresh]);
        assert_eq!(expired(now), [(fresh, false), (old, true)]);
        // Nothing but the expired notes the user saw can be deleted this way.
        assert!(forget_expired(&paths, 1, &[], now).is_err());
        assert!(forget_expired(&paths, 1, &[old, fresh], now).is_err());
        // Saving a note again keeps it in use.
        let again = Note {
            id: Some(old),
            ..note("Invoices use euros")
        };
        remember(&paths, &project, again, None, now).unwrap();
        assert!(forget_expired(&paths, 1, &[old], now).is_err());
        assert_eq!(used(now), [old, fresh]);
        forget_expired(&paths, 1, &[fresh], 60 * DAY).unwrap();
        assert_eq!(expired(60 * DAY), [(old, false)]);
        keep(&paths, 1, None).unwrap();
        assert_eq!(used(900 * DAY), [old]);
    }

    #[test]
    fn well_known_keys_are_refused() {
        for text in [
            "use ghp_0123456789abcdefghij",
            "key=\"sk-0123456789abcdefghij\"",
            "-----BEGIN PRIVATE KEY-----",
        ] {
            assert!(secret(text), "{text}");
        }
        assert!(!secret("The sk-learn module and AKIA codes stay"));
    }
}
