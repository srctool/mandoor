mod accounts;
mod attach;
mod autonomy;
mod base_check;
mod before;
mod budget;
mod choices;
mod codex;
mod criteria;
mod drafts;
mod followups;
mod graph;
mod guidance;
mod handoff;
mod inspection;
mod intents;
mod interview;
mod kill;
mod memory;
mod mentions;
mod models;
mod performance;
mod projects;
mod providers;
mod replan;
mod repository;
mod requests;
mod results;
mod review;
mod revisions;
mod runs;
mod search;
#[cfg(debug_assertions)]
mod smoke_flow;
mod sounds;
mod status_icon;
mod steer;
mod tasks;
mod team;
mod timeline;
mod updates;
mod workflows;
use anyhow::{Context as _, Result, ensure};
use gpui::{
    assets::IconName as Icon,
    base::Button,
    component::{
        ActiveTheme, Theme, ThemeMode, ThemeSet,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        scroll::ScrollableElement,
    },
    prelude::FluentBuilder,
    *,
};
use mandoor::{
    config::*,
    engine::*,
    paths::{APP_ID, NAME, PRODUCTION, Paths},
    preflight::{Check, Outcome, SIGN_IN},
    runtime::{self, Action as Cmd, View},
};
use std::{collections::HashMap, sync::Arc, time::Duration};

const APP_ICON: &[u8] = if PRODUCTION {
    include_bytes!("../assets/icon.svg")
} else {
    include_bytes!("../assets/icon-dev.svg")
};
const APP_ICON_SIZE: f32 = 40.;
const STARTER: &str = "https://github.com/iamutaki/mandoor-coordinator";

gpui::actions!(
    mandoor,
    [
        Quit,
        NextField,
        PreviousField,
        NextFile,
        PreviousFile,
        InsertFile,
        CloseFiles
    ]
);
// UI marker only. The runtime never issues a launch token for a local preview.
const LOCAL_PREVIEW: Id = 0;
const PROSE: &str = "Prose";
/// Set while the prompt shows its file list.
const MENTIONS: &str = "Mentions";
pub fn run(paths: Paths) {
    open(paths, false)
}
pub fn smoke(paths: Paths) {
    open(paths, true)
}
fn install_palette(cx: &mut App) {
    // Gitok's system pair, plus Mandoor's violet approval indicator.
    let palette: ThemeSet = serde_saphyr::from_str(include_str!("../assets/gitok.yaml"))
        .expect("Invalid embedded Gitok palette");
    Theme::update(cx, |theme| {
        for config in palette.themes {
            if config.mode.is_dark() {
                theme.dark_theme = config.into();
            } else {
                theme.light_theme = config.into();
            }
        }
    });
}
fn sync_system_theme(window: &mut Window, cx: &mut App) {
    Theme::sync_system_appearance(Some(window), cx);
}
fn main_window(
    paths: Paths,
    check_updates: bool,
    cx: &mut App,
) -> gpui::Task<Result<(AnyWindowHandle, Entity<Ui>)>> {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, size(px(1100.), px(710.)), cx)),
        window_min_size: Some(size(px(870.), px(560.))),
        titlebar: Some(TitlebarOptions {
            title: Some(NAME.into()),
            ..Default::default()
        }),
        app_id: Some(APP_ID.into()),
        focus: true,
        ..Default::default()
    };
    gpui::open_window(options, cx, move |window, cx| {
        sync_system_theme(window, cx);
        window.observe_window_appearance(sync_system_theme).detach();
        cx.new(|cx| {
            cx.observe_window_activation(window, |_: &mut Ui, w, cx| {
                if w.is_window_active() {
                    gpui::base::apply_system_reduce_motion(cx);
                    cx.notify();
                }
            })
            .detach();
            cx.observe_window_visibility(window, |_, _, _, cx| cx.notify())
                .detach();
            Ui::new(paths, check_updates, cx)
        })
    })
}
fn open(paths: Paths, smoke: bool) {
    let (tx, rx) = async_channel::unbounded();
    let app = gpui::application()
        .with_assets(gpui::assets::AllAssets)
        .with_quit_mode(QuitMode::LastWindowClosed);
    let reopen = tx.clone();
    app.on_reopen(move |_| {
        let _ = reopen.try_send(status_icon::Action::Open);
    });
    app.run(move |cx| {
        gpui::init(cx);
        cx.on_text_scale_factor_change(|cx| cx.refresh_windows())
            .detach();
        install_palette(cx);
        gpui::base::apply_system_reduce_motion(cx);
        cx.bind_keys([KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-q"
            } else {
                "ctrl-q"
            },
            Quit,
            None,
        )]);
        // Multiline fields hold prose, so Tab leaves them instead of indenting.
        let within = format!("{PROSE} > Input");
        cx.bind_keys([
            KeyBinding::new("tab", NextField, Some(&within)),
            KeyBinding::new("shift-tab", PreviousField, Some(&within)),
        ]);
        let within = format!("{MENTIONS} > {PROSE} > Input");
        cx.bind_keys([
            KeyBinding::new("down", NextFile, Some(&within)),
            KeyBinding::new("up", PreviousFile, Some(&within)),
            KeyBinding::new("enter", InsertFile, Some(&within)),
            KeyBinding::new("escape", CloseFiles, Some(&within)),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        sounds::watch(paths.clone(), smoke, cx);
        #[cfg(target_os = "linux")]
        {
            cx.global_mut::<sounds::Ears>().menu = Some(tx.clone());
        }
        let window = main_window(paths.clone(), !smoke, cx);
        let smoke_actions = tx.clone();
        cx.spawn(async move |cx| {
            let icon = match status_icon::install(tx).await {
                Ok(icon) => {
                    cx.update(|cx| {
                        cx.set_quit_mode(QuitMode::Explicit);
                        status_icon::show_muted(cx.global::<sounds::Ears>().muted());
                    });
                    icon
                }
                Err(error) => {
                    eprintln!("Status icon unavailable: {error}");
                    if smoke && !cfg!(target_os = "linux") {
                        std::process::exit(1);
                    }
                    return;
                }
            };
            while let Ok(action) = rx.recv().await {
                match action {
                    status_icon::Action::Open => {
                        let new_window = cx.update(|cx| {
                            cx.activate(true);
                            if let Some(handle) = cx.windows().first() {
                                let _ = handle.update(cx, |_, w, _| w.activate_window());
                                None
                            } else {
                                Some(main_window(paths.clone(), !smoke, cx))
                            }
                        });
                        if let Some(window) = new_window {
                            match window.await {
                                Err(error) => eprintln!("Cannot reopen {NAME}: {error}"),
                                Ok((_, view)) if smoke => {
                                    for _ in 0..100 {
                                        if view.read_with(cx, |ui, _| ui.connected && ui.rendered) {
                                            break;
                                        }
                                        smoke_pause(30, cx).await;
                                    }
                                    assert!(
                                        view.read_with(cx, |ui, _| ui.connected && ui.rendered)
                                    );
                                    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
                                    println!(
                                        "{NAME} reopened and connected via status icon command"
                                    );
                                }
                                Ok(_) => {}
                            }
                        }
                    }
                    #[cfg(target_os = "linux")]
                    status_icon::Action::RefreshMute(muted) => {
                        let _ = icon.update(|item| item.muted = muted).await;
                    }
                    status_icon::Action::Mute => {
                        let before = cx.update(|cx| cx.global::<sounds::Ears>().muted());
                        match sounds::toggle_mute(paths.clone(), cx).await {
                            Err(error) => {
                                status_icon::show_muted(before);
                                eprintln!("Cannot change the sounds: {error:#}");
                            }
                            Ok(()) if smoke => {
                                let now = cx.update(|cx| cx.global::<sounds::Ears>().muted());
                                assert!(now != before && status_icon::shows_muted() == now);
                                println!("{NAME} sounds changed via status icon command");
                            }
                            Ok(()) => {}
                        }
                    }
                    status_icon::Action::Quit => {
                        if smoke {
                            assert_eq!(cx.update(|cx| cx.windows().len()), 1);
                            #[cfg(target_os = "macos")]
                            {
                                let rect = icon.rect().expect("Missing macOS menu bar item");
                                assert!(rect.size.width > 0 && rect.size.height > 0);
                                println!("{NAME} menu bar item {rect:?}");
                            }
                        }
                        drop(icon);
                        cx.update(|cx| cx.quit());
                        break;
                    }
                }
            }
        })
        .detach();
        cx.activate(true);
        cx.spawn(async move |cx| {
            let (handle, entity) = window.await.expect("Cannot open Mandoor window");
            if smoke {
                handle
                    .update(cx, |_, w, cx| {
                        assert_eq!(cx.theme().mode, ThemeMode::from(w.appearance()));
                        for (mode, name, background) in [
                            (ThemeMode::Dark, "Gitok Dark", 0x141518),
                            (ThemeMode::Light, "Gitok Light", 0xfbfbfc),
                        ] {
                            Theme::change(mode, Some(w), cx);
                            assert_eq!(cx.theme().theme_name().as_ref(), name);
                            assert_eq!(cx.theme().background, Hsla::from(rgb(background)));
                        }
                        sync_system_theme(w, cx);
                        assert_eq!(cx.theme().mode, ThemeMode::from(w.appearance()));
                        w.activate_window();
                    })
                    .expect("activate smoke test window");
                // Drive AppKit's actual effectiveAppearance notifications without
                // changing the user's desktop preferences. No direct Theme::change
                // calls here: the normal window observer must update the palette.
                #[cfg(target_os = "macos")]
                {
                    let initial = cx.update(|cx| cx.theme().mode);
                    for (appearance, expected) in [
                        (Some(WindowAppearance::Light), ThemeMode::Light),
                        (Some(WindowAppearance::Dark), ThemeMode::Dark),
                        (None, initial),
                    ] {
                        cx.update(|cx| cx.set_window_appearance(appearance));
                        let mut synced = false;
                        for _ in 0..50 {
                            smoke_pause(30, cx).await;
                            synced = handle
                                .update(cx, |_, w, cx| {
                                    ThemeMode::from(w.appearance()) == expected
                                        && cx.theme().mode == expected
                                })
                                .expect("read macOS window appearance");
                            if synced {
                                break;
                            }
                        }
                        assert!(synced, "Window did not follow {expected:?} appearance");
                    }
                    println!("{NAME} followed live AppKit light, dark and system appearances");
                }
                for _ in 0..60 {
                    smoke_pause(100, cx).await;
                    if entity.read_with(cx, |v, _| {
                        v.rendered && v.connected && v.updates.highlight()
                    }) {
                        #[cfg(debug_assertions)]
                        if std::env::var_os("MANDOOR_SMOKE_WORKFLOW").is_some() {
                            smoke_flow::workflow(handle, &entity, cx).await;
                            cx.update(|cx| cx.quit());
                            return;
                        }
                        #[cfg(debug_assertions)]
                        if std::env::var_os("MANDOOR_SMOKE_FLOW").is_some() {
                            smoke_flow::run(handle, &entity, cx).await;
                        }
                        #[cfg(debug_assertions)]
                        if std::env::var_os("MANDOOR_SMOKE_RELEASES").is_some() {
                            smoke_flow::releases(handle, &entity, cx).await;
                        }
                        let mut pages = vec![
                            Page::Projects,
                            Page::Project(0),
                            Page::New,
                            Page::Sessions,
                            Page::Coordinator,
                            Page::Agents,
                            Page::Workers,
                            Page::Settings,
                            Page::Tasks(None),
                        ];
                        pages.extend(QUEUES.map(|s| Page::Tasks(Some(s))));
                        entity.read_with(cx, |ui, _| {
                            if let Some(id) = ui.view.state.projects.keys().next() {
                                pages.push(Page::Project(*id));
                            }
                            if let Some(id) = ui.view.state.tasks.keys().next() {
                                pages.push(Page::Task(*id));
                            }
                        });
                        pages.push(Page::Dashboard);
                        for page in &pages {
                            entity.update(cx, |ui, cx| {
                                ui.go(*page);
                                if *page == Page::New {
                                    ui.prompt_seed = "Draft survives mode changes".into();
                                }
                                if *page == Page::Dashboard {
                                    ui.expand_first_active_role();
                                }
                                ui.rendered = false;
                                cx.notify();
                            });
                            for _ in 0..50 {
                                smoke_pause(30, cx).await;
                                if entity.read_with(cx, |ui, _| ui.rendered) {
                                    break;
                                }
                            }
                            assert!(
                                entity.read_with(cx, |ui, _| ui.rendered),
                                "Page did not render: {page:?}"
                            );
                            if *page == Page::New
                                && entity
                                    .read_with(cx, |ui, _| ui.fields.contains_key("description"))
                            {
                                for mode in [RunMode::Ask, RunMode::Plan, RunMode::Task] {
                                    entity.update(cx, |ui, cx| {
                                        let project = ui.new_project;
                                        ui.choose_mode(mode);
                                        assert_eq!(ui.run_mode, mode);
                                        assert_eq!(ui.new_project, project);
                                        assert_eq!(
                                            ui.val("description", cx),
                                            "Draft survives mode changes"
                                        );
                                        assert!(ui.command.is_none() && ui.review.is_none());
                                        cx.notify();
                                    });
                                    smoke_pause(60, cx).await;
                                }
                                println!("{NAME} preserved prompt and project across all modes");
                            }
                            #[cfg(debug_assertions)]
                            if matches!(page, Page::Task(_))
                                && std::env::var_os("MANDOOR_SMOKE_ANSWERS").is_some()
                            {
                                smoke_flow::answers(handle, &entity, cx).await;
                            }
                            #[cfg(debug_assertions)]
                            if matches!(page, Page::Task(_))
                                && std::env::var_os("MANDOOR_SMOKE_HANDOFF").is_some()
                            {
                                smoke_flow::handoff(handle, &entity, cx).await;
                            }
                            #[cfg(debug_assertions)]
                            if matches!(page, Page::Task(_))
                                && let Ok(previous) = std::env::var("MANDOOR_SMOKE_PREVIOUS")
                            {
                                timeline::smoke_handoffs(handle, &entity, &previous, cx).await;
                            }
                            if matches!(page, Page::Project(id) if *id != 0) {
                                let opened = entity.update(cx, |ui, cx| {
                                    let Some(c) = &ui.view.coordinator else {
                                        return false;
                                    };
                                    let Some(id) = ui.edit.defaults.first().cloned() else {
                                        return false;
                                    };
                                    let Ok((_, settings)) = ui.edit.role(c, &id) else {
                                        return false;
                                    };
                                    ui.start_role(id, settings);
                                    ui.rendered = false;
                                    cx.notify();
                                    true
                                });
                                if opened {
                                    for _ in 0..50 {
                                        smoke_pause(30, cx).await;
                                        if entity.read_with(cx, |ui, _| ui.rendered) {
                                            break;
                                        }
                                    }
                                    assert!(entity.read_with(cx, |ui, _| ui.rendered
                                        && ui.fields.contains_key("role-context")));
                                }
                            }
                            if *page == Page::Project(0) {
                                handle
                                    .update(cx, |_, window, cx| {
                                        entity.update(cx, |ui, cx| {
                                            let Some(Field::Line(input)) = ui.fields.get("name")
                                            else {
                                                panic!("Missing project name field");
                                            };
                                            input.update(cx, |state, cx| {
                                                state.set_value("Draft", window, cx)
                                            });
                                        });
                                    })
                                    .expect("edit smoke test project");
                                for mode in [ThemeMode::Light, ThemeMode::Dark, ThemeMode::Light] {
                                    handle
                                        .update(cx, |_, w, cx| Theme::change(mode, Some(w), cx))
                                        .expect("switch palette");
                                    smoke_pause(65, cx).await;
                                    entity.read_with(cx, |ui, cx| {
                                        assert_eq!(cx.theme().mode, mode);
                                        assert_eq!(ui.page, Page::Project(0));
                                        assert_eq!(ui.val("name", cx), "Draft");
                                    });
                                }
                                handle
                                    .update(cx, |_, w, cx| sync_system_theme(w, cx))
                                    .expect("restore palette");
                            }
                        }
                        println!(
                            "{} window and IPC ready, {} views rendered",
                            NAME,
                            pages.len()
                        );
                        if std::env::var_os("MANDOOR_SMOKE_HOLD").is_none() {
                            if smoke_actions.is_closed() || cfg!(target_os = "linux") {
                                cx.update(|cx| cx.quit());
                                return;
                            }
                            handle
                                .update(cx, |_, w, _| w.remove_window())
                                .expect("close UI");
                            drop(entity);
                            assert!(cx.update(|cx| cx.windows().is_empty()));
                            smoke_actions.try_send(status_icon::Action::Mute).unwrap();
                            smoke_actions.try_send(status_icon::Action::Open).unwrap();
                            smoke_actions.try_send(status_icon::Action::Open).unwrap();
                            smoke_actions.try_send(status_icon::Action::Quit).unwrap();
                        }
                        return;
                    }
                }
                eprintln!("Window or runtime unavailable");
                std::process::exit(1)
            }
        })
        .detach();
    });
}

/// Smoke tests only. macOS stops drawing a covered window, so draw it here
/// instead of taking focus from whatever the user is doing.
async fn smoke_pause(ms: u64, cx: &mut AsyncApp) {
    cx.background_executor()
        .timer(Duration::from_millis(ms))
        .await;
    cx.update(|cx| {
        for window in cx.windows() {
            let _ = window.update(cx, |_, w, cx| {
                if !w.is_visible() {
                    w.draw(cx).clear(cx);
                }
            });
        }
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Dashboard,
    Tasks(Option<Status>),
    New,
    Projects,
    Project(Id),
    Memory(Id),
    FollowUps(Id),
    Sessions,
    Coordinator,
    Agents,
    Workers,
    Settings,
    Task(Id),
    Compare(Id),
    Performance,
}
const QUEUES: [Status; 5] = [
    Status::Running,
    Status::WaitingApproval,
    Status::WaitingInput,
    Status::Failed,
    Status::Completed,
];
impl Page {
    fn title(self) -> &'static str {
        match self {
            Self::Dashboard => "Dashboard",
            Self::Tasks(None) => "All Tasks",
            Self::Tasks(Some(s)) => s.label(),
            Self::New => "New Task",
            Self::Projects => "Projects",
            Self::Project(0) => "Add Project",
            Self::Project(_) => "Project Settings",
            Self::Memory(_) => "Project Memory",
            Self::FollowUps(_) => "Follow-ups",
            Self::Sessions => "Sessions",
            Self::Coordinator => "Coordinator",
            Self::Agents => "Agents",
            Self::Workers => "Workers",
            Self::Settings => "Settings",
            Self::Task(_) => "Task Details",
            Self::Compare(_) => "Compare Runs",
            Self::Performance => "Worker Performance",
        }
    }
}

enum Field {
    Model(models::Picker),
    Line(Entity<InputState>),
    Multi(Entity<TextareaState>),
}
struct Ui {
    paths: Paths,
    fetching: bool,
    notice: Option<String>,
    app_icon: Arc<RenderImage>,
    view: View,
    page: Page,
    connected: bool,
    storage: Option<String>,
    health: std::collections::BTreeMap<Id, mandoor::codex::Health>,
    history: std::collections::BTreeMap<Id, String>,
    rendered: bool,
    error: Option<String>,
    pending: bool,
    probing: bool,
    provider_checks: providers::Checks,
    account_status: HashMap<Option<String>, &'static str>,
    switching: Option<Id>,
    following: Option<mandoor::continuation::Request>,
    preflight: codex::Preflight,
    command: Option<Cmd>,
    fields: HashMap<String, Field>,
    pickers: HashMap<choices::Field, choices::Picker>,
    inspection: inspection::Inspection,
    edit: Project,
    role: Option<String>,
    role_draft: WorkerSettings,
    /// The name of a restored version until the form takes it over.
    role_name: Option<String>,
    remove_role: Option<String>,
    new_project: Id,
    /// The task whose actions are explained.
    intents: Option<Id>,
    run_mode: RunMode,
    release: bool,
    prompt_seed: String,
    mentions: mentions::Mentions,
    attachments: Vec<mandoor::attachments::Attachment>,
    attachment_epoch: u64,
    pending_attachments: usize,
    assignments_open: bool,
    work: Vec<Work>,
    comparison: review::Comparison,
    suspended: Option<review::Editor>,
    editor_scroll: ScrollHandle,
    focus_input: Option<String>,
    versions: drafts::Versions,
    workflows: workflows::Workflows,
    review: Option<(Id, Draft, Vec<Resolved>)>,
    checks: Vec<Check>,
    memory: memory::Notes,
    follow_ups: followups::FollowUps,
    revisions: revisions::Revisions,
    runs: Option<mandoor::runs::Runs>,
    events: Option<(Id, Vec<mandoor::timeline::Found>)>,
    performance: performance::Performance,
    questions: Vec<mandoor::interview::Question>,
    suggestions: Vec<mandoor::suggest::Suggestion>,
    role_special: mandoor::config::Specialization,
    remember: bool,
    criteria: Vec<mandoor::criteria::Criterion>,
    returning: Option<Box<mandoor::criteria::Return>>,
    /// The result that is open for editing.
    criterion: Option<usize>,
    /// Questions that must have an answer before the start.
    required: Vec<String>,
    graph: graph::Graph,
    selected_worker: Option<Id>,
    /// The failed work whose role choices are open.
    reassign: Option<Id>,
    handoff: handoff::Handoff,
    kill: Option<kill::Target>,
    steering: Option<steer::Steering>,
    replan: Option<replan::Replanning>,
    restart: Option<Box<mandoor::kill::Restart>>,
    changes: Option<Box<mandoor::kill::Changes>>,
    discard: bool,
    timeline: timeline::View,
    task_scroll: ScrollHandle,
    summary_open: bool,
    diff: Option<results::Diff>,
    updates: updates::Updates,
}
type Ctx<'a> = gpui::Context<'a, Ui>;
fn row() -> Div {
    div().flex().items_center().gap_2()
}
fn col() -> Div {
    div().flex().flex_col().gap_2()
}
fn panel(cx: &App) -> Div {
    col()
        .p_3()
        .rounded_lg()
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().popover)
}
fn hint(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_size(px(12.))
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}
fn heading(text: impl Into<SharedString>) -> Div {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(14.))
        .child(text.into())
}
/// Multiline fields let Tab move on instead of indenting.
fn prose(input: Textarea) -> Div {
    div()
        .key_context(PROSE)
        .on_action(|_: &NextField, window, cx| window.focus_next(cx))
        .on_action(|_: &PreviousField, window, cx| window.focus_prev(cx))
        .child(input)
}
fn pad() -> Div {
    div().flex_1()
}
/// Every clickable element starts here. Tab reaches it, Enter or Space runs it
/// and the ring appears only during keyboard use. Draw the ring inside so that
/// scrolling regions and rounded lists cannot clip it.
fn control(id: impl Into<SharedString>, label: impl Into<SharedString>, cx: &App) -> Button {
    let t = cx.theme();
    let band = |color, width: f32| BoxShadow {
        color,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(width),
        inset: true,
    };
    // The inner band separates the ring from a primary button of similar color.
    let ring = vec![band(t.background, 3.5), band(t.ring, 2.)];
    let id = id.into();
    let button = Button::new(id.clone());
    #[cfg(debug_assertions)]
    let button = smoke_flow::test_focus(button, &id, cx);
    button
        .accessibility_label(label)
        .line_height(phi())
        .cursor_pointer()
        .focus_visible(move |s| s.shadow(ring))
}
fn choice(on: bool) -> Toggled {
    if on { Toggled::True } else { Toggled::False }
}
fn button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    primary: bool,
    cx: &Ctx,
    action: impl Fn(&mut Ui, &mut Ctx) + 'static,
) -> Button {
    styled_button(id, label, primary, cx).on_click(cx.listener(move |ui, _, _, cx| {
        action(ui, cx);
        cx.notify();
    }))
}
fn styled_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    primary: bool,
    cx: &Ctx,
) -> Button {
    let label = label.into();
    let t = cx.theme();
    let bg = if primary { t.primary } else { t.secondary };
    let fg = if primary {
        t.primary_foreground
    } else {
        t.secondary_foreground
    };
    let hover = if primary {
        t.primary_hover
    } else {
        t.secondary_hover
    };
    control(id, label.clone(), cx)
        .gap_2()
        .px_3()
        .h(px(29.))
        .rounded_md()
        .bg(bg)
        .text_color(fg)
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .hover(move |s| s.bg(hover))
        .child(label)
}
fn missing_panel(missing: &[Missing], cx: &App) -> Div {
    let mut list = panel(cx)
        .border_color(cx.theme().warning)
        .child(heading("Reassign before starting new tasks"));
    for item in missing {
        list = list.child(item.label());
    }
    list.child(hint(
        "Running sessions keep the settings they started with.",
        cx,
    ))
}
fn goto(label: &'static str, page: Page, cx: &Ctx) -> Button {
    button(format!("go-{page:?}"), label, false, cx, move |ui, _| {
        ui.go(page)
    })
}
fn tone(s: Status, cx: &App) -> Hsla {
    let t = cx.theme();
    match s {
        Status::Failed => t.danger,
        Status::Running | Status::Completed => t.success,
        Status::WaitingApproval => t.magenta,
        Status::WaitingInput => t.warning,
        _ => t.muted_foreground,
    }
}
fn tag(s: Status, cx: &App) -> Div {
    tagged(s, s.label(), cx)
}
fn tagged(s: Status, label: &'static str, cx: &App) -> Div {
    let color = tone(s, cx);
    div()
        .px_2()
        .py_0p5()
        .rounded_md()
        .text_size(px(11.))
        .text_color(color)
        .bg(color.opacity(0.08))
        .child(label)
}

impl Ui {
    fn new(paths: Paths, check_updates: bool, cx: &mut Ctx) -> Self {
        let data = paths.clone();
        cx.spawn(async move |this, cx| {
            let mut lost = None;
            loop {
                if this
                    .update(cx, |ui, _| ui.updates.installing.is_some())
                    .unwrap_or(false)
                {
                    cx.background_executor()
                        .timer(Duration::from_millis(200))
                        .await;
                    continue;
                }
                let Ok((cmd, online)) = this.update(cx, |v, cx| {
                    if matches!(v.page, Page::Task(_)) {
                        v.timeline.poll_scroll();
                    }
                    let cmd = v
                        .command
                        .take()
                        .or_else(|| {
                            let due = v.timeline.due(&v.page, v.view.state.revision)?;
                            v.connected.then_some(Cmd::Timeline(due))
                        })
                        .unwrap_or(Cmd::Poll(v.view.generation, v.view.state.revision));
                    if !matches!(cmd, Cmd::Poll(..) | Cmd::Timeline(_)) {
                        v.pending = true;
                        cx.notify();
                    }
                    (cmd, v.connected)
                }) else {
                    break;
                };
                let path = paths.clone();
                let request = cmd.clone();
                let reply = cx
                    .background_spawn(async move {
                        if !online {
                            return runtime::connect(&path);
                        }
                        runtime::send(&path, &request)
                    })
                    .await;
                let failed = reply.is_err();
                if this
                    .update(cx, |v, cx| {
                        v.pending = false;
                        match reply {
                            Err(err) => {
                                if let Some(action) =
                                    requests::LostCommand::capture(&cmd, &mut v.command)
                                {
                                    let source = if matches!(cmd, Cmd::LaunchReviewed(_)) {
                                        v.review.as_ref().and_then(|(_,draft,_)|draft.saved_version)
                                    } else {None};
                                    lost = Some((action,source));
                                    if matches!(cmd, Cmd::LaunchReviewed(_)) {
                                        v.review = None;
                                        v.switching = None;
                                        v.following = None;
                                    }
                                }
                                v.connected = false;
                                v.health.clear();
                                v.error = Some(format!("{err:#}"));
                            }
                            Ok(mut res) => {
                                if !v.connected {
                                    v.error = None;
                                }
                                v.connected = true;
                                let changed = v.health != res.health
                                    || v.history != res.history
                                    || v.storage != res.storage;
                                v.storage = res.storage;
                                v.history = res.history;
                                v.health = res.health;
                                if let Some(offer) = res.restart.take() {
                                    if v.page == Page::Task(offer.task) {
                                        v.restart = Some(offer);
                                    }
                                    v.error = None;
                                    cx.notify();
                                }
                                if let Some(found) = res.returning.take() {
                                    if v.page == Page::Task(found.task) {
                                        v.returning = Some(found);
                                    }
                                    v.error = None;
                                    cx.notify();
                                }
                                if let Some(found) = res.replan.take() {
                                    v.reviewed_plan(found);
                                    v.error = None;
                                    cx.notify();
                                }
                                if let Some(found) = res.update.take() {
                                    v.reviewed_update(found);
                                    v.error = None;
                                    cx.notify();
                                }
                                if let Some(found) = res.changes.take() {
                                    if v.page == Page::Task(found.task) {
                                        v.changes = Some(found);
                                        v.discard = false;
                                    }
                                    v.error = None;
                                    cx.notify();
                                }
                                if let Some(offer) = res.handoff.take() {
                                    v.receive_offer(offer);
                                    v.error = None;
                                    cx.notify();
                                }
                                if let Some(data) = res.timeline.take() {
                                    v.timeline.receive(data, cx);
                                }
                                if let Some(view) = res.view.take() {
                                    if v.view.codex_cli != view.codex_cli
                                        || v.view.codex_accounts != view.codex_accounts
                                    {
                                        v.account_status.clear();
                                    }
                                    if let Some((action,source)) = lost.take() {
                                        if let Some(task)=source.and_then(|id|view.state.launched_draft(id)) {
                                            v.go(Page::Task(task));
                                            v.notice=Some("Recovered the saved draft's existing task after reconnecting.".into());
                                        } else {
                                            v.error = Some(action.reconcile(&view.state));
                                        }
                                    }
                                    v.discard_closed_answers(&view.state);
                                    cx.global_mut::<sounds::Ears>().choose(view.sounds.clone());
                                    v.view = view;
                                } else if matches!(cmd, Cmd::Poll(..)) {
                                    if changed || matches!(v.page, Page::Task(_)) {
                                        cx.notify();
                                    }
                                    return;
                                }
                                // A review can finish after an edit or project switch.
                                // Discard its notes, questions and errors along with
                                // the token. An already-created task still has a receipt.
                                if let Cmd::Preview(draft) | Cmd::ReadOnly(draft) = &cmd
                                    && res.saved.is_none()
                                    && (v.page != Page::New || v.task_draft(cx).as_ref() != Some(draft))
                                {
                                    if let Some(id) = res.review_id {
                                        v.send(Cmd::DiscardReview(id));
                                    }
                                    if v.page == Page::New && v.new_project == draft.project {
                                        v.review = None;
                                        v.notice = Some("The draft changed during review. Check the current inputs again.".into());
                                    }
                                    cx.notify();
                                    return;
                                }
                                // Polls also carry new snapshots. Only a review replaces its checks.
                                if matches!(
                                    cmd,
                                    Cmd::ReviewAccount { .. } | Cmd::ReviewContinuation(_)
                                ) || v.page == Page::New
                                    && matches!(cmd, Cmd::Preview(_) | Cmd::ReadOnly(_))
                                {
                                    v.comparison.blocked = match &cmd {
                                        Cmd::Preview(d)|Cmd::ReadOnly(d) if res.error.is_some()=> Some(d.clone()),
                                        _ => None,
                                    };
                                    v.checks = res.checks;
                                    v.set_questions(res.questions);
                                    v.suggestions = res.suggestions;
                                }
                                v.receive_follow_ups(&cmd, res.follow_ups, res.error.is_some());
                                v.receive_revisions(&cmd, res.revisions, res.error.is_some());
                                v.receive_runs(res.runs);
                                v.receive_performance(
                                    &cmd,
                                    res.performance,
                                    res.error.is_some(),
                                );
                                v.receive_events(&cmd, res.found, res.error.is_some());
                                v.receive_memory(
                                    &cmd,
                                    res.memory,
                                    res.keep_days,
                                    res.error.is_some(),
                                );
                                if let Some(error) = res.error {
                                    // Back to the editor, with the failed checks.
                                    if matches!(cmd, Cmd::Preview(_)) {
                                        v.review = None;
                                    }
                                    if matches!(cmd, Cmd::LaunchReviewed(_)) {
                                        v.review = None;
                                        v.switching = None;
                                        v.following = None;
                                        if let Some(task) = res.saved {
                                            v.go(Page::Task(task));
                                        }
                                    }
                                    v.error = Some(match cmd {
                                        Cmd::Reply(ref r) => format!(
                                            "Request #{} · Worker #{} · {error}",
                                            r.request, r.worker
                                        ),
                                        _ => error,
                                    });
                                } else {
                                    let cmd = match cmd {
                                        Cmd::ReadOnly(d)
                                            if res.review_id.is_some() || res.preview_only =>
                                        {
                                            Cmd::Preview(d)
                                        }
                                        other => other,
                                    };
                                    match cmd {
                                        Cmd::SaveDraft(ref draft) => {
                                            if let Some(version)=res.saved {v.draft_saved(draft,version,cx);}
                                        }
                                        Cmd::OpenDraft{version,..}=>{
                                            if let Some(opened)=res.opened.take(){v.draft_opened(version,opened,cx);}
                                        }
                                        Cmd::HandOff(_) => v.handoff = Default::default(),
                                        Cmd::DiscardChanges(_) => {
                                            v.changes = None;
                                            v.discard = false;
                                        }
                                        Cmd::Restart(_) => {
                                            v.restart = None;
                                            v.fields.remove("correction");
                                        }
                                        Cmd::SendUpdate(_) => v.close_steering(),
                                        Cmd::Replan(_) => v.close_replan(),
                                        Cmd::Return(review) => {
                                            if review.revision.is_some() {
                                                v.close_replan();
                                            }
                                            v.returning = None;
                                            v.fields
                                                .retain(|key, _| !key.starts_with("return-text"));
                                        }
                                        Cmd::KillReason { .. } => {
                                            v.fields.remove("kill-why");
                                            v.notice = Some("Reason saved in the timeline".into());
                                        }
                                        Cmd::AddAccount(_) => {
                                            v.fields.remove("account-label");
                                            v.fields.remove("account-home");
                                        }
                                        Cmd::ReviewContinuation(request) => {
                                            if v.follow_up_request(cx).as_ref() == Some(&request)
                                                && let Ok(draft) =
                                                    v.view.state.follow_up_draft(&request)
                                                && v.page
                                                    == Page::Task(
                                                        v.view.state.workers[&request.worker].task,
                                                    )
                                                && let Some((id, configs)) =
                                                    res.review_id.zip(res.preview)
                                            {
                                                v.following = Some(request);
                                                v.review = Some((id, draft, configs));
                                                v.verify_review(cx);
                                            } else if let Some(id) = res.review_id {
                                                v.send(Cmd::DiscardReview(id));
                                            }
                                        }
                                        Cmd::ReviewAccount { worker, account } => {
                                            if let Page::Task(task) = v.page
                                                && v.view
                                                    .state
                                                    .workers
                                                    .get(&worker)
                                                    .is_some_and(|w| w.task == task)
                                                && let Ok(draft) =
                                                    v.view.state.switch_draft(worker, account)
                                                && let Some((id, configs)) =
                                                    res.review_id.zip(res.preview)
                                            {
                                                v.switching = Some(worker);
                                                v.review = Some((id, draft, configs));
                                                v.verify_review(cx);
                                            } else if let Some(id) = res.review_id {
                                                v.send(Cmd::DiscardReview(id));
                                            }
                                        }
                                        Cmd::ConfigureProvider(provider, None) => {
                                            for suffix in ["cli", "model", "provider"] {
                                                v.fields
                                                    .remove(&format!("{}-{suffix}", provider.id()));
                                            }
                                        }
                                        Cmd::ConfigureCodex(_) => {
                                            v.fields.remove("codex-cli");
                                        }
                                        Cmd::Launch(_)
                                        | Cmd::ReadOnly(_)
                                        | Cmd::LaunchReviewed(_) => {
                                            if let Some(id) = res.saved {
                                                v.go(Page::Task(id))
                                            }
                                        }
                                        Cmd::Preview(d) => {
                                            if let Some(resolved)=&res.preview {
                                                v.comparison.observe(&d,resolved,&v.checks);
                                            }
                                            v.review = res
                                                .review_id
                                                .or_else(|| {
                                                    res.preview_only.then_some(LOCAL_PREVIEW)
                                                })
                                                .zip(res.preview)
                                                .map(|(id, configs)| (id, d, configs));
                                            v.verify_review(cx);
                                            if v.review.is_none() {
                                                v.error = Some(
                                                    "Update the runtime to use reviewed launches."
                                                        .into(),
                                                );
                                            }
                                        }
                                        Cmd::DraftFollowUp(project, _) => {
                                            if let Some(version) = res.saved
                                                && v.page == Page::FollowUps(project)
                                            {
                                                v.follow_up_drafted(project, version, cx);
                                            }
                                        }
                                        Cmd::Save(_) | Cmd::Remove(_) => {
                                            v.revisions = Default::default();
                                            v.go(Page::Projects)
                                        }
                                        Cmd::Select(_) | Cmd::SelectGit { .. } => {
                                            v.go(Page::Coordinator)
                                        }
                                        _ => {}
                                    }
                                }
                            }
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(if failed { 1800 } else { 260 }))
                    .await;
            }
        })
        .detach();
        let mut ui = Self {
            paths: data,
            fetching: false,
            notice: None,
            app_icon: cx
                .svg_renderer()
                .render_single_frame(APP_ICON, APP_ICON_SIZE / 1024.)
                .expect("Invalid embedded Mandoor icon"),
            view: View::default(),
            page: Page::Dashboard,
            connected: false,
            storage: None,
            health: Default::default(),
            history: Default::default(),
            rendered: false,
            error: None,
            command: None,
            pending: false,
            probing: false,
            provider_checks: Default::default(),
            account_status: HashMap::new(),
            switching: None,
            following: None,
            preflight: Default::default(),
            fields: HashMap::new(),
            pickers: HashMap::new(),
            inspection: Default::default(),
            edit: Project::default(),
            role: None,
            role_draft: WorkerSettings::default(),
            role_name: None,
            remove_role: None,
            new_project: 0,
            intents: None,
            run_mode: RunMode::Task,
            release: false,
            prompt_seed: String::new(),
            mentions: Default::default(),
            attachments: vec![],
            attachment_epoch: 0,
            pending_attachments: 0,
            assignments_open: false,
            work: vec![],
            comparison: Default::default(),
            suspended: None,
            editor_scroll: ScrollHandle::new(),
            focus_input: None,
            versions: Default::default(),
            workflows: Default::default(),
            review: None,
            checks: vec![],
            graph: Default::default(),
            selected_worker: None,
            reassign: None,
            handoff: Default::default(),
            kill: None,
            steering: None,
            replan: None,
            restart: None,
            changes: None,
            discard: false,
            memory: Default::default(),
            follow_ups: Default::default(),
            revisions: Default::default(),
            runs: None,
            events: None,
            performance: Default::default(),
            questions: vec![],
            suggestions: vec![],
            role_special: Default::default(),
            remember: false,
            criteria: vec![],
            returning: None,
            criterion: None,
            required: vec![],
            timeline: Default::default(),
            task_scroll: ScrollHandle::new(),
            summary_open: false,
            diff: None,
            updates: Default::default(),
        };
        if check_updates {
            ui.check_updates(cx);
        } else {
            ui.smoke_check(cx);
        }
        ui
    }
    fn open_worker(&mut self, task: Id, worker: Id) {
        self.go(Page::Task(task));
        self.selected_worker = Some(worker);
    }
    fn go(&mut self, page: Page) {
        self.focus_input = None;
        self.inspection.close();
        if self.resume_editor(page) {
            return;
        }
        self.editor_scroll = ScrollHandle::new();
        self.workflows.close();
        self.provider_checks.clear();
        if matches!(self.page, Page::Task(_)) {
            self.timeline = Default::default();
            self.task_scroll = ScrollHandle::new();
            self.summary_open = false;
            self.diff = None;
        }
        self.selected_worker = None;
        self.handoff = Default::default();
        self.kill = None;
        self.close_steering();
        self.close_replan();
        self.returning = None;
        self.restart = None;
        self.changes = None;
        self.discard = false;
        self.remove_role = None;
        self.comparison = Default::default();
        self.page = page;
        self.notice = None;
        self.error = None;
        self.fields.retain(|key, _| key.starts_with("answer"));
        self.pickers
            .retain(|field, _| matches!(field, choices::Field::Answer(_)));
        self.review = None;
        self.switching = None;
        self.following = None;
        self.checks.clear();
        self.role = None;
        if let Page::Project(id) = page {
            self.edit = self
                .view
                .state
                .projects
                .get(&id)
                .cloned()
                .unwrap_or_else(|| Project {
                    selected: Some(Default::default()),
                    ..Default::default()
                });
            if let Some(c) = &self.view.coordinator {
                self.edit.pin_roles(c);
            }
        }
        if page == Page::New {
            self.run_mode = RunMode::Task;
            self.prompt_seed.clear();
            self.assignments_open = false;
            self.pick_project(
                self.view
                    .state
                    .projects
                    .keys()
                    .next()
                    .copied()
                    .unwrap_or_default(),
            );
        }
    }
    fn send(&mut self, cmd: Cmd) {
        if !self.connected
            || self.pending
            || self.command.is_some()
            || self.updates.installing.is_some()
        {
            self.error = Some("Wait for the runtime to be ready.".into());
            return;
        }
        self.error = None;
        self.command = Some(cmd);
    }
    fn field(
        &mut self,
        key: &str,
        label: &str,
        value: &str,
        multi: bool,
        window: &mut Window,
        cx: &mut Ctx,
    ) -> Div {
        let field = self.fields.entry(key.to_owned()).or_insert_with(|| {
            if multi {
                let e = cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .rows(3)
                        .default_value(value.to_owned())
                });
                cx.subscribe(&e, |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify()
                    }
                })
                .detach();
                Field::Multi(e)
            } else {
                let e = cx.new(|cx| InputState::new(window, cx).default_value(value.to_owned()));
                cx.subscribe(&e, |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify()
                    }
                })
                .detach();
                Field::Line(e)
            }
        });
        let line = col()
            .gap_1()
            .flex_1()
            .min_w_0()
            .child(hint(label.to_owned(), cx));
        let line = if self.focus_input.as_deref() == Some(key) {
            self.focus_input = None;
            let focus = match field {
                Field::Line(input) => input.read(cx).focus_handle(cx),
                Field::Multi(input) => input.read(cx).focus_handle(cx),
                Field::Model(_) => unreachable!(),
            };
            // After this draw. A covered window gets no next frame.
            window.defer(cx, move |window, cx| focus.focus(window, cx));
            review::reveal(line, self.page == Page::New, &self.editor_scroll)
        } else {
            line
        };
        match field {
            Field::Multi(e) if matches!(key, "description" | "steer-text") => {
                let ui = cx.weak_entity();
                let input = Textarea::new(e).on_paste(move |item, _, cx| {
                    ui.update(cx, |ui, cx| ui.paste(item, cx)).unwrap_or(false)
                });
                line.child(prose(input))
            }
            Field::Multi(e) => line.child(prose(Textarea::new(e))),
            Field::Line(e)
                if matches!(
                    key,
                    "coordinator" | "root" | "history" | "codex-cli" | "claude-cli" | "hermes-cli"
                ) =>
            {
                let files = key.ends_with("-cli");
                let input = e.clone();
                let browse = control(format!("browse-{key}"), format!("Browse · {label}"), cx)
                    .gap_2()
                    .px_2()
                    .h(px(29.))
                    .rounded_md()
                    .child(Icon::Folder)
                    .child("Browse")
                    .on_click(cx.listener(move |_, _, window, cx| {
                        let folder = cx.prompt_for_paths(PathPromptOptions {
                            files,
                            directories: !files,
                            multiple: false,
                            prompt: Some(
                                if files {
                                    "Choose executable"
                                } else {
                                    "Choose folder"
                                }
                                .into(),
                            ),
                        });
                        let input = input.clone();
                        cx.spawn_in(window, async move |this, cx| match folder.await {
                            Ok(Ok(Some(paths))) => {
                                if let Some(path) = paths.first() {
                                    let _ = cx.update(|window, cx| {
                                        input.update(cx, |state, cx| {
                                            state.set_value(path.display().to_string(), window, cx)
                                        })
                                    });
                                }
                            }
                            Ok(Err(err)) => {
                                let _ = this.update(cx, |ui, cx| {
                                    ui.error = Some(err.to_string());
                                    cx.notify();
                                });
                            }
                            _ => {}
                        })
                        .detach()
                    }));
                line.child(
                    row()
                        .child(div().flex_1().min_w_0().child(Input::new(e)))
                        .child(browse),
                )
            }
            Field::Line(e) => line.child(Input::new(e)),
            Field::Model(_) => unreachable!(),
        }
    }
    fn val(&self, key: &str, cx: &App) -> String {
        self.fields
            .get(key)
            .map(|f| match f {
                Field::Model(p) => p.value(cx).into(),
                Field::Line(v) => v.read(cx).value(),
                Field::Multi(v) => v.read(cx).value(),
            })
            .unwrap_or_default()
            .trim()
            .to_string()
    }
    fn count(&self, status: Status) -> usize {
        self.view
            .state
            .tasks
            .values()
            .filter(|t| self.view.state.matches(t, status))
            .count()
    }
    fn link(&self, page: Page, icon: Icon, cx: &Ctx) -> Button {
        let t = cx.theme();
        let active = page == self.page
            || matches!(
                (page, self.page),
                (
                    Page::Projects,
                    Page::Project(_) | Page::Memory(_) | Page::FollowUps(_)
                ) | (Page::Tasks(None), Page::Task(_) | Page::Compare(_))
                    | (Page::Workers, Page::Performance)
            );
        let hover = t.sidebar_accent;
        let label = match page {
            Page::Tasks(Some(status)) => format!("{} · {} tasks", page.title(), self.count(status)),
            _ => page.title().to_owned(),
        };
        let mut item = control(format!("nav-{page:?}"), label, cx)
            .aria_selected(active)
            .w_full()
            .h(px(29.))
            .px_2()
            .rounded_md()
            .text_size(px(13.))
            .gap_2()
            .when(active, |d| d.bg(t.border).font_weight(FontWeight::MEDIUM))
            .when(!active, |d| d.hover(move |s| s.bg(hover)))
            .child(icon)
            .child(page.title())
            .child(pad());
        if page == Page::Settings && self.updates.highlight() {
            item = item.child(
                div()
                    .text_size(px(11.))
                    .text_color(t.primary)
                    .child("Update"),
            );
        }
        if let Page::Tasks(Some(status)) = page {
            let n = self.count(status);
            let color = if n > 0 {
                tone(status, cx)
            } else {
                t.muted_foreground
            };
            item = item.child(
                div()
                    .text_size(px(11.))
                    .text_color(color)
                    .child(n.to_string()),
            );
        }
        item.on_click(cx.listener(move |v, _, _, cx| {
            v.go(page);
            cx.notify()
        }))
    }
    fn sidebar(&self, cx: &Ctx) -> Div {
        let mut side = col()
            .gap_0p5()
            .w(px(194.))
            .flex_shrink_0()
            .h_full()
            .bg(cx.theme().sidebar)
            .text_color(cx.theme().sidebar_foreground)
            .border_r_1()
            .border_color(cx.theme().sidebar_border)
            .p_3()
            .child(
                row()
                    .flex_shrink_0()
                    .pb_2()
                    .child(img(self.app_icon.clone()).size(px(APP_ICON_SIZE)))
                    .child(heading(NAME)),
            )
            .child(button("new", "＋   New Task", true, cx, |v, _| {
                v.go(Page::New)
            }))
            .child(
                div()
                    .mt_2()
                    .child(self.link(Page::Dashboard, Icon::LayoutDashboard, cx)),
            )
            .child(hint("TASKS", cx).mt_3().ml_2().mb_1())
            .child(self.link(Page::Tasks(None), Icon::ListTodo, cx));
        for (s, icon) in QUEUES.into_iter().zip([
            Icon::Activity,
            Icon::ShieldCheck,
            Icon::MessageCircle,
            Icon::CircleX,
            Icon::CircleCheck,
        ]) {
            side = side.child(self.link(Page::Tasks(Some(s)), icon, cx));
        }
        side.child(hint("MANAGEMENT", cx).mt_3().ml_2().mb_1())
            .child(self.link(Page::Projects, Icon::Folder, cx))
            .child(self.link(Page::Sessions, Icon::Terminal, cx))
            .child(self.link(Page::Coordinator, Icon::Network, cx))
            .child(self.link(Page::Agents, Icon::Bot, cx))
            .child(self.link(Page::Workers, Icon::Users, cx))
            .child(pad())
            .child(self.link(Page::Settings, Icon::Settings, cx))
    }
    fn settings(&mut self, window: &mut Window, cx: &mut Ctx) -> Div {
        if let Some(card) = self.setup_for_draft(window, cx) {
            return card;
        }
        let path = self
            .view
            .selection
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        let mut body = col().child(heading("Coordinator"));
        if path.is_empty() {
            body = body
                .child(hint(
                    "Choose a local folder or fetch a Git repository. The address below is the starter coordinator. Replace it to use another one.",
                    cx,
                ))
                .child(row().child(button(
                    "starter",
                    "View starter repository",
                    false,
                    cx,
                    |_, cx| cx.open_url(STARTER),
                )));
        } else if self.view.warning.is_some() {
            body = body.child(
                panel(cx)
                    .border_color(cx.theme().warning)
                    .child(heading("Saved coordinator unavailable"))
                    .child(hint(path.clone(), cx))
                    .child("If the folder moved, browse to its new location. You can also choose a different coordinator. The saved selection stays until the new folder passes validation."),
            );
        } else if let Some(url) = &self.view.repository {
            body = body.child(hint(format!("Using a fetched copy of {url}"), cx));
        } else {
            body = body.child(hint("Choose another folder to switch coordinators.", cx));
        }
        // The fetched copy is not a folder for the user to edit.
        let folder = if self.view.repository.is_some() {
            String::new()
        } else {
            path
        };
        body
        .child(self.field("coordinator","Folder with coordinator.yaml",&folder,false,window,cx))
        .child(row().child(button("select","Validate & use folder",true,cx,|v,cx|v.send(Cmd::Select(v.val("coordinator",cx).into()))))
        .child(button("reload","Reload",false,cx,|v,_|v.send(Cmd::Reload))))
        .child(self.repository_settings(window,cx))
        .child(hint(format!("{}  ·  Default {DEFAULT_LIMIT} workers per project  ·  Global limit {GLOBAL_LIMIT}",APP_ID),cx))
        .child(self.sound_settings(cx))
        .child(self.codex_settings(window,cx))
        .child(self.provider_settings(mandoor::providers::Provider::Claude,window,cx))
        .child(self.provider_settings(mandoor::providers::Provider::Hermes,window,cx))
        .child(self.update_panel(cx))
    }
    fn catalog(&self, cx: &Ctx) -> Div {
        let Some(c) = &self.view.coordinator else {
            return col().child(goto("Set up coordinator", Page::Settings, cx));
        };
        let mut body = col()
            .child(
                row()
                    .child(heading(c.name.clone()))
                    .child(pad())
                    .child(goto("Settings", Page::Settings, cx))
                    .child(button("reload", "Reload", false, cx, |v, _| {
                        v.send(Cmd::Reload)
                    })),
            )
            .child(hint(c.root.display().to_string(), cx));
        match self.page {
            Page::Agents => {
                body = body.child(
                    panel(cx)
                        .child(heading("Mock · Simulation"))
                        .child(hint(
                            "Local scenarios only. No project files are changed.",
                            cx,
                        ))
                        .child(self.agent_usage(MOCK, cx)),
                );
                if !c.agents.contains_key(CODEX) {
                    body = body.child(
                        panel(cx)
                            .child(heading("Codex CLI · codex"))
                            .child(hint(
                                if self.view.codex_cli.is_some() {
                                    "Read-only Ask and Plan · review before sending"
                                } else {
                                    "Off · enable in Settings"
                                },
                                cx,
                            ))
                            .child(self.agent_usage(CODEX, cx)),
                    );
                }
                for provider in mandoor::providers::Provider::ALL {
                    if !c.agents.contains_key(provider.id()) {
                        body = body.child(
                            panel(cx)
                                .child(heading(format!("{} · {}", provider.label(), provider.id())))
                                .child(hint("Local Ask and Plan previews · No live requests", cx))
                                .child(self.agent_usage(provider.id(), cx)),
                        );
                    }
                }
                for profile in c.agents.values() {
                    body = body.child(
                        panel(cx)
                            .child(heading(profile.name.clone()))
                            .child(hint(
                                format!(
                                    "{} · {} · {}",
                                    profile.id,
                                    profile.adapter,
                                    profile.model.as_deref().unwrap_or("default")
                                ),
                                cx,
                            ))
                            .child(self.agent_usage(&profile.id, cx)),
                    )
                }
            }
            Page::Workers => {
                body = body.child(row().child(button(
                    "open-performance",
                    "Show performance",
                    false,
                    cx,
                    |ui, _| ui.open_performance(None),
                )));
                for (id, role) in &c.roles {
                    body = body.child(
                        panel(cx)
                            .child(heading(format!("{}  ·  {id}", role.name)))
                            .child(self.role_usage(id, cx))
                            .child(role.instructions.clone()),
                    )
                }
            }
            _ => {
                for project in self.view.state.projects.values() {
                    let missing = project.missing(c);
                    if !missing.is_empty() {
                        body = body.child(missing_panel(&missing, cx).child(
                            row().child(hint(project.name.clone(), cx)).child(goto(
                                "Edit project",
                                Page::Project(project.id),
                                cx,
                            )),
                        ));
                    }
                }
                body = body.child(panel(cx).child(c.shared.clone()))
            }
        }
        body
    }
    fn usage_line(
        &self,
        uses: impl Fn(&Project) -> bool,
        runs: impl Fn(&Resolved) -> bool,
        cx: &App,
    ) -> Div {
        let state = &self.view.state;
        let projects = state
            .projects
            .values()
            .filter(|p| uses(p))
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>();
        let active = state
            .workers
            .values()
            .filter(|w| !w.status().terminal() && runs(&w.config))
            .count();
        let projects = if projects.is_empty() {
            "No project settings use this".to_owned()
        } else {
            format!("Used in {}", projects.join(", "))
        };
        hint(format!("{projects}  ·  {active} active session(s)"), cx)
    }
    fn agent_usage(&self, id: &str, cx: &App) -> Div {
        self.usage_line(|p| p.uses_agent(id), |r| r.agent == id, cx)
    }
    fn role_usage(&self, id: &str, cx: &App) -> Div {
        self.usage_line(
            |p| p.overrides.contains_key(id) || p.defaults.iter().any(|role| role == id),
            |r| r.role == id,
            cx,
        )
    }
}
fn storage_notice(why: &str, cx: &App) -> impl IntoElement {
    let message = "Mandoor cannot save. Running agents continue. New work, replies and cancellations are blocked. Keep Mandoor open to retain unsaved results. Free disk space or check access to the data folder.";
    col()
        .id("storage-notice")
        .role(gpui::Role::Alert)
        .aria_label(message)
        .aria_description(why.to_owned())
        .flex_shrink_0()
        .w_full()
        .gap_1()
        .text_color(cx.theme().danger)
        .child(div().whitespace_normal().child(message))
        .child(hint(why.to_owned(), cx).truncate())
}

impl Render for Ui {
    fn render(&mut self, window: &mut Window, cx: &mut Ctx) -> impl IntoElement {
        self.rendered = true;
        let content = match self.page {
            Page::Dashboard => self.dashboard(window, cx),
            Page::Projects => self.projects(cx),
            Page::Project(_) => self.project_form(window, cx),
            Page::Memory(id) => self.memory_page(id, window, cx),
            Page::FollowUps(id) => self.follow_ups_page(id, window, cx),
            Page::Compare(id) => self.compare_page(id, cx),
            Page::Performance => self.performance_page(cx),
            Page::New => self.task_form(window, cx),
            Page::Tasks(None) => self.all_tasks(window, cx),
            Page::Tasks(status) => self.tasks(status, cx),
            Page::Task(id) => self.detail(id, window, cx),
            Page::Sessions => self.sessions(cx),
            Page::Settings => self.settings(window, cx),
            _ => self.catalog(cx),
        };
        let repair = self.view.warning.is_some() && self.page != Page::Settings;
        let repair = repair.then(|| goto("Fix in Settings", Page::Settings, cx));
        let t = cx.theme();
        let mut body = col().flex_1().min_w_0().h_full().gap_3().p_5().child(
            row()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(18.))
                        .child(self.page.title()),
                )
                .child(pad())
                .child(div().size(px(7.)).rounded_full().bg(if self.connected {
                    t.success
                } else {
                    t.warning
                }))
                .child(hint(
                    if !self.connected {
                        "Reconnecting…"
                    } else if self.pending {
                        "Saving…"
                    } else {
                        "Runtime connected"
                    },
                    cx,
                )),
        );
        body = body.children(self.review_summary(cx));
        for error in [&self.view.warning, &self.error].into_iter().flatten() {
            body = body.child(div().text_color(t.danger).child(error.clone()));
        }
        if let Some(why) = &self.storage {
            body = body.child(storage_notice(why, cx));
        }
        body = body.when_some(repair, |body, link| body.child(row().child(link)));
        let quiet = self.health.values().filter(|v| v.warning).count();
        if quiet > 0 && self.page != Page::Sessions {
            body = body.child(
                row()
                    .child(
                        div()
                            .text_color(t.warning)
                            .child(format!("Quiet Codex workers · {quiet}")),
                    )
                    .child(goto("Check sessions", Page::Sessions, cx)),
            );
        }
        #[cfg(all(debug_assertions, target_os = "macos"))]
        let content = if cx.has_global::<smoke_flow::PreviewNotices>() {
            body = body.child(storage_notice("No space left on device (os error 28)", cx));
            panel(cx)
                .child(heading("Developer #317"))
                .child(tasks::missed_updates(156, 317, cx))
        } else {
            content
        };
        let area = div()
            .id(format!("view-{:?}", self.page))
            .flex_1()
            .min_h_0()
            .min_w_0();
        let body = if self.page == Page::New {
            body.child(
                area.relative()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&self.editor_scroll)
                    .child(content.w_full().flex_shrink_0())
                    .vertical_scrollbar(&self.editor_scroll),
            )
        } else if matches!(self.page, Page::Task(_))
            && !self.timeline.inspecting()
            && self.switching.is_none()
            && self.following.is_none()
        {
            // Retain the outer position when visiting an event in a long task.
            body.child(
                area.relative()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&self.task_scroll)
                    .child(content.w_full().flex_shrink_0())
                    .vertical_scrollbar(&self.task_scroll),
            )
        } else {
            body.child(area.overflow_y_scrollbar().child(content))
        };
        row()
            .gap_0()
            .size_full()
            .bg(t.background)
            .text_color(t.foreground)
            .text_size(px(13.))
            .child(self.sidebar(cx))
            .child(body)
    }
}
