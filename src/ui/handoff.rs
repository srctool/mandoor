//! Moving unfinished work to another agent, with its checkpoint in view.
use super::*;
use mandoor::handoff::Offer;

#[derive(Default)]
pub(super) struct Handoff {
    /// The stopped worker whose agent choices are open.
    open: Option<Id>,
    pub offer: Option<Box<Offer>>,
}

impl Ui {
    pub(super) fn handoff_toggle(&self, worker: Id, cx: &Ctx) -> Button {
        let open = self.handoff.open == Some(worker);
        button(
            format!("switch-agent-{worker}"),
            "Switch agent",
            open,
            cx,
            move |ui, _| {
                ui.handoff = Handoff {
                    open: (!open).then_some(worker),
                    offer: None,
                }
            },
        )
        .aria_toggled(choice(open))
    }
    pub(super) fn receive_offer(&mut self, offer: Box<Offer>) {
        if self.handoff.open == Some(offer.worker) {
            self.handoff.offer = Some(offer);
        }
    }
    pub(super) fn handoff_panel(&self, w: &Worker, cx: &Ctx) -> Option<Div> {
        if self.handoff.open != Some(w.id) {
            return None;
        }
        let worker = w.id;
        let chosen = self.handoff.offer.as_ref();
        let c = self.view.coordinator.as_ref()?;
        let profiles = c.agents.values().filter(|a| a.adapter == MOCK);
        let agents = std::iter::once((MOCK.to_owned(), "Mock (simulation)".to_owned()))
            .chain(profiles.map(|a| (a.id.clone(), a.name.clone())))
            .filter(|(id, _)| *id != w.config.agent);
        let mut choices = row().flex_wrap();
        for (agent, name) in agents {
            let on = chosen.is_some_and(|o| o.config.agent == agent);
            choices = choices.child(
                button(
                    format!("handoff-{worker}-{agent}"),
                    name,
                    on,
                    cx,
                    move |ui, _| {
                        ui.handoff.offer = None;
                        let agent = agent.clone();
                        ui.send(Cmd::OfferHandoff { worker, agent });
                    },
                )
                .aria_toggled(choice(on)),
            );
        }
        let body = col().gap_2().child(choices);
        let Some(offer) = chosen else {
            return Some(body.child(hint(
                "Choose an agent to review what it would receive. Nothing starts yet.",
                cx,
            )));
        };
        let point = &offer.checkpoint;
        let mut facts = panel(cx).child(heading(format!(
            "{} → {} · From commit {}",
            point.agent,
            offer.config.agent,
            &point.commit[..point.commit.len().min(10)]
        )));
        if point.steps.is_empty() {
            facts = facts.child("No finished step yet");
        }
        for step in &point.steps {
            facts = facts.child(format!("Finished · {step}"));
        }
        facts = facts.child(format!("Next · {}", point.next));
        if !point.files.is_empty() {
            facts = facts.child(hint(format!("Changed · {}", point.files.join(", ")), cx));
        }
        if !point.left.is_empty() {
            facts = facts.child(
                hint(
                    format!(
                        "Not committed, stays in the worktree of #{worker} · {}",
                        point.left.join(", ")
                    ),
                    cx,
                )
                .text_color(cx.theme().warning),
            );
        }
        facts = facts.child(hint(
            format!("{} said, not verified · {}", point.agent, point.claim),
            cx,
        ));
        let accepted = offer.clone();
        Some(
            body.child(facts)
                .child(projects::effective(&offer.config, cx))
                .child(hint(
                    "The new agent gets a fresh session with this context. Write scope and dependencies stay the same. Earlier approvals do not carry over.",
                    cx,
                ))
                .child(row().child(button(
                    format!("continue-checkpoint-{worker}"),
                    "Continue from checkpoint",
                    true,
                    cx,
                    move |ui, _| ui.send(Cmd::HandOff(accepted.clone())),
                ))),
        )
    }
}
