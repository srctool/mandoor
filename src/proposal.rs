//! Work items that a Plan result proposes. They only fill in the New Task
//! form. The user edits and reviews them before anything starts.
use crate::engine::{Work, levels};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const OPEN: &str = "```mandoor-work";
const CLOSE: &str = "```";
const LIMIT: usize = 20;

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
        job.assignment.instructions = item.instructions.trim().into();
        work.push(job);
    }
    let order: Vec<_> = work.iter().map(|job| job.after.clone()).collect();
    levels(&order)?;
    Ok(work)
}
/// Asks an agent for work items in the format above.
pub(crate) fn request(roles: &[String]) -> String {
    format!(
        "After the plan, list its work items as a JSON array in one fenced block that starts with {OPEN} and ends with {CLOSE} on its own line. Use at most {LIMIT} items. Each item has \"role\", \"instructions\", \"scope\" (project files or folders that the item may change, or an empty array for work that changes nothing) and \"after\" (1-based positions of items that must finish first). Let independent items run together and give them separate scopes. Available roles: {}.",
        roles.join(", ")
    )
}
/// The simulated plan repeats its own roles, one after the other.
pub(crate) fn simulated(roles: &[&str]) -> String {
    let items: Vec<_> = roles
        .iter()
        .enumerate()
        .map(|(i, role)| Item {
            role: (*role).into(),
            instructions: format!("Complete step {} of the plan.", i + 1),
            scope: vec![],
            after: if i == 0 { vec![] } else { vec![i] },
        })
        .collect();
    let items = serde_json::to_string_pretty(&items).expect("Strings and numbers serialize");
    format!("{OPEN}\n{items}\n{CLOSE}")
}
