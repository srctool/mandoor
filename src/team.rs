//! Why a draft needs each worker, and how a smaller team could cover the same
//! results. It only reads the draft. The user decides, and nothing runs.
use crate::{
    config::Assignment,
    engine::{Draft, RunMode, Work, upstream},
    worktree,
};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Need {
    /// Positions in the list of results.
    Owns(usize),
    Checks(usize),
    Receives(usize),
    /// Waits for every writer before the release decision.
    Release,
    /// Positions of work items.
    Reviews(usize),
    SuppliesTo(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Smaller {
    /// No result covers this item and no needed work builds on it.
    Without(usize),
    /// The second item continues the first in the same files with the same
    /// settings. One worker can do both without a second investigation.
    Combine(usize, usize),
    /// Every worker of an Ask receives the whole question.
    Only(usize),
}

fn writes(item: &Work) -> bool {
    item.scenario.edits() || !item.scope.is_empty()
}
/// Everything the user chose except what the worker has to do.
fn settings(a: &Assignment) -> Assignment {
    Assignment {
        instructions: String::new(),
        exclusive: vec![],
        ..a.clone()
    }
}

impl Draft {
    /// The reasons per work item. An empty list means that none was found.
    pub fn needs(&self) -> Vec<Vec<Need>> {
        let mut needs = vec![vec![]; self.work.len()];
        if self.mode != RunMode::Task || self.levels().is_err() {
            return needs;
        }
        let mut add = |item: usize, need: Need| {
            if let Some(found) = needs.get_mut(item) {
                found.push(need);
            }
        };
        for (i, result) in self.criteria.iter().enumerate() {
            if let Some(owner) = result.owner {
                add(owner, Need::Owns(i));
            }
            if let Some(verifier) = result.verifier {
                add(verifier, Need::Checks(i));
            }
            for &item in result.output.iter().flat_map(|o| &o.consumers) {
                add(item, Need::Receives(i));
            }
        }
        let order: Vec<_> = self.work.iter().map(|w| w.after.clone()).collect();
        if self.release {
            let writers: BTreeSet<_> = (0..order.len())
                .filter(|&i| writes(&self.work[i]))
                .collect();
            for item in 0..order.len() {
                if !writers.contains(&item)
                    && !order[item].is_empty()
                    && writers.is_subset(&upstream(&order, item))
                {
                    add(item, Need::Release);
                }
            }
        }
        // Needed work also needs what it builds on. Somebody who only looks at
        // the result does not make that work necessary.
        loop {
            let mut found = vec![];
            for (item, after) in order.iter().enumerate() {
                let builds = writes(&self.work[item])
                    || needs[item]
                        .iter()
                        .any(|n| matches!(n, Need::Owns(_) | Need::SuppliesTo(_)));
                for &before in after {
                    if builds && !needs[item].is_empty() {
                        found.push((before, Need::SuppliesTo(item)));
                    }
                    if !writes(&self.work[item])
                        && needs[item].is_empty()
                        && !needs[before].is_empty()
                    {
                        found.push((item, Need::Reviews(before)));
                    }
                }
            }
            found.retain(|(item, need)| !needs[*item].contains(need));
            if found.is_empty() {
                return needs;
            }
            for (item, need) in found {
                if !needs[item].contains(&need) {
                    needs[item].push(need);
                }
            }
        }
    }

    /// Without any owned result, nothing says what the task needs.
    pub fn smaller(&self) -> Vec<Smaller> {
        if self.mode == RunMode::Ask && self.work.len() > 1 {
            return (0..self.work.len()).map(Smaller::Only).collect();
        }
        if self.mode != RunMode::Task || self.work.len() < 2 || self.levels().is_err() {
            return vec![];
        }
        // Combining loses no instruction, so it comes before leaving work out.
        let mut found = vec![];
        let count = self.work.len();
        for first in 0..count {
            for second in 0..count {
                if self.can_combine(first, second) {
                    found.push(Smaller::Combine(first, second));
                }
            }
        }
        if self.criteria.iter().any(|c| c.owner.is_some()) {
            let needs = self.needs();
            found.extend(
                (0..needs.len())
                    .filter(|&i| needs[i].is_empty())
                    .map(Smaller::Without),
            );
        }
        found
    }

    fn can_combine(&self, first: usize, second: usize) -> bool {
        let (a, b) = (&self.work[first], &self.work[second]);
        let order: Vec<_> = self.work.iter().map(|w| w.after.clone()).collect();
        let before = |item: usize| upstream(&order, item);
        // Overlapping writers need an order anyway. Other work keeps its own
        // start, so nothing may wait for only one of the two.
        let ordered = before(second).contains(&first);
        let unordered = first < second && !ordered && !before(first).contains(&second);
        first != second
            && (ordered || unordered)
            && writes(a)
            && writes(b)
            && a.scenario == b.scenario
            && settings(&a.assignment) == settings(&b.assignment)
            && worktree::overlap(&a.scope, &b.scope)
            && (0..order.len())
                .filter(|item| ![first, second].contains(item))
                .all(|item| {
                    let before = before(item);
                    before.contains(&first) == before.contains(&second)
                })
            // Nobody checks their own work.
            && self.criteria.iter().all(|c| {
                let pair = (c.owner, c.verifier);
                pair != (Some(first), Some(second)) && pair != (Some(second), Some(first))
            })
            // Work that must happen between the two would become a cycle.
            && self.with(&Smaller::Combine(first, second)).levels().is_ok()
    }

    /// The same draft with one proposal applied.
    pub fn with(&self, change: &Smaller) -> Self {
        let mut next = self.clone();
        // The new position of each item, or none if it left.
        let moved: Vec<Option<usize>> = match *change {
            Smaller::Without(gone) => {
                next.work.remove(gone);
                (0..self.work.len())
                    .map(|i| (i != gone).then(|| i - usize::from(i > gone)))
                    .collect()
            }
            Smaller::Only(kept) => {
                next.work = vec![self.work[kept].clone()];
                (0..self.work.len())
                    .map(|i| (i == kept).then_some(0))
                    .collect()
            }
            Smaller::Combine(first, second) => {
                let b = next.work.remove(second);
                let position = |i: usize| i - usize::from(i > second);
                let a = &mut next.work[position(first)];
                // It no longer matches the item that a Plan proposed.
                a.proposed = None;
                a.after.extend(b.after);
                let text = [&a.assignment.instructions, &b.assignment.instructions]
                    .map(|t| t.trim())
                    .into_iter()
                    .filter(|t| !t.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n\n");
                a.assignment.instructions = text;
                // An empty scope already covers the whole project.
                if a.scope.is_empty() || b.scope.is_empty() {
                    a.scope.clear();
                } else {
                    extend(&mut a.scope, b.scope);
                }
                extend(&mut a.assignment.exclusive, b.assignment.exclusive);
                (0..self.work.len())
                    .map(|i| Some(position(if i == second { first } else { i })))
                    .collect()
            }
        };
        let renumber = |items: &[usize], except: Option<usize>| -> Vec<usize> {
            let items: BTreeSet<_> = items.iter().filter_map(|i| *moved.get(*i)?).collect();
            items.into_iter().filter(|i| Some(*i) != except).collect()
        };
        for (i, item) in next.work.iter_mut().enumerate() {
            item.after = renumber(&item.after, Some(i));
        }
        for c in &mut next.criteria {
            c.owner = c.owner.and_then(|i| *moved.get(i)?);
            c.verifier = c.verifier.and_then(|i| *moved.get(i)?);
            if let Some(output) = &mut c.output {
                output.consumers = renumber(&output.consumers, None);
            }
        }
        next
    }
}
fn extend(list: &mut Vec<String>, more: Vec<String>) {
    for entry in more {
        if !list.contains(&entry) {
            list.push(entry);
        }
    }
}
