//! Private Unix socket per flavor. Only this process can append runtime events.
use crate::{
    codex::{Binary, Pool},
    config::*,
    engine::*,
    history,
    paths::{APP_ID, Paths},
    platform::{UnixListener, UnixStream, detach},
    preflight::{self, Check, Report},
    worktree::Repository,
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{BufReader, Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const HISTORY_RETRY: Duration = Duration::from_secs(5);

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
    Reload,
    Save(Project),
    Remove(Id),
    Preview(Draft),
    LaunchReviewed(Id),
    Launch(Draft),
    ReadOnly(Draft),
    DiscardReview(Id),
    Reply(Reply),
    Cancel(Id),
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
    #[serde(default)]
    pub timeline: Option<crate::timeline::Timeline>,
    pub saved: Option<Id>,
    pub error: Option<String>,
}
// Keep only the latest review in memory. A stale window must review again.
struct Review {
    binary: Option<Binary>,
    repository: Option<Repository>,
    draft: Draft,
    configs: Vec<Resolved>,
    project_name: String,
    root: PathBuf,
    limit: u16,
    check: Option<String>,
}
struct Service {
    codex_cli: Option<PathBuf>,
    idle_warning_seconds: u32,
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
}
impl Service {
    fn open(paths: Paths) -> Result<Self> {
        let (engine, recovered) = Engine::recover(&paths, now())?;
        let mut service = Self {
            codex_cli: None,
            idle_warning_seconds: IDLE_WARNING_SECONDS,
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
        };
        service.reload();
        if let Err(err) = crate::attachments::clean(&service.paths, &service.engine.state) {
            eprintln!("Cannot remove old attachments: {err:#}");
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
        self.selection = settings.as_ref().map(|s| s.coordinator.path.clone());
        self.repository = settings.as_ref().and_then(|s| s.coordinator.url.clone());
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
        self.engine.commit(&self.paths, |engine| {
            for id in saved {
                engine.record(now(), Change::HistorySaved(id))?;
            }
            Ok(())
        })
    }
    fn cli(&self) -> Result<Binary> {
        let path = Settings::codex(&self.paths)?
            .context("Set up Codex CLI in Settings before using this agent.")?;
        ensure!(
            self.codex_cli.as_ref() == Some(&path),
            "Codex configuration changed. Reload Settings."
        );
        Binary::resolve(&path)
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
            || self.cli(),
        )
    }
    fn handle(&mut self, action: Action) -> Result<Response> {
        let at = now();
        let mut out = Response::default();
        let mut expected = None;
        let mut binary = None;
        let mut repository = None;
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
                    && project.check == review.check,
                "Project changed. Review the task again."
            );
            if let Some(reviewed) = &review.binary {
                ensure!(
                    self.cli()? == *reviewed,
                    "Codex executable changed. Review again."
                );
            }
            binary = review.binary;
            expected = Some(review.configs);
            repository = review.repository;
            Action::Launch(review.draft)
        } else if let Action::ReadOnly(draft) = action {
            ensure!(draft.mode.read_only(), "Choose Ask or Plan");
            self.review = None;
            let report = self.preflight(&draft)?;
            if report.failure().is_some() || report.uses(CODEX) {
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
            Action::ExitIfIdle => {
                ensure!(
                    self.engine.state.idle(),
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
                out.checks = report.checks;
                if out.error.is_some() {
                    return Ok(out);
                }
                let (configs, binary) = (report.configs, report.binary);
                let repository = report.repository;
                let project = self.engine.state.project(draft.project)?;
                self.generation += 1;
                out.review_id = Some(self.generation);
                out.preview = Some(configs.clone());
                self.review = Some(Review {
                    binary,
                    repository,
                    draft,
                    configs,
                    project_name: project.name.clone(),
                    root: project.root.clone(),
                    limit: project.limit(),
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
                            let configs = engine.preview(&fresh, &draft)?;
                            crate::preflight::check_attachments(&self.paths, &draft, &configs)?;
                            out.saved = Some(engine.submit_checked(
                                &fresh,
                                draft,
                                at,
                                expected.as_deref(),
                                binary,
                            )?);
                        }
                        Action::Cancel(task) => engine.cancel(task, at)?,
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
                        } => engine.decide_release(task, candidate, approved, at)?,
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
            }
        }
        out.view = Some(View {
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
fn exchange(mut stream: UnixStream, service: &mut Service) -> Result<()> {
    stream.set_nonblocking(false)?;
    timeout(&stream)?;
    let (flavor, action): (String, Action) =
        serde_json::from_reader(BufReader::new((&stream).take(4 * 1024 * 1024)))?;
    ensure!(flavor == APP_ID, "Wrong application identity");
    let mut response = service.handle(action).unwrap_or_else(|err| Response {
        error: Some(format!("{err:#}")),
        ..Response::default()
    });
    // Even an unchanged revision carries liveness data. Avoid a full
    // snapshot and a journal write for every health check.
    response.heartbeat_ms = now();
    response.health = service
        .pool
        .health(&service.engine.state, service.idle_warning_seconds);
    response.history = service
        .history
        .iter()
        .map(|(id, (_, error))| (*id, error.clone()))
        .collect();
    let mut writer = std::io::BufWriter::new(&mut stream);
    serde_json::to_writer(&mut writer, &response)?;
    writer.flush()?;
    Ok(())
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
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                contact = Instant::now();
                if let Err(err) = exchange(stream, &mut service) {
                    eprintln!("Client connection: {err:#}");
                }
                if service.exiting {
                    break;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(30))
            }
            Err(e) => return Err(e.into()),
        }
        if last_tick.elapsed() >= Duration::from_millis(200) {
            last_tick = Instant::now();
            service.save_history()?;
            let active = !service.engine.state.idle();
            if active {
                service.engine.commit(&service.paths, |engine| {
                    let at = now();
                    service.pool.poll(engine, &service.paths, at)?;
                    service.workspaces.collect(engine, at)?;
                    engine.tick(at)
                })?;
                service.pool.committed();
                service
                    .workspaces
                    .start(&service.engine.state, &service.paths);
            } else if contact.elapsed() >= Duration::from_secs(20) {
                break;
            }
        }
    }
    Ok(())
}

pub fn send(paths: &Paths, action: &Action) -> Result<Response> {
    let mut conn = UnixStream::connect(paths.socket())?;
    timeout(&conn)?;
    let bytes = serde_json::to_vec(&(APP_ID, action))?;
    ensure!(bytes.len() < 4 * 1024 * 1024, "Command exceeds 4 MiB");
    conn.write_all(&bytes)?;
    conn.shutdown(std::net::Shutdown::Write)?;
    Ok(serde_json::from_reader(BufReader::new(conn))?)
}
pub fn connect(paths: &Paths) -> Result<Response> {
    if let Ok(response) = send(paths, &Action::Get) {
        return Ok(response);
    }
    paths.prepare()?;
    let log_path = paths.0.join("logs/runtime.log");
    let log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)?;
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
    bail!("Cannot connect to runtime. Check {}", log_path.display())
}
