//! The atomic rename publishes the entire ordered event stream. A staged file
//! is never a second source of truth, even if it happens to parse successfully.
use crate::{
    config::MOCK,
    engine::*,
    paths::{Paths, read_json, write_json},
    providers,
    texts::{self, Texts},
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::value::{RawValue, to_raw_value};
use std::{collections::BTreeSet, fs, mem, path::Path};

/// Raise this whenever a saved event changes, including a new kind of event.
/// An older build then refuses the file by its version, before reading events
/// that it cannot know. `tests/formats.rs` fails until both agree.
pub const JOURNAL: u32 = 9;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    schema_version: u32,
    /// The build that wrote the file, for the message in an older one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    build: Option<String>,
    revision: Option<Id>,
    crc32: Option<u32>,
    /// Worker contexts that the events refer to. Each key is its checksum.
    #[serde(default, skip_serializing_if = "Texts::is_empty")]
    texts: Texts,
    events: Box<RawValue>,
}

/// All that this build may read from a journal of a later version.
#[derive(Deserialize)]
struct Header {
    schema_version: u32,
    #[serde(default)]
    build: Option<String>,
}

/// Work that happened but is not safely on disk. Its source cannot report it
/// again, so it stays here until a save works. `Engine::state` keeps showing
/// the last saved state meanwhile.
pub(crate) struct Held {
    state: State,
    events: Vec<Event>,
    why: String,
}
struct SaveError {
    error: anyhow::Error,
    /// The new file is in place, but may not survive a power loss.
    published: bool,
}

fn sync_directory(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    fs::File::open(dir)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

impl Engine {
    pub fn load(paths: &Paths) -> Result<Self> {
        Self::read_journal(paths).map_err(|err| {
            let file = paths.state();
            match read_json::<Header>(&file) {
                Ok(newer) if newer.schema_version > JOURNAL => anyhow!(
                    "The saved work in {} comes from a newer Mandoor{}. Open that version. Nothing was changed.",
                    file.display(),
                    newer.build.map_or_else(String::new, |v| format!(" ({v})"))
                ),
                _ => err.context(format!(
                    "Recovery stopped. Preserve {} and its staging files before restoring a valid backup",
                    file.display()
                )),
            }
        })
    }

    fn read_journal(paths: &Paths) -> Result<Self> {
        let path = paths.state();
        let dir = path.parent().unwrap();
        if !path.try_exists()? {
            if dir.try_exists()? {
                for entry in fs::read_dir(dir)? {
                    let name = entry?.file_name();
                    ensure!(
                        name != "history.started"
                            && !name.to_string_lossy().starts_with(".state.json-"),
                        "Missing committed journal"
                    );
                }
            }
            return Ok(Self::default());
        }
        let stored: Envelope = read_json(&path)?;
        let raw = stored.events.get();
        match stored.schema_version {
            1 => ensure!(
                stored.revision.is_none() && stored.crc32.is_none(),
                "Unexpected v1 fields"
            ),
            2..=JOURNAL => ensure!(
                stored.crc32 == Some(crc32fast::hash(raw.as_bytes())),
                "Journal checksum mismatch"
            ),
            version => bail!("Unsupported journal version {version}"),
        }
        let events: Vec<Event> = texts::supply(stored.texts, || serde_json::from_str(raw))??;
        ensure!(!events.is_empty(), "Unexpected empty journal");
        if stored.schema_version >= 2 {
            ensure!(
                stored.revision == Some(events.len() as Id),
                "Incomplete journal"
            );
        }
        let mut state = State::default();
        for event in &events {
            // Live subscribers may receive duplicates. Persisted IDs must be contiguous.
            ensure!(
                event.id == state.revision + 1,
                "Invalid event sequence after {}",
                state.revision
            );
            state
                .apply(event)
                .with_context(|| format!("Invalid event {}", event.id))?;
        }
        Ok(Self {
            state,
            journal: Journal { events },
            ..Self::default()
        })
    }

    /// Called only by the owner of the runtime lock. Reading a live journal
    /// for diagnostics must never mutate it or change any worker timers.
    pub fn recover(paths: &Paths, now: u64) -> Result<(Self, BTreeSet<Id>)> {
        let mut engine = Self::load(paths)?;
        if engine.state.revision != 0 {
            mark_history(paths)?;
        }
        let mut recovered = BTreeSet::new();
        let mut unknown = Vec::new();
        // Pre-binding journals cannot prove the input of an unfinished Git check.
        let unbound = engine
            .state
            .workers
            .values()
            .filter(|w| {
                !w.status().terminal()
                    && w.status() != Status::Queued
                    && w.review.is_none()
                    && engine.state.review_tip(w).is_some()
            })
            .map(|w| w.id)
            .collect::<Vec<_>>();
        for w in engine
            .state
            .workers
            .values_mut()
            .filter(|w| !w.status().terminal())
        {
            recovered.insert(w.id);
            if providers::external(&w.config.adapter)
                && (w.status() == Status::Queued || w.quota_blocked())
            {
                // Queued attempts have no side effects. Only the scheduler may
                // admit them, after which the pinned CLI is checked again.
                continue;
            }
            if !w.config.can().simulated {
                if w.status() != Status::Interrupted {
                    unknown.push(w.id);
                }
            } else if matches!(w.status(), Status::Running | Status::RateLimited) {
                // Offline time is not execution. Keep pending requests' original age.
                w.progress.since = now;
            }
        }
        // Expiry is absolute. Reconcile before the first client sees the
        // restored queue, even if project settings have since changed.
        let expired = engine.state.workers.values().any(|w| {
            w.config.adapter == MOCK && w.progress.request.as_ref().is_some_and(|r| r.expired(now))
        });
        let sent = engine
            .state
            .tasks
            .values()
            .flat_map(|t| &t.updates)
            .flat_map(|u| &u.deliveries)
            .any(|d| d.receipt == crate::steer::Receipt::Sent);
        if !unknown.is_empty() || !unbound.is_empty() || expired || sent {
            engine.commit(paths, |e| {
                e.lose_receipts(now)?;
                for id in unbound {
                    let message = "No combined revision was recorded for this check. Retry it before release.";
                    e.transition_because(id, now, Status::Failed, message, None, Some(Reason::new(Author::Rule, message)))?;
                }
                e.expire_mock_requests(now)?;
                for id in unknown {
                    let worker = e.state.worker(id)?;
                    if providers::external(&worker.config.adapter)
                        && worker.backend_pid.is_none()
                        && worker.backend_session.is_none()
                    {
                        let message = format!(
                            "{} prompt never dispatched. Review again after restart.",
                            providers::label(&worker.config.adapter)
                        );
                        e.transition(id, now, Status::Cancelled, &message, None)?;
                        continue;
                    }
                    e.transition(
                        id,
                        now,
                        Status::Interrupted,
                        "Backend unavailable. Verify the session before releasing its slot.",
                        None,
                    )?;
                }
                Ok(())
            })?;
        }
        Ok((engine, recovered))
    }

    /// For commands. If saving fails, nothing happened and the user may retry.
    pub fn commit<T>(
        &mut self,
        paths: &Paths,
        f: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        self.transact(paths, f, false)
    }

    /// For results that workers report only once. If saving fails, they are
    /// held for `save_held`, and `unsaved` tells why.
    pub(crate) fn absorb(
        &mut self,
        paths: &Paths,
        f: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        self.transact(paths, f, true)
    }

    fn transact<T>(
        &mut self,
        paths: &Paths,
        f: impl FnOnce(&mut Self) -> Result<T>,
        keep: bool,
    ) -> Result<T> {
        if let Some(why) = self.unsaved() {
            bail!("Mandoor cannot save right now, so nothing was changed. {why}");
        }
        let len = self.journal.events.len();
        let mut previous = Some((self.state.clone(), len));
        if keep {
            self.base = previous.take();
        }
        let result = f(self);
        let (previous, _) = previous.or(self.base.take()).context("Nested save")?;
        let failure = match result {
            Ok(value) if len == self.journal.events.len() => return Ok(value),
            Ok(value) => match self.write(paths) {
                Ok(()) => return Ok(value),
                Err(failure) => failure,
            },
            Err(err) => {
                self.state = previous;
                self.journal.events.truncate(len);
                return Err(err);
            }
        };
        let events = self.journal.events.split_off(len);
        let state = mem::replace(&mut self.state, previous);
        // A published file already holds these events. Dropping them here
        // would let the next save overwrite a possibly durable intent.
        if keep || failure.published {
            self.held = Some(Held {
                state,
                events,
                why: format!("{:#}", failure.error),
            });
        }
        Err(failure.error.context(if failure.published {
            "Mandoor could not confirm that this was saved. It takes effect once saving works"
        } else {
            "Mandoor could not save this, so nothing was changed"
        }))
    }

    pub(crate) fn unsaved(&self) -> Option<&str> {
        self.held.as_ref().map(|h| h.why.as_str())
    }

    /// Save what is held, exactly once and before anything else may change.
    pub(crate) fn save_held(&mut self, paths: &Paths) -> Result<()> {
        let Some(mut held) = self.held.take() else {
            return Ok(());
        };
        let len = self.journal.events.len();
        self.journal.events.append(&mut held.events);
        if let Err(failure) = self.write(paths) {
            held.events = self.journal.events.split_off(len);
            held.why = format!("{:#}", failure.error);
            self.held = Some(held);
            return Err(failure.error);
        }
        self.state = held.state;
        Ok(())
    }

    fn write(&self, paths: &Paths) -> Result<(), SaveError> {
        let publish = || {
            let (events, texts) = texts::collect(|| to_raw_value(&self.journal.events));
            let events = events?;
            let stored = Envelope {
                schema_version: JOURNAL,
                build: Some(env!("CARGO_PKG_VERSION").into()),
                revision: self.journal.events.last().map(|e| e.id),
                crc32: Some(crc32fast::hash(events.get().as_bytes())),
                texts,
                events,
            };
            mark_history(paths)?;
            write_json(&paths.state(), &stored)
        };
        publish().map_err(|error| SaveError {
            error,
            published: false,
        })?;
        sync_directory(paths.state().parent().unwrap()).map_err(|error| SaveError {
            error: error.context("Cannot sync the journal folder"),
            published: true,
        })
    }

    /// One worker's part of `absorb`. If it fails, only that part is undone and
    /// only that worker stops, so the results of others are kept. Returns
    /// whether the step stands. A direct caller gets the error instead.
    pub(crate) fn isolated(
        &mut self,
        id: Id,
        now: u64,
        step: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<bool> {
        let mark = self.journal.events.len();
        let Err(err) = step(self) else {
            return Ok(true);
        };
        let Some((base, len)) = &self.base else {
            return Err(err);
        };
        let mut state = base.clone();
        self.journal.events.truncate(mark);
        for event in &self.journal.events[*len..] {
            state.apply(event)?;
        }
        self.state = state;
        self.set_aside(id, now, &format!("{err:#}"))?;
        Ok(false)
    }

    fn set_aside(&mut self, id: Id, now: u64, why: &str) -> Result<()> {
        let text = format!("Mandoor could not record the next step of this worker. {why}");
        // A step that fails on every tick is logged once.
        if self.problems.get(&id) != Some(&text) {
            crate::logs::note(format_args!("Worker {id}: {text}"));
            self.problems.insert(id, text.clone());
        }
        let w = self.state.worker(id)?;
        if w.merging()
            && let Some(mut workspace) = w.workspace.clone()
        {
            workspace.blocked = Some(text);
            return self.record(now, Change::Workspace(id, workspace));
        }
        // Nobody confirmed that a dispatched process or a kill has ended.
        let status = match w.status() {
            Status::Interrupted => return Ok(()),
            s if s.terminal() => return Ok(()),
            Status::Stopping => Status::Interrupted,
            _ if w.backend_pid.is_some() => Status::Interrupted,
            _ => Status::Failed,
        };
        let reason = Some(Reason::new(Author::Rule, text.clone()));
        self.transition_because(id, now, status, &text, None, reason)
    }
}

// Distinguish first launch from a missing state.json after an earlier write.
fn mark_history(paths: &Paths) -> Result<()> {
    let marker = paths.0.join("runtime/history.started");
    if !marker.try_exists()? {
        fs::File::create_new(&marker)?.sync_all()?;
        sync_directory(marker.parent().unwrap())?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::config::{Assignment, Coordinator, Project};

    /// One project per scenario, each with one slot.
    pub(crate) fn lab(
        scenarios: &[Scenario],
    ) -> (tempfile::TempDir, Paths, Coordinator, Engine, Vec<Id>) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::create_dir(root.join("roles")).unwrap();
        for (name, text) in [
            ("roles/qa.md", "# Tester"),
            ("agent.md", "Check scope"),
            (
                "coordinator.yaml",
                "schema_version: 1\nname: Lab\ninstructions: agent.md\nrules: []\nworkers_dir: roles\nagents: []\n",
            ),
        ] {
            fs::write(root.join(name), text).unwrap();
        }
        let paths = Paths(root.join("data"));
        paths.prepare().unwrap();
        let c = Coordinator::select(&paths, &root).unwrap();
        let mut engine = Engine::default();
        let mut projects = vec![];
        for (i, scenario) in scenarios.iter().enumerate() {
            let name = format!("p{i}");
            fs::create_dir(root.join(&name)).unwrap();
            let project = Project {
                root: root.join(&name),
                name,
                agent: Some(MOCK.into()),
                max_workers: Some(1),
                ..Default::default()
            };
            let id = engine.save_project(project, 0).unwrap();
            submit(&mut engine, &c, id, *scenario);
            projects.push(id);
        }
        engine.commit(&paths, |e| e.tick(1)).unwrap();
        (dir, paths, c, engine, projects)
    }
    fn submit(engine: &mut Engine, c: &Coordinator, project: Id, scenario: Scenario) -> Id {
        let work = Work {
            assignment: Assignment {
                role: "qa".into(),
                ..Default::default()
            },
            scenario,
            ..Default::default()
        };
        let draft = Draft {
            project,
            description: "Test".into(),
            work: vec![work],
            ..Default::default()
        };
        let task = engine.submit(c, draft, 0).unwrap();
        engine.state.tasks[&task].workers[0]
    }

    #[test]
    fn a_broken_worker_stops_alone_and_the_others_keep_their_results() {
        use Scenario::{Complete, Input};
        let (_dir, paths, c, mut engine, projects) = lab(&[Complete, Input]);
        let queued = submit(&mut engine, &c, projects[0], Complete);
        // Damage that no command can cause: an edit without a repository.
        engine.state.workers.get_mut(&queued).unwrap().scenario = Scenario::Edit;
        let status = |e: &Engine, p: usize| {
            let mut all = e.state.workers.values();
            all.find(|w| w.project == projects[p]).unwrap().status()
        };
        engine.absorb(&paths, |e| e.tick(10_000)).unwrap();
        assert_eq!(status(&engine, 0), Status::Completed);
        assert_eq!(status(&engine, 1), Status::WaitingInput);
        let broken = engine.state.worker(queued).unwrap();
        assert_eq!(broken.status(), Status::Failed);
        assert!(broken.progress.message.contains("Missing repository"));
        // Nothing of the failed step remains, and the slot is free.
        assert!(broken.workspace.is_none());
        assert_eq!(engine.state.usage(projects[0]), (0, 0));
        let revision = engine.state.revision;
        engine.absorb(&paths, |e| e.tick(10_001)).unwrap();
        assert_eq!(engine.state.revision, revision, "Reported more than once");
        // A command still fails as a whole, without touching any worker.
        let other = submit(&mut engine, &c, projects[0], Input);
        engine.state.workers.get_mut(&other).unwrap().scenario = Scenario::Edit;
        engine
            .state
            .workers
            .get_mut(&other)
            .unwrap()
            .progress
            .status = Status::Queued;
        assert!(engine.commit(&paths, |e| e.schedule(10_002)).is_err());
        assert_eq!(engine.state.worker(other).unwrap().status(), Status::Queued);
    }

    #[cfg(unix)]
    #[test]
    fn results_wait_in_memory_until_the_journal_can_be_saved() {
        use std::os::unix::fs::PermissionsExt;
        let (_dir, paths, _, mut engine, projects) = lab(&[Scenario::Complete]);
        let id = *engine.state.workers.keys().next().unwrap();
        let folder = paths.state().parent().unwrap().to_owned();
        let access = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
        let before = fs::read(paths.state()).unwrap();
        access(0o500);
        // A command simply did not happen.
        let mut renamed = engine.state.projects[&projects[0]].clone();
        renamed.name = "Renamed".into();
        let err = engine.commit(&paths, |e| e.save_project(renamed.clone(), 2));
        assert!(err.unwrap_err().to_string().contains("nothing was changed"));
        assert!(engine.unsaved().is_none());

        assert!(engine.absorb(&paths, |e| e.tick(10_000)).is_err());
        assert!(engine.unsaved().unwrap().contains("denied"));
        assert!(engine.save_held(&paths).is_err());
        // Clients keep seeing the last saved state, and nothing may overtake.
        assert_eq!(engine.state.worker(id).unwrap().status(), Status::Running);
        assert!(
            engine
                .commit(&paths, |e| e.save_project(renamed, 3))
                .is_err()
        );
        access(0o700);
        assert_eq!(fs::read(paths.state()).unwrap(), before);
        engine.save_held(&paths).unwrap();
        assert!(engine.unsaved().is_none());
        assert_eq!(engine.state.worker(id).unwrap().status(), Status::Completed);
        let saved = Engine::load(&paths).unwrap();
        assert_eq!(saved.state.revision, engine.state.revision);
        assert_eq!(saved.state.projects[&projects[0]].name, "p0");
    }

    #[test]
    fn a_shared_context_is_saved_once_and_verified() {
        use Scenario::Input;
        let (dir, paths, _, mut engine, projects) = lab(&[Input, Input, Input]);
        let long = "Keep the change inside the reviewed scope. ".repeat(50);
        fs::write(dir.path().join("agent.md"), &long).unwrap();
        let c = Coordinator::selected(&paths).unwrap().unwrap();
        engine
            .commit(&paths, |e| {
                for id in projects {
                    submit(e, &c, id, Input);
                }
                Ok(())
            })
            .unwrap();
        let text = fs::read_to_string(paths.state()).unwrap();
        assert_eq!(text.matches(long.trim()).count(), 1);
        let loaded = Engine::load(&paths).unwrap();
        // Clients still get the whole text.
        let sent = serde_json::to_string(&loaded.state).unwrap();
        assert_eq!(sent, serde_json::to_string(&engine.state).unwrap());
        assert_eq!(sent.matches(long.trim()).count(), 3);
        for (from, to) in [
            ("reviewed scope", "altered scope"),
            ("\"texts\"", "\"gone\""),
        ] {
            fs::write(paths.state(), text.replacen(from, to, 1)).unwrap();
            assert!(Engine::load(&paths).is_err(), "{to}");
        }
    }
}
