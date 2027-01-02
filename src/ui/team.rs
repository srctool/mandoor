//! Says why a draft needs each worker and offers a smaller team. Nothing
//! changes until the user picks a proposal.
use super::*;
use mandoor::team::{Need, Smaller};

impl Ui {
    /// One short line per assignment in the review.
    pub(super) fn needed_for(&self, draft: &Draft, item: usize) -> Option<String> {
        if draft.mode != RunMode::Task {
            return None;
        }
        let needs = draft.needs();
        let result = |i: usize| format!("“{}”", draft.criteria[i].text);
        let reasons: Vec<_> = needs
            .get(item)?
            .iter()
            .map(|need| match *need {
                Need::Owns(i) => format!("owns {}", result(i)),
                Need::Checks(i) => format!("checks {}", result(i)),
                Need::Receives(i) => format!("receives {}", result(i)),
                Need::Release => "reviews the release candidate".into(),
                Need::Reviews(i) => format!("follows the work of {}", self.item_name(i)),
                Need::SuppliesTo(i) => format!("{} builds on it", self.item_name(i)),
            })
            .collect();
        Some(if reasons.is_empty() {
            "Needed for · no listed result".into()
        } else {
            format!("Needed for · {}", reasons.join(", "))
        })
    }

    pub(super) fn smaller_team(&self, draft: &Draft, cx: &Ctx) -> Option<Div> {
        let all = draft.smaller();
        // One at a time, because each choice changes the numbers.
        let first = all.first()?.clone();
        let roles: Vec<_> = (draft.work.iter())
            .map(|w| w.assignment.role.clone())
            .collect();
        let team = (roles, all.clone());
        if self.comparison.kept.as_ref() == Some(&team) {
            return None;
        }
        let name = |i: usize| self.item_name(i);
        let mut body = panel(cx).child(heading("A smaller team is possible"));
        let mut options = row().flex_wrap();
        let use_it = |id: String, label: String, change: Smaller| {
            let shown = draft.clone();
            button(id, label, false, cx, move |ui: &mut Ui, cx: &mut Ctx| {
                ui.use_smaller_team(&shown, &change, cx)
            })
        };
        let (what, why) = match first {
            Smaller::Without(i) => {
                let waiting: Vec<_> = (0..draft.work.len())
                    .filter(|&n| draft.work[n].after.contains(&i))
                    .map(name)
                    .collect();
                let waits = if waiting.is_empty() {
                    String::new()
                } else {
                    format!(" {} would no longer wait for it.", waiting.join(" and "))
                };
                options = options.child(use_it(
                    format!("team-without-{i}"),
                    format!("Remove {}", name(i)),
                    first,
                ));
                (
                    format!("No listed result needs {}.{waits}", name(i)),
                    "Add a result instead if the task depends on this work.",
                )
            }
            Smaller::Combine(a, b) => {
                options = options.child(use_it(
                    format!("team-combine-{a}-{b}"),
                    "Combine into one worker".into(),
                    first,
                ));
                (
                    format!("{} and {} change the same files.", name(a), name(b)),
                    "They use the same settings and cannot run together. One worker would read the code once and keep both instructions.",
                )
            }
            Smaller::Only(_) => {
                for (i, change) in all.iter().enumerate() {
                    options = options.child(use_it(
                        format!("team-only-{i}"),
                        format!("Ask only {}", name(i)),
                        change.clone(),
                    ));
                }
                (
                    format!("All {} workers receive the whole question.", all.len()),
                    "One answer is usually enough. Keep more for a second opinion.",
                )
            }
        };
        body = body
            .child(div().whitespace_normal().child(what))
            .child(hint(why, cx).whitespace_normal());
        Some(body.child(options.child(button(
            "team-keep",
            "Keep this team",
            false,
            cx,
            move |ui, _| ui.comparison.kept = Some(team.clone()),
        ))))
    }

    fn use_smaller_team(&mut self, shown: &Draft, change: &Smaller, cx: &mut Ctx) {
        let same = |d: &Draft| d.work == shown.work && d.criteria == shown.criteria;
        if !self.task_draft(cx).as_ref().is_some_and(same) {
            self.error = Some("The assignments changed. Look at the proposal again.".into());
            return;
        }
        // The old review names positions that may no longer exist. The next
        // preview replaces it in the runtime.
        let reviewed = self.review.take().is_some();
        self.replace_items(shown.with(change));
        if reviewed {
            self.review_again(cx);
        }
    }

    /// New positions need new fields. The brief and the answers stay.
    pub(super) fn replace_items(&mut self, draft: Draft) {
        self.criteria = draft.criteria;
        self.work = draft.work;
        self.fields.retain(|k, _| {
            k == "description"
                || ["attempt-limit", "token-budget"].contains(&k.as_str())
                || k.starts_with("answer")
        });
        self.pickers
            .retain(|field, _| matches!(field, choices::Field::Answer(_)));
        self.criterion = None;
        self.checks.clear();
        self.suggestions.clear();
        self.error = None;
    }
}
