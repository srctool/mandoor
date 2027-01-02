//! Task summaries use recorded state. Git is read only on explicit request.
use super::*;
use mandoor::comparison::{Comparison, Revisions};
use mandoor::engine::Task as Job;
use mandoor::results::Summary;

pub(super) struct Diff {
    revisions: Revisions,
    pub(super) result: Option<Result<Comparison>>,
}

impl Ui {
    /// Leads with what the user got. It reads records and runs nothing.
    pub(super) fn result_card(&self, task: &Job, cx: &Ctx) -> Option<Div> {
        let branch = mandoor::workspace::tree(&self.paths, task.id, None).branch;
        let outcome = self.view.state.outcome(task, &branch)?;
        let mut body = panel(cx)
            .child(heading("Result"))
            .children(outcome.lines.into_iter().map(|(label, text)| {
                row()
                    .items_start()
                    .child(hint(label, cx).w(px(150.)).flex_shrink_0())
                    .child(div().flex_1().min_w_0().whitespace_normal().child(text))
            }));
        for (n, (label, command)) in outcome.commands.into_iter().enumerate() {
            let copied = command.clone();
            body = body.child(
                row()
                    .flex_wrap()
                    .child(
                        button(
                            format!("copy-result-{n}"),
                            "Copy",
                            false,
                            cx,
                            move |ui, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                                ui.notice = Some("Command copied. Mandoor did not run it.".into());
                            },
                        )
                        .accessibility_label(format!("Copy the command · {label}")),
                    )
                    .child(hint(format!("{label} · {command}"), cx).whitespace_normal()),
            );
        }
        Some(body)
    }
    pub(super) fn session_panel(&self, task: &Job, summary: &Summary, cx: &Ctx) -> Div {
        let state = &self.view.state;
        let expanded = self.summary_open;
        let mut body = panel(cx).child(
            row()
                .flex_wrap()
                .child(heading("Session summary"))
                .child(pad())
                .child(
                    button(
                        "show-summary",
                        if expanded {
                            "Hide details"
                        } else {
                            "Review session"
                        },
                        false,
                        cx,
                        move |ui, _| {
                            ui.summary_open = !expanded;
                            ui.diff = None;
                        },
                    )
                    .aria_toggled(choice(expanded)),
                ),
        );
        let checks = if summary.required == 0 {
            "No independent result checks defined".to_owned()
        } else {
            format!(
                "{}/{} independent result checks passed in simulation",
                summary.passed, summary.required
            )
        };
        body = body
            .child(format!(
                "{:?} · {} · {}/{} assignments complete · {} attempts started",
                task.mode,
                guidance::execution_label(
                    task.workers
                        .iter()
                        .filter_map(|id| state.workers.get(id).map(|w| w.config.adapter.as_str()))
                ),
                summary.complete,
                summary.total,
                task.attempts
            ))
            .child(format!("Verification · {checks}"))
            .when(summary.unchecked > 0, |d| {
                d.child(
                    hint(
                        format!(
                            "Results without an independent check · {}",
                            summary.unchecked
                        ),
                        cx,
                    )
                    .text_color(cx.theme().warning),
                )
            })
            .when(!summary.missing_reviews.is_empty(), |d| {
                d.child(
                    hint(
                        format!(
                            "Missing revision evidence for workers {:?}",
                            summary.missing_reviews
                        ),
                        cx,
                    )
                    .text_color(cx.theme().warning),
                )
            });
        if let Some(decision) = &task.decision {
            body = body.child(format!(
                "Release {} · Candidate {:.12}",
                if decision.approved {
                    "approved"
                } else {
                    "rejected"
                },
                decision.candidate
            ));
        } else if task.release {
            body = body.child(if state.awaiting_release(task) {
                "Release decision pending"
            } else {
                "Release has not been approved"
            });
        }
        if !expanded {
            return body;
        }
        if let Some(combined) = &task.combined {
            body = body
                .child(
                    hint(format!("Git base · {}", combined.repository.base), cx)
                        .whitespace_normal(),
                )
                .child(
                    hint(format!("Combined revision · {}", combined.tip), cx).whitespace_normal(),
                );
            if let Some(wanted) = state.comparison(task) {
                body = body.child(self.comparison_panel(wanted, cx));
            }
        }
        body = body.children(self.attempt_tokens(task, cx));
        if !summary.remaining.is_empty() {
            body = body.child(heading("Unfinished work"));
            for item in &summary.remaining {
                let w = &state.workers[&item.worker];
                let why = match (item.blocked_by, &item.reason) {
                    (Some(id), _) => format!(" · Blocked by #{id}"),
                    (_, Some(why)) => format!(" · {why}"),
                    _ => String::new(),
                };
                body = body.child(
                    hint(
                        format!("{} #{} · {}{why}", w.config.name, w.id, item.status.label()),
                        cx,
                    )
                    .whitespace_normal(),
                );
            }
        }
        for (id, commit) in &summary.revisions {
            let w = &state.workers[id];
            if let Some(point) = &w.checkpoint {
                body = body.child(
                    hint(
                        format!(
                            "Handoff #{} → #{id} · {commit} · Next at handoff · {}",
                            point.source, point.next
                        ),
                        cx,
                    )
                    .whitespace_normal(),
                );
            }
        }
        body = body.child(heading("Recent decisions"));
        match self.timeline.decisions(task.id, state.revision) {
            None => body = body.child(hint("Refreshing the timeline…", cx)),
            Some(rows) if rows.is_empty() => {
                body = body.child(hint("No request decisions recorded.", cx))
            }
            Some(rows) => {
                for (request, r) in rows {
                    body = body.child(
                        hint(
                            format!(
                                "Request #{request} · {} · Event #{}",
                                r.outcome.label(),
                                r.event
                            ),
                            cx,
                        )
                        .whitespace_normal(),
                    );
                }
            }
        }
        for update in task.updates.iter().rev().take(3) {
            let deliveries = update
                .deliveries
                .iter()
                .map(|d| format!("#{} · {}", d.to.worker, d.receipt.label()))
                .collect::<Vec<_>>()
                .join(", ");
            body = body.child(
                hint(
                    format!(
                        "{} #{} · {deliveries}",
                        if update.correction {
                            "Correction"
                        } else {
                            "Added context"
                        },
                        update.id
                    ),
                    cx,
                )
                .whitespace_normal(),
            );
        }
        body.child(hint("Only recent receipts appear here. Open the timeline for all attempts and decisions.",cx).whitespace_normal())
    }
}

impl Ui {
    fn comparison_panel(&self, wanted: Revisions, cx: &Ctx) -> Div {
        let shown = self.diff.as_ref().filter(|d| d.revisions == wanted);
        let open = shown.is_some();
        let mut body = col().gap_2().child(
            button(
                "compare-commits",
                if open {
                    "Hide comparison"
                } else {
                    "Compare recorded commits"
                },
                false,
                cx,
                move |ui, cx| {
                    if open {
                        ui.diff = None;
                        return;
                    }
                    let revisions = wanted.clone();
                    ui.diff = Some(Diff {
                        revisions: revisions.clone(),
                        result: None,
                    });
                    cx.spawn(async move |this, cx| {
                        let (revisions, result) = cx
                            .background_spawn(async move {
                                let result = revisions.read();
                                (revisions, result)
                            })
                            .await;
                        let _ = this.update(cx, |ui, cx| {
                            if let Some(current) = &mut ui.diff
                                && current.revisions == revisions
                            {
                                current.result = Some(result);
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                },
            )
            .aria_toggled(choice(open)),
        );
        let Some(active) = shown else {
            return body;
        };
        let comparison = match &active.result {
            None => return body.child(hint("Reading recorded Git commits…", cx)),
            Some(Err(error)) => {
                return body.child(
                    hint(error.to_string(), cx)
                        .text_color(cx.theme().warning)
                        .whitespace_normal(),
                );
            }
            Some(Ok(result)) => result,
        };
        if comparison.files.is_empty() {
            return body.child(hint("No file changes between the two commits.", cx));
        }
        body = body.child(hint(
            "Read-only comparison. Local edits and the staging area are excluded.",
            cx,
        ));
        for (owner, files) in &comparison.files {
            let label = match owner.and_then(|id| self.view.state.workers.get(&id)) {
                Some(w) => format!("{} · Attempt #{}", w.config.name, w.id),
                None => "Shared or integration changes · Attribution uncertain".into(),
            };
            body = body.child(heading(label)).child(
                hint(
                    files
                        .iter()
                        .map(|s| s.escape_debug().to_string())
                        .collect::<Vec<_>>()
                        .join("\n"),
                    cx,
                )
                .whitespace_normal(),
            );
        }
        match &comparison.patch {
            Ok(patch) => body.child(
                div()
                    .text_size(px(13.))
                    .whitespace_normal()
                    .child(patch.clone()),
            ),
            Err(error) => body.child(
                hint(error.to_string(), cx)
                    .text_color(cx.theme().warning)
                    .whitespace_normal(),
            ),
        }
    }
}
