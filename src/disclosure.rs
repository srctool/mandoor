//! What a worker says about an action before the user approves it.
//! Missing information is named as missing and never read as harmless.
use crate::engine::{Kind, Request, State, Worker};
use serde::{Deserialize, Serialize};

/// Longer statements are cut, so one answer cannot hide the others.
const LONGEST: usize = 500;

/// Statements of the agent. `None` means that it did not say.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Effects {
    pub purpose: Option<String>,
    pub target: Option<String>,
    pub expected: Option<String>,
    pub undo: Option<String>,
    pub deletes: Option<bool>,
    pub network: Option<bool>,
    pub private_data: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub label: &'static str,
    pub text: String,
    /// Something to notice before a decision.
    pub notice: bool,
}

impl State {
    /// The answers a user needs before deciding. Empty for other questions.
    pub fn disclosure(&self, w: &Worker, request: &Request) -> Vec<Line> {
        if request.kind != Kind::Approval {
            return vec![];
        }
        let stated = request.effects.clone().unwrap_or_default();
        let text = |label, value: Option<String>| {
            let value = value.filter(|v| !v.trim().is_empty());
            let notice = value.is_none();
            let mut text = value.unwrap_or_else(|| "Not stated by the agent".into());
            if let Some((end, _)) = text.char_indices().nth(LONGEST) {
                text.truncate(end);
                text.push('…');
            }
            Line {
                label,
                text,
                notice,
            }
        };
        let fact = |label, value: Option<bool>| Line {
            label,
            text: match value {
                Some(true) => "Yes",
                Some(false) => "No",
                None => "Not stated by the agent",
            }
            .into(),
            notice: value != Some(false),
        };
        let mut lines = vec![
            text("Purpose", stated.purpose),
            text("Target", stated.target),
            text("Expected effect", stated.expected),
            text("Can it be undone?", stated.undo),
            fact("Deletes something", stated.deletes),
            fact("Uses the network", stated.network),
            fact("Shares private data", stated.private_data),
        ];
        let waiting = (self.tasks.get(&w.task)).map_or(vec![], |task| {
            self.followers(task, &[w.id], |w| !w.status().terminal())
        });
        let mut declined = format!("{} #{} is cancelled", w.config.name, w.id);
        if !waiting.is_empty() {
            let names: Vec<_> = (waiting.iter())
                .map(|id| format!("{} #{id}", self.workers[id].config.name))
                .collect();
            declined.push_str(&format!(" and {} cannot start", names.join(", ")));
        }
        lines.push(Line {
            label: "If you reject",
            text: declined,
            notice: false,
        });
        lines
    }
}
