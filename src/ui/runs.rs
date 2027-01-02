//! Two ended runs of one project side by side.
use super::*;
use mandoor::{
    engine::Task as Job,
    runs::{Row, Runs},
};

const LISTED: usize = 20;

impl Ui {
    pub(super) fn compare_button(&self, task: &Job, cx: &Ctx) -> Option<Button> {
        let id = task.id;
        (!self.view.state.comparable(task).is_empty()).then(|| {
            button("compare-runs", "Compare runs", false, cx, move |ui, _| {
                ui.runs = None;
                ui.go(Page::Compare(id));
            })
        })
    }
    pub(super) fn receive_runs(&mut self, runs: Option<Runs>) {
        if let Some(runs) = runs
            && self.page == Page::Compare(runs.left)
        {
            self.runs = Some(runs);
        }
    }
    pub(super) fn compare_page(&self, id: Id, cx: &Ctx) -> Div {
        let state = &self.view.state;
        let Some(task) = state.tasks.get(&id) else {
            return col().child(hint("This task no longer exists.", cx));
        };
        let brief = |t: &Job| t.description.lines().next().unwrap_or_default().to_owned();
        let page = col()
            .gap_4()
            .child(row().child(button(
                "compare-back",
                format!("Back to task #{id}"),
                false,
                cx,
                move |ui, _| ui.go(Page::Task(id)),
            )))
            .child(heading(format!("Task #{id} · {}", brief(task))).whitespace_normal());
        if let Some(runs) = self.runs.as_ref().filter(|r| r.left == id) {
            return page.child(comparison(runs, cx));
        }
        let others = state.comparable(task);
        let mut page = page.child(hint(
            "Choose another ended run of this project. Comparing reads saved records only.",
            cx,
        ));
        for other in others.iter().take(LISTED) {
            let other_id = other.id;
            page = page.child(
                panel(cx).child(
                    row()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .whitespace_normal()
                                .child(format!("#{other_id} · {}", brief(other))),
                        )
                        .child(hint(timeline::moment(other.created), cx))
                        .child(button(
                            format!("compare-with-{other_id}"),
                            "Compare",
                            false,
                            cx,
                            move |ui, _| ui.send(Cmd::CompareRuns(id, other_id)),
                        )),
                ),
            );
        }
        page.when(others.len() > LISTED, |d| {
            d.child(hint(
                format!("The {LISTED} newest of {} runs", others.len()),
                cx,
            ))
        })
    }
}

fn line(name: &str, left: &str, right: &str, last: Option<&str>, differs: bool, cx: &Ctx) -> Div {
    let cell = |text: &str| {
        div()
            .flex_1()
            .min_w_0()
            .whitespace_normal()
            .child(text.to_owned())
    };
    row()
        .items_start()
        .gap_3()
        .child(
            hint(name.to_owned(), cx)
                .w(px(170.))
                .flex_none()
                .whitespace_normal(),
        )
        .child(cell(left))
        .child(cell(right).when(differs, |d| d.text_color(cx.theme().warning)))
        .children(last.map(|text| hint(text.to_owned(), cx).w(px(110.)).flex_none()))
}

fn comparison(runs: &Runs, cx: &Ctx) -> Div {
    let (left, right) = (runs.left, runs.right);
    let names = (format!("Task #{left}"), format!("Task #{right}"));
    let table = |title: &str, rows: &[&Row]| {
        let mut body = panel(cx)
            .child(heading(title.to_owned()))
            .child(line("", &names.0, &names.1, None, false, cx));
        for r in rows {
            body = body.child(line(&r.name, &r.left, &r.right, None, !r.same, cx));
        }
        body
    };
    let (same, changed): (Vec<_>, Vec<_>) = runs.inputs.iter().partition(|r| r.same);
    let equal = runs.mismatches.is_empty();
    let mut numbers = panel(cx).child(heading("Time and tokens")).child(line(
        "",
        &names.0,
        &names.1,
        equal.then_some("Difference"),
        false,
        cx,
    ));
    for m in &runs.measures {
        let last = equal.then(|| m.difference.as_deref().unwrap_or("Unknown"));
        numbers = numbers.child(line(&m.name, &m.left, &m.right, last, false, cx));
    }
    let note = if equal {
        "Same brief, base, checks and mode. One pair of runs still does not prove what caused a difference.".to_owned()
    } else {
        format!(
            "No differences are calculated. {}",
            runs.mismatches.join(" ")
        )
    };
    numbers = numbers
        .child(hint(note, cx).whitespace_normal())
        .when(runs.simulated, |d| {
            d.child(hint(
                "Simulated times and tokens say nothing about a live agent.",
                cx,
            ))
        });
    let mut page = col().gap_4().child(
        row()
            .child(button(
                "compare-other",
                "Choose another run",
                false,
                cx,
                |ui, _| ui.runs = None,
            ))
            .child(button(
                "compare-open",
                format!("Open task #{right}"),
                false,
                cx,
                move |ui, _| ui.go(Page::Task(right)),
            )),
    );
    page = if changed.is_empty() {
        page.child(hint("Both runs had the same inputs.", cx))
    } else {
        page.child(table("Changed inputs", &changed))
    };
    page = page
        .child(table("Results", &runs.results.iter().collect::<Vec<_>>()))
        .child(numbers);
    if !runs.evidence.is_empty() {
        let mut body = panel(cx).child(heading("Look closer"));
        for e in &runs.evidence {
            let (task, worker) = (e.task, e.worker);
            body = body.child(
                row()
                    .child(
                        button(
                            format!("evidence-{}-{worker}", e.reason),
                            format!("#{worker}"),
                            false,
                            cx,
                            move |ui, _| ui.open_worker(task, worker),
                        )
                        .accessibility_label(format!("Open #{worker} · {}", e.reason)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .whitespace_normal()
                            .child(format!("Task #{task} · {}", e.reason)),
                    ),
            );
        }
        page = page.child(body);
    }
    let names: Vec<_> = same.iter().map(|r| r.name.to_lowercase()).collect();
    page.when(!names.is_empty(), |d| {
        d.child(hint(format!("The same in both: {}.", names.join(", ")), cx).whitespace_normal())
    })
}
