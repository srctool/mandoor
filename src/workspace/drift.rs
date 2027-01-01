//! Watches the files of running writers. Changes outside the write scope give
//! the user a reason to look. They never stop, pause or fail the work.
use super::{Paths, tree, worktree};
use crate::engine::*;
use anyhow::Result;
use std::{
    collections::BTreeMap,
    thread,
    time::{Duration, Instant},
};

const INTERVAL: Duration = Duration::from_secs(1);
/// Enough to judge by, without filling the journal.
const MAX_FILES: usize = 20;

#[derive(Default)]
pub(super) struct Drift {
    running: BTreeMap<Id, thread::JoinHandle<Result<Vec<String>>>>,
    last: BTreeMap<Id, Instant>,
}
fn watched(w: &Worker) -> bool {
    w.status() == Status::Running
        && w.scenario.edits()
        && !w.scope.is_empty()
        && w.off_track.len() < MAX_FILES
        && w.workspace.as_ref().is_some_and(|w| w.head.is_none())
}

impl Drift {
    pub fn start(&mut self, state: &State, paths: &Paths) {
        self.last
            .retain(|id, _| state.workers.get(id).is_some_and(watched));
        for w in state.workers.values().filter(|w| watched(w)) {
            let recent = self.last.get(&w.id);
            if self.running.contains_key(&w.id) || recent.is_some_and(|t| t.elapsed() < INTERVAL) {
                continue;
            }
            let Some(combined) = &state.tasks[&w.task].combined else {
                continue;
            };
            let root = combined.repository.root.clone();
            // A worker that took over a checkpoint answers for its own changes.
            let base = match (&w.checkpoint, &w.workspace) {
                (Some(point), _) => point.commit.clone(),
                (None, Some(workspace)) => workspace.base.clone(),
                (None, None) => continue,
            };
            let (tree, scope) = (tree(paths, w.task, Some(w.id)), w.scope.clone());
            self.last.insert(w.id, Instant::now());
            self.running.insert(
                w.id,
                thread::spawn(move || {
                    let found = worktree::progress(&root, &tree, &base)?;
                    let files = [found.files, found.left].concat();
                    Ok(worktree::outside(&scope, &files))
                }),
            );
        }
    }
    pub fn collect(&mut self, engine: &mut Engine, now: u64) -> Result<()> {
        let ready: Vec<_> = self
            .running
            .iter()
            .filter(|(_, job)| job.is_finished())
            .map(|(id, _)| *id)
            .collect();
        for id in ready {
            let result = self.running.remove(&id).unwrap().join();
            // The commit at the end is checked again, so a failed look at a
            // worktree that is still changing needs no report.
            let Ok(Ok(mut files)) = result else {
                continue;
            };
            let w = engine.state.worker(id)?;
            files.retain(|file| !w.off_track.contains(file));
            files.truncate(MAX_FILES - w.off_track.len().min(MAX_FILES));
            if watched(w) && !files.is_empty() {
                engine.isolated(id, now, |e| e.record(now, Change::OffTrack(id, files)))?;
            }
        }
        Ok(())
    }
}
