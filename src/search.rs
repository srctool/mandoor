//! Finds past work by what the user still remembers of it. It reads the saved
//! state only, so it also works without a Git history export.
use crate::engine::{Id, State, Task, Worker};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub task: Id,
    /// The attempts that match by themselves, oldest first, and why.
    pub attempts: Vec<(Id, String)>,
}

/// Seven characters are what Git shows for a short commit.
fn commit(word: &str) -> bool {
    (7..=64).contains(&word.len()) && word.bytes().all(|b| b.is_ascii_hexdigit())
}
/// An ID with or without its `#`.
pub fn number(word: &str) -> Option<Id> {
    word.strip_prefix('#').unwrap_or(word).parse().ok()
}
fn about_attempt(w: &Worker, word: &str) -> Option<String> {
    if number(word) == Some(w.id) {
        return Some("Attempt ID".into());
    }
    let workspace = w.workspace.as_ref();
    let commits = [
        ("Result commit", workspace.and_then(|s| s.head.as_ref())),
        ("Started from commit", workspace.map(|s| &s.base)),
        ("Checkpoint", w.checkpoint.as_ref().map(|c| &c.commit)),
        ("Checked commit", w.review.as_ref().map(|r| &r.commit)),
        (
            "Failed commit",
            w.failed_check.as_ref().map(|f| &f.candidate),
        ),
    ];
    if commit(word)
        && let Some((label, id)) = commits
            .into_iter()
            .filter_map(|(label, id)| Some((label, id?)))
            .find(|(_, id)| id.starts_with(word))
    {
        return Some(format!("{label} {}", &id[..id.len().min(12)]));
    }
    // A number is an ID here, never a part of a name.
    let named = number(word).is_none()
        && [&w.config.name, &w.config.role]
            .iter()
            .any(|name| name.to_lowercase().contains(word));
    named.then(|| "Role".into())
}
fn about_task(task: &Task, word: &str) -> bool {
    let commits = task
        .combined
        .iter()
        .flat_map(|c| [&c.repository.base, &c.tip]);
    number(word) == Some(task.id)
        || (commit(word) && commits.into_iter().any(|id| id.starts_with(word)))
        || [&task.project_name, &task.description]
            .iter()
            .any(|text| text.to_lowercase().contains(word))
}

impl State {
    /// Newest tasks first. Every word must match the task or one of its
    /// attempts. Words about attempts must all match the same attempt.
    pub fn search(&self, query: &str) -> Vec<Found> {
        let query = query.to_lowercase();
        let words: Vec<_> = query.split_whitespace().collect();
        if words.is_empty() {
            return vec![];
        }
        let find = |task: &Task| {
            let rest: Vec<_> = (words.iter().copied())
                .filter(|word| !about_task(task, word))
                .collect();
            let attempts: Vec<_> = (task.workers.iter().filter_map(|id| self.workers.get(id)))
                .filter(|w| rest.iter().all(|word| about_attempt(w, word).is_some()))
                .filter_map(|w| {
                    let mut why: Vec<_> = words
                        .iter()
                        .filter_map(|word| about_attempt(w, word))
                        .collect();
                    why.dedup();
                    (!why.is_empty()).then(|| (w.id, why.join(" · ")))
                })
                .collect();
            (rest.is_empty() || !attempts.is_empty()).then_some(Found {
                task: task.id,
                attempts,
            })
        };
        self.tasks.values().rev().filter_map(find).collect()
    }
}
