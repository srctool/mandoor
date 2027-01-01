mod links;
mod overview;
use super::*;
use links::{Link, Motion, counts, draw_links, marker, marker_position};
use std::collections::BTreeMap;

const MIN_NETWORK_WIDTH: f32 = 590.;

#[derive(Default)]
pub(super) struct Graph {
    network: bool,
    open_project: Option<Id>,
    show_idle: bool,
    expanded: Option<Key>,
    focus: Option<Id>,
    inspect: Option<(Key, Id)>,
    paused: bool,
    zoom: i32,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    owner: Option<Id>,
    role: String,
}
impl Key {
    fn new(p: Id, id: &str) -> Self {
        Self {
            owner: id.starts_with("local:").then_some(p),
            role: id.into(),
        }
    }
}
#[derive(Default)]
struct Group {
    name: String,
    projects: BTreeMap<Id, Vec<Id>>,
}
fn groups(view: &View) -> BTreeMap<Key, Group> {
    let mut groups = BTreeMap::<Key, Group>::new();
    if let Some(c) = &view.coordinator {
        for p in view.state.projects.values() {
            for id in p.role_ids(c) {
                let Ok((r, w)) = p.role(c, &id) else { continue };
                if w.disabled
                    || (!id.starts_with("local:")
                        && !p.defaults.contains(&id)
                        && !p.overrides.contains_key(&id))
                {
                    continue;
                }
                let group = groups.entry(Key::new(p.id, &id)).or_default();
                group.name = r.name;
                group.projects.entry(p.id).or_default();
            }
        }
    }
    for w in view
        .state
        .workers
        .values()
        .filter(|w| w.visible() && view.state.projects.contains_key(&w.project))
    {
        let group = groups
            .entry(Key::new(w.project, &w.config.role))
            .or_default();
        if group.name.is_empty() {
            group.name = w.config.name.clone();
        }
        group.projects.entry(w.project).or_default().push(w.id);
    }
    groups
}
#[derive(Clone, Copy)]
struct Position {
    column: usize,
    y: f32,
}
struct Edge {
    from: Position,
    to: Position,
    status: Option<Status>,
    dim: bool,
    idle: bool,
}
fn ordinate(index: usize, count: usize, height: f32) -> f32 {
    height * (index as f32 + 0.5) / count.max(1) as f32
}
fn column(x: usize, expanded: bool) -> f32 {
    if expanded {
        [0.134, 0.397, 0.623, 0.872][x]
    } else {
        [0.155, 0.447, 0.65, 0.868][x]
    }
}
fn node_width(col: usize) -> f32 {
    match col {
        0 => 172.,
        2 => 98.,
        _ => 132.,
    }
}
fn node(pos: Position, expanded: bool, content: impl IntoElement) -> Div {
    let width = node_width(pos.column);
    div()
        .absolute()
        .left(relative(column(pos.column, expanded)))
        .top(px(pos.y - 21.))
        .child(
            div()
                .ml(px(-width / 2.))
                .w(px(width))
                .h(px(42.))
                .child(content),
        )
}
fn tile(
    id: String,
    title: String,
    note: String,
    active: bool,
    color: Hsla,
    cx: &Ctx,
    click: impl Fn(&mut Ui) + 'static,
) -> Button {
    let bg = cx.theme().secondary;
    control(id, format!("{title} · {note}"), cx)
        .flex_col()
        .items_stretch()
        .size_full()
        .gap_0()
        .px_2()
        .rounded_lg()
        .border_1()
        .bg(if active {
            cx.theme().background.blend(color.opacity(0.12))
        } else {
            cx.theme().background
        })
        .border_color(if active { color } else { cx.theme().border })
        .hover(move |s| s.bg(bg))
        .child(
            div()
                .text_size(px(12.))
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(
            div()
                .text_size(px(11.))
                .text_color(color)
                .truncate()
                .child(note),
        )
        .on_click(cx.listener(move |ui, _, _, cx| {
            click(ui);
            cx.notify();
        }))
}

impl Ui {
    pub(super) fn expand_first_active_role(&mut self) {
        self.graph.network = true;
        self.graph.expanded = groups(&self.view)
            .into_iter()
            .find(|(_, g)| g.projects.values().any(|ids| !ids.is_empty()))
            .map(|(key, _)| key);
    }
    pub(super) fn dashboard(&self, window: &mut Window, cx: &Ctx) -> Div {
        let mut summary = row();
        for s in QUEUES {
            let bg = cx.theme().secondary;
            let icon = match s {
                Status::Running => Icon::Activity,
                Status::Failed => Icon::CircleX,
                Status::WaitingApproval => Icon::ShieldCheck,
                Status::WaitingInput => Icon::MessageCircle,
                _ => Icon::CircleCheck,
            };
            summary = summary.child(
                control(
                    s.label(),
                    format!("{} · {} tasks", s.label(), self.count(s)),
                    cx,
                )
                .flex_col()
                .items_stretch()
                .gap_2()
                .flex_1()
                .min_w_0()
                .p_2()
                .rounded_lg()
                .border_1()
                .border_color(cx.theme().border)
                .hover(move |st| st.bg(bg))
                .child(
                    row()
                        .text_color(tone(s, cx))
                        .child(icon)
                        .child(hint(s.label(), cx)),
                )
                .child(
                    div()
                        .text_size(px(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(self.count(s).to_string()),
                )
                .on_click(cx.listener(move |ui, _, _, cx| {
                    ui.go(Page::Tasks(Some(s)));
                    cx.notify();
                })),
            );
        }
        let mut body = col().gap_3().child(summary);
        let Some(c) = &self.view.coordinator else {
            if let Some(path) = &self.view.selection {
                return body.child(
                    panel(cx)
                        .child(heading("Saved coordinator unavailable"))
                        .child(hint(path.display().to_string(), cx))
                        .child(row().child(goto("Locate or replace", Page::Settings, cx))),
                );
            }
            return body.child(panel(cx).child(heading("Choose a coordinator")).child(hint("Connect a local folder containing coordinator.yaml and worker definitions.",cx))
            .child(row().child(goto("Set up coordinator",Page::Settings,cx))));
        };
        let state = &self.view.state;
        if !self.connected {
            body = body.child(hint("Offline · Showing the last known worker states", cx));
        }
        let network = self.graph.network;
        if state.projects.is_empty() {
            body = body.child(
                panel(cx)
                    .child(heading("No projects yet"))
                    .child(hint(
                        "Add a project to see worker activity and capacity.",
                        cx,
                    ))
                    .child(row().child(goto("Add Project", Page::Project(0), cx))),
            );
        } else {
            body = body.child(
                row()
                    .child(heading(if network {
                        "Worker network"
                    } else {
                        "Workers by project"
                    }))
                    .child(pad())
                    .child(button("overview", "Overview", !network, cx, |ui, _| {
                        ui.graph.network = false
                    }))
                    .child(button("network", "Network", network, cx, |ui, _| {
                        ui.graph.network = true
                    })),
            );
            body = if network {
                self.network(body, c, window, cx)
            } else {
                body.child(self.overview(cx))
            };
        }
        let focused = self
            .graph
            .focus
            .filter(|id| network && state.projects.contains_key(id));
        let mut recent = state
            .tasks
            .values()
            .rev()
            .filter(|t| focused.is_none_or(|p| p == t.project))
            .take(5)
            .peekable();
        if recent.peek().is_some() {
            body = body.child(heading("Recent tasks"));
            for task in recent {
                body = body.child(self.job_row(task, cx));
            }
        }
        body
    }

    fn network(&self, mut body: Div, c: &Coordinator, window: &mut Window, cx: &Ctx) -> Div {
        let groups = groups(&self.view);
        let state = &self.view.state;
        if groups.is_empty() {
            return body.child(
                panel(cx)
                    .child(hint(
                        "Assign workers to a project or start a task to see connections.",
                        cx,
                    ))
                    .child(row().child(goto("Projects", Page::Projects, cx))),
            );
        }
        let selected = self
            .graph
            .expanded
            .as_ref()
            .filter(|k| groups.contains_key(k));
        let expanded = selected.is_some();
        let total = selected.map_or(0, |key| groups[key].projects.values().map(Vec::len).sum());
        let height = (groups.len().max(state.projects.len()).max(total) as f32 * 60.).max(260.);
        let motion = Motion::frame(
            runtime::now(),
            window.is_visible(),
            self.connected,
            self.graph.paused,
            cx.reduce_motion(),
        );
        let mut markers = vec![];
        let mut occupied = Vec::new();
        let mut max_states = 1;
        let mut edges = Vec::new();
        let mut nodes = vec![];
        let origin = Position {
            column: 0,
            y: height / 2.,
        };
        let ink = cx.theme().info;
        nodes.push(node(
            origin,
            expanded,
            tile(
                "coordinator".into(),
                c.name.clone(),
                "Coordinator".into(),
                true,
                ink,
                cx,
                |ui| {
                    ui.graph.expanded = None;
                    ui.graph.focus = None;
                    ui.graph.inspect = None;
                },
            ),
        ));
        let mut ends = HashMap::new();
        for (index, p) in state.projects.values().enumerate() {
            let pos = Position {
                column: 3,
                y: ordinate(index, state.projects.len(), height),
            };
            let (used, queued) = state.usage(p.id);
            let id = p.id;
            ends.insert(id, pos);
            nodes.push(node(
                pos,
                expanded,
                tile(
                    format!("p{id}"),
                    p.name.clone(),
                    format!("{used}/{} slots · {queued} queued", p.limit()),
                    self.graph.focus == Some(id),
                    ink,
                    cx,
                    move |ui| {
                        ui.graph.inspect = None;
                        ui.graph.expanded = None;
                        ui.graph.focus = if ui.graph.focus == Some(id) {
                            None
                        } else {
                            Some(id)
                        };
                    },
                ),
            ));
        }
        let mut instance = 0;
        for (index, (key, g)) in groups.iter().enumerate() {
            let role = Position {
                column: 1,
                y: ordinate(index, groups.len(), height),
            };
            let on = selected == Some(key);
            let dim = selected.is_some_and(|k| k != key)
                || self
                    .graph
                    .focus
                    .is_some_and(|id| !g.projects.contains_key(&id));
            if key.owner.is_none() {
                edges.push(Edge {
                    from: origin,
                    to: role,
                    status: None,
                    dim,
                    idle: false,
                });
            }
            let k = key.clone();
            let count: usize = g.projects.values().map(Vec::len).sum();
            let kind = if key.owner.is_some() {
                "local"
            } else {
                "shared"
            };
            nodes.push(node(
                role,
                expanded,
                tile(
                    format!("role-{key:?}"),
                    g.name.clone(),
                    format!(
                        "{kind} · {count} instance{}",
                        if count == 1 { "" } else { "s" }
                    ),
                    on,
                    ink,
                    cx,
                    move |ui| {
                        ui.graph.inspect = None;
                        ui.graph.focus = None;
                        ui.graph.expanded = if on { None } else { Some(k.clone()) };
                    },
                ),
            ));
            for (&pid, ids) in &g.projects {
                let dim = dim || self.graph.focus.is_some_and(|p| p != pid);
                let to = ends[&pid];
                let custom = state.projects[&pid].overrides.contains_key(&key.role);
                let link = |instance| Link {
                    key,
                    project: pid,
                    instance,
                    customized: custom,
                    expanded,
                };
                if ids.is_empty() {
                    let edge = Edge {
                        from: role,
                        to,
                        status: None,
                        dim,
                        idle: true,
                    };
                    if !dim && (custom || on || self.graph.focus == Some(pid)) {
                        markers.push(marker(
                            link(None),
                            &edge,
                            if custom { 0.26 } else { 0.73 },
                            0,
                            motion,
                            cx,
                        ));
                    }
                    edges.push(edge);
                    continue;
                }
                if !on {
                    let statuses = counts(state, ids);
                    let n = statuses.len();
                    // Switching status must not move the nodes or change the viewport.
                    max_states = max_states.max(ids.len().min(5));
                    let mut edge = Edge {
                        from: role,
                        to,
                        status: None,
                        dim,
                        idle: statuses.iter().all(|(s, _)| *s == Status::Queued),
                    };
                    for (index, &(s, count)) in statuses.iter().enumerate() {
                        edge.status = Some(s);
                        if !dim {
                            let t = marker_position(&edge, index, n, &mut occupied);
                            markers.push(marker(link(None), &edge, t, count, motion, cx));
                        }
                    }
                    // One stroke per link, even if it carries several states.
                    edge.status = statuses.iter().map(|(s, _)| *s).max_by_key(|s| match s {
                        Status::Running => 3,
                        Status::WaitingApproval | Status::WaitingInput | Status::Failed => 2,
                        _ => 1,
                    });
                    edges.push(edge);
                    continue;
                }
                for id in ids {
                    let w = &state.workers[id];
                    let status = state.display_status(w);
                    let from = Position {
                        column: 2,
                        y: ordinate(instance, total, height),
                    };
                    instance += 1;
                    let task = w.task;
                    let worker = *id;
                    let symbol = match status {
                        Status::Failed => "×",
                        Status::WaitingInput => "?",
                        Status::WaitingApproval => "◇",
                        Status::Queued => "◷",
                        Status::Running => "▶",
                        _ => "·",
                    };
                    nodes.push(node(
                        from,
                        expanded,
                        tile(
                            format!("w{id}"),
                            format!("{symbol}  #{id}"),
                            status.label().into(),
                            true,
                            tone(status, cx),
                            cx,
                            move |ui| ui.open_worker(task, worker),
                        ),
                    ));
                    edges.push(Edge {
                        from: role,
                        to: from,
                        status: None,
                        dim,
                        idle: false,
                    });
                    let edge = Edge {
                        from,
                        to,
                        status: Some(status),
                        dim,
                        idle: status == Status::Queued,
                    };
                    if !dim {
                        markers.push(marker(link(Some(worker)), &edge, 0.5, 1, motion, cx));
                    }
                    edges.push(edge);
                }
            }
        }
        if motion != Motion::default()
            && edges.iter().any(|e| {
                !e.dim
                    && matches!(
                        e.status,
                        Some(
                            Status::Running
                                | Status::WaitingInput
                                | Status::WaitingApproval
                                | Status::Failed
                        )
                    )
            })
        {
            window.request_animation_frame();
        }
        let scale = 1. + self.graph.zoom as f32 * 0.25;
        let diagram = div().id("mesh").w_full().overflow_x_scroll().child(
            div()
                .relative()
                .w(relative(scale))
                .min_w(px(if expanded {
                    700.
                } else {
                    (360. + max_states as f32 * 101.).max(MIN_NETWORK_WIDTH)
                }))
                .h(px(height))
                .child(draw_links(edges, expanded, motion))
                .children(markers)
                .children(nodes),
        );
        let controls = row()
            .child(hint(
                format!(
                    "{} connected role{}",
                    groups.len(),
                    if groups.len() == 1 { "" } else { "s" }
                ),
                cx,
            ))
            .child(pad())
            .child(button(
                "motion",
                if cx.reduce_motion() {
                    "Reduced motion"
                } else if self.graph.paused {
                    "Play"
                } else {
                    "Pause"
                },
                false,
                cx,
                |ui, _| ui.graph.paused = !ui.graph.paused,
            ))
            .child(button("out", "−", false, cx, |ui, _| {
                ui.graph.zoom = (ui.graph.zoom - 1).max(0)
            }))
            .child(button("fit", "Fit", false, cx, |ui, _| ui.graph.zoom = 0))
            .child(button("in", "+", false, cx, |ui, _| {
                ui.graph.zoom = (ui.graph.zoom + 1).min(5)
            }));
        let mut legend = row().flex_wrap().child(hint("Dashed · idle or queued", cx));
        for status in [
            Status::Running,
            Status::WaitingInput,
            Status::WaitingApproval,
            Status::Failed,
            Status::Queued,
        ] {
            legend = legend.child(tag(status, cx));
        }
        body=body.child(panel(cx).child(controls).child(diagram)
            .child(legend)
            .child(hint("Select a role to expand it or a link marker to inspect it. A pencil marks a project override.",cx)));
        if let Some((key, pid)) = &self.graph.inspect
            && let Some(group) = groups.get(key)
            && let Some(ids) = group.projects.get(pid)
        {
            let p = &state.projects[pid];
            let kind = if key.owner.is_some() {
                "Local"
            } else if p.overrides.contains_key(&key.role) {
                "Customized"
            } else {
                "Shared"
            };
            let mut details = panel(cx).child(
                row()
                    .child(heading(format!("{}  →  {}", group.name, p.name)))
                    .child(hint(format!("{kind} · {} instances", ids.len()), cx))
                    .child(pad())
                    .child(button("clear-link", "Close", false, cx, |ui, _| {
                        ui.graph.inspect = None;
                        ui.graph.focus = None;
                    })),
            );
            for id in ids {
                let w = &state.workers[id];
                let worker = w.id;
                let task = w.task;
                let mut line = row()
                    .flex_wrap()
                    .child(tag(state.display_status(w), cx))
                    .child(heading(format!("#{worker}  ·  {}", w.config.agent)))
                    .child(hint(format!("Task #{task}  ·  Session {}", w.session), cx))
                    .child(pad());
                if state.display_status(w) == Status::Failed {
                    line = line.child(button(
                        format!("review-{worker}"),
                        "Acknowledge",
                        false,
                        cx,
                        move |ui, _| ui.send(Cmd::Acknowledge(worker)),
                    ));
                }
                let label = w
                    .progress
                    .request
                    .as_ref()
                    .map_or("Open task".to_string(), |r| format!("Request #{}", r.id));
                line = line.child(button(
                    format!("open-{worker}"),
                    label,
                    false,
                    cx,
                    move |ui, _| ui.open_worker(task, worker),
                ));
                details = details.child(line);
                if let Some(owner) = state.waiting_for_merge(w) {
                    details = details.child(hint(
                        format!("Waiting for worker #{owner} to finish integration"),
                        cx,
                    ));
                } else if w.status() == Status::Queued || w.progress.request.is_some() {
                    details = details.child(hint(w.progress.message.clone(), cx));
                }
            }
            body = body.child(details);
        }
        if let Some(id) = self
            .graph
            .focus
            .filter(|id| state.projects.contains_key(id))
        {
            body = body.child(
                row()
                    .child(heading(state.projects[&id].name.clone()))
                    .child(pad())
                    .child(goto("Project Settings", Page::Project(id), cx)),
            );
        }
        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn scoped_roles_do_not_merge_and_disabled_roles_have_no_idle_link() {
        let mut view = View::default();
        let mut c = Coordinator::default();
        c.roles.insert(
            "qa".into(),
            mandoor::config::Role {
                name: "QA".into(),
                instructions: String::new(),
                special: Default::default(),
            },
        );
        c.roles.insert("unassigned".into(), Default::default());
        view.coordinator = Some(c);
        for id in [1, 2] {
            let mut p = Project {
                id,
                defaults: vec!["qa".into()],
                ..Default::default()
            };
            p.local.insert(
                "qa".into(),
                LocalRole {
                    name: "QA".into(),
                    ..Default::default()
                },
            );
            if id == 2 {
                p.overrides.insert(
                    "qa".into(),
                    WorkerSettings {
                        disabled: true,
                        ..Default::default()
                    },
                );
            }
            view.state.projects.insert(id, p);
        }
        let g = groups(&view);
        assert_eq!(g.len(), 3);
        assert!(!g.contains_key(&Key::new(0, "unassigned")));
        assert_eq!(g[&Key::new(0, "qa")].projects.len(), 1);
        for id in [1, 2] {
            assert!(g[&Key::new(id, "local:qa")].projects.contains_key(&id));
        }
    }

    #[::core::prelude::v1::test]
    fn temporary_assignment_keeps_each_status_until_its_own_outcome() {
        use Status::*;
        let dir = tempfile::tempdir().unwrap();
        let mut coordinator = Coordinator::default();
        coordinator.roles.insert(
            "tester".into(),
            mandoor::config::Role {
                name: "Tester".into(),
                ..Default::default()
            },
        );
        let mut engine = Engine::default();
        let project = engine
            .save_project(
                Project {
                    name: "Web".into(),
                    root: dir.path().into(),
                    agent: Some(MOCK.into()),
                    max_workers: Some(5),
                    ..Default::default()
                },
                0,
            )
            .unwrap();
        let key = Key::new(project, "tester");
        let summary = |engine: &Engine| {
            let view = View {
                state: engine.state.clone(),
                coordinator: Some(coordinator.clone()),
                ..Default::default()
            };
            groups(&view)
                .get(&key)
                .and_then(|group| group.projects.get(&project))
                .map(|members| counts(&engine.state, members))
        };
        assert_eq!(summary(&engine), None);
        let task = engine
            .submit(
                &coordinator,
                Draft {
                    project,
                    description: "test".into(),
                    work: [
                        Scenario::Input,
                        Scenario::Approval,
                        Scenario::Pause,
                        Scenario::Fail,
                        Scenario::Fail,
                    ]
                    .into_iter()
                    .map(|scenario| Work {
                        after: vec![],
                        scope: vec![],
                        proposed: None,
                        scenario,
                        assignment: Assignment {
                            role: "tester".into(),
                            ..Default::default()
                        },
                    })
                    .collect(),
                    ..Default::default()
                },
                0,
            )
            .unwrap();
        engine.tick(1).unwrap();
        engine.tick(1300).unwrap();
        let ids = engine.state.tasks[&task].workers.clone();
        let rows = overview::activity(&engine.state);
        assert_eq!(rows[0].workers, [ids[1], ids[0], ids[3], ids[4], ids[2]]);
        assert_eq!(
            summary(&engine).unwrap(),
            vec![
                (WaitingInput, 1),
                (WaitingApproval, 1),
                (Running, 1),
                (Failed, 2)
            ]
        );
        // Graph and overview must include outstanding integration work
        // even after the adapter session has released its slot.
        let saved = engine.state.clone();
        for (index, id) in ids.iter().enumerate() {
            let w = engine.state.workers.get_mut(id).unwrap();
            w.progress.status = Completed;
            w.progress.request = None;
            if index < 3 {
                w.workspace = Some(Workspace {
                    base: "a".repeat(40),
                    head: Some("b".repeat(40)),
                    files: vec![],
                    merged: false,
                    unexpected: if index == 0 {
                        vec!["other".into()]
                    } else {
                        vec![]
                    },
                    accepted: false,
                    blocked: (index == 2).then(|| "Conflict".into()),
                    place: Place::Open,
                });
            }
        }
        assert_eq!(engine.state.occupied(), 0);
        assert_eq!(
            summary(&engine).unwrap(),
            [(WaitingApproval, 1), (Running, 1), (Failed, 1)]
        );
        assert_eq!(
            overview::activity(&engine.state)[0].workers,
            [ids[0], ids[2], ids[1]]
        );
        for id in &ids {
            engine.state.workers.get_mut(id).unwrap().workspace = None;
        }
        engine.state.tasks.get_mut(&task).unwrap().release = true;
        let rows = overview::activity(&engine.state);
        assert!(rows[0].workers.is_empty());
        assert_eq!(rows[0].releases, [task]);
        assert!(
            engine
                .state
                .matches(&engine.state.tasks[&task], WaitingApproval)
        );
        engine.state = saved;
        engine.acknowledge(ids[3], 1400).unwrap();
        assert_eq!(
            summary(&engine).unwrap(),
            vec![
                (WaitingInput, 1),
                (WaitingApproval, 1),
                (Running, 1),
                (Failed, 1)
            ]
        );
        assert_eq!(engine.state.usage(project), (3, 0));
        engine.cancel(task, 1500).unwrap();
        assert_eq!(summary(&engine).unwrap(), vec![(Failed, 1)]);
        engine.acknowledge(ids[4], 1600).unwrap();
        assert_eq!(summary(&engine), None);
        assert!(overview::activity(&engine.state)[0].workers.is_empty());
        assert!(engine.state.matches(&engine.state.tasks[&task], Failed));
        assert!(engine.acknowledge(ids[4], 1700).is_err());
    }
}
