//! The short answer to "what will happen" above the details of a review.
use super::*;
use mandoor::{autonomy::Level, budget, providers::Provider};

const LISTED: usize = 3;

fn listed(all: &[String]) -> String {
    let shown = all[..all.len().min(LISTED)].join("; ");
    match all.len().saturating_sub(LISTED) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}
/// Only facts of the reviewed draft. An unknown stays unknown.
fn summary(
    draft: &Draft,
    resolved: &[Resolved],
    level: Level,
    open: usize,
    local: bool,
) -> Vec<(&'static str, String)> {
    let sizes = budget::requests(draft, resolved);
    let outside: Vec<_> = (resolved.iter().zip(&sizes))
        .filter(|(r, _)| !r.can().simulated)
        .collect();
    let external = !outside.is_empty() && !local;

    let results: Vec<_> = draft.criteria.iter().map(|c| c.text.clone()).collect();
    let result = match draft.mode {
        RunMode::Ask => "An answer".into(),
        RunMode::Plan => "A plan with proposed work".into(),
        RunMode::Task if results.is_empty() => {
            "No expected result is defined, so nobody checks the outcome".into()
        }
        RunMode::Task => listed(&results),
    };

    let writers: Vec<_> = (draft.work.iter().filter(|w| w.scenario.edits())).collect();
    let files = if writers.is_empty() {
        "No project file changes".into()
    } else {
        let mut scopes: Vec<_> = writers.iter().flat_map(|w| w.scope.clone()).collect();
        scopes.sort();
        scopes.dedup();
        let place = if writers.iter().any(|w| w.scope.is_empty()) {
            "Any file of the project".into()
        } else {
            listed(&scopes)
        };
        format!("{place}, on separate task branches. Your own checkout stays as it is")
    };

    let data = if external {
        let mut names: Vec<_> = (outside.iter())
            .map(|(r, _)| match Provider::from_adapter(&r.adapter) {
                Some(provider) => provider.label().to_owned(),
                None if r.adapter == CODEX => "Codex".into(),
                None => r.adapter.clone(),
            })
            .collect();
        names.sort();
        names.dedup();
        let bytes: usize = outside.iter().map(|(_, size)| **size).sum();
        format!(
            "{} request(s) with {bytes} bytes to {}. The exact text is below",
            outside.len(),
            names.join(", ")
        )
    } else {
        "Nothing".into()
    };

    let mut usage = vec![if external {
        "Cost is unknown".to_owned()
    } else {
        "No model quota".into()
    }];
    usage.extend(draft.attempt_limit.map(|n| format!("at most {n} attempts")));
    usage.extend((draft.token_budget).map(|n| format!("a budget of {n} tokens")));

    let mut decisions = vec![];
    if open > 0 {
        decisions.push(format!("{open} open question(s) in this brief"));
    }
    if level == Level::Assisted && draft.mode == RunMode::Task {
        decisions.push("the start of every item".into());
    }
    if draft.release {
        decisions.push("the release at the end".into());
    }
    let decisions = if decisions.is_empty() {
        "None planned. A worker can still ask".into()
    } else {
        format!("{}. A worker can still ask", decisions.join(", "))
    };

    let mut lines = vec![
        ("Result", result),
        ("Files", files),
        ("Leaves this computer", data),
        ("Usage", usage.join(", ")),
        ("Your decisions", decisions),
    ];
    if !local {
        let pause = resolved.iter().all(|r| r.can().pause);
        lines.push((
            "How to stop",
            format!(
                "{} in Task Details. Closing this window leaves work running{}",
                if pause {
                    "Pause or Cancel task"
                } else {
                    "Cancel task"
                },
                if external { " and consuming quota" } else { "" }
            ),
        ));
    }
    lines
}

impl Ui {
    pub(super) fn before_start(
        &self,
        draft: &Draft,
        resolved: &[Resolved],
        local: bool,
        cx: &Ctx,
    ) -> Div {
        let limit = (self.view.state.projects.get(&draft.project)).and_then(|p| p.autonomy);
        let level = mandoor::autonomy::effective(limit, draft).unwrap_or_default();
        let open = self.questions.iter().filter(|q| q.answer.is_none()).count();
        let lines = summary(draft, resolved, level, open, local).into_iter();
        panel(cx)
            .child(heading("Before you start"))
            .children(lines.map(|(label, text)| {
                row()
                    .items_start()
                    .child(hint(label, cx).w(px(150.)).flex_shrink_0())
                    .child(div().flex_1().min_w_0().whitespace_normal().child(text))
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::{Level, summary};
    use mandoor::{config::*, engine::*};

    fn resolved(adapter: &str) -> Resolved {
        let project = Project {
            agent: Some(adapter.into()),
            root: std::env::temp_dir().canonicalize().unwrap(),
            ..Default::default()
        };
        let mut c = Coordinator::default();
        c.roles.insert("qa".into(), Default::default());
        let assignment = Assignment {
            role: "qa".into(),
            ..Default::default()
        };
        project.resolve(&c, &assignment).unwrap()
    }
    #[test]
    fn a_review_starts_with_what_will_happen() {
        let mut draft = Draft {
            work: vec![Work::default()],
            ..Default::default()
        };
        let text = |draft: &Draft, adapter, level, label| {
            let all = summary(draft, &[resolved(adapter)], level, 1, false);
            let found = all.into_iter().find(|(name, _)| *name == label);
            found.unwrap().1
        };
        let usual = Level::Supervised;
        assert!(text(&draft, MOCK, usual, "Result").contains("nobody checks"));
        assert_eq!(
            text(&draft, MOCK, usual, "Files"),
            "No project file changes"
        );
        assert_eq!(text(&draft, MOCK, usual, "Leaves this computer"), "Nothing");
        assert!(text(&draft, MOCK, usual, "How to stop").starts_with("Pause or Cancel"));
        draft.work[0].scenario = Scenario::Edit;
        assert!(text(&draft, MOCK, usual, "Files").starts_with("Any file"));
        draft.work[0].scope = vec!["docs".into()];
        assert!(text(&draft, MOCK, usual, "Files").starts_with("docs, on separate"));
        draft.release = true;
        draft.attempt_limit = Some(3);
        let decisions = text(&draft, MOCK, Level::Assisted, "Your decisions");
        for part in ["1 open question", "every item", "release"] {
            assert!(decisions.contains(part), "{decisions}");
        }
        assert!(text(&draft, MOCK, usual, "Usage").contains("at most 3 attempts"));

        draft.mode = RunMode::Ask;
        assert_eq!(text(&draft, CODEX, usual, "Result"), "An answer");
        assert!(text(&draft, CODEX, usual, "Leaves this computer").contains("to Codex"));
        assert!(text(&draft, CODEX, usual, "Usage").contains("unknown"));
        assert!(text(&draft, CODEX, usual, "How to stop").contains("consuming quota"));
    }
}
