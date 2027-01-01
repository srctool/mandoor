//! Only for the isolated IPC test fixture in a debug build.
use super::*;

struct FocusTarget {
    id: String,
    handle: FocusHandle,
}
impl Global for FocusTarget {}

pub(super) fn test_focus(button: Button, id: &str, cx: &App) -> Button {
    match cx.try_global::<FocusTarget>() {
        Some(target) if target.id == id => button.track_focus(&target.handle),
        _ => button,
    }
}

/// Give the isolated GPUI test a keyboard starting point. The button's real
/// handler receives the keystroke, including its captured instance IDs.
pub(super) async fn activate_button(
    handle: AnyWindowHandle,
    entity: &Entity<Ui>,
    id: String,
    cx: &mut AsyncApp,
) {
    // Keep this starting point attached until the next activation. A poll
    // can redraw the expanded row before Tab moves to its child link.
    focus_button(handle, entity, id, cx).await;
    key(handle, "enter", cx).await;
}

async fn focus_button(handle: AnyWindowHandle, entity: &Entity<Ui>, id: String, cx: &mut AsyncApp) {
    let focus = entity.update(cx, |_, cx| {
        let focus = cx.focus_handle();
        cx.set_global(FocusTarget {
            id,
            handle: focus.clone(),
        });
        cx.notify();
        focus
    });
    smoke_pause(110, cx).await;
    handle.update(cx, |_, w, cx| focus.focus(w, cx)).unwrap();
    smoke_pause(110, cx).await;
}

/// Two release candidates for one mock project. Reviewing either candidate
/// must not consume a decision, a worker slot, or a sibling's approval.
pub(super) async fn releases(handle: AnyWindowHandle, entity: &Entity<Ui>, cx: &mut AsyncApp) {
    #[cfg(target_os = "macos")]
    cx.update(|_| timeline::smoke::activate_accessibility());
    let (project, ids, name) = entity.read_with(cx, |ui, _| {
        let s = &ui.view.state;
        assert_eq!(s.projects.len(), 1);
        assert_eq!(s.tasks.len(), 2);
        assert!(s.workers.values().all(|w| w.config.adapter == MOCK));
        assert!(
            s.tasks
                .values()
                .all(|t| t.description == "Isolated keyboard release" && s.awaiting_release(t))
        );
        let p = s.projects.values().next().unwrap();
        (
            p.id,
            s.tasks.keys().copied().collect::<Vec<_>>(),
            p.name.clone(),
        )
    });
    let inspect = |ui: &Ui, index: usize| {
        let task = ids[index];
        let s = &ui.view.state;
        assert_eq!(ui.page, Page::Task(task));
        assert!(s.awaiting_release(&s.tasks[&task]));
        assert_eq!(s.usage(project), (0, 0));
        s.candidate(&s.tasks[&task]).unwrap()
    };
    let focus = |cx: &mut AsyncApp, label: &str| {
        handle
            .update(cx, |_, w, _| timeline::smoke::check_focus(w, label))
            .unwrap();
    };
    activate_button(handle, entity, format!("activity-{project}"), cx).await;
    key(handle, "tab", cx).await;
    focus(
        cx,
        &format!("Review release for task #{} in {name}", ids[0]),
    );
    key(handle, "enter", cx).await;
    let first = entity.read_with(cx, |ui, _| inspect(ui, 0));
    let queue = Page::Tasks(Some(Status::WaitingApproval));
    activate_button(handle, entity, format!("nav-{queue:?}"), cx).await;
    assert!(entity.read_with(cx, |ui, _| ui.page == queue
        && ui.count(Status::WaitingApproval) == 2));
    activate_button(handle, entity, format!("review-release-{}", ids[1]), cx).await;
    let second = entity.read_with(cx, |ui, _| inspect(ui, 1));
    assert_ne!(first, second);
    focus_button(handle, entity, "release-approve".into(), cx).await;
    focus(
        cx,
        &format!(
            "Approve release for task #{} in {name}, candidate {}",
            ids[1],
            &second[..12]
        ),
    );
    key(handle, "tab", cx).await;
    focus(
        cx,
        &format!(
            "Reject release for task #{} in {name}, candidate {}",
            ids[1],
            &second[..12]
        ),
    );
    key(handle, "enter", cx).await;
    cx.update(|cx| {
        cx.remove_global::<FocusTarget>();
    });
    wait(entity, cx, |ui| ui.count(Status::WaitingApproval) == 1).await;
    entity.read_with(cx, |ui, _| {
        let decision = ui.view.state.tasks[&ids[1]].decision.as_ref().unwrap();
        assert!(!decision.approved);
        assert_eq!(decision.candidate, second);
    });
    activate_button(handle, entity, "nav-Dashboard".into(), cx).await;
    activate_button(handle, entity, format!("review-release-{}", ids[0]), cx).await;
    assert_eq!(entity.read_with(cx, |ui, _| inspect(ui, 0)), first);
    let tip = entity.read_with(cx, |ui, _| {
        let s = &ui.view.state;
        let tip = &s.tasks[&ids[0]].combined.as_ref().unwrap().tip;
        assert_eq!(
            &s.workers[&(ids[0] * 100 + 1)]
                .review
                .as_ref()
                .unwrap()
                .commit,
            tip
        );
        tip.clone()
    });
    focus_button(handle, entity, "release-approve".into(), cx).await;
    focus(
        cx,
        &format!(
            "Approve release for task #{} in {name}, candidate {}, combined commit {}",
            ids[0],
            &first[..12],
            &tip[..12]
        ),
    );
    key(handle, "enter", cx).await;
    cx.update(|cx| {
        cx.remove_global::<FocusTarget>();
    });
    wait(entity, cx, |ui| {
        ui.count(Status::WaitingApproval) == 0 && ui.view.state.idle()
    })
    .await;
    entity.read_with(cx, |ui, _| {
        let decision = ui.view.state.tasks[&ids[0]].decision.as_ref().unwrap();
        assert!(decision.approved);
        assert_eq!(decision.candidate, first);
    });
    println!("Verified independent release decisions from Overview and Need Approval by keyboard");
}

async fn settle(cx: &mut AsyncApp) {
    smoke_pause(90, cx).await;
}
pub(super) async fn key(handle: AnyWindowHandle, key: &'static str, cx: &mut AsyncApp) {
    handle
        .update(cx, |_, w, cx| {
            let stroke = Keystroke::parse_with_os(key, cx.platform_info().os).unwrap();
            w.dispatch_keystroke(stroke.clone(), cx);
            w.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke: stroke }), cx);
        })
        .unwrap();
    settle(cx).await;
}

async fn wait(entity: &Entity<Ui>, cx: &mut AsyncApp, ready: impl Fn(&Ui) -> bool) {
    for _ in 0..160 {
        settle(cx).await;
        if entity.read_with(cx, |ui, _| {
            assert!(ui.error.is_none(), "{:?}", ui.error);
            ready(ui)
        }) {
            return;
        }
    }
    // macOS stops drawing covered windows, which looks like a stalled page.
    let visible = cx.update(|cx| {
        cx.windows()
            .first()
            .and_then(|w| w.update(cx, |_, w, _| w.is_visible()).ok())
    });
    entity.read_with(cx, |ui, _| {
        panic!(
            "Timeout with window visible {visible:?} at {:?} mode {:?}, online {}, pending {}, fields {:?}, statuses {:?}",
            ui.page,
            ui.run_mode,
            ui.connected,
            ui.pending,
            ui.fields.keys(),
            ui.view
                .state
                .workers
                .values()
                .map(Worker::status)
                .collect::<Vec<_>>()
        )
    })
}

async fn choose_model(
    handle: AnyWindowHandle,
    entity: &Entity<Ui>,
    field: &str,
    search: &[&'static str],
    expected: &str,
    cx: &mut AsyncApp,
) {
    wait(entity, cx, |ui| ui.fields.contains_key(field)).await;
    handle
        .update(cx, |_, w, cx| {
            entity.update(cx, |ui, cx| {
                let Field::Model(picker) = &ui.fields[field] else {
                    panic!()
                };
                picker.focus(w, cx)
            })
        })
        .unwrap();
    settle(cx).await;
    key(handle, "enter", cx).await;
    for stroke in search {
        key(handle, stroke, cx).await;
    }
    key(handle, "enter", cx).await;
    entity.read_with(cx, |ui, cx| {
        let Field::Model(picker) = &ui.fields[field] else {
            panic!()
        };
        picker.check_model(expected, cx);
    });
}

async fn select_lab_agent(
    handle: AnyWindowHandle,
    entity: &Entity<Ui>,
    field: &str,
    cx: &mut AsyncApp,
) {
    handle
        .update(cx, |_, w, cx| {
            entity.update(cx, |ui, cx| {
                let Field::Line(agent) = &ui.fields[field] else {
                    panic!()
                };
                agent.update(cx, |s, cx| s.set_value("lab", w, cx));
                cx.notify();
            })
        })
        .unwrap();
    settle(cx).await;
}

// Leave the original task untouched for restart assertions. Only the separate
// delivery fixture receives replies.
pub(super) async fn answers(handle: AnyWindowHandle, entity: &Entity<Ui>, cx: &mut AsyncApp) {
    let mut ids = vec![];
    for kind in [Kind::Single, Kind::Multiple] {
        let request = entity.read_with(cx, |ui, _| {
            ui.view
                .state
                .workers
                .values()
                .filter_map(|w| w.progress.request.as_ref())
                .find(|r| r.kind == kind)
                .unwrap()
                .id
        });
        ids.push(request);
        handle
            .update(cx, |_, window, cx| {
                entity.update(cx, |ui, cx| {
                    ui.focus_picker(choices::Field::Answer(request), window, cx)
                });
            })
            .unwrap();
        settle(cx).await;
        for stroke in ["enter", "t", "e", "s", "enter", "escape"] {
            key(handle, stroke, cx).await;
        }
        assert_eq!(
            entity.read_with(cx, |ui, cx| ui.answer_values(request, cx)),
            ["Tests"]
        );
    }
    for stroke in ["enter", "d", "o", "c", "enter", "escape"] {
        key(handle, stroke, cx).await;
    }
    entity.read_with(cx, |ui, cx| {
        assert_eq!(ui.answer_values(ids[0], cx), ["Tests"]);
        let mut many = ui.answer_values(ids[1], cx);
        many.sort();
        assert_eq!(many, ["Documentation", "Tests"]);
    });
    println!("Verified independent single and multiple choice drafts across runtime polls");
    wait(entity, cx, |ui| {
        ui.timeline.due(&ui.page, ui.view.state.revision).is_none()
            && ui
                .view
                .state
                .workers
                .values()
                .any(|w| w.scenario == Scenario::Complete && w.status() == Status::Completed)
    })
    .await;
    timeline::smoke_links(handle, entity, cx).await;
    let (task, worker, field) = handle
        .update(cx, |_, window, cx| {
            entity.update(cx, |ui, cx| {
                let (task, worker, request) = ui
                    .view
                    .state
                    .workers
                    .values()
                    .find_map(|w| {
                        let r = w.progress.request.as_ref()?;
                        (r.kind == Kind::Clarification).then_some((w.task, w.id, r.id))
                    })
                    .unwrap();
                let field = format!("answer{request}");
                let Field::Multi(input) = &ui.fields[&field] else {
                    panic!()
                };
                input.update(cx, |s, cx| s.set_value("temporary local draft", window, cx));
                (task, worker, field)
            })
        })
        .unwrap();
    for page in [Page::New, Page::Tasks(Some(Status::WaitingInput))] {
        entity.update(cx, |ui, cx| {
            ui.go(page);
            cx.notify()
        });
        settle(cx).await;
    }
    entity.update(cx, |ui, cx| {
        ui.open_worker(task, worker);
        cx.notify()
    });
    settle(cx).await;
    entity.read_with(cx, |ui, cx| {
        assert_eq!(ui.selected_worker, Some(worker));
        assert_eq!(ui.val(&field, cx), "temporary local draft");
        assert_eq!(ui.answer_values(ids[0], cx), ["Tests"]);
        assert_eq!(ui.answer_values(ids[1], cx).len(), 2);
    });
    entity.update(cx, |ui, cx| {
        // A click during a failed poll must not be mistaken for a successful
        // reply when the connection returns. Simulate the transport boundary.
        let state = &ui.view.state;
        let w = &state.workers[&worker];
        let reply = Cmd::Reply(Reply {
            worker,
            session: w.session,
            request: w.progress.request.as_ref().unwrap().id,
            answer: Answer::Text(ui.val(&field, cx)),
        });
        let mut queued = Some(reply.clone());
        let lost = requests::LostCommand::capture(&Cmd::Poll(0, 0), &mut queued).unwrap();
        assert!(queued.is_none());
        let notice = lost.reconcile(state);
        assert!(notice.contains("before sending") && !notice.contains("temporary local draft"));
        let sent = || requests::LostCommand::capture(&reply, &mut None).unwrap();
        assert!(
            sent()
                .reconcile(state)
                .contains("still shows this request as open")
        );
        let approval = state
            .workers
            .values()
            .find(|w| w.status() == Status::WaitingApproval)
            .unwrap();
        let approve = Reply {
            worker: approval.id,
            session: approval.session,
            request: approval.progress.request.as_ref().unwrap().id,
            answer: Answer::Decision(true),
        };
        let mut interrupted = state.clone();
        interrupted
            .apply(&Event {
                integration: None,
                id: interrupted.revision + 1,
                at: runtime::now(),
                change: Change::ApprovalIntent(approve.key()),
            })
            .unwrap();
        let lost = requests::LostCommand::capture(&Cmd::Reply(approve), &mut None).unwrap();
        assert!(
            lost.reconcile(&interrupted)
                .contains("Delivery unconfirmed")
        );
        // Reconcile a simulated session replacement and a resolved request.
        let mut next = state.clone();
        next.workers.get_mut(&worker).unwrap().session += 1;
        let single = next
            .workers
            .values_mut()
            .find(|w| w.progress.request.as_ref().is_some_and(|r| r.id == ids[0]))
            .unwrap();
        single.progress.request = None;
        assert!(sent().reconcile(&next).contains("no longer open"));
        ui.discard_closed_answers(&next);
        assert!(!ui.fields.contains_key(&field));
        assert!(!ui.pickers.contains_key(&choices::Field::Answer(ids[0])));
        assert_eq!(ui.answer_values(ids[1], cx).len(), 2);
        assert!(ui.command.is_none());
    });
    println!("Verified local drafts survive navigation and close independently");
    if let Ok(task) = std::env::var("MANDOOR_SMOKE_REPLY_TASK") {
        deliver(handle, entity, task.parse().unwrap(), cx).await;
    }
}

async fn deliver(handle: AnyWindowHandle, entity: &Entity<Ui>, task: Id, cx: &mut AsyncApp) {
    let ids = entity.read_with(cx, |ui, _| {
        let t = &ui.view.state.tasks[&task];
        assert_eq!(t.description, "Mandoor isolated delivery fixture");
        assert_eq!(t.workers.len(), 3);
        assert!(
            t.workers
                .iter()
                .all(|id| ui.view.state.workers[id].config.adapter == MOCK)
        );
        t.workers.clone()
    });
    wait(entity, cx, |ui| {
        ids.iter()
            .all(|id| ui.view.state.workers[id].progress.request.is_some())
    })
    .await;
    for (index, action, filter) in [
        (0, "submit", Status::WaitingInput),
        (2, "reject", Status::WaitingApproval),
        (1, "approve", Status::WaitingApproval),
    ] {
        let id = ids[index];
        let request = entity.update(cx, |ui, cx| {
            ui.go(Page::Tasks(Some(filter)));
            cx.notify();
            ui.view.state.workers[&id]
                .progress
                .request
                .as_ref()
                .unwrap()
                .id
        });
        settle(cx).await;
        activate_button(handle, entity, format!("request-{id}"), cx).await;
        wait(entity, cx, |ui| {
            ui.page == Page::Task(task) && ui.selected_worker == Some(id)
        })
        .await;
        let field = format!("answer{request}");
        if index == 0 {
            handle
                .update(cx, |_, window, cx| {
                    let Field::Multi(input) = &entity.read(cx).fields[&field] else {
                        panic!()
                    };
                    input.clone().update(cx, |s, cx| {
                        s.set_value("isolated delivery answer", window, cx)
                    });
                })
                .unwrap();
            settle(cx).await;
        }
        activate_button(handle, entity, format!("{action}{request}"), cx).await;
        wait(entity, cx, |ui| {
            ui.view.state.workers[&id].progress.request.is_none()
        })
        .await;
        entity.read_with(cx, |ui, _| {
            assert!(!ui.fields.contains_key(&field));
            assert_eq!(
                ui.view.state.matches(&ui.view.state.tasks[&task], filter),
                index == 2
            );
            if index == 2 {
                assert_eq!(ui.view.state.workers[&id].status(), Status::Cancelled);
                assert_eq!(
                    ui.view.state.workers[&ids[1]].status(),
                    Status::WaitingApproval
                );
            }
        });
    }
    wait(entity, cx, |ui| {
        let s = &ui.view.state;
        ids.iter().all(|id| s.workers[id].status().terminal())
    })
    .await;
    entity.read_with(cx, |ui, _| {
        let s = &ui.view.state;
        assert_eq!(s.workers[&ids[0]].status(), Status::Completed);
        assert_eq!(s.workers[&ids[1]].status(), Status::Completed);
        assert_eq!(s.workers[&ids[2]].status(), Status::Cancelled);
    });
    println!("Verified keyboard delivery, rejection and approval through both request queues");
}

/// Review a checkpoint and let another simulated agent finish the work.
pub(super) async fn handoff(handle: AnyWindowHandle, entity: &Entity<Ui>, cx: &mut AsyncApp) {
    let source = entity.read_with(cx, |ui, _| {
        let workers = &ui.view.state.workers;
        workers
            .values()
            .find(|w| ui.view.state.can_hand_off(w))
            .unwrap()
            .id
    });
    activate_button(handle, entity, format!("switch-agent-{source}"), cx).await;
    settle(cx).await;
    activate_button(handle, entity, format!("handoff-{source}-mock"), cx).await;
    wait(entity, cx, |ui| ui.handoff.offer.is_some()).await;
    entity.read_with(cx, |ui, _| {
        let point = &ui.handoff.offer.as_ref().unwrap().checkpoint;
        assert_eq!((point.steps.len(), point.left.len()), (1, 1));
        assert!(ui.view.state.can_hand_off(&ui.view.state.workers[&source]));
    });
    settle(cx).await;
    activate_button(handle, entity, format!("continue-checkpoint-{source}"), cx).await;
    wait(entity, cx, |ui| {
        let next = ui.view.state.workers[&source].replaced_by;
        ui.handoff.offer.is_none()
            && next.is_some_and(|id| ui.view.state.workers[&id].status() == Status::Completed)
    })
    .await;
    println!("Verified a reviewed checkpoint handoff with the keyboard");
    // The second worker waits for a decision about its changes.
    let worker = source + 1;
    activate_button(handle, entity, format!("kill-worker-{worker}"), cx).await;
    settle(cx).await;
    assert!(entity.read_with(cx, |ui, _| ui.view.state.workers[&worker].killed.is_none()));
    activate_button(handle, entity, "kill-now".into(), cx).await;
    wait(entity, cx, |ui| {
        ui.view.state.workers[&worker].kill_label() == Some("Killed")
    })
    .await;
    println!("Verified a confirmed kill with the keyboard");
    let place = move |ui: &Ui| {
        let workspace = ui.view.state.workers[&worker].workspace.as_ref();
        workspace.map(|w| w.place.clone())
    };
    settle(cx).await;
    activate_button(handle, entity, "view-changes".into(), cx).await;
    wait(entity, cx, |ui| ui.changes.is_some()).await;
    settle(cx).await;
    activate_button(handle, entity, "discard-changes".into(), cx).await;
    settle(cx).await;
    assert_eq!(entity.read_with(cx, |ui, _| place(ui)), Some(Place::Open));
    activate_button(handle, entity, "delete-changes".into(), cx).await;
    wait(entity, cx, |ui| place(ui) == Some(Place::Removed)).await;
    println!("Verified a confirmed discard with the keyboard");
    settle(cx).await;
    write(handle, entity, "kill-why", "Ignored the scope", cx).await;
    settle(cx).await;
    activate_button(handle, entity, "kill-reason-own".into(), cx).await;
    wait(entity, cx, |ui| {
        ui.notice.as_deref() == Some("Reason saved in the timeline")
    })
    .await;
    settle(cx).await;
    write(
        handle,
        entity,
        "correction",
        "Stop after the first check",
        cx,
    )
    .await;
    settle(cx).await;
    activate_button(handle, entity, "offer-restart".into(), cx).await;
    wait(entity, cx, |ui| ui.restart.is_some()).await;
    settle(cx).await;
    activate_button(handle, entity, "restart-killed".into(), cx).await;
    wait(entity, cx, |ui| {
        let next = ui.view.state.workers[&worker].replaced_by;
        next.is_some_and(|id| ui.view.state.workers[&id].status() == Status::Completed)
    })
    .await;
    println!("Verified a reviewed restart with a correction");
    let project = entity.read_with(cx, |ui, _| ui.view.state.workers[&worker].task);
    let project = entity.read_with(cx, |ui, _| ui.view.state.tasks[&project].project);
    steering(handle, entity, project, cx).await;
}

/// Context for one of two workers, then a correction that was edited late.
async fn steering(handle: AnyWindowHandle, entity: &Entity<Ui>, project: Id, cx: &mut AsyncApp) {
    let work = Work {
        scenario: Scenario::Pause,
        assignment: Assignment {
            role: "demo".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    entity.update(cx, |ui, cx| {
        ui.send(Cmd::Launch(Draft {
            project,
            description: "Check the token parser".into(),
            work: vec![work.clone(), work],
            ..Default::default()
        }));
        cx.notify();
    });
    let both = |ui: &Ui| {
        let task = ui.view.state.tasks.values().last().unwrap();
        (task.description == "Check the token parser").then(|| (task.id, task.workers.clone()))
    };
    wait(entity, cx, move |ui| both(ui).is_some()).await;
    let (task, workers) = entity.read_with(cx, |ui, _| both(ui)).unwrap();
    let (first, second) = (workers[0], workers[1]);
    entity.update(cx, |ui, cx| {
        ui.go(Page::Task(task));
        cx.notify();
    });
    let received = move |ui: &Ui, update: usize| {
        let updates = &ui.view.state.tasks[&task].updates;
        updates.get(update).is_some_and(|u| {
            u.deliveries
                .iter()
                .all(|d| d.receipt == mandoor::steer::Receipt::Acknowledged)
        })
    };
    settle(cx).await;
    activate_button(handle, entity, format!("add-context-task-{task}"), cx).await;
    settle(cx).await;
    activate_button(handle, entity, format!("steer-to-{first}"), cx).await;
    // The text names the other worker, so the suggestion selects that one.
    let text = format!("The parser exists, #{first}").leak();
    write(handle, entity, "steer-text", text, cx).await;
    settle(cx).await;
    activate_button(handle, entity, "steer-suggest".into(), cx).await;
    settle(cx).await;
    activate_button(handle, entity, "steer-review".into(), cx).await;
    wait(entity, cx, |ui| ui.has_reviewed_update()).await;
    settle(cx).await;
    activate_button(handle, entity, "steer-send".into(), cx).await;
    wait(entity, cx, move |ui| received(ui, 0)).await;
    entity.read_with(cx, |ui, _| {
        let sent = &ui.view.state.tasks[&task].updates[0].deliveries;
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].to.worker, first);
    });
    settle(cx).await;
    activate_button(handle, entity, format!("steer-worker-{second}"), cx).await;
    write(handle, entity, "steer-text", "Write a new parser", cx).await;
    write(handle, entity, "steer-replaces", "Reuse the parser", cx).await;
    settle(cx).await;
    activate_button(handle, entity, "steer-review".into(), cx).await;
    wait(entity, cx, |ui| ui.has_reviewed_update()).await;
    // An edit after the review must be reviewed as well.
    write(handle, entity, "steer-text", "Write a small parser", cx).await;
    settle(cx).await;
    activate_button(handle, entity, "steer-send".into(), cx).await;
    entity.update(cx, |ui, _| {
        assert_eq!(
            ui.error.take().as_deref(),
            Some("The update changed. Review it again.")
        );
        assert!(!ui.has_reviewed_update());
        assert_eq!(ui.view.state.tasks[&task].updates.len(), 1);
    });
    settle(cx).await;
    activate_button(handle, entity, "steer-review".into(), cx).await;
    wait(entity, cx, |ui| ui.has_reviewed_update()).await;
    settle(cx).await;
    activate_button(handle, entity, "steer-send".into(), cx).await;
    wait(entity, cx, move |ui| received(ui, 1)).await;
    entity.read_with(cx, |ui, _| {
        let updates = &ui.view.state.tasks[&task].updates;
        assert_eq!(updates.len(), 2);
        assert!(updates[1].correction && updates[1].message.contains("Write a small parser"));
        assert_eq!(updates[1].deliveries[0].to.worker, second);
    });
    settle(cx).await;
    activate_button(handle, entity, format!("pause-worker-{second}"), cx).await;
    wait(entity, cx, move |ui| {
        ui.view.state.workers[&second].hold_label() == Some("Paused")
    })
    .await;
    entity.read_with(cx, |ui, _| {
        assert!(ui.view.state.workers[&first].hold.is_none())
    });
    settle(cx).await;
    activate_button(handle, entity, format!("continue-task-{task}"), cx).await;
    wait(entity, cx, move |ui| {
        ui.view.state.workers[&second].hold.is_none()
    })
    .await;
    println!("Verified context, a correction and a pause for running workers with the keyboard");
    entity.update(cx, |ui, cx| {
        ui.send(Cmd::Cancel(task));
        cx.notify();
    });
    wait(entity, cx, move |ui| {
        ui.view.state.workers[&second].status() == Status::Cancelled
    })
    .await;
    correction(handle, entity, project, cx).await;
}

/// A reviewer rejects a result, and the user sends it back to its owner.
async fn correction(handle: AnyWindowHandle, entity: &Entity<Ui>, project: Id, cx: &mut AsyncApp) {
    use mandoor::criteria::{Criterion, Progress};
    let work = |scenario, after| Work {
        scenario,
        after,
        assignment: Assignment {
            role: "demo".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    entity.update(cx, |ui, cx| {
        ui.send(Cmd::Launch(Draft {
            project,
            description: "Export every order".into(),
            work: vec![
                work(Scenario::Complete, vec![]),
                work(Scenario::Fail, vec![0]),
            ],
            criteria: vec![Criterion {
                text: "Every order is in the file".into(),
                check: "Compare 25 order IDs".into(),
                owner: Some(0),
                verifier: Some(1),
            }],
            ..Default::default()
        }));
        cx.notify();
    });
    let find = |ui: &Ui| {
        let task = ui.view.state.tasks.values().last().unwrap();
        (task.description == "Export every order").then_some(task.id)
    };
    wait(entity, cx, move |ui| find(ui).is_some()).await;
    let task = entity.read_with(cx, |ui, _| find(ui)).unwrap();
    entity.update(cx, |ui, cx| {
        ui.go(Page::Task(task));
        cx.notify();
    });
    let at = move |ui: &Ui| ui.view.state.progress(&ui.view.state.tasks[&task], 0);
    wait(entity, cx, move |ui| at(ui) == Progress::Rejected).await;
    write(handle, entity, "return-text-0", "Read every page", cx).await;
    settle(cx).await;
    activate_button(handle, entity, "offer-return-0".into(), cx).await;
    wait(entity, cx, |ui| {
        ui.returning.as_ref().is_some_and(|r| r.items.len() == 2)
    })
    .await;
    settle(cx).await;
    activate_button(handle, entity, "return-now-0".into(), cx).await;
    wait(entity, cx, move |ui| {
        ui.returning.is_none() && at(ui) == Progress::Passed
    })
    .await;
    println!("Verified a rejected result that returns to its owner");
    replanning(handle, entity, project, cx).await;
}

/// The user changes waiting work while another worker keeps running.
async fn replanning(handle: AnyWindowHandle, entity: &Entity<Ui>, project: Id, cx: &mut AsyncApp) {
    let work = |scenario, after| Work {
        scenario,
        after,
        assignment: Assignment {
            role: "demo".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    entity.update(cx, |ui, cx| {
        ui.send(Cmd::Launch(Draft {
            project,
            description: "Import every order".into(),
            work: vec![
                work(Scenario::Pause, vec![]),
                work(Scenario::Complete, vec![0]),
            ],
            ..Default::default()
        }));
        cx.notify();
    });
    let find = |ui: &Ui| {
        let task = ui.view.state.tasks.values().last().unwrap();
        (task.description == "Import every order").then(|| (task.id, task.workers.clone()))
    };
    wait(entity, cx, move |ui| {
        find(ui).is_some_and(|(_, w)| ui.view.state.workers[&w[0]].status() == Status::Running)
    })
    .await;
    let (task, workers) = entity.read_with(cx, |ui, _| find(ui)).unwrap();
    let (first, second) = (workers[0], workers[1]);
    entity.update(cx, |ui, cx| {
        ui.go(Page::Task(task));
        cx.notify();
    });
    settle(cx).await;
    activate_button(handle, entity, "replan".into(), cx).await;
    let field = format!("replan-text-{second}").leak();
    write(handle, entity, field, "Read every page", cx).await;
    activate_button(handle, entity, format!("replan-wait-{second}-{first}"), cx).await;
    settle(cx).await;
    // Two new workers, and one of them leaves again.
    let (third, fourth) = (second + 1, second + 2);
    for id in [third, fourth] {
        activate_button(handle, entity, "replan-add-demo".into(), cx).await;
        let field: &str = format!("replan-text-{id}").leak();
        write(handle, entity, field, "Count the orders", cx).await;
        settle(cx).await;
    }
    activate_button(handle, entity, format!("replan-remove-{third}"), cx).await;
    wait(entity, cx, move |ui| {
        let gone: &str = &format!("replan-text-{fourth}");
        !ui.fields.contains_key(gone)
    })
    .await;
    settle(cx).await;
    // The new worker also delivers a new result.
    activate_button(handle, entity, "replan-add-result".into(), cx).await;
    write(handle, entity, "replan-result-0", "A count", cx).await;
    write(handle, entity, "replan-check-0", "Count again", cx).await;
    activate_button(handle, entity, format!("replan-owner-0-{third}"), cx).await;
    settle(cx).await;
    activate_button(handle, entity, "replan-review".into(), cx).await;
    wait(entity, cx, |ui| {
        ui.plan_differences().is_some_and(|lines| lines.len() == 4)
    })
    .await;
    settle(cx).await;
    activate_button(handle, entity, "replan-apply".into(), cx).await;
    wait(entity, cx, move |ui| {
        let workers = &ui.view.state.workers;
        ui.replan.is_none()
            && workers[&second].status() == Status::Completed
            && workers
                .get(&third)
                .is_some_and(|w| w.status() == Status::Completed)
            && workers[&first].status() == Status::Running
    })
    .await;
    entity.update(cx, |ui, cx| {
        ui.send(Cmd::Cancel(task));
        cx.notify();
    });
    wait(entity, cx, move |ui| {
        ui.view.state.workers[&first].status() == Status::Cancelled
    })
    .await;
    println!("Verified a reviewed change to the plan of waiting work");

    // Tests stay silent, but they know which sound was chosen.
    // A sound that came too soon plays within the gap.
    smoke_pause(mandoor::sounds::GAP + 1_500, cx).await;
    entity.update(cx, |ui, cx| {
        let ears = cx.global_mut::<super::sounds::Ears>();
        assert!(ears.heard.take().is_some());
        ui.go(Page::Settings);
        cx.notify();
    });
    if cfg!(target_os = "macos") {
        settle(cx).await;
        activate_button(handle, entity, "sound-preview-Finished".into(), cx).await;
        cx.update(|cx| {
            let heard = cx.global::<super::sounds::Ears>().heard;
            assert_eq!(heard, Some(mandoor::sounds::Event::Finished));
        });
        for muted in [true, false] {
            activate_button(handle, entity, "sounds-on".into(), cx).await;
            wait(entity, cx, move |ui| ui.view.sounds.muted == muted).await;
            settle(cx).await;
        }
        activate_button(handle, entity, "sounds-remind".into(), cx).await;
        wait(entity, cx, |ui| ui.view.sounds.remind).await;
        println!("Verified sound settings with the keyboard");
    }
}

// Reference a project file from the prompt with the keyboard alone.
async fn reference(handle: AnyWindowHandle, entity: &Entity<Ui>, cx: &mut AsyncApp) {
    let open = |cx: &mut AsyncApp| {
        handle
            .update(cx, |_, w, cx| {
                entity.read(cx).open_mention(w, cx).map(|(_, files)| files)
            })
            .unwrap()
    };
    handle
        .update(cx, |_, w, cx| {
            let state = entity.read(cx).prompt_state().unwrap();
            state.update(cx, |state, cx| {
                let end = state.value().len();
                state.set_selected_range(end..end, cx);
                state.focus(w, cx);
            });
        })
        .unwrap();
    for stroke in ["space", "@"] {
        key(handle, stroke, cx).await;
    }
    wait(entity, cx, |ui| ui.project_files().is_some()).await;
    assert!(open(cx).unwrap().len() > 1);
    for stroke in ["w", "r", "i"] {
        key(handle, stroke, cx).await;
    }
    assert_eq!(open(cx).unwrap(), ["workers/writer.md"]);
    key(handle, "escape", cx).await;
    assert!(open(cx).is_none());
    for stroke in ["space", "@", "down", "up", "w", "r", "i", "enter"] {
        key(handle, stroke, cx).await;
    }
    assert!(open(cx).is_none());
    entity.read_with(cx, |ui, cx| {
        assert!(
            ui.val("description", cx)
                .ends_with("Edited Task @wri @workers/writer.md")
        );
        assert_eq!(
            ui.references(cx).unwrap(),
            [std::path::PathBuf::from("workers/writer.md")]
        );
    });
    println!("Verified a keyboard file reference in the prompt");
    // Call the paste handler itself. Never touch the system clipboard.
    entity.update(cx, |ui, cx| {
        let icon = include_bytes!("../../assets/icon-dev.png").to_vec();
        let image = gpui::Image::from_bytes(ImageFormat::Png, icon);
        assert!(!ui.paste(&ClipboardItem::new_string("plain".into()), cx));
        assert!(ui.paste(&ClipboardItem::new_image(&image), cx));
    });
    wait(entity, cx, |ui| ui.attachments.len() == 1).await;
}

async fn write(
    handle: AnyWindowHandle,
    entity: &Entity<Ui>,
    field: &'static str,
    text: &'static str,
    cx: &mut AsyncApp,
) {
    wait(entity, cx, |ui| ui.fields.contains_key(field)).await;
    handle
        .update(cx, |_, w, cx| {
            entity.update(cx, |ui, cx| match &ui.fields[field] {
                Field::Multi(e) => e.update(cx, |s, cx| s.set_value(text, w, cx)),
                Field::Line(e) => e.update(cx, |s, cx| s.set_value(text, w, cx)),
                Field::Model(_) => panic!(),
            })
        })
        .unwrap();
}
/// A saved note reaches the review, can stay out of it and can be forgotten.
async fn memory(handle: AnyWindowHandle, entity: &Entity<Ui>, project: Id, cx: &mut AsyncApp) {
    entity.update(cx, |ui, cx| {
        ui.open_memory(project, None);
        cx.notify();
    });
    write(
        handle,
        entity,
        "note",
        "Invoices keep their original currency",
        cx,
    )
    .await;
    write(handle, entity, "note-why", "Finance confirmed it", cx).await;
    settle(cx).await;
    activate_button(handle, entity, "save-note".into(), cx).await;
    wait(entity, cx, |ui| ui.memory.list.len() == 1).await;
    wait(entity, cx, |ui| ui.fields.contains_key("note")).await;
    assert!(entity.read_with(cx, |ui, cx| ui.val("note", cx).is_empty()));
    settle(cx).await;
    activate_button(handle, entity, "keep-days-90".into(), cx).await;
    wait(entity, cx, |ui| ui.memory.keep_days == Some(90)).await;
    write(handle, entity, "note-search", "finance INVOICES", cx).await;
    settle(cx).await;
    activate_button(handle, entity, "forget-1".into(), cx).await;
    settle(cx).await;
    activate_button(handle, entity, "keep-1".into(), cx).await;
    settle(cx).await;
    assert_eq!(entity.read_with(cx, |ui, _| ui.memory.list.len()), 1);
    entity.update(cx, |ui, cx| {
        ui.go(Page::New);
        cx.notify();
    });
    write(handle, entity, "description", "Sort the invoices", cx).await;
    entity.update(cx, |ui, cx| {
        ui.submit_prompt(cx);
        cx.notify();
    });
    let received = |ui: &Ui| {
        ui.review
            .as_ref()
            .is_some_and(|(_, _, r)| r.iter().all(|r| r.context.contains("original currency")))
    };
    wait(entity, cx, received).await;
    activate_button(handle, entity, "use-note-1".into(), cx).await;
    wait(entity, cx, |ui| ui.review.is_some() && !received(ui)).await;
    assert!(entity.read_with(cx, |ui, _| !ui.memory.recalled[0].used));
    activate_button(handle, entity, "use-note-1".into(), cx).await;
    wait(entity, cx, received).await;
    activate_button(handle, entity, "memory-off".into(), cx).await;
    wait(entity, cx, |ui| ui.review.is_some() && !received(ui)).await;
    activate_button(handle, entity, "memory-on".into(), cx).await;
    wait(entity, cx, received).await;
    // An open criterion is asked once, and its answer joins the brief.
    entity.update(cx, |ui, cx| {
        ui.choose_mode(RunMode::Task);
        cx.notify();
    });
    wait(entity, cx, |ui| ui.command.is_none() && !ui.pending).await;
    write(
        handle,
        entity,
        "description",
        "Sort the invoices\nAccept: TBD",
        cx,
    )
    .await;
    settle(cx).await;
    entity.update(cx, |ui, cx| {
        ui.submit_prompt(cx);
        cx.notify();
    });
    write(handle, entity, "ask-0", "Newest first", cx).await;
    settle(cx).await;
    activate_button(handle, entity, "add-answers".into(), cx).await;
    let answered = |ui: &Ui| {
        ui.review.as_ref().is_some_and(|(_, d, _)| {
            d.description == "Sort the invoices\nAccept: TBD\nAnswer: Newest first"
        })
    };
    wait(entity, cx, answered).await;
    activate_button(handle, entity, "remember-answers".into(), cx).await;
    wait(entity, cx, |ui| {
        ui.review.as_ref().is_some_and(|(_, d, _)| d.remember)
    })
    .await;
    println!("Verified project questions for an open brief");
    entity.update(cx, |ui, cx| {
        assert!(ui.view.state.tasks.is_empty());
        ui.open_memory(project, None);
        cx.notify();
    });
    wait(entity, cx, |ui| ui.memory.list.len() == 1).await;
    settle(cx).await;
    activate_button(handle, entity, "forget-1".into(), cx).await;
    settle(cx).await;
    activate_button(handle, entity, "forget-now-1".into(), cx).await;
    wait(entity, cx, |ui| ui.memory.list.is_empty()).await;
    println!("Verified project notes from the editor to the review");
}

/// The expected refusal of a review. `wait` stops at any other error.
async fn refusal(entity: &Entity<Ui>, why: &str, cx: &mut AsyncApp) {
    for _ in 0..100 {
        let error = entity.update(cx, |ui, _| {
            (ui.command.is_none() && !ui.pending)
                .then(|| ui.error.take())
                .flatten()
        });
        if let Some(error) = error {
            assert!(error.contains(why), "{error}");
            assert!(entity.read_with(cx, |ui, _| ui.review.is_none()));
            return;
        }
        smoke_pause(50, cx).await;
    }
    panic!("Expected a refusal: {why}");
}
/// A required question and a result without a check both hold the start.
async fn agree(handle: AnyWindowHandle, entity: &Entity<Ui>, cx: &mut AsyncApp) {
    entity.update(cx, |ui, cx| {
        ui.go(Page::New);
        cx.notify();
    });
    wait(entity, cx, |ui| ui.command.is_none() && !ui.pending).await;
    let brief = "Export the orders\nAll orders or only this page?";
    write(handle, entity, "description", brief, cx).await;
    settle(cx).await;
    activate_button(handle, entity, "review".into(), cx).await;
    wait(entity, cx, |ui| ui.review.is_some()).await;
    settle(cx).await;
    activate_button(handle, entity, "require-0".into(), cx).await;
    refusal(entity, "All orders or only this page?", cx).await;
    write(handle, entity, "ask-0", "All orders", cx).await;
    settle(cx).await;
    activate_button(handle, entity, "add-answers".into(), cx).await;
    wait(entity, cx, |ui| ui.review.is_some()).await;
    settle(cx).await;
    activate_button(handle, entity, "back".into(), cx).await;
    write(
        handle,
        entity,
        "criterion-text",
        "Every order is in the file",
        cx,
    )
    .await;
    settle(cx).await;
    activate_button(handle, entity, "criterion-save".into(), cx).await;
    settle(cx).await;
    activate_button(handle, entity, "review".into(), cx).await;
    refusal(entity, "Criterion 1 has no check", cx).await;
    settle(cx).await;
    activate_button(handle, entity, "criterion-edit-0".into(), cx).await;
    settle(cx).await;
    write(
        handle,
        entity,
        "criterion-check",
        "Compare the order IDs",
        cx,
    )
    .await;
    settle(cx).await;
    activate_button(handle, entity, "criterion-save".into(), cx).await;
    settle(cx).await;
    activate_button(handle, entity, "review".into(), cx).await;
    wait(entity, cx, |ui| ui.review.is_some()).await;
    settle(cx).await;
    entity.read_with(cx, |ui, _| {
        let (_, draft, configs) = ui.review.as_ref().unwrap();
        assert!(draft.description.contains("All orders"));
        let c = &draft.criteria[0];
        assert_eq!((c.owner, c.verifier), (Some(0), None));
        assert_eq!(c.text, "Every order is in the file");
        assert!(configs[0].context.contains("Compare the order IDs"));
        assert!(ui.view.state.tasks.is_empty());
    });
    println!("Verified a required decision and a result with its check");
}

/// A private specialization of a shared worker is suggested by a file, used
/// only when chosen, and removed again.
async fn specialization(
    handle: AnyWindowHandle,
    entity: &Entity<Ui>,
    project: Id,
    cx: &mut AsyncApp,
) {
    let marker = entity.read_with(cx, |ui, _| {
        ui.view.state.projects[&project].root.join("page.marker")
    });
    std::fs::write(&marker, "").unwrap();
    let edit = |cx: &mut AsyncApp| {
        entity.update(cx, |ui, cx| {
            ui.go(Page::Project(project));
            cx.notify();
        })
    };
    let saved = move |ui: &Ui| ui.view.state.projects[&project].local.get("pages").cloned();
    edit(cx);
    settle(cx).await;
    activate_button(handle, entity, "specialize-demo".into(), cx).await;
    write(handle, entity, "role-key", "pages", cx).await;
    write(handle, entity, "role-name", "Page tester", cx).await;
    write(handle, entity, "role-files", "page.marker", cx).await;
    settle(cx).await;
    activate_button(handle, entity, "apply".into(), cx).await;
    settle(cx).await;
    handle
        .update(cx, |_, w, cx| {
            entity.update(cx, |ui, cx| {
                ui.focus_picker(choices::Field::Platforms, w, cx)
            });
        })
        .unwrap();
    settle(cx).await;
    for stroke in ["enter", "w", "e", "b", "enter", "escape"] {
        key(handle, stroke, cx).await;
    }
    settle(cx).await;
    activate_button(handle, entity, "save".into(), cx).await;
    wait(entity, cx, move |ui| saved(ui).is_some()).await;
    entity.read_with(cx, |ui, _| {
        let special = saved(ui).unwrap().special;
        assert_eq!(special.parent.as_deref(), Some("demo"));
        assert_eq!(special.files, [std::path::PathBuf::from("page.marker")]);
    });
    entity.update(cx, |ui, cx| {
        ui.go(Page::New);
        cx.notify();
    });
    wait(entity, cx, |ui| ui.command.is_none() && !ui.pending).await;
    write(handle, entity, "description", "Look at the page", cx).await;
    entity.update(cx, |ui, cx| {
        ui.submit_prompt(cx);
        cx.notify();
    });
    wait(entity, cx, |ui| ui.suggestions.len() == 1).await;
    settle(cx).await;
    assert_eq!(
        entity.read_with(cx, |ui, _| ui.work[0].assignment.role.clone()),
        "demo"
    );
    activate_button(handle, entity, "use-role-0".into(), cx).await;
    wait(entity, cx, |ui| {
        ui.suggestions.is_empty()
            && ui.review.as_ref().is_some_and(|(_, _, configs)| {
                configs[0].parents == ["QA"] && configs[0].platforms == ["Web"]
            })
    })
    .await;
    std::fs::remove_file(&marker).unwrap();
    edit(cx);
    settle(cx).await;
    activate_button(handle, entity, "reset-local:pages".into(), cx).await;
    settle(cx).await;
    activate_button(handle, entity, "remove-role".into(), cx).await;
    entity.update(cx, |ui, _| ui.edit.platforms.clear());
    settle(cx).await;
    activate_button(handle, entity, "save".into(), cx).await;
    wait(entity, cx, move |ui| saved(ui).is_none()).await;
    println!("Verified a suggested worker specialization with the keyboard");
}

pub(super) async fn run(handle: AnyWindowHandle, entity: &Entity<Ui>, cx: &mut AsyncApp) {
    let id = entity.update(cx, |ui, cx| {
        let root = std::path::PathBuf::from(std::env::var_os("MANDOOR_SMOKE_FLOW").unwrap())
            .canonicalize()
            .unwrap();
        assert_eq!(
            root,
            std::path::PathBuf::from(std::env::var_os("MANDOOR_DATA_DIR").unwrap())
                .canonicalize()
                .unwrap()
                .join("Example Project")
        );
        assert!(ui.view.state.tasks.is_empty());
        let p = ui.view.state.projects.values().next().unwrap();
        assert_eq!(p.root, root);
        assert_eq!(p.agent.as_deref(), Some(MOCK));
        let id = p.id;
        ui.go(Page::Project(id));
        cx.notify();
        id
    });
    settle(cx).await;
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        handle
            .update(cx, |_, w, cx| {
                Theme::change(mode, Some(w), cx);
                entity.update(cx, |ui, cx| ui.focus_defaults(w, cx));
            })
            .unwrap();
        settle(cx).await;
        for stroke in ["enter", "down", "up", "w", "r", "i", "enter", "escape"] {
            key(handle, stroke, cx).await;
        }
        let defaults = entity.read_with(cx, |ui, _| ui.edit.defaults.clone());
        assert_eq!(defaults, ["demo", "writer"]);
        for stroke in ["enter", "d", "e", "m", "enter", "escape"] {
            key(handle, stroke, cx).await;
        }
        assert_eq!(
            entity.read_with(cx, |ui, _| ui.edit.defaults.clone()),
            ["writer"]
        );
        key(handle, "tab", cx).await;
        key(handle, "space", cx).await;
        assert!(entity.read_with(cx, |ui, _| {
            ui.edit.overrides.get("demo").is_some_and(|s| s.disabled)
        }));
        key(handle, "space", cx).await;
        assert!(entity.read_with(cx, |ui, _| !ui.edit.overrides["demo"].disabled));
        entity.update(cx, |ui, cx| {
            ui.edit.defaults = vec!["demo".into()];
            cx.notify();
        });
        settle(cx).await;
        println!("Verified multi-select and toggle keyboard flow in {mode:?}");
    }
    // Temporary form edits only. Leave the saved project unchanged.
    choose_model(handle, entity, "model", &["s", "i", "m"], "simulation", cx).await;
    select_lab_agent(handle, entity, "agent", cx).await;
    choose_model(handle, entity, "model", &["f", "i", "r"], "first-model", cx).await;
    entity.update(cx, |ui, cx| {
        ui.start_role("demo".into(), WorkerSettings::default());
        cx.notify();
    });
    choose_model(
        handle,
        entity,
        "role-model",
        &["s", "e", "c"],
        "second-model",
        cx,
    )
    .await;
    assert_eq!(
        entity.read_with(cx, |ui, cx| ui.val("model", cx)),
        "first-model"
    );
    println!("Verified searchable model choices in project and worker settings");
    memory(handle, entity, id, cx).await;
    specialization(handle, entity, id, cx).await;
    agree(handle, entity, cx).await;
    // Buttons and navigation must work without a pointer. Tab starts at the top.
    entity.update(cx, |ui, cx| {
        ui.go(Page::Projects);
        cx.notify();
    });
    handle.update(cx, |_, w, cx| w.blur(cx)).unwrap();
    settle(cx).await;
    for (stroke, page) in [("enter", Page::New), ("space", Page::Dashboard)] {
        key(handle, "tab", cx).await;
        assert!(
            handle
                .update(cx, |_, w, cx| w.focused(cx).is_some())
                .unwrap()
        );
        key(handle, stroke, cx).await;
        assert_eq!(entity.read_with(cx, |ui, _| ui.page), page);
    }
    key(handle, "shift-tab", cx).await;
    key(handle, "enter", cx).await;
    assert_eq!(entity.read_with(cx, |ui, _| ui.page), Page::New);
    // Every control on a long form is reachable and Tab never edits its text.
    entity.update(cx, |ui, cx| {
        ui.go(Page::Project(id));
        cx.notify();
    });
    handle.update(cx, |_, w, cx| w.blur(cx)).unwrap();
    settle(cx).await;
    wait(entity, cx, |ui| ui.fields.contains_key("context")).await;
    let context = entity.read_with(cx, |ui, cx| ui.val("context", cx));
    let mut reached = vec![];
    for _ in 0..100 {
        key(handle, "tab", cx).await;
        let focus = handle
            .update(cx, |_, w, cx| w.focused(cx))
            .unwrap()
            .unwrap();
        if reached.contains(&focus) {
            break;
        }
        reached.push(focus);
    }
    assert!(reached.len() >= 32, "Tab stopped after {}", reached.len());
    entity.read_with(cx, |ui, cx| {
        let Field::Multi(field) = &ui.fields["context"] else {
            panic!()
        };
        assert_eq!(field.read(cx).value(), context);
    });
    println!("Verified Tab through {} project controls", reached.len());
    println!("Verified sidebar navigation with Tab, Shift-Tab, Enter and Space");
    handle
        .update(cx, |_, w, cx| sync_system_theme(w, cx))
        .unwrap();
    entity.update(cx, |ui, cx| {
        ui.go(Page::New);
        ui.choose_mode(RunMode::Ask);
        ui.prompt_seed = "Who is assigned?".into();
        cx.notify();
    });
    for (index, mode) in [RunMode::Ask, RunMode::Plan, RunMode::Task]
        .into_iter()
        .enumerate()
    {
        println!("Preparing {mode:?}");
        wait(entity, cx, |ui| ui.fields.contains_key("description")).await;
        if mode == RunMode::Task {
            entity.update(cx, |ui, cx| {
                ui.assignments_open = true;
                ui.add_instance(0);
                ui.add_instance(0);
                cx.notify();
            });
            wait(entity, cx, |ui| ui.fields.contains_key("model2")).await;
            select_lab_agent(handle, entity, "agent2", cx).await;
            choose_model(
                handle,
                entity,
                "model2",
                &["s", "e", "c"],
                "second-model",
                cx,
            )
            .await;
            println!("Verified per-instance model search in New Task");
            handle
                .update(cx, |_, _, cx| {
                    entity.update(cx, |ui, cx| {
                        // Removing an item renumbers what the others wait for.
                        ui.work[2].after = vec![0, 1];
                        ui.drop_instance(1);
                        assert_eq!(ui.work.len(), 2);
                        assert_eq!(ui.work[1].after, [0]);
                        ui.move_stage(1, false);
                        assert!(ui.work[1].after.is_empty());
                        assert_eq!(ui.val("model1", cx), "second-model");
                        ui.move_stage(1, true);
                        assert_eq!(ui.work[1].after, [0]);
                        ui.work[1].assignment.writes = Policy::Deny;
                        ui.release = true;
                        cx.notify();
                    });
                })
                .unwrap();
            settle(cx).await;
        }
        handle
            .update(cx, |_, window, cx| {
                entity.update(cx, |ui, cx| {
                    assert_eq!(ui.new_project, id);
                    assert_eq!(ui.run_mode, mode);
                    assert_eq!(ui.view.state.tasks.len(), index);
                    assert!(ui.command.is_none() && ui.review.is_none());
                    let prior = ui.val("description", cx);
                    assert!(
                        prior.contains(["Who is assigned?", "Mock answer", "Mock plan"][index])
                    );
                    let Field::Multi(field) = &ui.fields["description"] else {
                        panic!()
                    };
                    field.update(cx, |state, cx| {
                        state.set_value(format!("{prior}\nEdited {mode:?}"), window, cx)
                    });
                    cx.notify();
                })
            })
            .unwrap();
        if mode == RunMode::Task {
            reference(handle, entity, cx).await;
        }
        entity.update(cx, |ui, cx| {
            ui.submit_prompt(cx);
            cx.notify();
        });
        if mode == RunMode::Task {
            wait(entity, cx, |ui| ui.review.is_some()).await;
            entity.update(cx, |ui, cx| {
                assert_eq!(ui.view.state.tasks.len(), 2);
                assert!(ui.checks.iter().any(|c| c.name.starts_with("Plan #")
                    && c.reason.starts_with("1 of 2 assignments match")));
                let files = &ui.review.as_ref().unwrap().1.attachments;
                assert_eq!(files[0].name, "Pasted image.png");
                let reviewed = &ui.review.as_ref().unwrap().2;
                assert_eq!(reviewed.len(), 2);
                assert_eq!(reviewed[0].model, "simulation");
                assert_eq!(reviewed[1].model, "second-model");
                assert!(!ui.checks.is_empty());
                assert!(ui.checks.iter().all(|c| c.outcome == Outcome::Passed));
                assert!(
                    ui.review
                        .as_ref()
                        .unwrap()
                        .1
                        .description
                        .ends_with("Edited Task @wri @workers/writer.md")
                );
                for config in reviewed {
                    assert!(
                        config
                            .context
                            .contains("## Assignment / workers/writer.md\n# Writer")
                    );
                }
                ui.start_reviewed();
                cx.notify();
            });
            let awaiting = |ui: &Ui| match ui.page {
                Page::Task(id) => ui
                    .view
                    .state
                    .tasks
                    .get(&id)
                    .filter(|t| ui.view.state.awaiting_release(t))
                    .cloned(),
                _ => None,
            };
            wait(entity, cx, |ui| awaiting(ui).is_some()).await;
            assert_eq!(
                entity.read_with(cx, |ui, _| ui.count(Status::WaitingApproval)),
                1
            );
            activate_button(handle, entity, "release-approve".into(), cx).await;
            println!("Verified staged review and the release decision");
        }
        wait(entity,cx,|ui|matches!(ui.page,Page::Task(task) if ui.view.state.tasks.get(&task).is_some_and(|t|t.mode==mode && ui.view.state.matches(t,Status::Completed)))).await;
        wait(entity, cx, |ui| {
            let Page::Task(id) = ui.page else {
                return false;
            };
            ui.timeline_summary(&ui.view.state.tasks[&id])
                .is_some_and(|text| text.starts_with("Finished in"))
        })
        .await;
        if mode == RunMode::Task {
            entity.read_with(cx, |ui, _| {
                let Page::Task(id) = ui.page else { panic!() };
                let sources: Vec<_> = ui.view.state.tasks[&id]
                    .workers
                    .iter()
                    .map(|worker| {
                        ui.view.state.workers[worker]
                            .delegated
                            .as_ref()
                            .unwrap()
                            .source
                    })
                    .collect();
                assert_eq!(sources, [Author::Plan, Author::User]);
            });
        }
        if mode.read_only() {
            entity.update(cx, |ui, cx| {
                let Page::Task(id) = ui.page else { panic!() };
                let task = ui.view.state.tasks[&id].clone();
                ui.carry(&task);
                if mode == RunMode::Plan {
                    // The proposal fills in the form and starts nothing.
                    assert!(ui.error.is_none());
                    let job = &ui.work[0].assignment;
                    assert!(job.instructions.starts_with("Complete step 1"));
                    assert_eq!(ui.criteria[0].text, "Step 1 is complete");
                    assert_eq!(ui.criteria[0].owner, Some(0));
                }
                cx.notify();
            });
        }
    }
    println!("Verified edited Ask to Plan to reviewed Task via IPC");
    // Wait for the release event to land before showing a synthetic timeline.
    wait(entity, cx, |ui| {
        ui.view.state.idle() && ui.timeline.due(&ui.page, ui.view.state.revision).is_none()
    })
    .await;
    timeline::smoke(handle, entity, cx).await;
    // The test builds a fresh provider substitute beside the isolated test
    // executable. Never probe an automatically suggested Codex installation.
    let dir = std::env::current_exe()
        .unwrap()
        .canonicalize()
        .unwrap()
        .parent()
        .unwrap()
        .to_owned();
    assert_eq!(
        dir,
        std::path::PathBuf::from(std::env::var_os("MANDOOR_DATA_DIR").unwrap())
            .canonicalize()
            .unwrap()
    );
    let cli = dir.join(format!("codex{}", std::env::consts::EXE_SUFFIX));
    assert!(cli.is_file() && !cli.is_symlink());
    entity.update(cx, |ui, cx| {
        ui.go(Page::Settings);
        cx.notify();
    });
    wait(entity, cx, |ui| ui.fields.contains_key("codex-cli")).await;
    for provider in mandoor::providers::Provider::ALL {
        let id = provider.id();
        let path = dir.join(format!("{}{}", id, std::env::consts::EXE_SUFFIX));
        assert!(path.is_file() && !path.is_symlink());
        handle
            .update(cx, |_, w, cx| {
                entity.update(cx, |ui, cx| {
                    let mut fields = vec![
                        (format!("{id}-cli"), path.display().to_string()),
                        (format!("{id}-model"), "fixture-model".to_string()),
                    ];
                    if provider == mandoor::providers::Provider::Hermes {
                        fields.push(("hermes-provider".into(), "demo".into()));
                    }
                    for (key, value) in fields {
                        let Field::Line(input) = &ui.fields[&key] else {
                            panic!()
                        };
                        input.update(cx, |s, cx| s.set_value(value, w, cx));
                    }
                    cx.notify();
                });
            })
            .unwrap();
        settle(cx).await;
        assert_eq!(
            entity.read_with(cx, |ui, cx| ui.val(&format!("{id}-cli"), cx)),
            path.display().to_string()
        );
        if provider == mandoor::providers::Provider::Claude {
            std::fs::write(dir.join("mode"), "hang").unwrap();
            activate_button(handle, entity, format!("check-{id}"), cx).await;
            wait(entity, cx, |_| dir.join("waiting").is_file()).await;
            activate_button(handle, entity, format!("cancel-check-{id}"), cx).await;
            wait(entity, cx, |_| {
                std::fs::File::open(dir.join("checking")).is_ok_and(|file| file.try_lock().is_ok())
            })
            .await;
            assert!(entity.read_with(cx, |ui, _| !ui.view.provider_clis.contains_key(&provider)));
            std::fs::remove_file(dir.join("mode")).unwrap();
            println!("Cancelled a stalled setup check via keyboard and confirmed process exit");
        }
        activate_button(handle, entity, format!("check-{id}"), cx).await;
        wait(entity, cx, |ui| {
            ui.view
                .provider_clis
                .get(&provider)
                .is_some_and(|c| c.path == path && c.model.as_deref() == Some("fixture-model"))
        })
        .await;
        activate_button(handle, entity, format!("auth-{id}"), cx).await;
        wait(entity, cx, |ui| ui.provider_checks.confirmed(provider)).await;
        activate_button(handle, entity, format!("forget-{id}"), cx).await;
        wait(entity, cx, |ui| {
            !ui.view.provider_clis.contains_key(&provider)
        })
        .await;
    }
    println!("Verified both provider setup forms with isolated CLI fixtures");
    handle
        .update(cx, |_, w, cx| {
            entity.update(cx, |ui, cx| {
                let Field::Line(input) = &ui.fields["codex-cli"] else {
                    panic!()
                };
                input.update(cx, |s, cx| s.set_value(cli.display().to_string(), w, cx));
                cx.notify();
            });
        })
        .unwrap();
    for n in 1..=2 {
        let home = dir.join(format!("fake-home-{n}"));
        std::fs::create_dir(&home).unwrap();
        if n == 1 {
            std::fs::write(home.join("exhausted"), "").unwrap();
        }
        wait(entity, cx, |ui| ui.fields.contains_key("account-home")).await;
        handle
            .update(cx, |_, w, cx| {
                entity.update(cx, |ui, cx| {
                    for (key, value) in [
                        ("account-label", format!("Fixture {n}")),
                        ("account-home", home.display().to_string()),
                    ] {
                        let Field::Line(input) = &ui.fields[key] else {
                            panic!()
                        };
                        input.update(cx, |s, cx| s.set_value(value, w, cx));
                    }
                    ui.add_profile(cx);
                    cx.notify();
                })
            })
            .unwrap();
        wait(entity, cx, |ui| ui.view.codex_accounts.len() == n).await;
    }
    let accounts = entity.read_with(cx, |ui, _| ui.view.codex_accounts.clone());
    // Enabling a named profile does not require signing into the default.
    std::fs::write(cli.with_extension("default-signed-out"), "").unwrap();
    entity.update(cx, |ui, cx| {
        assert_eq!(std::path::Path::new(&ui.val("codex-cli", cx)), cli);
        ui.check_codex(Some(accounts[0].clone()), cx);
        cx.notify();
    });
    wait(entity, cx, |ui| ui.view.codex_cli.as_ref() == Some(&cli)).await;
    entity.update(cx, |ui, cx| {
        ui.check_profile(Some(accounts[1].clone()), cx);
        cx.notify();
    });
    wait(entity, cx, |ui| {
        ui.account_status.get(&Some(accounts[1].id())) == Some(&"Signed in")
    })
    .await;
    for (mode, adapter) in [(RunMode::Ask, "claude"), (RunMode::Plan, "hermes")] {
        entity.update(cx, |ui, cx| {
            ui.go(Page::New);
            ui.choose_mode(mode);
            ui.assignments_open = true;
            ui.prompt_seed = "Local preview only".into();
            cx.notify();
        });
        wait(entity, cx, |ui| ui.fields.contains_key("agent0")).await;
        handle
            .update(cx, |_, w, cx| {
                entity.update(cx, |ui, cx| {
                    let Field::Line(agent) = &ui.fields["agent0"] else {
                        panic!()
                    };
                    agent.update(cx, |s, cx| s.set_value(adapter, w, cx));
                    cx.notify();
                });
            })
            .unwrap();
        settle(cx).await;
        activate_button(handle, entity, "review".into(), cx).await;
        wait(entity, cx, |ui| ui.review.is_some()).await;
        entity.update(cx, |ui, _| {
            let (token, draft, assignments) = ui.review.as_ref().unwrap();
            assert_eq!(*token, LOCAL_PREVIEW);
            assert_eq!(draft.mode, mode);
            assert_eq!(assignments[0].adapter, adapter);
            assert_eq!(assignments[0].writes, Policy::Deny);
            assert!(!ui.review_ready());
            assert_eq!(ui.view.state.tasks.len(), 3);
        });
        activate_button(handle, entity, "back".into(), cx).await;
        wait(entity, cx, |ui| ui.review.is_none()).await;
    }
    println!("Verified local Claude and Hermes previews without dispatch");
    entity.update(cx, |ui, cx| {
        ui.go(Page::New);
        ui.choose_mode(RunMode::Ask);
        ui.assignments_open = true;
        ui.prompt_seed = "Check profile isolation".into();
        cx.notify();
    });
    wait(entity, cx, |ui| ui.fields.contains_key("model0")).await;
    handle
        .update(cx, |_, w, cx| {
            entity.update(cx, |ui, cx| {
                let Field::Line(agent) = &ui.fields["agent0"] else {
                    panic!()
                };
                agent.update(cx, |s, cx| s.set_value(CODEX, w, cx));
                let Field::Model(model) = &ui.fields["model0"] else {
                    panic!()
                };
                model.type_custom("fixture", w, cx);
                ui.select_account(accounts::Target::Work(0), Some(accounts[0].id()));
                ui.submit_prompt(cx);
                cx.notify();
            });
        })
        .unwrap();
    wait(entity, cx, Ui::review_ready).await;
    entity.update(cx, |ui, cx| {
        assert!(!cli.with_extension("runs").exists());
        assert_eq!(ui.view.state.tasks.len(), 3);
        assert_eq!(ui.review.as_ref().unwrap().2[0].adapter, CODEX);
        let login = ui.checks.iter().find(|c| c.name == SIGN_IN).unwrap();
        assert_eq!(login.outcome, Outcome::Passed);
        // Model access stays visibly unverified until the provider responds.
        assert!(ui.checks.iter().any(|c| c.outcome == Outcome::Unverified));
        ui.start_reviewed();
        cx.notify();
    });
    wait(entity, cx, |ui| {
        ui.view.state.workers.values().any(Worker::quota_blocked)
    })
    .await;
    entity.update(cx, |ui, cx| {
        let w = ui
            .view
            .state
            .workers
            .values()
            .find(|w| w.quota_blocked())
            .unwrap();
        assert_eq!(w.config.account, Some(accounts[0].id()));
        ui.send(Cmd::ReviewAccount {
            worker: w.id,
            account: Some(accounts[1].id()),
        });
        cx.notify();
    });
    wait(entity, cx, |ui| ui.switching.is_some() && ui.review_ready()).await;
    entity.update(cx, |ui, cx| {
        assert_eq!(
            ui.review.as_ref().unwrap().2[0].account,
            Some(accounts[1].id())
        );
        assert!(!accounts[1].home.join("sent").exists());
        ui.start_reviewed();
        cx.notify();
    });
    wait(entity, cx, |ui| {
        ui.view.state.tasks.len() == 4 && ui.view.state.idle()
    })
    .await;
    entity.read_with(cx, |ui, _| {
        let external = ui.view.state.workers.values().next_back().unwrap();
        assert_eq!(external.progress.message, "Final result");
        assert!(external.backend_session.is_some());
        assert_eq!(external.config.account, Some(accounts[1].id()));
        for account in &accounts {
            assert_eq!(std::fs::read(account.home.join("sent")).unwrap(), b"1");
        }
        assert_eq!(external.config.writes, Policy::Deny);
    });
    println!("Verified two CLI profiles, quota block and one reviewed switch in GPUI");
    let url = reqwest::Url::from_file_path(dir.join("rules"))
        .unwrap()
        .to_string();
    entity.update(cx, |ui, cx| {
        ui.go(Page::Settings);
        cx.notify();
    });
    wait(entity, cx, |ui| ui.fields.contains_key("repository")).await;
    handle
        .update(cx, |_, w, cx| {
            entity.update(cx, |ui, cx| {
                let Field::Line(input) = &ui.fields["repository"] else {
                    panic!()
                };
                input.update(cx, |s, cx| s.set_value(url.clone(), w, cx));
                ui.fetch_coordinator(cx);
                cx.notify();
            });
        })
        .unwrap();
    wait(entity, cx, |ui| ui.view.repository.as_ref() == Some(&url)).await;
    entity.read_with(cx, |ui, _| {
        let c = ui.view.coordinator.as_ref().unwrap();
        assert_eq!(c.name, "Fetched");
        assert!(
            c.root.starts_with(
                mandoor::checkout::directory(&ui.paths)
                    .canonicalize()
                    .unwrap()
            )
        );
        assert!(ui.view.codex_cli.is_some(), "Switching kept local settings");
    });
    println!("Verified fetching and selecting a Git coordinator in GPUI");
}
