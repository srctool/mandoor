//! How each role did with one agent and model in ended tasks.
use super::*;
use mandoor::performance::{Record, Setup, TASKS};

/// Fewer attempts than this can differ by chance alone.
const SMALL: usize = 5;

#[derive(Default)]
pub(super) struct Performance {
    project: Option<Id>,
    found: Option<Vec<(Setup, Record)>>,
}

impl Performance {
    #[cfg(debug_assertions)]
    pub(super) fn latest(&self) -> Option<Id> {
        let (_, record) = self.found.as_ref()?.first()?;
        record.recent.first().map(|(_, worker)| *worker)
    }
}

impl Ui {
    pub(super) fn open_performance(&mut self, project: Option<Id>) {
        self.go(Page::Performance);
        self.performance = Performance {
            project,
            found: None,
        };
        self.send(Cmd::Performance(project));
    }
    pub(super) fn receive_performance(
        &mut self,
        cmd: &Cmd,
        found: Vec<(Setup, Record)>,
        failed: bool,
    ) {
        if let Cmd::Performance(project) = cmd
            && !failed
            && self.performance.project == *project
        {
            self.performance.found = Some(found);
        }
    }
    pub(super) fn performance_page(&self, cx: &Ctx) -> Div {
        let chosen = self.performance.project;
        let mut choices = row().flex_wrap();
        let projects = self.view.state.projects.values();
        for (id, name) in [(None, "All projects".to_owned())]
            .into_iter()
            .chain(projects.map(|p| (Some(p.id), p.name.clone())))
        {
            let active = id == chosen;
            choices = choices.child(
                button(
                    format!("performance-{}", id.unwrap_or_default()),
                    name,
                    active,
                    cx,
                    move |ui, _| ui.open_performance(id),
                )
                .aria_toggled(choice(active)),
            );
        }
        let page = col()
            .gap_4()
            .child(row().child(goto("Back to workers", Page::Workers, cx)))
            .child(
                hint(
                    format!("From the saved records of up to {TASKS} ended tasks, newest first. Tasks differ in difficulty, so these numbers do not rank agents. Compare runs of the same brief to judge a change."),
                    cx,
                )
                .whitespace_normal(),
            )
            .child(choices);
        let Some(found) = &self.performance.found else {
            return page.child(hint("Loading the records", cx));
        };
        if found.is_empty() {
            return page.child(hint("No ended task has a started worker yet.", cx));
        }
        page.children(found.iter().map(|(setup, r)| record(setup, r, cx)))
    }
}

fn record(setup: &Setup, r: &Record, cx: &Ctx) -> Div {
    let each = |sum: u64| mandoor::timeline::duration(sum / r.attempts.max(1) as u64);
    let part = |(good, all): (usize, usize)| match all {
        0 => "None".into(),
        _ => format!("{good} of {all}"),
    };
    let tokens = match r.reports {
        0 => "Not reported".into(),
        n if n == r.attempts => format!("{} per attempt", r.tokens / n as u64),
        n => format!(
            "{} per attempt, reported by {n} of {}",
            r.tokens / n as u64,
            r.attempts
        ),
    };
    let lines = [
        (
            "Average attempt",
            format!(
                "{} working · {} waiting · {} on you",
                each(r.working),
                each(r.waiting),
                each(r.asking)
            ),
        ),
        ("Passed the first check", part(r.first_checks)),
        ("Verified at the end", part(r.verified)),
        ("Failed attempts", part((r.failed, r.attempts))),
        ("Replaced attempts", part((r.replaced, r.attempts))),
        ("Tokens", tokens),
    ];
    let mut body = panel(cx).child(
        row()
            .flex_wrap()
            .child(heading(format!("{} · {}", r.name, setup.role)))
            .child(hint(
                format!(
                    "{} / {} · {}{} · {}",
                    setup.agent,
                    setup.model,
                    setup.mode,
                    (setup.workflow.as_ref())
                        .map(|id| format!(" · Workflow {id}"))
                        .unwrap_or_default(),
                    if setup.simulated {
                        "Simulation"
                    } else {
                        "Live"
                    }
                ),
                cx,
            )),
    );
    let sample = format!("{} attempts in {} tasks", r.attempts, r.tasks);
    body = body.child(if r.attempts < SMALL {
        hint(
            format!("{sample} · A small sample can differ by chance"),
            cx,
        )
        .text_color(cx.theme().warning)
    } else {
        hint(sample, cx)
    });
    for (name, value) in lines {
        body = body.child(
            row()
                .items_start()
                .gap_3()
                .child(hint(name, cx).w(px(170.)).flex_none())
                .child(div().flex_1().min_w_0().whitespace_normal().child(value)),
        );
    }
    let mut links = row().flex_wrap().child(hint("Latest attempts", cx));
    for (task, worker) in r.recent.iter().copied() {
        links = links.child(button(
            format!("measured-{worker}"),
            format!("#{worker}"),
            false,
            cx,
            move |ui, _| ui.open_worker(task, worker),
        ));
    }
    body.child(links)
}
