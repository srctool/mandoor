//! Private Unix socket per flavor. Only this process can append runtime events.
use crate::{
    accounts::{self, Account},
    codex::{Binary, Pool},
    config::*,
    engine::*,
    history,
    paths::{APP_ID, Paths},
    platform::{UnixListener, UnixStream, detach},
    preflight::{self, Check, Report},
    providers::{Installation, Installations, Pins, Provider},
    worktree::Repository,
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::value::{RawValue, to_raw_value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const HISTORY_RETRY: Duration = Duration::from_secs(5);
const STORAGE_RETRY: Duration = Duration::from_secs(1);

/// Raise this whenever a command, a response or the state inside it changes.
/// The window and the runtime are separate processes, so after an update they
/// can come from different builds. `tests/formats.rs` fails until both agree.
pub const PROTOCOL: u32 = 1;
const BUILD: &str = env!("CARGO_PKG_VERSION");

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Action {
    Get,
    /// Everything recorded about one task, for reading.
    Timeline(Id),
    Poll(u64, u64),
    Select(PathBuf),
    SelectGit {
        url: String,
        path: PathBuf,
    },
    ConfigureCodex(Option<PathBuf>),
    ConfigureProvider(Provider, Option<Installation>),
    SetSounds(crate::sounds::Sounds),
    AddAccount(Account),
    RemoveAccount(String),
    ReviewAccount {
        worker: Id,
        account: Option<String>,
    },
    Reload,
    /// Every note of one project.
    Memory(Id),
    Remember(Id, crate::memory::Note),
    /// How many days new prompts use a note. None means always.
    KeepNotes(Id, Option<u32>),
    ForgetExpired(Id, Vec<Id>),
    Forget {
        project: Id,
        note: Id,
    },
    Save(Project),
    Remove(Id),
    Preview(Draft),
    LaunchReviewed(Id),
    Launch(Draft),
    ReadOnly(Draft),
    DiscardReview(Id),
    Reply(Reply),
    Cancel(Id),
    /// End a worker, or everything in the task, without waiting for it.
    Kill {
        task: Id,
        worker: Option<Id>,
    },
    KillReason {
        task: Id,
        text: String,
    },
    /// Read what killed work would get when it starts again.
    OfferRestart {
        task: Id,
        worker: Option<Id>,
        correction: String,
    },
    OfferReturn {
        task: Id,
        criterion: usize,
        correction: String,
    },
    Return(Box<crate::criteria::Return>),
    ReviewPlan(crate::replan::Plan),
    Replan(Box<crate::replan::Review>),
    /// One worker, or everything in the task that has not ended.
    Pause {
        task: Id,
        worker: Option<Id>,
    },
    Continue {
        task: Id,
        worker: Option<Id>,
    },
    /// Read exactly what the chosen workers would receive.
    ReviewUpdate(crate::steer::Draft),
    SendUpdate(Box<crate::steer::Review>),
    /// Read what killed work left in its worktrees.
    ViewChanges(Id),
    /// Delete exactly those worktrees and branches.
    DiscardChanges(Box<crate::kill::Changes>),
    /// Accept a restart exactly as it was shown.
    Restart(Box<crate::kill::Restart>),
    CancelWorker {
        worker: Id,
        session: Id,
    },
    CloseInterrupted(Id),
    Resume(Id),
    Acknowledge(Id),
    Retry(Id),
    /// Retry with another role.
    Reassign(Id, String),
    /// Read the checkpoint and the context another agent would get.
    OfferHandoff {
        worker: Id,
        agent: String,
    },
    /// Accept an offer exactly as it was shown.
    HandOff(Box<crate::handoff::Offer>),
    /// Combine a worker's changes outside its write scope.
    AcceptChanges(Id),
    /// Remove an ended attempt's worktree if nothing would be lost.
    RemoveWorktree(Id),
    /// Approve or reject the exact candidate that the user reviewed.
    Release {
        task: Id,
        candidate: String,
        approved: bool,
    },
    ExitIfIdle,
}
#[derive(Default, Debug, Serialize, Deserialize)]
pub struct View {
    #[serde(default)]
    pub sounds: crate::sounds::Sounds,
    #[serde(default)]
    pub provider_clis: Installations,
    #[serde(default)]
    pub codex_accounts: Vec<Account>,
    #[serde(default)]
    pub codex_cli: Option<PathBuf>,
    pub coordinator: Option<Coordinator>,
    /// The saved folder, even when it is missing or cannot be validated.
    #[serde(default)]
    pub selection: Option<PathBuf>,
    #[serde(default)]
    pub repository: Option<String>,
    pub warning: Option<String>,
    pub state: State,
    #[serde(default)]
    pub recovered: BTreeSet<Id>,
    pub generation: u64,
}
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Response {
    #[serde(default)]
    pub protocol: u32,
    #[serde(default)]
    pub build: String,
    /// Why finished work is waiting to be saved. Nothing new starts meanwhile.
    #[serde(default)]
    pub storage: Option<String>,
    #[serde(default)]
    pub heartbeat_ms: u64,
    #[serde(default)]
    pub health: BTreeMap<Id, crate::codex::Health>,
    /// Projects whose latest summary could not be written.
    #[serde(default)]
    pub history: BTreeMap<Id, String>,
    pub view: Option<View>,
    pub preview: Option<Vec<Resolved>>,
    #[serde(default)]
    pub checks: Vec<Check>,
    pub review_id: Option<Id>,
    /// A local context preview never carries a capability to launch.
    #[serde(default)]
    pub preview_only: bool,
    /// Notes for a review, or every note of a project.
    #[serde(default)]
    pub memory: Vec<crate::memory::Recalled>,
    #[serde(default)]
    pub keep_days: Option<u32>,
    /// What the reviewed brief leaves open or answers.
    #[serde(default)]
    pub questions: Vec<crate::interview::Question>,
    #[serde(default)]
    pub suggestions: Vec<crate::suggest::Suggestion>,
    #[serde(default)]
    pub timeline: Option<crate::timeline::Timeline>,
    #[serde(default)]
    pub handoff: Option<Box<crate::handoff::Offer>>,
    #[serde(default)]
    pub restart: Option<Box<crate::kill::Restart>>,
    #[serde(default)]
    pub changes: Option<Box<crate::kill::Changes>>,
    #[serde(default)]
    pub update: Option<Box<crate::steer::Review>>,
    #[serde(default)]
    pub returning: Option<Box<crate::criteria::Return>>,
    #[serde(default)]
    pub replan: Option<Box<crate::replan::Review>>,
    pub saved: Option<Id>,
    pub error: Option<String>,
}
// Keep only the latest review in memory. A stale window must review again.
struct Review {
    answers: Vec<crate::memory::Note>,
    switch: Option<Id>,
    roles: Vec<String>,
    pins: Pins,
    repository: Option<Repository>,
    draft: Draft,
    configs: Vec<Resolved>,
    project_name: String,
    root: PathBuf,
    limit: u16,
    mock_reply_timeout_seconds: Option<std::num::NonZeroU32>,
    check: Option<String>,
}
struct Service {
    codex_accounts: Vec<Account>,
    provider_clis: Installations,
    codex_cli: Option<PathBuf>,
    idle_warning_seconds: u32,
    sounds: crate::sounds::Sounds,
    pool: Pool,
    workspaces: crate::workspace::Pool,
    exiting: bool,
    review: Option<Review>,
    paths: Paths,
    engine: Engine,
    recovered: BTreeSet<Id>,
    coordinator: Option<Coordinator>,
    selection: Option<PathBuf>,
    repository: Option<String>,
    warning: Option<String>,
    generation: u64,
    history: BTreeMap<Id, (Instant, String)>,
    /// The last attempt to save work that is held in memory.
    save: Instant,
}
impl Service {
    fn open(paths: Paths) -> Result<Self> {
        let (engine, recovered) = Engine::recover(&paths, now())?;
        let mut service = Self {
            codex_accounts: vec![],
            provider_clis: Default::default(),
            codex_cli: None,
            idle_warning_seconds: IDLE_WARNING_SECONDS,
            sounds: Default::default(),
            pool: Pool::default(),
            workspaces: Default::default(),
            exiting: false,
            review: None,
            engine,
            recovered,
            paths,
            coordinator: None,
            selection: None,
            repository: None,
            warning: None,
            generation: now(),
            history: BTreeMap::new(),
            save: Instant::now(),
        };
        service.reload();
        if let Err(err) = crate::attachments::clean(&service.paths, &service.engine.state) {
            crate::logs::note(format_args!("Cannot remove old attachments: {err:#}"));
        }
        Ok(service)
    }
    fn reload(&mut self) {
        self.review = None;
        self.generation += 1;
        self.load_preferences();
        match Coordinator::selected(&self.paths) {
            Ok(c) => {
                self.coordinator = c;
                self.warning = None;
            }
            Err(err) => self.warning = Some(format!("{err:#}")),
        }
    }
    fn load_preferences(&mut self) {
        let settings = Settings::load(&self.paths).ok().flatten().map(|(_, s)| s);
        self.idle_warning_seconds = settings
            .as_ref()
            .and_then(|s| s.idle_warning_seconds)
            .map_or(IDLE_WARNING_SECONDS, |v| v.get());
        self.sounds = settings
            .as_ref()
            .map(|s| s.sounds.clone())
            .unwrap_or_default();
        self.selection = settings.as_ref().map(|s| s.coordinator.path.clone());
        self.repository = settings.as_ref().and_then(|s| s.coordinator.url.clone());
        self.codex_accounts = settings
            .as_ref()
            .map(|s| s.codex_accounts.clone())
            .unwrap_or_default();
        self.provider_clis = settings
            .as_ref()
            .map(|s| s.provider_clis.clone())
            .unwrap_or_default();
        self.codex_cli = settings.and_then(|s| s.codex_cli);
    }
    /// Errors never change a task. Its journal entry remains until a retry works.
    fn save_history(&mut self) -> Result<()> {
        let state = &self.engine.state;
        self.history
            .retain(|id, _| state.projects.get(id).is_some_and(|p| p.history.is_some()));
        let mut saved = vec![];
        for task in state.unsaved_history() {
            let waiting = self
                .history
                .get(&task.project)
                .is_some_and(|(at, _)| at.elapsed() < HISTORY_RETRY);
            if waiting {
                continue;
            }
            let folder = task.history.as_ref().context("Missing history folder")?;
            let result =
                history::destination(&self.paths, state, self.selection.as_deref(), folder)
                    .and_then(|folder| {
                        let commits =
                            task.history_commit && state.projects[&task.project].history_commit;
                        if commits {
                            history::check_repository(state, &folder)?;
                        }
                        let timeline = crate::timeline::build(&self.engine.journal.events, task.id);
                        let file = history::save(state, task, &timeline, &folder)?;
                        if commits {
                            history::commit(&folder, &file, task.id)?;
                        }
                        Ok(())
                    });
            match result {
                Ok(_) => {
                    self.history.remove(&task.project);
                    saved.push(task.id);
                }
                Err(err) => {
                    self.history
                        .insert(task.project, (Instant::now(), format!("{err:#}")));
                }
            }
        }
        if saved.is_empty() {
            return Ok(());
        }
        let projects: Vec<_> = saved.iter().map(|id| state.tasks[id].project).collect();
        let result = self.engine.commit(&self.paths, |engine| {
            for id in saved {
                engine.record(now(), Change::HistorySaved(id))?;
            }
            Ok(())
        });
        // The summaries exist. The next attempt finds the same files.
        if let Err(err) = result {
            let error = format!("{err:#}");
            for id in projects {
                self.history.insert(id, (Instant::now(), error.clone()));
            }
        }
        Ok(())
    }
    /// One turn of the scheduler. Returns whether any work is left.
    fn advance(&mut self) -> Result<bool> {
        if self.engine.unsaved().is_some() {
            if self.save.elapsed() < STORAGE_RETRY {
                return Ok(true);
            }
            self.save = Instant::now();
            if self.engine.save_held(&self.paths).is_err() {
                return Ok(true);
            }
            crate::logs::note(format_args!("The journal was saved again"));
            self.saved();
        }
        self.save_history()?;
        if self.engine.state.idle() {
            // A summary may have left the journal unconfirmed.
            return Ok(self.engine.unsaved().is_some());
        }
        let result = self.engine.absorb(&self.paths, |engine| {
            let at = now();
            self.pool.poll(engine, &self.paths, at)?;
            self.workspaces.collect(engine, at)?;
            let pool = &self.workspaces;
            engine.confirm_kills(at, |task, id| pool.working(task, id))?;
            engine.confirm_pauses(at, |task, id| pool.working(task, id))?;
            engine.tick(at)
        });
        match result {
            Ok(()) => self.saved(),
            // Workers may have ended by now and cannot report it again. Keep
            // their results, and let nothing else happen before they are saved.
            Err(err) if self.engine.unsaved().is_some() => {
                crate::logs::note(format_args!("Cannot save the journal: {err:#}"));
                self.save = Instant::now();
            }
            Err(err) => return Err(err),
        }
        Ok(true)
    }
    /// Only saved state may cause effects outside the runtime.
    fn saved(&mut self) {
        self.pool.committed();
        self.workspaces.start(&self.engine.state, &self.paths);
    }
    fn cli(&self) -> Result<Binary> {
        let (_, settings) = Settings::load(&self.paths)?.context("Select a coordinator first")?;
        ensure!(
            settings.codex_accounts == self.codex_accounts,
            "Codex accounts changed. Reload Settings."
        );
        let path = settings
            .codex_cli
            .context("Set up Codex CLI in Settings before using this agent.")?;
        ensure!(
            self.codex_cli.as_ref() == Some(&path),
            "Codex configuration changed. Reload Settings."
        );
        Binary::resolve(&path)
    }
    fn current_coordinator(&self) -> Result<Coordinator> {
        let fresh = Coordinator::selected(&self.paths)?.context("Coordinator missing")?;
        ensure!(
            self.warning.is_none() && self.coordinator.as_ref() == Some(&fresh),
            "Coordinator changed. Reload it first."
        );
        Ok(fresh)
    }
    fn offer(&self, worker: Id, agent: &str) -> Result<crate::handoff::Offer> {
        let task = self.engine.state.worker(worker)?.task;
        ensure!(
            !self.workspaces.working(task, worker),
            "The earlier agent is still writing. Try again in a moment"
        );
        let fresh = self.current_coordinator()?;
        crate::handoff::offer(&self.paths, &self.engine.state, &fresh, worker, agent)
    }
    fn preflight(&self, draft: &Draft) -> Result<Report> {
        ensure!(
            self.warning.is_none(),
            "Reload a valid coordinator before review"
        );
        let c = self
            .coordinator
            .as_ref()
            .context("Select a coordinator first")?;
        preflight::run(
            &self.paths,
            &self.engine.state,
            c,
            draft,
            Coordinator::selected(&self.paths),
            &self.provider_clis,
            || self.cli(),
        )
    }
    fn handle(&mut self, action: Action) -> Result<Response> {
        let at = now();
        let mut out = Response::default();
        let mut expected = None;
        let mut pins = Pins::default();
        let mut repository = None;
        let mut switching = None;
        let mut reviewed_roles = None;
        let mut answers = vec![];
        let action = if let Action::LaunchReviewed(id) = action {
            ensure!(
                self.generation == id,
                "Review expired. Review the task again."
            );
            let review = self
                .review
                .take()
                .context("Review expired. Review the task again.")?;
            let project = self.engine.state.project(review.draft.project)?;
            ensure!(
                project.root == review.root
                    && project.name == review.project_name
                    && project.limit() == review.limit
                    && project.mock_reply_timeout_seconds == review.mock_reply_timeout_seconds
                    && project.check == review.check,
                "Project changed. Review the task again."
            );
            if let Some(reviewed) = &review.pins.codex {
                ensure!(
                    self.cli()? == *reviewed,
                    "Codex executable changed. Review again."
                );
                for config in review.configs.iter().filter(|c| c.adapter == CODEX) {
                    accounts::find(&self.codex_accounts, config.account.as_deref())?;
                }
            }
            if !review.pins.providers.is_empty() {
                let (_, settings) =
                    Settings::load(&self.paths)?.context("Select a coordinator first")?;
                for (provider, reviewed) in &review.pins.providers {
                    let now = settings.provider_clis.get(provider);
                    ensure!(
                        now.is_some_and(|i| provider.pin(i).is_ok_and(|p| p == *reviewed)),
                        "{} changed. Review again.",
                        provider.label()
                    );
                }
            }
            switching = review.switch;
            reviewed_roles = Some(review.roles);
            answers = review.answers;
            pins = review.pins;
            expected = Some(review.configs);
            repository = review.repository;
            Action::Launch(review.draft)
        } else if let Action::ReviewAccount { worker, account } = action {
            self.review = None;
            switching = Some(worker);
            Action::Preview(self.engine.state.switch_draft(worker, account)?)
        } else if let Action::ReadOnly(draft) = action {
            ensure!(draft.mode.read_only(), "Choose Ask or Plan");
            self.review = None;
            let report = self.preflight(&draft)?;
            let open = report.questions.iter().any(|q| q.answer.is_none());
            if report.failure().is_some() || report.external() || open {
                Action::Preview(draft)
            } else {
                Action::Launch(draft)
            }
        } else {
            action
        };
        match action {
            Action::Poll(g, v) if g == self.generation && v == self.engine.state.revision => {
                return Ok(out);
            }
            Action::Poll(..) | Action::Get => {}
            Action::Timeline(task) => {
                ensure!(
                    self.engine.state.tasks.contains_key(&task),
                    "Task not found"
                );
                out.timeline = Some(crate::timeline::build(&self.engine.journal.events, task));
            }
            Action::Memory(id) => {
                let project = self.engine.state.project(id)?;
                (out.memory, out.keep_days) = crate::memory::list(&self.paths, project, at)?;
                return Ok(out);
            }
            Action::Remember(id, note) => {
                let project = self.engine.state.project(id)?;
                out.saved = Some(crate::memory::remember(&self.paths, project, note, at)?);
                (out.memory, out.keep_days) = crate::memory::list(&self.paths, project, at)?;
            }
            Action::KeepNotes(id, days) => {
                let project = self.engine.state.project(id)?;
                crate::memory::keep(&self.paths, id, days)?;
                (out.memory, out.keep_days) = crate::memory::list(&self.paths, project, at)?;
            }
            Action::ForgetExpired(id, notes) => {
                let project = self.engine.state.project(id)?;
                crate::memory::forget_expired(&self.paths, id, &notes, at)?;
                (out.memory, out.keep_days) = crate::memory::list(&self.paths, project, at)?;
            }
            Action::Forget { project, note } => {
                let project = self.engine.state.project(project)?;
                crate::memory::forget(&self.paths, project.id, note)?;
                (out.memory, out.keep_days) = crate::memory::list(&self.paths, project, at)?;
            }
            Action::OfferHandoff { worker, agent } => {
                out.handoff = Some(Box::new(self.offer(worker, &agent)?));
                return Ok(out);
            }
            Action::OfferRestart {
                task,
                worker,
                correction,
            } => {
                let fresh = self.current_coordinator()?;
                let found = self
                    .engine
                    .state
                    .restart(&fresh, task, worker, &correction)?;
                out.restart = Some(Box::new(found));
                return Ok(out);
            }
            Action::OfferReturn {
                task,
                criterion,
                correction,
            } => {
                let fresh = self.current_coordinator()?;
                let state = &self.engine.state;
                let found = state.return_work(&fresh, task, criterion, &correction)?;
                out.returning = Some(Box::new(found));
                return Ok(out);
            }
            Action::Return(shown) => {
                let fresh = self.current_coordinator()?;
                let found = self.engine.state.return_work(
                    &fresh,
                    shown.task,
                    shown.criterion,
                    &shown.correction,
                )?;
                ensure!(
                    found == *shown,
                    "The work or its settings changed. Review the return again."
                );
                self.engine.commit(&self.paths, |engine| {
                    engine.return_for_correction(found, at)
                })?;
            }
            Action::ReviewPlan(plan) => {
                let fresh = self.current_coordinator()?;
                let found = self.engine.state.review_plan(&fresh, plan)?;
                out.replan = Some(Box::new(found));
                return Ok(out);
            }
            Action::Replan(shown) => {
                let fresh = self.current_coordinator()?;
                let state = &self.engine.state;
                let found = state.review_plan(&fresh, shown.plan.clone())?;
                ensure!(
                    found == *shown,
                    "The work or its settings changed. Review the plan again."
                );
                self.engine
                    .commit(&self.paths, |engine| engine.replan(found, at))?;
            }
            Action::ReviewUpdate(draft) => {
                out.update = Some(Box::new(self.engine.state.review_update(draft)?));
                return Ok(out);
            }
            Action::SendUpdate(shown) => {
                let found = self.engine.state.review_update(shown.draft.clone())?;
                ensure!(
                    found == *shown,
                    "A file or worker changed. Review the update again."
                );
                self.engine
                    .commit(&self.paths, |engine| engine.send_update(found, at))?;
            }
            Action::ViewChanges(task) => {
                let found = crate::kill::changes(&self.paths, &self.engine.state, task)?;
                out.changes = Some(Box::new(found));
                return Ok(out);
            }
            Action::DiscardChanges(shown) => {
                let found = crate::kill::changes(&self.paths, &self.engine.state, shown.task)?;
                ensure!(
                    found == *shown,
                    "The files changed. View the changes again."
                );
                self.engine
                    .commit(&self.paths, |engine| engine.discard(found, at))?;
            }
            Action::Restart(shown) => {
                let fresh = self.current_coordinator()?;
                let found = self.engine.state.restart(
                    &fresh,
                    shown.task,
                    shown.worker,
                    &shown.correction,
                )?;
                ensure!(
                    found == *shown,
                    "The work or its settings changed. Review the restart again."
                );
                self.engine
                    .commit(&self.paths, |engine| engine.restart_killed(found, at))?;
            }
            Action::HandOff(offer) => {
                let agent = offer.assignment.agent.as_deref().unwrap_or_default();
                let found = self.offer(offer.worker, agent)?;
                ensure!(
                    found == *offer,
                    "The work or its settings changed. Review the handoff again."
                );
                self.engine
                    .commit(&self.paths, |engine| engine.hand_off(found, at))?;
            }
            Action::ExitIfIdle => {
                ensure!(
                    self.engine.state.idle() && self.engine.unsaved().is_none(),
                    "Finish or cancel all outstanding work before updating."
                );
                self.exiting = true;
            }
            action @ (Action::Select(_) | Action::SelectGit { .. }) => {
                let (path, url) = match action {
                    Action::SelectGit { url, path } => (path, Some(url)),
                    Action::Select(path) => (path, None),
                    _ => unreachable!(),
                };
                self.coordinator = Some(Coordinator::select_source(&self.paths, &path, url)?);
                self.load_preferences();
                self.review = None;
                self.warning = None;
                self.generation += 1;
            }
            Action::ConfigureProvider(provider, install) => {
                Settings::configure_provider(&self.paths, provider, install)?;
                self.reload();
            }
            Action::ConfigureCodex(path) => {
                if let Some(path) = &path {
                    Binary::resolve(path)?;
                }
                ensure!(
                    !self
                        .engine
                        .state
                        .workers
                        .values()
                        .any(|w| w.config.adapter == CODEX
                            && !w.status().terminal()
                            && w.status() != Status::Interrupted),
                    "Finish or cancel active Codex runs before changing the executable"
                );
                Settings::configure_codex(&self.paths, path)?;
                self.reload();
            }
            Action::AddAccount(account) => {
                accounts::update(&self.paths, Some(account), None)?;
                self.reload();
            }
            Action::RemoveAccount(id) => {
                let state = &self.engine.state;
                ensure!(
                    !state
                        .workers
                        .values()
                        .any(|w| !w.status().terminal() && w.config.account.as_ref() == Some(&id)),
                    "Finish, switch or cancel workers using this account first"
                );
                ensure!(
                    !state
                        .projects
                        .values()
                        .any(|p| p.account.as_ref() == Some(&id)
                            || p.overrides
                                .values()
                                .chain(p.local.values().map(|r| &r.settings))
                                .any(|w| w.account.as_ref() == Some(&id))),
                    "Change project and worker defaults using this account first"
                );
                accounts::update(&self.paths, None, Some(&id))?;
                self.reload();
            }
            Action::SetSounds(sounds) => {
                ensure!(sounds.volume <= 100, "Choose a volume from 0 to 100");
                let (file, mut settings) =
                    Settings::load(&self.paths)?.context("Select a coordinator first")?;
                settings.sounds = sounds;
                settings.save(&self.paths, file)?;
                self.sounds = settings.sounds;
            }
            Action::Reload => self.reload(),
            Action::DiscardReview(id) => {
                if self.generation == id {
                    self.review = None;
                }
            }
            Action::Preview(draft) => {
                self.review = None;
                let report = self.preflight(&draft)?;
                out.error = report.failure();
                let local = report.preview_only();
                let answers = if draft.remember {
                    crate::interview::decisions(&report.questions, &report.memory)
                } else {
                    vec![]
                };
                out.questions = report.questions;
                out.suggestions = report.suggestions;
                out.memory = report.memory;
                out.checks = report.checks;
                if out.error.is_some() {
                    return Ok(out);
                }
                if local {
                    ensure!(
                        switching.is_none(),
                        "Switching an account requires a supported adapter"
                    );
                    out.preview_only = true;
                    out.preview = Some(report.configs);
                    return Ok(out);
                }
                let (configs, pins) = (report.configs, report.pins);
                let repository = report.repository;
                let project = self.engine.state.project(draft.project)?;
                let roles = if draft.mode == RunMode::Plan && !pins.is_empty() {
                    project.enabled_roles(
                        self.coordinator
                            .as_ref()
                            .context("Select a coordinator first")?,
                    )
                } else {
                    Vec::new()
                };
                if let Some(id) = switching {
                    self.engine
                        .state
                        .check_switch(id, &configs, pins.codex.as_ref())?;
                    let task = &self.engine.state.tasks[&self.engine.state.worker(id)?.task];
                    ensure!(
                        task.roles == roles,
                        "Plan roles changed. Review a new task."
                    );
                }
                self.generation += 1;
                out.review_id = Some(self.generation);
                out.preview = Some(configs.clone());
                self.review = Some(Review {
                    answers,
                    switch: switching,
                    roles,
                    pins,
                    repository,
                    draft,
                    configs,
                    project_name: project.name.clone(),
                    root: project.root.clone(),
                    limit: project.limit(),
                    mock_reply_timeout_seconds: project.mock_reply_timeout_seconds,
                    check: project.check.clone(),
                });
            }
            Action::Reply(reply) => self.engine.reply(&self.paths, reply, at)?,
            mut command => {
                if let Action::Save(project) = &mut command
                    && let Some(folder) = &project.history
                {
                    // An unplugged drive must not block unrelated project edits.
                    let state = &self.engine.state;
                    let current = state.projects.get(&project.id);
                    if current.is_none_or(|p| {
                        p.history != project.history
                            || (project.history_commit && !p.history_commit)
                    }) {
                        let coordinator = self.selection.as_deref();
                        let folder = history::destination(&self.paths, state, coordinator, folder)?;
                        ensure!(
                            project
                                .root
                                .canonicalize()
                                .is_ok_and(|root| !folder.starts_with(root)),
                            "Choose a history folder outside the project"
                        );
                        if project.history_commit {
                            // Include the root being saved, which may be new.
                            let mut next = self.engine.state.clone();
                            next.projects.insert(project.id, project.clone());
                            history::check_repository(&next, &folder)?;
                        }
                        project.history = Some(folder);
                    }
                    self.history.remove(&project.id);
                }
                // Revalidate sources without silently adopting different settings.
                let removed = match &command {
                    Action::Remove(id) => Some(*id),
                    _ => None,
                };
                let current = || {
                    ensure!(
                        self.warning.is_none(),
                        "Reload a valid coordinator before starting work"
                    );
                    let c = self.coordinator.as_ref();
                    let c = c.context("Select a coordinator first")?;
                    let fresh =
                        Coordinator::selected(&self.paths)?.context("Coordinator missing")?;
                    ensure!(
                        *c == fresh,
                        "Coordinator changed. Reload and review the task."
                    );
                    Ok(fresh)
                };
                self.engine.commit(&self.paths, |engine| {
                    match command {
                        Action::Save(p) => {
                            out.saved = Some(engine.save_project(p, at)?);
                            engine.schedule(at)?;
                        }
                        Action::Remove(id) => engine.remove_project(id, at)?,
                        Action::Launch(mut draft) => {
                            if draft.edits() {
                                let project = engine.state.project(draft.project)?;
                                let found = crate::worktree::survey(&project.root)?;
                                ensure!(
                                    repository.as_ref().is_none_or(|r| *r == found),
                                    "The project has a new commit. Review the task again."
                                );
                                draft.repository = Some(found);
                            }
                            let fresh = current()?;
                            if draft.memory.is_none() {
                                let project = engine.state.project(draft.project)?;
                                let notes = crate::memory::recall(&self.paths, project, &draft, at)?;
                                draft.memory = Some(crate::memory::section(&notes));
                            }
                            let configs =
                                engine.resolve(&fresh, &draft, &pins.installations())?;
                            crate::preflight::check_attachments(&self.paths, &draft, &configs)?;
                            if draft.mode==RunMode::Plan && !pins.is_empty() {
                                ensure!(reviewed_roles.as_ref()==Some(&engine.state.project(draft.project)?.enabled_roles(&fresh)),
                                    "Plan roles changed. Review the task again.");
                            }
                            if let Some(id)=switching {
                                ensure!(expected.as_ref()==Some(&configs),"Worker settings or references changed. Review again.");
                                engine.state.check_switch(id,&configs,pins.codex.as_ref())?;
                                let old=engine.state.worker(id)?;
                                out.saved=Some(old.task);
                                let reason=if old.quota_blocked() {
                                    "You reviewed another account after the previous account ran out of quota"
                                } else {
                                    "You reviewed another account before the queued work started"
                                };
                                engine.record(at,Change::AccountSwitched(id,configs[0].account.clone(),Reason::new(Author::User,reason)))?;
                                return engine.schedule(at);
                            }
                            out.saved = Some(engine.submit_checked(
                                &fresh,
                                draft,
                                at,
                                expected.as_deref(),
                                pins,
                            )?);
                        }
                        Action::Cancel(task) => engine.cancel(task, at)?,
                        Action::Kill { task, worker } => engine.kill(task, worker, at)?,
                        Action::Pause { task, worker } => engine.pause(task, worker, at)?,
                        Action::Continue { task, worker } => {
                            crate::workspace::check_paused(
                                &engine.state,
                                &self.paths,
                                task,
                                worker,
                            )?;
                            engine.unpause(task, worker, at)?
                        }
                        Action::KillReason { task, text } => engine.explain_kill(task, &text, at)?,
                        Action::CancelWorker { worker, session } => {
                            engine.cancel_worker(worker, session, at)?
                        }
                        Action::CloseInterrupted(id) => {
                            crate::codex::close_interrupted(engine, id, at)?
                        }
                        Action::Acknowledge(id) => engine.acknowledge(id, at)?,
                        Action::Release {
                            task,
                            candidate,
                            approved,
                        } => engine.decide_release(&self.paths, task, candidate, approved, at)?,
                        Action::Retry(id) => engine.retry(id, at)?,
                        Action::Reassign(id, role) => {
                            engine.reassign(&current()?, id, &role, at)?
                        }
                        Action::AcceptChanges(id) => engine.accept_changes(id, at)?,
                        Action::RemoveWorktree(id) => engine.remove_worktree(id, at)?,
                        Action::Resume(id) => engine.resume_mock(id, at)?,
                        _ => unreachable!(),
                    }
                    Ok(())
                })?;
                // The task is already saved, so a failure here must not hide it.
                if let Some(task) = out.saved
                    && let Err(err) = answers.into_iter().try_for_each(|note| {
                        let project = self.engine.state.tasks[&task].project;
                        let project = self.engine.state.project(project)?;
                        let note = crate::memory::Note {
                            task: Some(task),
                            ..note
                        };
                        crate::memory::remember(&self.paths, project, note, at).map(|_| ())
                    })
                {
                    out.error = Some(format!(
                        "The task started, but its answers were not all saved: {err:#}"
                    ));
                }
                if let Some(id) = removed
                    && let Err(err) = crate::memory::remove(&self.paths, id)
                {
                    crate::logs::note(format_args!(
                        "Cannot remove the notes of project {id}: {err:#}"
                    ));
                }
            }
        }
        out.view = Some(View {
            sounds: self.sounds.clone(),
            codex_accounts: self.codex_accounts.clone(),
            provider_clis: self.provider_clis.clone(),
            codex_cli: self.codex_cli.clone(),
            state: self.engine.state.clone(),
            recovered: self.recovered.clone(),
            coordinator: self.coordinator.clone(),
            selection: self.selection.clone(),
            repository: self.repository.clone(),
            warning: self.warning.clone(),
            generation: self.generation,
        });
        Ok(out)
    }
}

fn timeout(stream: &UnixStream) -> Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))?;
    Ok(())
}
/// The outer form of every command. It never changes, so that two builds can
/// always tell each other why they cannot work together.
#[derive(Serialize, Deserialize)]
struct Frame {
    app: String,
    protocol: u32,
    action: Box<RawValue>,
}
/// The part of a response that every build can read.
#[derive(Serialize, Deserialize)]
struct Hello {
    #[serde(default)]
    protocol: u32,
    #[serde(default)]
    build: String,
    #[serde(default)]
    error: Option<String>,
}
/// The runtime belongs to another version of Mandoor.
#[derive(Debug)]
pub struct OtherBuild {
    pub protocol: u32,
    pub build: String,
}
impl std::error::Error for OtherBuild {}
impl std::fmt::Display for OtherBuild {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let build = &self.build;
        if self.protocol > PROTOCOL {
            write!(
                f,
                "Mandoor {build} is running in the background and is newer than this window ({BUILD}). Open the newer version."
            )
        } else {
            write!(
                f,
                "Mandoor {build} is still running in the background with open work. This version ({BUILD}) takes over once that work has ended. Open Mandoor {build} to answer or cancel it."
            )
        }
    }
}

/// One complete command, as it travels to the runtime.
pub fn frame(action: &Action) -> Result<Vec<u8>> {
    let bytes = serde_json::to_vec(&Frame {
        app: APP_ID.into(),
        protocol: PROTOCOL,
        action: to_raw_value(action)?,
    })?;
    ensure!(bytes.len() < MAX_COMMAND, "Command exceeds 4 MiB");
    Ok(bytes)
}
/// Any build may ask an idle runtime to make room for it.
fn read_frame(bytes: &[u8]) -> Result<Action, String> {
    let unknown = |err: serde_json::Error| {
        // The full error can quote the command, which may hold a prompt.
        let (kind, at) = (err.classify(), err.column());
        crate::logs::note(format_args!("Unreadable command: {kind:?} at byte {at}"));
        "The runtime did not understand this command. Quit Mandoor and open it again.".to_owned()
    };
    let frame: Frame = serde_json::from_slice(bytes).map_err(unknown)?;
    if frame.app != APP_ID {
        return Err("Wrong application identity".into());
    }
    let action = frame.action.get();
    if frame.protocol != PROTOCOL && serde_json::from_str(action).ok() != Some("ExitIfIdle") {
        return Err(format!(
            "This runtime belongs to Mandoor {BUILD} and cannot work with another version."
        ));
    }
    serde_json::from_str(action).map_err(unknown)
}

// Slow, incomplete requests and clients that stop reading must not block
// adapter polling, deadlines or other clients. Only the service thread can
// apply a command, in the order that complete requests arrive.
const MAX_CLIENTS: usize = 8;
const MAX_COMMAND: usize = 4 * 1024 * 1024;

struct Incoming {
    action: Action,
    reply: mpsc::SyncSender<Response>,
    client: thread::ThreadId,
}

fn exchange(mut stream: UnixStream, commands: mpsc::SyncSender<Incoming>) -> Result<()> {
    stream.set_nonblocking(false)?;
    timeout(&stream)?;
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        ensure!(!left.is_zero(), "Incomplete command timed out");
        stream.set_read_timeout(Some(left))?;
        let count = stream.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        ensure!(bytes.len() + count < MAX_COMMAND, "Command exceeds 4 MiB");
        bytes.extend_from_slice(&buffer[..count]);
    }
    let action = match read_frame(&bytes) {
        Ok(action) => action,
        Err(error) => {
            let refusal = Hello {
                protocol: PROTOCOL,
                build: BUILD.into(),
                error: Some(error),
            };
            return Ok(serde_json::to_writer(&mut stream, &refusal)?);
        }
    };
    drop(bytes);
    let (reply, result) = mpsc::sync_channel(1);
    commands
        .send(Incoming {
            action,
            reply,
            client: thread::current().id(),
        })
        .map_err(|_| anyhow::anyhow!("Runtime stopped before handling request"))?;
    let response = result.recv()?;
    let mut writer = std::io::BufWriter::new(&mut stream);
    serde_json::to_writer(&mut writer, &response)?;
    writer.flush()?;
    Ok(())
}

fn respond(service: &mut Service, action: Action) -> Response {
    let mut response = service.handle(action).unwrap_or_else(|err| Response {
        error: Some(format!("{err:#}")),
        ..Response::default()
    });
    // Even an unchanged revision carries liveness data. Avoid a full
    // snapshot and a journal write for every health check.
    response.heartbeat_ms = now();
    response.protocol = PROTOCOL;
    response.build = BUILD.into();
    response.health = service
        .pool
        .health(&service.engine.state, service.idle_warning_seconds);
    response.storage = service.engine.unsaved().map(str::to_owned);
    response.history = service
        .history
        .iter()
        .map(|(id, (_, error))| (*id, error.clone()))
        .collect();
    response
}
struct Endpoint(PathBuf);
impl Drop for Endpoint {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub fn runtime_lock(paths: &Paths) -> Result<fs::File> {
    let lock = fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(paths.0.join("runtime/lock"))?;
    lock.try_lock()
        .context("Another runtime is already active")?;
    Ok(lock)
}

pub fn serve(paths: Paths) -> Result<()> {
    paths.prepare()?;
    let _lock = runtime_lock(&paths)?;
    let socket = paths.socket();
    if socket.try_exists()? {
        fs::remove_file(&socket)?;
    }
    let mut service = Service::open(paths)?;
    let listener =
        UnixListener::bind(&socket).with_context(|| format!("Cannot bind {}", socket.display()))?;
    let _endpoint = Endpoint(socket);
    listener.set_nonblocking(true)?;
    let mut contact = Instant::now();
    let mut last_tick = Instant::now();
    let mut trouble = None;
    let (commands, ready) = mpsc::sync_channel(MAX_CLIENTS);
    let mut clients: Vec<thread::JoinHandle<()>> = Vec::new();
    loop {
        clients.retain(|c| !c.is_finished());
        match listener.accept() {
            Ok((stream, _)) => {
                contact = Instant::now();
                if clients.len() < MAX_CLIENTS {
                    let tx = commands.clone();
                    match thread::Builder::new()
                        .name("mandoor-ipc".into())
                        .spawn(move || {
                            if let Err(err) = exchange(stream, tx) {
                                crate::logs::note(format_args!("Client connection: {err:#}"));
                            }
                        }) {
                        Ok(client) => clients.push(client),
                        Err(err) => {
                            crate::logs::note(format_args!("Cannot start client handler: {err}"))
                        }
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            // One failed connection, or too many open files, must not end the
            // work of every project. Log a lasting problem once.
            Err(e) => {
                let kind = Some(e.kind());
                if trouble != kind {
                    crate::logs::note(format_args!("Cannot accept a client: {e}"));
                    trouble = kind;
                }
            }
        }
        if let Ok(incoming) = ready.recv_timeout(Duration::from_millis(25)) {
            let response = respond(&mut service, incoming.action);
            let _ = incoming.reply.send(response);
            if service.exiting {
                // The updater needs the final response before this process exits.
                if let Some(client) = clients
                    .into_iter()
                    .find(|c| c.thread().id() == incoming.client)
                {
                    let _ = client.join();
                }
                break;
            }
        }
        if last_tick.elapsed() >= Duration::from_millis(200) {
            last_tick = Instant::now();
            if !service.advance()? && contact.elapsed() >= Duration::from_secs(20) {
                break;
            }
        }
    }
    Ok(())
}

fn exchange_frame(paths: &Paths, action: &Action) -> Result<Vec<u8>> {
    let mut conn = UnixStream::connect(paths.socket())?;
    timeout(&conn)?;
    conn.write_all(&frame(action)?)?;
    conn.shutdown(std::net::Shutdown::Write)?;
    let mut reply = Vec::new();
    conn.read_to_end(&mut reply)?;
    ensure!(!reply.is_empty(), "The runtime closed the connection");
    Ok(reply)
}
pub fn send(paths: &Paths, action: &Action) -> Result<Response> {
    let reply = exchange_frame(paths, action)?;
    let response = serde_json::from_slice::<Response>(&reply);
    if let Ok(response) = response
        && response.protocol == PROTOCOL
    {
        return Ok(response);
    }
    let Hello {
        protocol, build, ..
    } = serde_json::from_slice(&reply)?;
    ensure!(
        protocol != PROTOCOL,
        "The runtime sent an unreadable response. Quit Mandoor and open it again."
    );
    Err(OtherBuild { protocol, build }.into())
}
/// Take over from an older runtime, but only when it has nothing left to do.
fn replace(paths: &Paths, old: OtherBuild) -> Result<()> {
    if old.protocol > PROTOCOL {
        return Err(old.into());
    }
    let reply: Hello = serde_json::from_slice(&exchange_frame(paths, &Action::ExitIfIdle)?)?;
    if reply.error.is_some() {
        return Err(old.into());
    }
    for _ in 0..40 {
        if runtime_lock(paths).is_ok() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(50));
    }
    bail!("Mandoor {} did not stop in time. Try again.", old.build)
}
pub fn connect(paths: &Paths) -> Result<Response> {
    match send(paths, &Action::Get) {
        Ok(response) => return Ok(response),
        Err(err) => {
            if let Ok(old) = err.downcast::<OtherBuild>() {
                replace(paths, old)?;
            }
        }
    }
    paths.prepare()?;
    let log_path = paths.0.join("logs/runtime.log");
    let log = crate::logs::open(&log_path)?;
    let mut command = Command::new(std::env::current_exe()?);
    detach(&mut command);
    let mut child = command
        .arg("--runtime")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log)
        .spawn()?;
    for _ in 0..60 {
        thread::sleep(Duration::from_millis(50));
        if let Ok(response) = send(paths, &Action::Get) {
            thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(response);
        }
        if child.try_wait()?.is_some() {
            break;
        }
    }
    // Surface recovery errors to the UI without attempting repairs.
    Engine::load(paths)?;
    ensure!(
        runtime_lock(paths).is_ok(),
        "Another Mandoor runtime is active but does not answer. If you just updated, finish the work in the earlier version first."
    );
    bail!("Cannot connect to runtime. Check {}", log_path.display())
}
