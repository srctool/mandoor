//! Two ended runs side by side, from recorded state and events only.
use crate::{
    budget::Spent,
    criteria::Progress,
    engine::{Event, Id, State, Status, Task, Worker},
    revisions::{Line, compare},
    timeline::{self, Phase, Timeline},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub name: String,
    pub left: String,
    pub right: String,
    pub same: bool,
}
impl Row {
    fn new(name: impl Into<String>, left: impl Into<String>, right: impl Into<String>) -> Self {
        let (left, right) = (left.into(), right.into());
        Self {
            name: name.into(),
            same: left == right,
            left,
            right,
        }
    }
    /// Long texts are only described. They still have to match exactly.
    fn text(name: &str, left: &str, right: &str) -> Self {
        let size = |text: &str, here: Line| match text.lines().count() {
            0 => "None".into(),
            n if left == right => format!("{n} lines"),
            n => {
                let only = (compare(left, right).iter().filter(|l| l.0 == here)).count();
                format!("{n} lines, {only} only here")
            }
        };
        Self {
            name: name.into(),
            left: size(left, Line::Removed),
            right: size(right, Line::Added),
            same: left == right,
        }
    }
}
/// A number that both runs measured.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Measure {
    pub name: String,
    pub left: String,
    pub right: String,
    /// Only for equal inputs and complete reports.
    pub difference: Option<String>,
}
/// An attempt behind one of the numbers, and why it is worth a look.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    pub task: Id,
    pub worker: Id,
    pub reason: String,
}
/// Per run. The rest is in its Task Details.
const SHOWN: usize = 6;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Runs {
    pub left: Id,
    pub right: Id,
    /// What the user and the project gave each run.
    pub inputs: Vec<Row>,
    /// What each run delivered.
    pub results: Vec<Row>,
    pub measures: Vec<Measure>,
    /// The left run first.
    #[serde(default)]
    pub evidence: Vec<Evidence>,
    /// Why the numbers say nothing about each other.
    pub mismatches: Vec<String>,
    pub simulated: bool,
}

/// A run without its timeline cannot be judged, so both belong together.
struct Run<'a> {
    state: &'a State,
    task: &'a Task,
    timeline: Timeline,
}
impl<'a> Run<'a> {
    fn new(state: &'a State, events: &[Event], id: Id) -> Result<Self> {
        let task = state.tasks.get(&id).context("Task not found")?;
        ensure!(
            state.settled(task),
            "Task #{id} has not ended. Compare it when no work is left."
        );
        let timeline = timeline::build(events, id);
        Ok(Self {
            state,
            task,
            timeline,
        })
    }
    /// The first attempt at each item holds what the user reviewed.
    fn team(&self) -> Vec<&'a Worker> {
        let all: Vec<_> = (self.task.workers.iter())
            .filter_map(|id| self.state.workers.get(id))
            .collect();
        let later: BTreeSet<_> = all.iter().filter_map(|w| w.replaced_by).collect();
        all.into_iter().filter(|w| !later.contains(&w.id)).collect()
    }
    fn mode(&self) -> String {
        let agents: BTreeSet<_> = (self.team().iter())
            .map(|w| {
                if w.config.can().simulated {
                    "simulation"
                } else {
                    w.config.agent.as_str()
                }
            })
            .collect();
        let agents: Vec<_> = agents.into_iter().collect();
        format!("{:?} · {}", self.task.mode, agents.join(", "))
    }
    fn simulated(&self) -> bool {
        self.team().iter().all(|w| w.config.can().simulated)
    }
    fn base(&self) -> Option<&str> {
        let combined = self.task.combined.as_ref()?;
        Some(&combined.repository.base)
    }
    fn command(&self) -> Option<&str> {
        self.task.combined.as_ref()?.check.as_deref()
    }
    fn criteria(&self) -> String {
        let lines: Vec<_> = (self.task.criteria.iter())
            .map(|c| {
                let checked = if c.verifier.is_some() {
                    "checked"
                } else {
                    "reported"
                };
                format!("{} → {} ({checked})", c.text, c.check)
            })
            .collect();
        lines.join("\n")
    }
    /// Positions instead of IDs, which differ in every run.
    fn order(&self) -> String {
        let team = self.team();
        let steps: Vec<_> = (team.iter().enumerate())
            .filter_map(|(at, w)| {
                let first: Vec<_> = (team.iter().enumerate())
                    .filter(|(_, other)| w.after.contains(&other.id) || other.stage < w.stage)
                    .map(|(i, _)| (i + 1).to_string())
                    .collect();
                (!first.is_empty()).then(|| format!("{} after {}", at + 1, first.join(" and ")))
            })
            .collect();
        if steps.is_empty() {
            "All at once".into()
        } else {
            steps.join(" · ")
        }
    }
    fn files(&self) -> String {
        let files: Vec<_> = (self.task.attachments.iter())
            .map(|f| format!("{} ({:.8})", f.name, f.sha256))
            .collect();
        if files.is_empty() {
            "None".into()
        } else {
            files.join(", ")
        }
    }
    fn limits(&self) -> String {
        let attempts = match self.task.attempt_limit {
            Some(limit) => format!("{limit} attempts"),
            None => "No attempt limit".into(),
        };
        match self.task.token_budget {
            Some(tokens) => format!("{attempts} · {tokens} tokens"),
            None => attempts,
        }
    }
    fn autonomy(&self) -> String {
        self.task.autonomy.unwrap_or_default().label().into()
    }
    fn outcome(&self) -> String {
        let is = |status| self.state.matches(self.task, status);
        let text = if is(Status::Completed) {
            "Finished"
        } else if is(Status::Failed) {
            "Failed"
        } else {
            "Cancelled"
        };
        match &self.task.decision {
            Some(d) if d.approved => format!("{text} · Release approved"),
            Some(_) => format!("{text} · Release rejected"),
            None => text.into(),
        }
    }
    fn checks(&self) -> String {
        let summary = self.state.session_summary(self.task);
        if summary.required == 0 {
            return "None required".into();
        }
        let mut text = format!("{}/{} passed", summary.passed, summary.required);
        for (index, progress) in &summary.results {
            if *progress != Progress::Passed && self.task.criteria[*index].verifier.is_some() {
                text.push_str(&format!(" · Open: {}", self.task.criteria[*index].text));
            }
        }
        text
    }
    /// Open checks first, then corrections and the longest waits.
    fn evidence(&self) -> Vec<Evidence> {
        let found = |worker, reason| Evidence {
            task: self.task.id,
            worker,
            reason,
        };
        let mut list = vec![];
        for (index, progress) in &self.state.session_summary(self.task).results {
            let criterion = &self.task.criteria[*index];
            let owner = criterion.owner.and_then(|id| self.state.latest(id));
            if *progress != Progress::Passed
                && criterion.verifier.is_some()
                && let Some(owner) = owner
            {
                let reason = format!("{} · {}", progress.label(), criterion.text);
                list.push(found(owner.id, reason));
            }
        }
        for w in (self.task.workers.iter()).filter_map(|id| self.state.workers.get(id)) {
            if let Some(next) = w.replaced_by {
                list.push(found(w.id, format!("Replaced by #{next}")));
            }
        }
        list.truncate(SHOWN - 2);
        let end = self.timeline.last_activity().unwrap_or(self.task.created);
        for (phase, name) in [
            (Phase::Waiting, "Longest wait"),
            (Phase::NeedsYou, "Longest wait for you"),
        ] {
            let time = |bar: &timeline::Bar| bar.phase_times(end)[phase as usize];
            let bar = self.timeline.bars.iter().max_by_key(|bar| time(bar));
            if let Some(bar) = bar.filter(|bar| time(bar) > 0) {
                let reason = format!("{name} · {}", timeline::duration(time(bar)));
                list.push(found(bar.worker, reason));
            }
        }
        list
    }
    fn elapsed(&self) -> u64 {
        let end = self.timeline.last_activity().unwrap_or(self.task.created);
        end.saturating_sub(self.task.created)
    }
    /// Waiting, working, waiting for the user.
    fn phases(&self) -> [u64; 3] {
        let end = self.timeline.last_activity().unwrap_or(self.task.created);
        let mut sum = [0; 3];
        for bar in &self.timeline.bars {
            for (sum, time) in sum.iter_mut().zip(bar.phase_times(end)) {
                *sum += time;
            }
        }
        sum
    }
    /// Starts whose use nobody reported. Never counted as zero.
    fn unreported(&self) -> usize {
        let started = |w: &&Worker| {
            let mut bars = self.timeline.bars.iter().filter(|b| b.worker == w.id);
            bars.any(|b| b.spans.iter().any(|s| s.phase != Phase::Waiting))
        };
        (self.task.workers.iter())
            .filter_map(|id| self.state.workers.get(id))
            .filter(|w| w.token_usage.is_none())
            .filter(started)
            .count()
    }
    fn tokens(&self, spent: &Spent) -> String {
        match (spent.reported, self.unreported()) {
            (0, 0) => "None".into(),
            (0, _) => "Not reported".into(),
            (n, 0) => n.to_string(),
            (n, missing) => format!("At least {n}, {missing} attempts without a report"),
        }
    }
}

fn change(from: u64, to: u64, text: impl Fn(u64) -> String) -> String {
    match to.cmp(&from) {
        std::cmp::Ordering::Equal => "Same".into(),
        std::cmp::Ordering::Less => format!("{} less", text(from - to)),
        std::cmp::Ordering::Greater => format!("{} more", text(to - from)),
    }
}

impl State {
    /// Runs that can be compared with this one, newest first.
    pub fn comparable(&self, task: &Task) -> Vec<&Task> {
        if !self.settled(task) {
            return vec![];
        }
        (self.tasks.values().rev())
            .filter(|t| t.id != task.id && t.project == task.project && self.settled(t))
            .collect()
    }
}

/// Differences are measured from `left` to `right`.
pub fn compare_runs(state: &State, events: &[Event], left: Id, right: Id) -> Result<Runs> {
    ensure!(left != right, "Choose another run");
    let a = Run::new(state, events, left)?;
    let b = Run::new(state, events, right)?;
    let commit = |run: &Run| match run.base() {
        Some(base) => format!("{base:.12}"),
        None => "No Git base".into(),
    };
    let workflow = |run: &Run| run.task.workflow.clone().unwrap_or_else(|| "None".into());
    let command = |run: &Run| run.command().unwrap_or("None").to_owned();
    let mut inputs = vec![
        Row::new("Project", &a.task.project_name, &b.task.project_name),
        Row::new("Brief", &a.task.description, &b.task.description),
        Row::new("Execution", a.mode(), b.mode()),
        Row::new("Workflow", workflow(&a), workflow(&b)),
        Row::new("Base revision", commit(&a), commit(&b)),
        Row::text("Results to deliver", &a.criteria(), &b.criteria()),
        Row::new("Check after merges", command(&a), command(&b)),
        Row::new("Order", a.order(), b.order()),
        Row::new("Limits", a.limits(), b.limits()),
        Row::new("Autonomy", a.autonomy(), b.autonomy()),
        Row::new("Files", a.files(), b.files()),
        Row::text("Project notes", &a.task.memory, &b.task.memory),
    ];
    let (one, two) = (a.team(), b.team());
    for index in 0..one.len().max(two.len()) {
        let show = |w: Option<&&Worker>| match w {
            Some(w) => {
                let step = if w.config.can().simulated {
                    format!(" · {:?}", w.scenario)
                } else {
                    String::new()
                };
                format!(
                    "{} · {} / {} · Writes {}{step}",
                    w.config.name,
                    w.config.agent,
                    w.config.model,
                    w.config.writes.label().to_lowercase()
                )
            }
            None => "None".into(),
        };
        let (x, y) = (one.get(index), two.get(index));
        let name = format!("Assignment {}", index + 1);
        inputs.push(Row::new(&name, show(x), show(y)));
        if let (Some(x), Some(y)) = (x, y) {
            inputs.push(Row::text(
                &format!("{name} instructions"),
                &x.config.context,
                &y.config.context,
            ));
        }
    }
    let results = vec![
        Row::new("Outcome", a.outcome(), b.outcome()),
        Row::new("Independent checks", a.checks(), b.checks()),
        Row::new(
            "Attempts started",
            a.task.attempts.to_string(),
            b.task.attempts.to_string(),
        ),
        Row::new(
            "Updates from you",
            a.task.updates.len().to_string(),
            b.task.updates.len().to_string(),
        ),
    ];
    let mut mismatches = vec![];
    for (differs, why) in [
        (
            a.task.project != b.task.project,
            "They belong to different projects.",
        ),
        (
            a.task.description != b.task.description,
            "The briefs differ.",
        ),
        (a.base() != b.base(), "They started from different commits."),
        (
            a.criteria() != b.criteria() || a.command() != b.command(),
            "The required results or checks differ.",
        ),
        (
            a.mode() != b.mode(),
            "They ran in different modes or with different agents.",
        ),
        // Two failures at different steps do not share an amount of work.
        (
            [&a, &b]
                .iter()
                .any(|r| !state.matches(r.task, Status::Completed)),
            "At least one run did not finish its work.",
        ),
    ] {
        if differs {
            mismatches.push(why.to_owned());
        }
    }
    let equal = mismatches.is_empty();
    let time = |name: &str, x: u64, y: u64| Measure {
        name: name.into(),
        left: timeline::duration(x),
        right: timeline::duration(y),
        difference: equal.then(|| change(x, y, timeline::duration)),
    };
    let ([wait_a, work_a, you_a], [wait_b, work_b, you_b]) = (a.phases(), b.phases());
    let (spent_a, spent_b) = (state.spent(a.task), state.spent(b.task));
    let complete = a.unreported() + b.unreported() == 0 && spent_a.reported + spent_b.reported > 0;
    Ok(Runs {
        left,
        right,
        inputs,
        results,
        measures: vec![
            time("From start to end", a.elapsed(), b.elapsed()),
            time("All workers working", work_a, work_b),
            time("All workers waiting", wait_a, wait_b),
            time("All workers waiting for you", you_a, you_b),
            Measure {
                name: "Reported tokens".into(),
                left: a.tokens(&spent_a),
                right: b.tokens(&spent_b),
                difference: (equal && complete)
                    .then(|| change(spent_a.reported, spent_b.reported, |n| n.to_string())),
            },
        ],
        evidence: [a.evidence(), b.evidence()].concat(),
        mismatches,
        simulated: a.simulated() && b.simulated(),
    })
}
