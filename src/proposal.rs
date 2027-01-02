//! Work items that a Plan result proposes. They only fill in the New Task
//! form. The user edits and reviews them before anything starts.
use crate::{
    criteria::Criterion,
    engine::{Draft, Id, RunMode, State, Status, Work, levels},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const OPEN: &str = "```mandoor-work";
const CLOSE: &str = "```";
const LIMIT: usize = 20;

/// Only the editor can attach a source. The agent's proposal format cannot
/// refer to a different task or claim an earlier delegation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub plan: Id,
    pub worker: Id,
    /// One-based position in the original proposal.
    pub item: usize,
}

/// Only credit items whose role, instructions, scope and prerequisites
/// still match. If a prerequisite changes, the dependent item now consumes
/// a different result. Added items carry no source, even if text matches.
pub(crate) fn sources(state: &State, draft: &Draft) -> Result<Vec<Option<Source>>> {
    let mut verified = vec![None; draft.work.len()];
    let Some(source) = draft.work.iter().find_map(|w| w.proposed) else {
        return Ok(verified);
    };
    let plan = state
        .tasks
        .get(&source.plan)
        .context("Original plan unavailable")?;
    let author = state.worker(source.worker)?;
    ensure!(
        draft.mode == RunMode::Task
            && plan.mode == RunMode::Plan
            && plan.project == draft.project
            && plan.proposer() == Some(author.id)
            && author.task == plan.id
            && state.matches(plan, Status::Completed),
        "The proposal must come from the completed plan for this project"
    );
    let (_, block) = split(&author.progress.message);
    let original = parse(
        block.context("Plan has no proposed items")?,
        &plan.roles.iter().cloned().collect(),
    )?;
    let mut seen = BTreeSet::new();
    let levels = draft.levels()?;
    let mut order: Vec<_> = (0..draft.work.len()).collect();
    order.sort_by_key(|i| levels[*i]);
    for i in order {
        let job = &draft.work[i];
        let Some(origin) = job.proposed else { continue };
        ensure!(
            origin.plan == source.plan
                && origin.worker == source.worker
                && (1..=original.len()).contains(&origin.item)
                && seen.insert(origin.item),
            "Unknown or repeated plan item"
        );
        let item = &original[origin.item - 1];
        if job.assignment.role == item.assignment.role
            && job.assignment.instructions == item.assignment.instructions
            && job.assignment.exclusive == item.assignment.exclusive
            && job.assignment.planned == item.assignment.planned
            && job.scope == item.scope
            && job.after.len() == item.after.len()
            && job
                .after
                .iter()
                .all(|i| verified[*i].is_some_and(|s: Source| item.after.contains(&(s.item - 1))))
        {
            verified[i] = Some(origin);
        }
    }
    Ok(verified)
}

/// The format an agent writes. Positions start at 1, as in the form.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    role: String,
    instructions: String,
    #[serde(default)]
    scope: Vec<String>,
    #[serde(default)]
    after: Vec<usize>,
    /// Files that an earlier item creates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    planned: Vec<String>,
    /// What must be true when this item is done.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    results: Vec<Outcome>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Outcome {
    text: String,
    /// The user can add a missing check before the start.
    #[serde(default)]
    check: String,
    /// The position of another item that checks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    checked_by: Option<usize>,
}

/// Separates the readable plan from its work items.
pub fn split(text: &str) -> (String, Option<&str>) {
    let whole = || (text.trim().to_owned(), None);
    let Some((before, rest)) = text.split_once(OPEN) else {
        return whole();
    };
    // The fence ends on its own line, so instructions can mention one.
    let Some((items, after)) = rest.split_once(&format!("\n{CLOSE}")) else {
        return whole();
    };
    let prose = format!("{}\n{}", before.trim(), after.trim());
    (prose.trim().to_owned(), Some(items.trim()))
}
/// Checks everything that the form could not show or correct.
pub fn parse(items: &str, roles: &BTreeSet<String>) -> Result<Vec<Work>> {
    let items: Vec<Item> = serde_json::from_str(items).context("The list cannot be read")?;
    ensure!(
        (1..=LIMIT).contains(&items.len()),
        "Propose between 1 and {LIMIT} work items"
    );
    let mut work = vec![];
    for (i, item) in items.into_iter().enumerate() {
        let n = i + 1;
        ensure!(
            roles.contains(&item.role),
            "Item {n} uses the unavailable role {}",
            item.role.chars().take(80).collect::<String>()
        );
        ensure!(
            !item.instructions.trim().is_empty() && item.instructions.len() <= 8000,
            "Item {n} needs instructions of at most 8000 bytes"
        );
        let scope: Vec<_> = item
            .scope
            .iter()
            .map(|entry| entry.trim_end_matches('/').to_owned())
            .collect();
        // The form separates entries with commas.
        ensure!(
            !scope.iter().any(|entry| entry.contains(',')),
            "Item {n} has a comma in its write scope"
        );
        crate::worktree::check_scope(&scope).with_context(|| format!("Write scope of item {n}"))?;
        let clean = |entry: &String| !entry.contains(',');
        ensure!(
            item.planned.iter().all(clean),
            "Item {n} has a comma in its planned inputs"
        );
        crate::worktree::check_scope(&item.planned)
            .with_context(|| format!("Planned inputs of item {n}"))?;
        ensure!(
            item.planned.is_empty() || !item.after.is_empty(),
            "Item {n} has planned inputs, but it waits for no item"
        );
        let mut job = Work {
            after: item
                .after
                .iter()
                .map(|position| position.checked_sub(1).context("Positions start at 1"))
                .collect::<Result<_>>()?,
            scope,
            ..Default::default()
        };
        job.assignment.role = item.role;
        job.assignment.planned = item.planned;
        job.assignment.instructions = item.instructions.trim().into();
        work.push(job);
    }
    let order: Vec<_> = work.iter().map(|job| job.after.clone()).collect();
    levels(&order)?;
    Ok(work)
}
/// The results in a list that `parse` accepted. The item that names a result
/// owns it. Missing checks and wrong reviewers hold the start, not the form.
pub fn results(items: &str) -> Result<Vec<Criterion>> {
    let items: Vec<Item> = serde_json::from_str(items).context("The list cannot be read")?;
    let count = items.len();
    let mut found = vec![];
    for (i, item) in items.into_iter().enumerate() {
        for outcome in item.results {
            let n = i + 1;
            ensure!(
                !outcome.text.trim().is_empty()
                    && outcome.text.len() + outcome.check.len() <= crate::criteria::MAX_TEXT,
                "Item {n} has an empty or too long result"
            );
            let verifier = match outcome.checked_by {
                Some(position) if (1..=count).contains(&position) => Some(position - 1),
                Some(position) => anyhow::bail!("Item {n} names the missing item {position}"),
                None => None,
            };
            found.push(Criterion {
                output: None,
                text: outcome.text.trim().into(),
                check: outcome.check.trim().into(),
                owner: Some(i),
                verifier,
            });
        }
    }
    ensure!(
        found.len() <= crate::criteria::MAX,
        "Propose at most {} results",
        crate::criteria::MAX
    );
    Ok(found)
}
/// Asks an agent for work items in the format above.
pub(crate) fn request(roles: &[String]) -> String {
    format!(
        "After the plan, list its work items as a JSON array in one fenced block that starts with {OPEN} and ends with {CLOSE} on its own line. Use at most {LIMIT} items. Each item has \"role\", \"instructions\", \"scope\" (project files or folders that the item may change, or an empty array for work that changes nothing), \"after\" (1-based positions of items that must finish first), optionally \"planned\" (new files that an earlier item creates and this one needs) and \"results\" (an array of what must be true when the item is done, each with \"text\", \"check\" for how to verify it and what it must show, and optionally \"checked_by\" for the position of another item that checks it and waits for this one). Let independent items run together and give them separate scopes. Available roles: {}.",
        roles.join(", ")
    )
}
/// The simulated plan repeats its own roles, one after the other.
pub(crate) fn simulated(roles: &[&str]) -> String {
    let items: Vec<_> = roles
        .iter()
        .enumerate()
        .map(|(i, role)| Item {
            planned: vec![],
            role: (*role).into(),
            instructions: format!("Complete step {} of the plan.", i + 1),
            scope: vec![],
            after: if i == 0 { vec![] } else { vec![i] },
            results: vec![Outcome {
                text: format!("Step {} is complete", i + 1),
                check: format!("Look at the result of step {}", i + 1),
                checked_by: (i + 1 < roles.len()).then_some(i + 2),
            }],
        })
        .collect();
    let items = serde_json::to_string_pretty(&items).expect("Strings and numbers serialize");
    format!("{OPEN}\n{items}\n{CLOSE}")
}
