//! The atomic rename publishes the entire ordered event stream. A staged file
//! is never a second source of truth, even if it happens to parse successfully.
use crate::{
    config::MOCK,
    engine::*,
    paths::{Paths, read_json, write_json},
    providers,
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::value::{RawValue, to_raw_value};
use std::{collections::BTreeSet, fs, path::Path};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    schema_version: u32,
    revision: Option<Id>,
    crc32: Option<u32>,
    events: Box<RawValue>,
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
        Self::read_journal(paths).with_context(|| {
            format!(
                "Recovery stopped. Preserve {} and its staging files before restoring a valid backup",
                paths.state().display()
            )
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
            2 => ensure!(
                stored.crc32 == Some(crc32fast::hash(raw.as_bytes())),
                "Journal checksum mismatch"
            ),
            version => bail!("Unsupported journal version {version}"),
        }
        let events: Vec<Event> = serde_json::from_str(raw)?;
        ensure!(!events.is_empty(), "Unexpected empty journal");
        if stored.schema_version == 2 {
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
            storage_failed: false,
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
            if w.config.adapter != MOCK {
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

    pub fn commit<T>(
        &mut self,
        paths: &Paths,
        f: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        ensure!(
            !self.storage_failed,
            "Journal durability unknown. Restart the runtime to recover."
        );
        let previous = self.state.clone();
        let len = self.journal.events.len();
        let result = f(self).and_then(|value| {
            if len != self.journal.events.len() {
                let events = to_raw_value(&self.journal.events)?;
                let stored = Envelope {
                    schema_version: 2,
                    revision: Some(self.state.revision),
                    crc32: Some(crc32fast::hash(events.get().as_bytes())),
                    events,
                };
                mark_history(paths)?;
                write_json(&paths.state(), &stored)?;
                // Once rename succeeds, rolling back memory would allow the
                // next transaction to overwrite a potentially durable intent.
                if let Err(err) = sync_directory(paths.state().parent().unwrap()) {
                    self.storage_failed = true;
                    return Err(err.context("Cannot sync journal directory. Restart to recover"));
                }
            }
            Ok(value)
        });
        if result.is_err() && !self.storage_failed {
            self.state = previous;
            self.journal.events.truncate(len);
        }
        result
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
