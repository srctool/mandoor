//! Compares a check that failed after a merge with the same command on the
//! recorded base. It helps to find the cause and never waives the check.
use crate::{engine::*, worktree::Failure, worktree::Run};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

/// Each run may take minutes, and more of them say little.
pub const MAX_RUNS: usize = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Step {
    #[default]
    Idle,
    Running,
    Stopping,
}
/// All failed checks of a task share the command and the base, so they also
/// share these runs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BaseCheck {
    pub step: Step,
    pub runs: Vec<Run>,
}
impl BaseCheck {
    pub(crate) fn unused(&self) -> bool {
        *self == Self::default()
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BaseChange {
    Requested,
    Stopped,
    Finished(Run),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    OnlyCandidate,
    Same,
    Inconclusive(String),
}
impl Verdict {
    pub fn label(&self) -> &'static str {
        match self {
            Self::OnlyCandidate => "Failed only on candidate",
            Self::Same => "Same failure on both",
            Self::Inconclusive(_) => "Inconclusive",
        }
    }
    pub fn meaning(&self) -> &str {
        match self {
            Self::OnlyCandidate => {
                "The base passes this check, so the combined work likely causes it"
            }
            Self::Same => "The base already fails this way. The check still blocks this merge",
            Self::Inconclusive(why) => why,
        }
    }
}

/// Durations, addresses and process numbers differ between two equal runs.
fn outline(line: &str) -> String {
    let word = |word: &str| {
        let inner = word.trim_matches(|c: char| !c.is_alphanumeric());
        let number = inner.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
        let time = number.len() < inner.len() && ["s", "ms", "us", "µs", "ns"].contains(&number);
        let address = inner.len() > 2 && inner.starts_with("0x");
        let process = word.starts_with('(') && inner.len() > 3 && number.is_empty();
        if time || address || process {
            "#".into()
        } else {
            word.to_owned()
        }
    };
    line.split_whitespace()
        .map(word)
        .collect::<Vec<_>>()
        .join(" ")
}
/// Both ended by themselves with the same code and the same last lines.
pub(crate) fn same(a: &Run, b: &Run) -> bool {
    let lines = |run: &Run| {
        let found = run.output.lines().map(outline).filter(|l| !l.is_empty());
        found.collect::<Vec<_>>()
    };
    let (x, y) = (lines(a), lines(b));
    // Only the end of a long output is saved.
    let n = if a.cut || b.cut {
        x.len().min(y.len())
    } else {
        x.len().max(y.len())
    };
    let end = |lines: &[String]| lines[lines.len().saturating_sub(n)..].to_vec();
    a.code.is_some() && a.code == b.code && end(&x) == end(&y)
}
pub fn verdict(failure: &Failure, runs: &[Run]) -> Option<Verdict> {
    let last = runs.last()?;
    let unclear = |why: String| Some(Verdict::Inconclusive(why));
    if failure.run.code.is_none() {
        return unclear(format!(
            "The combined work has no clear result. {}",
            failure.run.reason
        ));
    }
    if last.code.is_none() {
        return unclear(format!("The base has no clear result. {}", last.reason));
    }
    let complete = || runs.iter().filter(|r| r.code.is_some());
    if complete().any(|r| r.passed() != last.passed() || !(r.passed() || same(r, last))) {
        return unclear("The check gave different results on the same base".into());
    }
    if !last.passed() {
        return if same(&failure.run, last) {
            Some(Verdict::Same)
        } else {
            unclear("The base also fails, but with another result".into())
        };
    }
    if !failure.definitions.is_empty() {
        return unclear(format!(
            "The base passes, but the combined work also changes what this check runs: {}",
            failure.definitions.join(", ")
        ));
    }
    Some(Verdict::OnlyCandidate)
}

impl State {
    fn base_check(&mut self, task: Id) -> Result<(&mut BaseCheck, bool)> {
        let task = self.tasks.get_mut(&task).context("Task not found")?;
        let failed = (task.workers.iter()).any(|id| {
            self.workers
                .get(id)
                .is_some_and(|w| w.failed_check.is_some())
        });
        let combined = task.combined.as_mut().context("Missing combined branch")?;
        Ok((&mut combined.base_check, failed && combined.check.is_some()))
    }
    pub(crate) fn apply_failed_check(&mut self, id: Id, failure: &Failure) -> Result<()> {
        let w = self.workers.get_mut(&id).context("Missing worker")?;
        ensure!(
            w.merging() && commit_id(&failure.candidate) && !failure.run.passed(),
            "Invalid failed check"
        );
        w.failed_check = Some(Box::new(failure.clone()));
        Ok(())
    }
    pub(crate) fn apply_base_check(&mut self, task: Id, change: &BaseChange) -> Result<()> {
        let (check, failed) = self.base_check(task)?;
        match change {
            BaseChange::Requested => {
                ensure!(failed, "No check failed in this task");
                ensure!(
                    check.step == Step::Idle,
                    "This check already runs on the base"
                );
                ensure!(
                    check.runs.len() < MAX_RUNS,
                    "The base was already checked {MAX_RUNS} times"
                );
                check.step = Step::Running;
            }
            BaseChange::Stopped => {
                ensure!(check.step == Step::Running, "The check is not running");
                check.step = Step::Stopping;
            }
            BaseChange::Finished(run) => {
                ensure!(check.step != Step::Idle, "The check was not started");
                check.runs.push(run.clone());
                check.step = Step::Idle;
            }
        }
        Ok(())
    }
    /// Nothing until the base was checked.
    pub fn base_verdict(&self, w: &Worker) -> Option<Verdict> {
        let combined = self.tasks.get(&w.task)?.combined.as_ref()?;
        verdict(w.failed_check.as_ref()?, &combined.base_check.runs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(code: Option<i32>, output: &str) -> Run {
        Run {
            code,
            reason: "It took too long".into(),
            output: output.into(),
            cut: false,
        }
    }
    fn failure(run: Run, definitions: &[&str]) -> Failure {
        Failure {
            candidate: "a".repeat(40),
            run,
            definitions: definitions.iter().map(|s| (*s).into()).collect(),
        }
    }

    #[test]
    fn only_equal_failures_or_a_clean_pass_give_a_verdict() {
        let failed = failure(
            run(Some(1), "thread 'sum' (81234) panicked\nfinished in 0.31s"),
            &[],
        );
        let equal = run(Some(1), "thread 'sum' (99887) panicked\nfinished in 12ms");
        let other = run(
            Some(1),
            "thread 'total' (99887) panicked\nfinished in 0.31s",
        );
        let passed = run(Some(0), "finished in 0.20s");
        let label = |f: &Failure, runs: &[Run]| verdict(f, runs).map(|v| v.label());
        let unclear = Some("Inconclusive");
        assert_eq!(label(&failed, &[]), None);
        assert_eq!(
            label(&failed, std::slice::from_ref(&equal)),
            Some("Same failure on both")
        );
        assert_eq!(
            label(&failed, std::slice::from_ref(&passed)),
            Some("Failed only on candidate")
        );
        assert_eq!(label(&failed, std::slice::from_ref(&other)), unclear);
        assert_eq!(label(&failed, &[run(Some(2), &equal.output)]), unclear);
        // The result must repeat, and a run that never ended proves nothing.
        assert_eq!(label(&failed, &[passed.clone(), equal.clone()]), unclear);
        assert_eq!(label(&failed, &[run(None, "")]), unclear);
        assert_eq!(
            label(&failed, &[run(None, ""), passed.clone()]),
            Some("Failed only on candidate")
        );
        assert_eq!(
            label(&failure(run(None, ""), &[]), std::slice::from_ref(&passed)),
            unclear
        );
        // The failing test may not exist on the base.
        let changed = failure(equal, &["tests/sum.rs"]);
        let found = verdict(&changed, &[passed]).unwrap();
        assert!(found.meaning().contains("tests/sum.rs"));
    }

    #[test]
    fn a_shortened_output_is_compared_by_its_end() {
        let long = Run {
            cut: true,
            ..run(Some(1), "c\nd")
        };
        let short = run(Some(1), "a\nb\nc\nd");
        assert!(same(&long, &short));
        assert!(!same(&run(Some(1), "c\nd"), &short));
        assert_eq!(
            outline("took 1.5s at 0x7ff, 3 failed (12)"),
            "took # at # 3 failed (12)"
        );
    }
}
