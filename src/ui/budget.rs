//! Request sizes before a start, and the token budget of a running task.
use super::*;
use mandoor::budget;

impl Ui {
    /// The size of one request and its largest part.
    pub(super) fn request_line(&self, draft: &Draft, resolved: &[Resolved], item: usize) -> String {
        let bytes = budget::requests(draft, resolved)[item];
        let tokens = match budget::estimate(&resolved[item].adapter, bytes) {
            Some(tokens) => format!("about {tokens} simulated tokens"),
            None => "tokens unknown".into(),
        };
        let largest = (self.checks.iter())
            .filter_map(|check| check.context.as_ref())
            .find(|report| report.item == item)
            .and_then(|report| report.sources.iter().max_by_key(|s| s.bytes))
            .map_or_else(String::new, |s| {
                format!(" · Largest part {}, {} bytes", s.label, s.bytes)
            });
        format!("Request · {bytes} bytes · {tokens}{largest}")
    }
    pub(super) fn request_total(&self, draft: &Draft, resolved: &[Resolved]) -> String {
        let sizes = budget::requests(draft, resolved);
        let total: usize = sizes.iter().sum();
        let mut text = if sizes.len() == 1 {
            format!("One request · {total} bytes.")
        } else {
            format!(
                "{} requests · {total} bytes. Shared text counts in every request that includes it.",
                sizes.len()
            )
        };
        if draft.work.iter().any(|w| !w.after.is_empty()) {
            text.push_str(" Results of earlier work are added later.");
        }
        if !draft.attachments.is_empty() {
            text.push_str(" Attachments are not measured.");
        }
        text
    }

    /// Cached input is a part of the input, never an addition to it.
    pub(super) fn attempt_tokens(&self, task: &mandoor::engine::Task, cx: &Ctx) -> Option<Div> {
        let attempts = self.view.state.attempt_tokens(task);
        if attempts.is_empty() {
            return None;
        }
        let total: u64 = (attempts.iter())
            .filter_map(|(_, usage)| usage.map(|u| u.total()))
            .sum();
        let (mut input, mut cached, mut output) = (0, None, 0);
        let mut body = col().gap_2().child(heading("Tokens by attempt"));
        for (w, usage) in attempts {
            let mut text = match usage {
                Some(u) => {
                    input += u.input_tokens;
                    output += u.output_tokens;
                    let part = u.cached_input_tokens.map_or_else(String::new, |n| {
                        *cached.get_or_insert(0) += n;
                        format!(", {n} of it cached")
                    });
                    let share = (u.total() * 100).checked_div(total).unwrap_or_default();
                    format!(
                        "{} input{part} · {} output · {share}%",
                        u.input_tokens, u.output_tokens
                    )
                }
                None if w.status().terminal() => "No report".into(),
                None => "Still working".into(),
            };
            if let Some(next) = w.replaced_by {
                text.push_str(&format!(" · Replaced by #{next}"));
            }
            body = body.child(
                hint(format!("{} #{} · {text}", w.config.name, w.id), cx).whitespace_normal(),
            );
        }
        let cached = cached.map_or_else(String::new, |n| format!(", {n} of it cached"));
        Some(
            body.child(format!(
                "Reported · {input} input{cached} · {output} output"
            ))
            .child(hint(
                "The cost is unknown because Mandoor has no price list.",
                cx,
            )),
        )
    }
    pub(super) fn task_tokens(&self, task: &mandoor::engine::Task, cx: &Ctx) -> Option<Div> {
        let limit = task.token_budget?;
        let spent = self.view.state.spent(task);
        let mut parts = vec![format!("{} reported", spent.reported)];
        if spent.replaced > 0 {
            parts.push(format!("{} of it by replaced attempts", spent.replaced));
        }
        if spent.running > 0 {
            parts.push(format!("{} reserved for running work", spent.running));
        }
        if spent.missing > 0 {
            parts.push(format!(
                "{} still reserved for {} worker(s) without a report",
                spent.missing, spent.without_report
            ));
        }
        if spent.total() > limit {
            parts.push(format!("{} over the budget", spent.total() - limit));
        }
        let mut line = row().flex_wrap().child(format!(
            "Token budget · {} of {limit} · {}",
            spent.total(),
            parts.join(" · ")
        ));
        if let Some(to) = self.view.state.awaiting_tokens(task) {
            let id = task.id;
            line = line.child(tag(Status::WaitingApproval, cx)).child(button(
                format!("raise-tokens-{id}"),
                format!("Raise the budget to {to}"),
                false,
                cx,
                move |ui, _| {
                    ui.send(Cmd::RaiseTokenBudget {
                        task: id,
                        from: limit,
                        to,
                    })
                },
            ));
        }
        Some(line)
    }
}
