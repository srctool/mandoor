//! Only for the isolated IPC test fixture in a debug build.
use super::*;
use mandoor::autonomy::Level;

/// Only the keyboard fixture uses these synthetic notices. No journal or
/// provider failure is needed to exercise the two real UI components.
#[cfg(target_os = "macos")]
pub(super) struct PreviewNotices;
#[cfg(target_os = "macos")]
impl Global for PreviewNotices {}

#[cfg(target_os = "macos")]
async fn notices(handle: AnyWindowHandle, cx: &mut AsyncApp) {
    let original = handle
        .update(cx, |_, w, cx| {
            timeline::smoke::activate_accessibility();
            cx.set_global(PreviewNotices);
            let original = w.viewport_size();
            w.resize(size(px(870.), px(560.)));
            original
        })
        .unwrap();
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        handle
            .update(cx, |_, w, cx| Theme::change(mode, Some(w), cx))
            .unwrap();
        smoke_pause(250, cx).await;
        handle
            .update(cx, |_, w, cx| {
                assert_eq!(cx.theme().mode, mode);
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let nodes = tree["nodes"].as_object().unwrap();
                for (role, text) in [
                    ("Alert", "Mandoor cannot save"),
                    ("Note", "Worker #317 did not receive updates sent to #156"),
                ] {
                    assert!(
                        nodes.values().any(|n| n["aria"]["role"] == role
                            && n["aria"]["label"]
                                .as_str()
                                .is_some_and(|s| s.contains(text))),
                        "Missing {role}"
                    );
                }
                println!(
                    "Confirmed both notices at {:?} in {mode:?}",
                    w.viewport_size()
                );
            })
            .unwrap();
    }
    handle
        .update(cx, |_, w, cx| {
            cx.remove_global::<PreviewNotices>();
            sync_system_theme(w, cx);
            w.resize(original);
            w.refresh();
        })
        .unwrap();
    smoke_pause(250, cx).await;
}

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

async fn capture_window(handle: AnyWindowHandle, cx: &mut AsyncApp, flag: &str, label: &str) {
    if std::env::var_os(flag).is_some() {
        handle
            .update(cx, |_, w, cx| {
                cx.activate(true);
                w.activate_window();
                w.refresh();
            })
            .unwrap();
        settle(cx).await;
        println!("{label} ready for window {}", std::process::id());
        for _ in 0..45 {
            handle.update(cx, |_, w, _| w.refresh()).unwrap();
            smoke_pause(120, cx).await;
        }
    }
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
    activate_button(handle, entity, "show-summary".into(), cx).await;
    entity.read_with(cx, |ui, _| {
        assert!(ui.summary_open);
        assert_eq!(first, inspect(ui, 0));
    });
    activate_button(handle, entity, "compare-commits".into(), cx).await;
    wait(entity, cx, |ui| {
        ui.diff.as_ref().is_some_and(|diff| diff.result.is_some())
    })
    .await;
    entity.read_with(cx, |ui, _| {
        let diff = ui
            .diff
            .as_ref()
            .unwrap()
            .result
            .as_ref()
            .unwrap()
            .as_ref()
            .unwrap();
        assert!(!diff.files.is_empty() && diff.files.keys().all(Option::is_some));
        assert!(diff.patch.as_ref().unwrap().contains("mandoor-simulation"));
        assert_eq!(first, inspect(ui, 0));
    });
    capture_window(handle, cx, "MANDOOR_SMOKE_SUMMARY_HOLD", "Session summary").await;
    activate_button(handle, entity, "compare-commits".into(), cx).await;
    activate_button(handle, entity, "show-summary".into(), cx).await;
    entity.read_with(cx, |ui, _| assert!(!ui.summary_open));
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
/// A busy computer may need more than one pause to mount the field.
async fn focused(handle: AnyWindowHandle, entity: &Entity<Ui>, field: &str, cx: &mut AsyncApp) {
    for _ in 0..40 {
        settle(cx).await;
        let found = handle.update(cx, |_, window, cx| {
            match entity.read(cx).fields.get(field) {
                Some(Field::Line(input)) => input.read(cx).focus_handle(cx).is_focused(window),
                _ => false,
            }
        });
        if found.unwrap() {
            return;
        }
    }
    panic!("The focus did not reach {field}");
}
async fn wait_hidden(handle: AnyWindowHandle, hidden: bool, cx: &mut AsyncApp) {
    for _ in 0..40 {
        settle(cx).await;
        if handle.update(cx, |_, w, _| w.is_visible()).unwrap() != hidden {
            return;
        }
    }
    panic!("The window did not change its visibility");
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
            "Timeout with window visible {visible:?} at {:?} mode {:?}, online {}, pending {}, fields {:?}, failed checks {:?}, statuses {:?}",
            ui.page,
            ui.run_mode,
            ui.connected,
            ui.pending,
            ui.fields.keys(),
            (ui.checks.iter())
                .filter(|c| c.outcome == Outcome::Failed)
                .map(|c| &c.reason)
                .collect::<Vec<_>>(),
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
    // This screen must not look up the last New Task project.
    entity.update(cx, |ui, _| ui.new_project = Id::MAX);
    pick_writer(handle, entity, cx).await;
    paste_picture(entity, cx).await;
    write(handle, entity, "steer-files", "workers/writer.md", cx).await;
    settle(cx).await;
    activate_button(handle, entity, "steer-suggest".into(), cx).await;
    settle(cx).await;
    activate_button(handle, entity, "steer-review".into(), cx).await;
    wait(entity, cx, |ui| ui.has_reviewed_update()).await;
    settle(cx).await;
    activate_button(handle, entity, "steer-send".into(), cx).await;
    wait(entity, cx, move |ui| received(ui, 0)).await;
    entity.read_with(cx, |ui, _| {
        let update = &ui.view.state.tasks[&task].updates[0];
        assert!(update.message.contains("@workers/writer.md"));
        assert_eq!(update.message.matches("Existing parser example").count(), 1);
        assert_eq!(update.attachments.len(), 1);
        assert_eq!(update.attachments[0].name, "Pasted image.png");
        assert!(ui.attachments.is_empty());
        let sent = &update.deliveries;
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
        assert!(updates[1].attachments.is_empty());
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
                output: None,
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
    settle(cx).await;
    capture_window(
        handle,
        cx,
        "MANDOOR_SMOKE_FINDINGS_HOLD",
        "Result that needs you",
    )
    .await;
    activate_button(handle, entity, "now-0".into(), cx).await;
    settle(cx).await;
    assert!(entity.read_with(cx, |ui, _| ui.page == Page::Task(task)));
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
    tokens(handle, entity, project, cx).await;
    assisted(handle, entity, project, cx).await;
    killed_after_approval(handle, entity, project, cx).await;
    let worker = compared(handle, entity, project, cx).await;
    kept_for_later(handle, entity, worker, cx).await;
    searched(handle, entity, worker, cx).await;
    runs_compared(handle, entity, worker, cx).await;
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
    {
        settle(cx).await;
        for event in mandoor::sounds::Event::ALL {
            activate_button(handle, entity, format!("sound-preview-{event:?}"), cx).await;
            cx.update(|cx| {
                let heard = cx.global_mut::<super::sounds::Ears>().heard.take();
                assert_eq!(heard, Some(event));
            });
        }
        for (op, expected) in [("quieter", 40), ("louder", 60)] {
            activate_button(handle, entity, format!("sounds-{op}"), cx).await;
            wait(entity, cx, move |ui| ui.view.sounds.volume == expected).await;
            settle(cx).await;
        }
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

/// Launch work that the project check always rejects. The editor is not part
/// of this step, so the runtime gets the review.
async fn break_check(
    entity: &Entity<Ui>,
    project: Id,
    autonomy: Option<Level>,
    cx: &mut AsyncApp,
) -> Id {
    let paths = entity.read_with(cx, |ui, _| ui.paths.clone());
    let started = cx.background_executor().spawn(async move {
        let send = |action| mandoor::runtime::send(&paths, &action).unwrap();
        let review = send(Cmd::Preview(Draft {
            project,
            description: "Break the check of the project".into(),
            work: vec![Work {
                scenario: Scenario::Edit,
                assignment: Assignment {
                    role: "demo".into(),
                    ..Default::default()
                },
                ..Default::default()
            }],
            attempt_limit: autonomy.map(|_| 8),
            autonomy,
            ..Default::default()
        }));
        let launched = send(Cmd::LaunchReviewed(review.review_id.unwrap()));
        launched.saved.unwrap()
    });
    started.await
}
/// Level 4 repeats failed work once and then asks.
async fn corrected(handle: AnyWindowHandle, entity: &Entity<Ui>, project: Id, cx: &mut AsyncApp) {
    let task = break_check(entity, project, Some(Level::Autonomous), cx).await;
    let held = move |ui: &Ui| {
        let state = &ui.view.state;
        let mut all = state.tasks.get(&task)?.workers.iter();
        all.find(|id| state.repeated_failure(&state.workers[id]).is_some())
            .copied()
    };
    wait(entity, cx, move |ui| held(ui).is_some()).await;
    let first = entity.read_with(cx, |ui, _| held(ui)).unwrap();
    assert_eq!(first, task * 100 + 2);
    entity.update(cx, |ui, cx| {
        ui.go(Page::Tasks(Some(Status::WaitingInput)));
        cx.notify();
    });
    settle(cx).await;
    activate_button(handle, entity, format!("failures-review-{task}"), cx).await;
    wait(entity, cx, move |ui| ui.page == Page::Task(task)).await;
    settle(cx).await;
    capture_window(
        handle,
        cx,
        "MANDOOR_SMOKE_FINDINGS_HOLD",
        "Repeated failure",
    )
    .await;
    activate_button(handle, entity, format!("resume-repeated-{first}"), cx).await;
    wait(entity, cx, move |ui| held(ui) == Some(first + 1)).await;
    settle(cx).await;
    activate_button(handle, entity, format!("cancel-repeated-{}", first + 1), cx).await;
    wait(entity, cx, move |ui| {
        ui.view.state.workers[&(first + 1)].status() == Status::Cancelled
    })
    .await;
    println!("Verified a repeated failure that waits for the keyboard");
}
/// The user asks whether the base already fails a check.
async fn compared(
    handle: AnyWindowHandle,
    entity: &Entity<Ui>,
    project: Id,
    cx: &mut AsyncApp,
) -> Id {
    use mandoor::base_check::Verdict;
    let old = entity.read_with(cx, |ui, _| ui.view.state.projects[&project].clone());
    let command = if cfg!(windows) {
        "if exist mandoor-simulation\\demo.md exit 1"
    } else {
        "test ! -e mandoor-simulation/demo.md"
    };
    entity.update(cx, |ui, cx| {
        ui.send(Cmd::Save(Project {
            check: Some(command.into()),
            autonomy: Some(Level::Autonomous),
            ..old.clone()
        }));
        cx.notify();
    });
    wait(entity, cx, move |ui| {
        ui.view.state.projects[&project].check.is_some()
    })
    .await;
    let task = break_check(entity, project, None, cx).await;
    let worker = task * 100;
    wait(entity, cx, move |ui| {
        let found = ui.view.state.workers.get(&worker);
        found.is_some_and(|w| w.failed_check.is_some())
    })
    .await;
    entity.update(cx, |ui, cx| {
        assert_eq!(
            ui.view.state.base_verdict(&ui.view.state.workers[&worker]),
            None
        );
        ui.go(Page::Task(task));
        cx.notify();
    });
    settle(cx).await;
    activate_button(handle, entity, format!("check-base-{worker}"), cx).await;
    wait(entity, cx, move |ui| {
        let state = &ui.view.state;
        state.base_verdict(&state.workers[&worker]) == Some(Verdict::OnlyCandidate)
    })
    .await;
    capture_window(handle, cx, "MANDOOR_SMOKE_FINDINGS_HOLD", "Base comparison").await;
    corrected(handle, entity, project, cx).await;
    entity.update(cx, |ui, cx| {
        let combined = ui.view.state.tasks[&task].combined.as_ref().unwrap();
        assert_eq!(combined.base_check.runs.len(), 1);
        ui.send(Cmd::Save(old));
        cx.notify();
    });
    wait(entity, cx, move |ui| {
        ui.view.state.projects[&project].check.is_none()
    })
    .await;
    println!("Verified a failed check against the base with the keyboard");
    worker
}

/// The ID of an attempt leads to its task and card.
async fn searched(handle: AnyWindowHandle, entity: &Entity<Ui>, worker: Id, cx: &mut AsyncApp) {
    entity.update(cx, |ui, cx| {
        ui.go(Page::Tasks(None));
        cx.notify();
    });
    settle(cx).await;
    let query = format!("#{worker}").leak();
    write(handle, entity, "task-search", query, cx).await;
    settle(cx).await;
    capture_window(handle, cx, "MANDOOR_SMOKE_FINDINGS_HOLD", "Task search").await;
    activate_button(handle, entity, format!("found-{worker}"), cx).await;
    entity.read_with(cx, |ui, _| {
        let task = ui.view.state.workers[&worker].task;
        assert!(ui.page == Page::Task(task) && ui.selected_worker == Some(worker));
    });
    println!("Verified a search for one attempt with the keyboard");
}

/// Two ended runs with different briefs show what differs and no differences.
async fn runs_compared(
    handle: AnyWindowHandle,
    entity: &Entity<Ui>,
    worker: Id,
    cx: &mut AsyncApp,
) {
    let (task, other) = entity.read_with(cx, |ui, _| {
        let state = &ui.view.state;
        let task = &state.tasks[&state.workers[&worker].task];
        (task.id, state.comparable(task).last().unwrap().id)
    });
    settle(cx).await;
    activate_button(handle, entity, "compare-runs".into(), cx).await;
    settle(cx).await;
    activate_button(handle, entity, format!("compare-with-{other}"), cx).await;
    wait(entity, cx, |ui| ui.runs.is_some()).await;
    settle(cx).await;
    capture_window(handle, cx, "MANDOOR_SMOKE_FINDINGS_HOLD", "Compared runs").await;
    entity.read_with(cx, |ui, _| {
        let runs = ui.runs.as_ref().unwrap();
        assert!(ui.page == Page::Compare(task) && (runs.left, runs.right) == (task, other));
        assert!(!runs.mismatches.is_empty());
        assert!(runs.measures.iter().all(|m| m.difference.is_none()));
        assert!((runs.evidence.iter()).all(|e| [task, other].contains(&e.task)));
    });
    activate_button(handle, entity, "compare-open".into(), cx).await;
    entity.read_with(cx, |ui, _| assert!(ui.page == Page::Task(other)));
    println!("Verified a comparison of two runs with the keyboard");

    // The first event of the older task, far from the end of its timeline.
    wait(entity, cx, move |ui| ui.timeline.first(task).is_none()).await;
    entity.update(cx, |ui, cx| {
        ui.go(Page::Task(task));
        cx.notify();
    });
    wait(entity, cx, move |ui| ui.timeline.first(task).is_some()).await;
    let event = entity.read_with(cx, |ui, _| ui.timeline.first(task).unwrap());
    entity.update(cx, |ui, cx| {
        ui.go(Page::Tasks(None));
        cx.notify();
    });
    settle(cx).await;
    write(
        handle,
        entity,
        "task-search",
        format!("#{event}").leak(),
        cx,
    )
    .await;
    settle(cx).await;
    activate_button(handle, entity, "find-event".into(), cx).await;
    wait(entity, cx, move |ui| {
        ui.page == Page::Task(task) && ui.timeline.opened(0)
    })
    .await;
    settle(cx).await;
    capture_window(handle, cx, "MANDOOR_SMOKE_FINDINGS_HOLD", "One event").await;
    handle
        .update(cx, |_, w, cx| {
            entity.read_with(cx, |ui, _| {
                assert!(
                    ui.task_scroll.offset().y < px(0.),
                    "The page did not scroll"
                );
                assert!(ui.timeline.focused(0, w), "The event has no focus");
            })
        })
        .unwrap();
    println!("Verified one event by its ID with the keyboard");

    entity.update(cx, |ui, cx| {
        ui.go(Page::Workers);
        cx.notify();
    });
    settle(cx).await;
    activate_button(handle, entity, "open-performance".into(), cx).await;
    let attempt = move |ui: &Ui| ui.performance.latest();
    wait(entity, cx, move |ui| attempt(ui).is_some()).await;
    settle(cx).await;
    capture_window(handle, cx, "MANDOOR_SMOKE_FINDINGS_HOLD", "Performance").await;
    let latest = entity.read_with(cx, |ui, _| attempt(ui).unwrap());
    activate_button(handle, entity, format!("measured-{latest}"), cx).await;
    entity.read_with(cx, |ui, _| assert_eq!(ui.selected_worker, Some(latest)));
    println!("Verified the worker performance page with the keyboard");

    // The offered note of the failed task stays a draft until it is saved.
    entity.update(cx, |ui, cx| {
        ui.go(Page::Task(task));
        cx.notify();
    });
    settle(cx).await;
    activate_button(handle, entity, "draft-note".into(), cx).await;
    wait(entity, cx, |ui| !ui.pending && ui.command.is_none()).await;
    settle(cx).await;
    capture_window(handle, cx, "MANDOOR_SMOKE_FINDINGS_HOLD", "Draft note").await;
    let notes = entity.read_with(cx, |ui, cx| {
        assert!(matches!(ui.page, Page::Memory(_)));
        assert!(ui.val("note", cx).contains("Ended before it was finished"));
        ui.memory.list.len()
    });
    activate_button(handle, entity, "save-note".into(), cx).await;
    wait(entity, cx, move |ui| ui.memory.list.len() == notes + 1).await;
    entity.read_with(cx, |ui, _| {
        let saved = ui.memory.list.iter().find(|n| n.entry.task == Some(task));
        assert!(saved.unwrap().entry.revision.is_some());
    });
    println!("Verified a drafted note with its commit and the keyboard");
}

/// A finding becomes one draft, however often the user asks for it.
async fn kept_for_later(
    handle: AnyWindowHandle,
    entity: &Entity<Ui>,
    worker: Id,
    cx: &mut AsyncApp,
) {
    let (project, tasks) = entity.update(cx, |ui, cx| {
        let w = &ui.view.state.workers[&worker];
        let found = (w.project, ui.view.state.tasks.len());
        ui.go(Page::Task(w.task));
        cx.notify();
        found
    });
    settle(cx).await;
    activate_button(handle, entity, format!("later-from-{worker}"), cx).await;
    write(handle, entity, "later", "The check prints no reason", cx).await;
    write(handle, entity, "later-check", "Read its output", cx).await;
    activate_button(handle, entity, "save-later".into(), cx).await;
    wait(entity, cx, |ui| !ui.pending).await;
    settle(cx).await;
    capture_window(handle, cx, "MANDOOR_SMOKE_FINDINGS_HOLD", "Follow-ups").await;
    activate_button(handle, entity, "later-draft-1".into(), cx).await;
    wait(entity, cx, |ui| {
        ui.page == Page::New && ui.versions.version.is_some()
    })
    .await;
    settle(cx).await;
    let version = entity.read_with(cx, |ui, cx| {
        let draft = ui.task_draft(cx).unwrap();
        assert!(draft.description.starts_with("The check prints no reason"));
        assert!(
            draft
                .description
                .contains(&format!("worker #{worker}, commit "))
        );
        assert_eq!(draft.criteria[0].check, "Read its output");
        ui.versions.version
    });
    // The editor now holds work, so the same draft is offered, not loaded.
    entity.update(cx, |ui, cx| {
        ui.open_follow_ups(project, None);
        cx.notify();
    });
    wait(entity, cx, |ui| !ui.pending).await;
    settle(cx).await;
    activate_button(handle, entity, "later-draft-1".into(), cx).await;
    wait(entity, cx, |ui| ui.page == Page::New).await;
    entity.read_with(cx, |ui, _| {
        let notice = ui.notice.clone().unwrap();
        assert!(
            notice.contains(&format!("draft #{}", version.unwrap())),
            "{notice}"
        );
        assert_eq!(ui.view.state.drafts.len(), 1);
        assert_eq!(ui.view.state.tasks.len(), tasks, "Nothing started");
    });
    println!("Verified a follow-up and its one draft with the keyboard");
}

/// The second worker starts only after the user raises the shared budget.
async fn tokens(handle: AnyWindowHandle, entity: &Entity<Ui>, project: Id, cx: &mut AsyncApp) {
    let assignment = Assignment {
        role: "demo".into(),
        ..Default::default()
    };
    let description = "Count what every order needs";
    let need = entity.read_with(cx, |ui, _| {
        let coordinator = ui.view.coordinator.as_ref().unwrap();
        let config = ui.view.state.projects[&project].resolve(coordinator, &assignment);
        let bytes = config.unwrap().context.len() + description.len();
        mandoor::budget::need(MOCK, bytes).unwrap()
    });
    let budget = need * 3 / 2;
    entity.update(cx, |ui, cx| {
        let work = Work {
            scenario: Scenario::Pause,
            assignment,
            ..Default::default()
        };
        ui.send(Cmd::Launch(Draft {
            project,
            description: description.into(),
            work: vec![work.clone(), work],
            token_budget: Some(budget),
            ..Default::default()
        }));
        cx.notify();
    });
    let find = move |ui: &Ui| {
        let task = ui.view.state.tasks.values().last().unwrap();
        (task.description == description).then(|| (task.id, task.workers.clone()))
    };
    wait(entity, cx, move |ui| {
        find(ui).is_some_and(|(_, w)| ui.view.state.workers[&w[0]].status() == Status::Running)
    })
    .await;
    let (task, workers) = entity.read_with(cx, |ui, _| find(ui)).unwrap();
    let (first, second) = (workers[0], workers[1]);
    entity.update(cx, |ui, cx| {
        let state = &ui.view.state;
        assert_eq!(state.workers[&second].status(), Status::Queued);
        assert_eq!(state.awaiting_tokens(&state.tasks[&task]), None);
        let session = state.workers[&first].session;
        ui.go(Page::Task(task));
        ui.send(Cmd::CancelWorker {
            worker: first,
            session,
        });
        cx.notify();
    });
    // The stopped worker never reported, so its tokens stay reserved.
    wait(entity, cx, move |ui| {
        let state = &ui.view.state;
        state.awaiting_tokens(&state.tasks[&task]) == Some(need * 2)
    })
    .await;
    settle(cx).await;
    activate_button(handle, entity, format!("raise-tokens-{task}"), cx).await;
    wait(entity, cx, move |ui| {
        ui.view.state.workers[&second].status() == Status::Running
    })
    .await;
    entity.update(cx, |ui, cx| {
        assert_eq!(ui.view.state.tasks[&task].token_budget, Some(need * 2));
        ui.send(Cmd::Cancel(task));
        cx.notify();
    });
    wait(entity, cx, move |ui| {
        ui.view.state.workers[&second].status() == Status::Cancelled
    })
    .await;
    println!("Verified a raised token budget with the keyboard");
}

/// The kill panel names what the user already allowed.
async fn killed_after_approval(
    handle: AnyWindowHandle,
    entity: &Entity<Ui>,
    project: Id,
    cx: &mut AsyncApp,
) {
    let description = "Publish a note and keep going";
    entity.update(cx, |ui, cx| {
        let work = [Scenario::Approval, Scenario::Pause].map(|scenario| Work {
            scenario,
            assignment: Assignment {
                role: "demo".into(),
                ..Default::default()
            },
            ..Default::default()
        });
        ui.send(Cmd::Launch(Draft {
            project,
            description: description.into(),
            work: work.into(),
            ..Default::default()
        }));
        cx.notify();
    });
    let find = move |ui: &Ui| {
        let task = ui.view.state.tasks.values().last().unwrap();
        let w = &ui.view.state.workers[&task.workers[0]];
        let request = w.progress.request.as_ref()?.id;
        (task.description == description).then_some((task.id, w.id, request))
    };
    wait(entity, cx, move |ui| find(ui).is_some()).await;
    let (task, worker, request) = entity.read_with(cx, |ui, _| find(ui)).unwrap();
    entity.update(cx, |ui, cx| {
        ui.go(Page::Task(task));
        cx.notify();
    });
    settle(cx).await;
    capture_window(
        handle,
        cx,
        "MANDOOR_SMOKE_FINDINGS_HOLD",
        "Approval statements",
    )
    .await;
    activate_button(handle, entity, format!("approve{request}"), cx).await;
    wait(entity, cx, move |ui| {
        let approved = ui.timeline.approved(task);
        approved.is_some_and(|found| found.len() == 1 && found[0].0 == worker)
    })
    .await;
    settle(cx).await;
    activate_button(handle, entity, "which-action".into(), cx).await;
    settle(cx).await;
    assert!(entity.read_with(cx, |ui, _| ui.intents == Some(task)));
    capture_window(
        handle,
        cx,
        "MANDOOR_SMOKE_FINDINGS_HOLD",
        "Actions by intent",
    )
    .await;
    activate_button(handle, entity, "which-action".into(), cx).await;
    settle(cx).await;
    activate_button(handle, entity, format!("kill-task-{task}"), cx).await;
    settle(cx).await;
    capture_window(
        handle,
        cx,
        "MANDOOR_SMOKE_FINDINGS_HOLD",
        "Kill after approval",
    )
    .await;
    activate_button(handle, entity, "kill-now".into(), cx).await;
    wait(entity, cx, move |ui| {
        ui.view.state.workers[&(worker + 1)].kill_label() == Some("Killed")
    })
    .await;
    println!("Verified a kill that names an approved action with the keyboard");
}

/// An assisted task starts nothing until the user approves the item.
async fn assisted(handle: AnyWindowHandle, entity: &Entity<Ui>, project: Id, cx: &mut AsyncApp) {
    let description = "Ask before each start";
    entity.update(cx, |ui, cx| {
        ui.send(Cmd::Launch(Draft {
            project,
            description: description.into(),
            work: vec![Work {
                assignment: Assignment {
                    role: "demo".into(),
                    ..Default::default()
                },
                ..Default::default()
            }],
            autonomy: Some(Level::Assisted),
            ..Default::default()
        }));
        cx.notify();
    });
    let find = move |ui: &Ui| {
        let task = ui.view.state.tasks.values().last().unwrap();
        let asks = ui.view.state.waiting_starts(task).next().map(|w| w.id);
        (task.description == description).then_some((task.id, asks?))
    };
    wait(entity, cx, move |ui| find(ui).is_some()).await;
    let (task, worker) = entity.read_with(cx, |ui, _| find(ui)).unwrap();
    entity.update(cx, |ui, cx| {
        ui.go(Page::Tasks(Some(Status::WaitingApproval)));
        cx.notify();
    });
    settle(cx).await;
    activate_button(handle, entity, format!("starts-review-{task}"), cx).await;
    wait(entity, cx, move |ui| ui.page == Page::Task(task)).await;
    settle(cx).await;
    capture_window(handle, cx, "MANDOOR_SMOKE_FINDINGS_HOLD", "Assisted start").await;
    activate_button(handle, entity, format!("approve-start-{worker}"), cx).await;
    wait(entity, cx, move |ui| ui.view.state.workers[&worker].done()).await;
    println!("Verified an approved start of an assisted task with the keyboard");
}

// Exercise the same keyboard menu for a new task, update and follow-up.
async fn pick_writer(handle: AnyWindowHandle, entity: &Entity<Ui>, cx: &mut AsyncApp) {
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
}

async fn reference(handle: AnyWindowHandle, entity: &Entity<Ui>, cx: &mut AsyncApp) {
    pick_writer(handle, entity, cx).await;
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
    paste_picture(entity, cx).await;
}

async fn paste_picture(entity: &Entity<Ui>, cx: &mut AsyncApp) {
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
/// Invalid assignments and machine-local setup must return to the
/// original inputs. Neither visiting settings nor a recheck may dispatch.
async fn repair_assignment(handle: AnyWindowHandle, entity: &Entity<Ui>, cx: &mut AsyncApp) {
    entity.update(cx, |ui, cx| {
        ui.go(Page::New);
        ui.assignments_open = true;
        cx.notify();
    });
    settle(cx).await;
    write(
        handle,
        entity,
        "description",
        "Repair the second assignment",
        cx,
    )
    .await;
    entity.update(cx, |ui, cx| {
        ui.add_instance(0);
        cx.notify();
    });
    settle(cx).await;
    write(handle, entity, "agent1", "missing-agent", cx).await;
    write(handle, entity, "extra1", "Keep this worker instruction", cx).await;
    activate_button(handle, entity, "toggle-assignments".into(), cx).await;
    settle(cx).await;
    activate_button(handle, entity, "review".into(), cx).await;
    refusal(entity, "Missing agent missing-agent", cx).await;
    settle(cx).await;
    // A covered window gets no frames. The focus must still arrive.
    cx.update(|cx| cx.hide());
    wait_hidden(handle, true, cx).await;
    activate_button(handle, entity, "fix-agent1-1".into(), cx).await;
    focused(handle, entity, "agent1", cx).await;
    cx.update(|cx| cx.activate(true));
    wait_hidden(handle, false, cx).await;
    assert!(entity.read_with(cx, |ui, _| ui.assignments_open));
    write(handle, entity, "agent1", "codex", cx).await;
    activate_button(handle, entity, "recheck-editor".into(), cx).await;
    refusal(entity, "read-only", cx).await;
    settle(cx).await;
    let original = entity.read_with(cx, |ui, cx| ui.task_draft(cx).unwrap());
    activate_button(handle, entity, "fix-codex".into(), cx).await;
    settle(cx).await;
    entity.read_with(cx, |ui, _| {
        assert!(ui.page == Page::Settings && ui.fields.contains_key("codex-cli"));
        assert!(!ui.probing && ui.view.state.tasks.is_empty());
    });
    activate_button(handle, entity, "resume-draft".into(), cx).await;
    settle(cx).await;
    entity.read_with(cx, |ui, cx| {
        assert_eq!(ui.task_draft(cx).unwrap(), original);
        assert!(ui.review.is_none() && ui.view.state.tasks.is_empty());
    });
    write(handle, entity, "agent1", "mock", cx).await;
    write(handle, entity, "resources1", "test-db, test-db", cx).await;
    activate_button(handle, entity, "review".into(), cx).await;
    refusal(entity, "Duplicate resource", cx).await;
    settle(cx).await;
    activate_button(handle, entity, "fix-resources1-1".into(), cx).await;
    focused(handle, entity, "resources1", cx).await;
    write(handle, entity, "resources1", "test-db", cx).await;
    for (key, level) in [("assisted", Some(Level::Assisted)), ("project", None)] {
        activate_button(handle, entity, format!("autonomy-{key}"), cx).await;
        entity.read_with(cx, |ui, cx| {
            assert_eq!(ui.task_draft(cx).unwrap().autonomy, level);
        });
    }
    // Item 1 writes no file, so nobody can create this input.
    entity.update(cx, |ui, cx| {
        ui.work[1].after = vec![0];
        cx.notify();
    });
    settle(cx).await;
    write(handle, entity, "planned1", "docs/api.yaml", cx).await;
    activate_button(handle, entity, "recheck-editor".into(), cx).await;
    refusal(entity, "Item 2 needs docs/api.yaml", cx).await;
    settle(cx).await;
    activate_button(handle, entity, "fix-planned1-1".into(), cx).await;
    focused(handle, entity, "planned1", cx).await;
    capture_window(handle, cx, "MANDOOR_SMOKE_ROLE_HOLD", "Planned input").await;
    write(handle, entity, "planned1", "", cx).await;
    entity.update(cx, |ui, cx| {
        ui.work[1].after.clear();
        cx.notify();
    });
    settle(cx).await;
    println!("Verified a planned input without a source and its field");
    activate_button(handle, entity, "recheck-editor".into(), cx).await;
    wait(entity, cx, |ui| ui.review.is_some()).await;
    entity.read_with(cx, |ui, _| {
        assert!(ui.view.state.tasks.is_empty());
        let after = &ui.review.as_ref().unwrap().1;
        assert_eq!(
            after.work[1].assignment.instructions,
            original.work[1].assignment.instructions
        );
        assert_eq!(after.work[1].assignment.exclusive, ["test-db"]);
    });
    activate_button(handle, entity, "back".into(), cx).await;
    wait(entity, cx, |ui| ui.command.is_none() && !ui.pending).await;
    println!(
        "Repaired a second worker, visited Codex settings and rechecked resources without dispatch."
    );
}

/// A required question and a result without a check both hold the start.
async fn agree(handle: AnyWindowHandle, entity: &Entity<Ui>, cx: &mut AsyncApp) {
    repair_assignment(handle, entity, cx).await;
    entity.update(cx, |ui, cx| {
        ui.go(Page::New);
        cx.notify();
    });
    wait(entity, cx, |ui| ui.command.is_none() && !ui.pending).await;
    // The user has already changed the draft by the time an earlier
    // report arrives, including its required question and failed check.
    entity.update(cx, |ui, cx| {
        let mut old = ui.task_draft(cx).unwrap();
        old.description = "Old brief\nPrevious question?".into();
        old.required = vec!["Previous question?".into()];
        ui.send(Cmd::Preview(old));
        cx.notify();
    });
    wait(entity, cx, |ui| ui.command.is_none() && !ui.pending).await;
    entity.read_with(cx, |ui, _| {
        assert!(ui.questions.is_empty() && ui.checks.is_empty());
        assert!(ui.review.is_none() && ui.view.state.tasks.is_empty());
    });
    println!("Discarded a late review with a required question.");
    let brief = "Export the orders\nAll orders or only this page?";
    write(handle, entity, "description", brief, cx).await;
    settle(cx).await;
    activate_button(handle, entity, "review".into(), cx).await;
    wait(entity, cx, |ui| ui.review.is_some()).await;
    settle(cx).await;
    activate_button(handle, entity, "require-0".into(), cx).await;
    refusal(entity, "All orders or only this page?", cx).await;
    settle(cx).await;
    activate_button(handle, entity, "fix-question".into(), cx).await;
    focused(handle, entity, "ask-0", cx).await;
    write(handle, entity, "ask-0", "All orders", cx).await;
    settle(cx).await;
    entity.update(cx, |ui, cx| {
        let original = ui.questions.clone();
        let mut extra = original[0].clone();
        extra.text = "Which currency?".into();
        ui.set_questions(vec![extra, original[0].clone()]);
        assert!(ui.val("ask-0", cx).is_empty());
        assert_eq!(ui.val("ask-1", cx), "All orders");
        ui.set_questions(original);
        assert_eq!(ui.val("ask-0", cx), "All orders");
        cx.notify();
    });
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
    let (before, offset) = entity.read_with(cx, |ui, cx| {
        (ui.task_draft(cx).unwrap(), ui.editor_scroll.offset())
    });
    activate_button(handle, entity, "fix-project".into(), cx).await;
    settle(cx).await;
    assert!(entity.read_with(cx, |ui, _| ui.suspended.is_some()));
    write(handle, entity, "name", "Discarded edit", cx).await;
    activate_button(handle, entity, "go-Projects".into(), cx).await;
    settle(cx).await;
    entity.read_with(cx, |ui, cx| {
        assert_eq!(ui.task_draft(cx).unwrap(), before);
        assert_eq!(ui.editor_scroll.offset(), offset);
        assert!(ui.review.is_none() && ui.suspended.is_none());
        assert!(ui.view.state.tasks.is_empty());
    });
    activate_button(handle, entity, "review".into(), cx).await;
    refusal(entity, "Criterion 1 has no check", cx).await;
    settle(cx).await;
    activate_button(handle, entity, "fix-project".into(), cx).await;
    settle(cx).await;
    write(
        handle,
        entity,
        "context",
        "Scoped context with updated requirements",
        cx,
    )
    .await;
    activate_button(handle, entity, "save".into(), cx).await;
    wait(entity, cx, |ui| {
        ui.page == Page::New && ui.suspended.is_none()
    })
    .await;
    settle(cx).await;
    entity.read_with(cx, |ui, cx| {
        assert_eq!(
            ui.view.state.projects[&before.project].context,
            "Scoped context with updated requirements"
        );
        assert_eq!(ui.task_draft(cx).unwrap(), before);
        assert_eq!(ui.editor_scroll.offset(), offset);
        assert!(ui.review.is_none() && ui.view.state.tasks.is_empty());
    });
    println!("Saved project settings and restored the draft and scroll position.");
    activate_button(handle, entity, "review".into(), cx).await;
    refusal(entity, "Criterion 1 has no check", cx).await;
    settle(cx).await;
    activate_button(handle, entity, "fix-result".into(), cx).await;
    focused(handle, entity, "criterion-check", cx).await;
    println!("Returned to the same draft, focused the required question and missing check.");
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
    activate_button(handle, entity, "back".into(), cx).await;
    settle(cx).await;
    entity.update(cx, |ui, cx| {
        ui.add_instance(0);
        ui.add_instance(0);
        ui.work[1].after = vec![0];
        ui.work[2].after = vec![1];
        ui.assignments_open = true;
        cx.notify();
    });
    settle(cx).await;
    write(
        handle,
        entity,
        "extra0",
        "Document how to use cursor pagination.",
        cx,
    )
    .await;
    activate_button(handle, entity, "criterion-edit-0".into(), cx).await;
    settle(cx).await;
    write(handle, entity, "criterion-output", "pagination", cx).await;
    write(handle, entity, "attempt-limit", "2", cx).await;
    settle(cx).await;
    for key in ["criterion-save", "reviewer-0-1", "consumer-0-2", "review"] {
        activate_button(handle, entity, key.into(), cx).await;
        settle(cx).await;
    }
    wait(entity, cx, |ui| ui.review.is_some()).await;
    entity.read_with(cx, |ui, _| {
        let (_, draft, configs) = ui.review.as_ref().unwrap();
        let output = draft.criteria[0].output.as_ref().unwrap();
        assert_eq!(draft.attempt_limit, Some(2));
        assert_eq!(output.id, "pagination");
        assert_eq!(output.consumers, [2]);
        let differences = ui.comparison.changes.join(" ");
        assert!(
            differences.contains("attempt limit")
                && differences.contains("Item 2 added")
                && differences.contains("Item 1 · context"),
            "{differences}"
        );
        assert!(configs[2].context.contains("Required input · pagination"));
        assert!(!configs[1].context.contains("Required input · pagination"));
        assert!(ui.view.state.tasks.is_empty());
    });
    println!("Verified a checked output and its recipient before launch");
    activate_button(handle, entity, "back".into(), cx).await;
    settle(cx).await;
    entity.update(cx, |ui, cx| {
        ui.assignments_open = true;
        cx.notify();
    });
    settle(cx).await;
    write(handle, entity, "resources2", "emulator-1, test-db", cx).await;
    settle(cx).await;
    activate_button(handle, entity, "save-draft".into(), cx).await;
    wait(entity, cx, |ui| ui.versions.version.is_some()).await;
    let original = entity.read_with(cx, |ui, cx| ui.task_draft(cx).unwrap());
    assert_eq!(
        original.work[2].assignment.exclusive,
        ["emulator-1", "test-db"]
    );
    let version = original.saved_version.unwrap();
    entity.update(cx, |ui, cx| {
        ui.go(Page::New);
        cx.notify();
    });
    settle(cx).await;
    activate_button(handle, entity, "saved-drafts".into(), cx).await;
    settle(cx).await;
    for _ in 0..2 {
        activate_button(handle, entity, format!("open-draft-{version}"), cx).await;
        settle(cx).await;
    }
    wait(entity, cx, |ui| ui.versions.version == Some(version)).await;
    entity.read_with(cx, |ui, cx| {
        assert_eq!(ui.task_draft(cx).unwrap(), original);
        assert!(ui.review.is_none());
        assert!(ui.view.state.tasks.is_empty());
    });
    activate_button(handle, entity, "review".into(), cx).await;
    wait(entity, cx, |ui| ui.review.is_some()).await;
    println!(
        "Reopened the exact saved version with resources and checked inputs. Fresh review required."
    );
    settle(cx).await;
    capture_window(handle, cx, "MANDOOR_SMOKE_REVIEW_HOLD", "Task review").await;
    activate_button(handle, entity, "context-sources-0".into(), cx).await;
    settle(cx).await;
    entity.read_with(cx, |ui, _| {
        assert!(ui.comparison.expanded.contains(&0));
        let trace = ui
            .checks
            .iter()
            .filter_map(|c| c.context.as_ref())
            .find(|trace| trace.item == 0)
            .unwrap();
        assert!(
            trace
                .sources
                .iter()
                .any(|s| s.label == "Project / notes.md")
        );
        assert_eq!(
            trace.sources.iter().map(|s| s.bytes).sum::<usize>(),
            ui.review.as_ref().unwrap().2[0].context.len()
        );
    });
    println!("Verified context sources and exact byte totals for the first recipient.");
    let prior = entity.read_with(cx, |ui, _| ui.review.as_ref().unwrap().0);
    activate_button(handle, entity, "check-again".into(), cx).await;
    wait(entity, cx, |ui| {
        ui.review.as_ref().is_some_and(|r| r.0 != prior)
    })
    .await;
    settle(cx).await;
    write(handle, entity, "review-filter", "emulator-1", cx).await;
    settle(cx).await;
    entity.read_with(cx, |ui, cx| {
        let (_, draft, _) = ui.review.as_ref().unwrap();
        assert_eq!(ui.filtered_items(draft, cx), [2]);
        assert!(
            ui.comparison.changes[0].starts_with("No changes"),
            "{:?}",
            ui.comparison.changes
        );
        assert_eq!(*draft, original);
    });
    activate_button(handle, entity, "review-show-all".into(), cx).await;
    settle(cx).await;
    entity.read_with(cx, |ui, cx| {
        let (_, draft, _) = ui.review.as_ref().unwrap();
        assert_eq!(ui.filtered_items(draft, cx), [0, 1, 2]);
        assert_eq!(*draft, original);
    });
    activate_button(handle, entity, "back".into(), cx).await;
    settle(cx).await;
    entity.update(cx, |ui, cx| {
        ui.work[0].scenario = Scenario::Edit;
        ui.work[1].scenario = Scenario::Edit;
        ui.work[1].after.clear();
        ui.pickers.remove(&choices::Field::Waits(1));
        cx.notify();
    });
    settle(cx).await;
    activate_button(handle, entity, "order-0-1".into(), cx).await;
    settle(cx).await;
    entity.read_with(cx, |ui, cx| {
        let d = ui.task_draft(cx).unwrap();
        assert_eq!(d.work[1].after, [0]);
        assert!(d.shared_writes().is_empty());
        assert!(ui.review.is_none() && ui.view.state.tasks.is_empty());
    });
    println!("Verified assignment filtering and a reviewed write order without dispatch.");
    entity.update(cx, |ui, cx| {
        let result = &mut ui.criteria[0];
        result.verifier = Some(2);
        result.output = None;
        // A saved version would need a new save before each review.
        ui.versions = Default::default();
        // This project has no Git repository, so nothing edits in the review.
        for item in &mut ui.work[..2] {
            item.scenario = Scenario::Complete;
        }
        cx.notify();
    });
    write(handle, entity, "extra1", "Add an example.", cx).await;
    write(handle, entity, "scope0", "src/export", cx).await;
    write(handle, entity, "scope1", "src/export, docs", cx).await;
    settle(cx).await;
    entity.read_with(cx, |ui, cx| {
        let draft = ui.task_draft(cx).unwrap();
        let both = mandoor::team::Smaller::Combine(0, 1);
        assert_eq!(draft.smaller().first(), Some(&both), "{:#?}", draft.work);
    });
    activate_button(handle, entity, "team-keep".into(), cx).await;
    settle(cx).await;
    entity.update(cx, |ui, cx| {
        let draft = ui.task_draft(cx).unwrap();
        assert_eq!(draft.work.len(), 3, "Keeping the team changes nothing");
        assert!(ui.smaller_team(&draft, cx).is_none());
        ui.comparison.kept = None;
        cx.notify();
    });
    settle(cx).await;
    activate_button(handle, entity, "review".into(), cx).await;
    wait(entity, cx, |ui| ui.review.is_some()).await;
    settle(cx).await;
    activate_button(handle, entity, "team-combine-0-1".into(), cx).await;
    wait(entity, cx, |ui| {
        ui.review
            .as_ref()
            .is_some_and(|(_, d, _)| d.work.len() == 2)
    })
    .await;
    entity.read_with(cx, |ui, _| {
        let (_, draft, _) = ui.review.as_ref().unwrap();
        let text = &draft.work[0].assignment.instructions;
        assert!(text.starts_with("Document how") && text.ends_with("Add an example."));
        assert_eq!(draft.work[1].after, [0]);
        assert_eq!(draft.criteria[0].verifier, Some(1));
        assert!(ui.needed_for(draft, 0).unwrap().contains("owns"));
        assert!(ui.needed_for(draft, 1).unwrap().contains("checks"));
        assert!(ui.view.state.tasks.is_empty());
    });
    println!("Verified a smaller team with the keyboard, without dispatch.");
    let before = entity.read_with(cx, |ui, cx| ui.val("description", cx));
    let brief = format!("{before}\nPagination: all pages");
    for everyone in [false, true] {
        activate_button(handle, entity, "back".into(), cx).await;
        entity.update(cx, |ui, cx| {
            ui.assignments_open = true;
            cx.notify();
        });
        settle(cx).await;
        handle
            .update(cx, |_, w, cx| {
                let prompt = entity.read(cx).prompt_state().unwrap();
                prompt.update(cx, |state, cx| state.set_value(brief.clone(), w, cx));
            })
            .unwrap();
        write(handle, entity, "extra0", "Pagination: current page", cx).await;
        write(handle, entity, "token-budget", "100000", cx).await;
        settle(cx).await;
        activate_button(handle, entity, "review".into(), cx).await;
        wait(entity, cx, |ui| ui.review.is_some()).await;
        settle(cx).await;
        let asked = entity.read_with(cx, |ui, _| {
            let mut open = ui.questions.iter().filter(|q| q.answer.is_none());
            open.position(|q| q.text.contains("Pagination")).unwrap()
        });
        let choice = if everyone { "0" } else { "exception" };
        let id = format!("decide-{asked}-{choice}");
        activate_button(handle, entity, id, cx).await;
        wait(entity, cx, |ui| {
            ui.review
                .as_ref()
                .is_some_and(|(_, d, _)| d.description.contains("Answer: all pages"))
        })
        .await;
        entity.read_with(cx, |ui, _| {
            let (_, draft, _) = ui.review.as_ref().unwrap();
            let text = &draft.work[0].assignment.instructions;
            if everyone {
                assert_eq!(text, "Pagination: all pages");
            } else {
                assert_eq!(text, "Pagination: current page");
                assert!(draft.description.contains("except current page for 1 · "));
            }
            assert_eq!(draft.token_budget, Some(100_000));
            let budget = ui.checks.iter().find(|c| c.name == "Token budget");
            assert_eq!(budget.unwrap().outcome, Outcome::Passed);
            let said = |c: &&Check| c.name == "Instructions";
            assert!(ui.checks.iter().find(said).is_none());
            assert!(ui.view.state.tasks.is_empty());
        });
        settle(cx).await;
    }
    println!("Verified a decision for everyone and an exception with the keyboard.");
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
    // A second version, then the first one again from its history.
    let rules = move |ui: &Ui| saved(ui).map(|role| role.settings.instructions);
    edit(cx);
    settle(cx).await;
    activate_button(handle, entity, "edit-local:pages".into(), cx).await;
    write(handle, entity, "role-context", "Test the empty page", cx).await;
    settle(cx).await;
    activate_button(handle, entity, "apply".into(), cx).await;
    settle(cx).await;
    activate_button(handle, entity, "save".into(), cx).await;
    wait(entity, cx, move |ui| {
        rules(ui).as_deref() == Some("Test the empty page")
    })
    .await;
    edit(cx);
    settle(cx).await;
    activate_button(handle, entity, "edit-local:pages".into(), cx).await;
    settle(cx).await;
    activate_button(handle, entity, "role-history".into(), cx).await;
    wait(entity, cx, |ui| ui.revisions.ids().len() == 2).await;
    let first = entity.read_with(cx, |ui, _| ui.revisions.ids()[1]);
    settle(cx).await;
    activate_button(handle, entity, format!("compare-role-{first}"), cx).await;
    settle(cx).await;
    activate_button(handle, entity, format!("inherited-{first}"), cx).await;
    settle(cx).await;
    capture_window(handle, cx, "MANDOOR_SMOKE_ROLE_HOLD", "Role versions").await;
    activate_button(handle, entity, format!("restore-role-{first}"), cx).await;
    settle(cx).await;
    // Nothing is saved until the user applies and saves it.
    entity.read_with(cx, |ui, cx| {
        assert_eq!(ui.val("role-context", cx), "");
        assert_eq!(rules(ui).as_deref(), Some("Test the empty page"));
    });
    activate_button(handle, entity, "apply".into(), cx).await;
    settle(cx).await;
    activate_button(handle, entity, "save".into(), cx).await;
    wait(entity, cx, move |ui| rules(ui).as_deref() == Some("")).await;
    println!("Verified an earlier role version with the keyboard");
    edit(cx);
    settle(cx).await;
    activate_button(handle, entity, "autonomy-limit-assisted".into(), cx).await;
    settle(cx).await;
    capture_window(handle, cx, "MANDOOR_SMOKE_ROLE_HOLD", "Autonomy limit").await;
    entity.read_with(cx, |ui, _| {
        assert_eq!(ui.edit.autonomy, Some(Level::Assisted));
    });
    activate_button(handle, entity, "autonomy-limit-unset".into(), cx).await;
    activate_button(handle, entity, "reset-local:pages".into(), cx).await;
    settle(cx).await;
    activate_button(handle, entity, "remove-role".into(), cx).await;
    entity.update(cx, |ui, _| ui.edit.platforms.clear());
    settle(cx).await;
    activate_button(handle, entity, "save".into(), cx).await;
    wait(entity, cx, move |ui| saved(ui).is_none()).await;
    println!("Verified a suggested worker specialization with the keyboard");
    // A new project starts without workers and suggests one that it names.
    entity.update(cx, |ui, cx| {
        ui.go(Page::Project(0));
        cx.notify();
    });
    settle(cx).await;
    write(handle, entity, "name", "QA for the shop", cx).await;
    settle(cx).await;
    let on = |ui: &Ui| ui.edit.enabled_roles(ui.view.coordinator.as_ref().unwrap());
    assert!(entity.read_with(cx, |ui, _| on(ui).is_empty()));
    capture_window(handle, cx, "MANDOOR_SMOKE_ROLE_HOLD", "Project workers").await;
    activate_button(handle, entity, "staff-demo".into(), cx).await;
    settle(cx).await;
    assert_eq!(entity.read_with(cx, |ui, _| on(ui)), ["demo"]);
    entity.update(cx, |ui, cx| {
        ui.go(Page::Projects);
        cx.notify();
    });
    settle(cx).await;
    println!("Verified the worker choice of a new project with the keyboard");
}

pub(super) async fn run(handle: AnyWindowHandle, entity: &Entity<Ui>, cx: &mut AsyncApp) {
    #[cfg(target_os = "macos")]
    notices(handle, cx).await;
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
            let c = ui.view.coordinator.as_ref().unwrap();
            ui.edit.role(c, "demo").unwrap().1.disabled
        }));
        key(handle, "space", cx).await;
        assert!(entity.read_with(cx, |ui, _| {
            let c = ui.view.coordinator.as_ref().unwrap();
            !ui.edit.role(c, "demo").unwrap().1.disabled
        }));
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
    let previous = entity.read_with(cx, |ui, _| {
        ui.view.state.workers.values().next_back().unwrap().id
    });
    settle(cx).await;
    activate_button(handle, entity, format!("follow-up-{previous}"), cx).await;
    wait(entity, cx, |ui| ui.fields.contains_key("steer-text")).await;
    write(handle, entity, "steer-text", "Check again", cx).await;
    activate_button(handle, entity, "steer-review".into(), cx).await;
    wait(entity, cx, |ui| ui.following.is_some() && ui.review_ready()).await;
    activate_button(handle, entity, "edit-follow-up".into(), cx).await;
    wait(entity, cx, |ui| {
        ui.following.is_none() && ui.review.is_none()
    })
    .await;
    assert_eq!(std::fs::read(accounts[1].home.join("sent")).unwrap(), b"1");
    write(
        handle,
        entity,
        "steer-text",
        "Verify the second example",
        cx,
    )
    .await;
    pick_writer(handle, entity, cx).await;
    activate_button(handle, entity, "steer-review".into(), cx).await;
    wait(entity, cx, |ui| ui.following.is_some() && ui.review_ready()).await;
    entity.read_with(cx, |ui, _| {
        let config = &ui.review.as_ref().unwrap().2[0];
        assert!(config.context.contains("Verify the second example"));
        assert!(config.context.contains("# Writer"));
        assert!(
            ui.following
                .as_ref()
                .unwrap()
                .references
                .iter()
                .any(|p| p.ends_with("workers/writer.md"))
        );
        assert!(!config.context.contains("Check again"));
        assert_eq!(config.account, Some(accounts[1].id()));
    });
    activate_button(handle, entity, "send-follow-up".into(), cx).await;
    wait(entity, cx, |ui| {
        ui.view.state.workers[&previous].replaced_by.is_some() && ui.view.state.idle()
    })
    .await;
    entity.read_with(cx, |ui, _| {
        let first = &ui.view.state.workers[&previous];
        let next = &ui.view.state.workers[&first.replaced_by.unwrap()];
        assert_eq!(next.status(), Status::Completed);
        assert_ne!(next.backend_session, first.backend_session);
        assert_eq!(std::fs::read(accounts[1].home.join("sent")).unwrap(), b"11");
        assert_eq!(std::fs::read(accounts[0].home.join("sent")).unwrap(), b"1");
    });
    println!("Verified keyboard follow-up, edit, review and one fresh session");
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

/// Real keyboard handlers in a disposable project. Applying a draft must
/// preserve the brief and never start any workers.
pub(super) async fn workflow(handle: AnyWindowHandle, entity: &Entity<Ui>, cx: &mut AsyncApp) {
    let id = entity.update(cx, |ui, cx| {
        let id = ui
            .view
            .state
            .projects
            .values()
            .find(|p| p.name == "P0")
            .unwrap()
            .id;
        ui.go(Page::Projects);
        ui.inspection.test_copy = Some(String::new());
        cx.notify();
        id
    });
    settle(cx).await;
    activate_button(handle, entity, format!("check-project-{id}"), cx).await;
    wait(entity, cx, |ui| ui.inspection.report.is_some()).await;
    entity.read_with(cx, |ui, _| {
        let report = ui.inspection.report.as_ref().unwrap();
        assert!(report.complete(), "{:?}", report.issues);
        assert_eq!(report.findings.len(), 3);
        assert_eq!(report.unconfirmed.len(), 1);
        assert!(ui.edit.defaults.is_empty());
    });
    for (i, command) in [(1, "go test ./..."), (2, "flutter test")] {
        activate_button(handle, entity, format!("inspect-module-{i}"), cx).await;
        activate_button(handle, entity, "inspect-copy".into(), cx).await;
        entity.read_with(cx, |ui, _| {
            assert_eq!(ui.inspection.test_copy.as_deref(), Some(command))
        });
    }
    capture_window(handle, cx, "MANDOOR_SMOKE_PROJECT_HOLD", "Project check").await;
    activate_button(handle, entity, "inspect-review".into(), cx).await;
    activate_button(handle, entity, "inspect-add-0".into(), cx).await;
    entity.read_with(cx, |ui, _| {
        assert_eq!(ui.edit.defaults.len(), 1);
        assert!(ui.view.state.projects[&id].defaults.is_empty());
    });
    activate_button(handle, entity, "inspect-project".into(), cx).await;
    wait(entity, cx, |ui| {
        ui.inspection.report.as_ref().is_some_and(|r| r.compared)
    })
    .await;
    activate_button(handle, entity, "inspect-skip".into(), cx).await;
    entity.update(cx, |ui, cx| {
        assert!(ui.inspection.report.is_none());
        assert_eq!(ui.edit.defaults.len(), 1);
        assert!(ui.view.state.tasks.is_empty());
        ui.inspection.test_copy = None;
        ui.go(Page::New);
        ui.pick_project(id);
        cx.notify();
    });
    settle(cx).await;
    write(
        handle,
        entity,
        "description",
        "Add login to a Flutter app with a Go backend.",
        cx,
    )
    .await;
    activate_button(handle, entity, "workflows".into(), cx).await;
    activate_button(handle, entity, "workflow-new-feature".into(), cx).await;
    wait(entity, cx, |ui| ui.workflows.pending.is_some()).await;
    entity.read_with(cx, |ui, _| {
        assert!(ui.workflows.preview.is_none() && ui.work.is_empty());
    });
    // The temporary project contains admin and mobile, in that order.
    activate_button(handle, entity, "workflow-module-1".into(), cx).await;
    wait(entity, cx, |ui| ui.workflows.preview.is_some()).await;
    entity.read_with(cx, |ui, _| {
        assert!(ui.work.is_empty() && ui.view.state.tasks.is_empty());
        assert!(
            ui.workflows
                .preview
                .as_ref()
                .unwrap()
                .1
                .summary
                .contains("riverpod.yaml")
        );
    });
    if std::env::var_os("MANDOOR_SMOKE_HOLD").is_some() {
        handle
            .update(cx, |_, w, cx| {
                cx.activate(true);
                w.activate_window();
                w.refresh();
            })
            .unwrap();
        settle(cx).await;
        println!("Workflow preview ready for window {}", std::process::id());
        for _ in 0..30 {
            handle.update(cx, |_, w, _| w.refresh()).unwrap();
            smoke_pause(120, cx).await;
        }
    }
    activate_button(handle, entity, "workflow-apply".into(), cx).await;
    wait(entity, cx, |ui| ui.work.len() == 11 && ui.assignments_open).await;
    entity.read_with(cx, |ui, cx| {
        let draft = ui.task_draft(cx).unwrap();
        assert!(draft.workflow.is_some() && draft.description.starts_with("Add login"));
        assert_eq!(draft.work[3].scope, ["mobile"]);
        assert_eq!(draft.work[4].after, [2]);
        assert!(
            draft.work[3]
                .assignment
                .instructions
                .contains("riverpod.yaml")
        );
        assert_eq!(draft.criteria.len(), 4);
        assert!(ui.view.state.tasks.is_empty());
    });
    let original = entity.read_with(cx, |ui, cx| ui.task_draft(cx).unwrap());
    activate_button(handle, entity, "workflows".into(), cx).await;
    activate_button(handle, entity, "rehearse".into(), cx).await;
    wait(entity, cx, |ui| ui.workflows.rehearsal.is_some()).await;
    activate_button(handle, entity, "trial-slot".into(), cx).await;
    activate_button(handle, entity, "trial-item-2".into(), cx).await;
    entity.read_with(cx, |ui, _| {
        let (_, plan) = ui.workflows.rehearsal.as_ref().unwrap();
        let trial = plan.project(ui.workflows.trial);
        assert!(trial.groups.iter().all(|g| g.len() == 1));
        assert!(!trial.holds.is_empty() && !trial.issues.is_empty());
    });
    activate_button(handle, entity, "trial-fail-2".into(), cx).await;
    entity.read_with(cx, |ui, _| {
        let (_, plan) = ui.workflows.rehearsal.as_ref().unwrap();
        assert!(
            plan.project(ui.workflows.trial)
                .holds
                .iter()
                .any(|(i, why)| *i == 2 && why.contains("Failed"))
        );
    });
    activate_button(handle, entity, "workflows".into(), cx).await;
    entity.read_with(cx, |ui, cx| {
        assert!(ui.workflows.rehearsal.is_none() && ui.view.state.tasks.is_empty());
        assert_eq!(original, ui.task_draft(cx).unwrap());
    });
    println!("Verified module choice and discarded a one-slot rehearsal without launch");
}
