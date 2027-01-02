//! Run only inside the disposable desktop IPC fixture.
use super::*;
use crate::ui::smoke_flow::key;
use mandoor::timeline::Target;

/// Asking our own content view for its accessibility children activates the
/// same AccessKit adapter used by VoiceOver, without changing OS settings.
#[cfg(target_os = "macos")]
pub(in crate::ui) fn activate_accessibility() {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSAccessibility, NSApplication};
    let app = NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
    for window in app.windows().iter() {
        if let Some(content) = window.contentView() {
            let _ = content.accessibilityChildren();
        }
    }
}

#[cfg(target_os = "macos")]
pub(in crate::ui) fn check_focus(window: &Window, expected: &str) {
    assert!(window.is_a11y_active(), "AppKit did not request a tree");
    let tree: serde_json::Value =
        serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
    let focus = tree["gpui_focus"]
        .as_str()
        .expect("Missing screen reader focus");
    let aria = &tree["nodes"][focus]["aria"];
    assert_eq!(aria["role"], "Button");
    assert!(
        aria["label"].as_str().unwrap().contains(expected),
        "Missing {expected} in {aria}"
    );
}
#[cfg(not(target_os = "macos"))]
pub(in crate::ui) fn check_focus(_window: &Window, _expected: &str) {}

pub(in crate::ui) async fn smoke_links(
    handle: AnyWindowHandle,
    entity: &Entity<Ui>,
    cx: &mut AsyncApp,
) {
    #[cfg(target_os = "macos")]
    cx.update(|_| activate_accessibility());
    let original = handle
        .update(cx, |_, window, _| {
            let original = window.viewport_size();
            window.resize(size(px(870.), px(560.)));
            original
        })
        .unwrap();
    smoke_pause(280, cx).await;
    let (question, completed, closed, active) = entity.update(cx, |ui, cx| {
        let data = ui.timeline.data.as_ref().unwrap();
        let index = |scenario, request| {
            data.entries
                .iter()
                .enumerate()
                .rev()
                .find_map(|(i, e)| {
                    let w = ui.view.state.workers.get(&e.worker?)?;
                    (w.scenario == scenario
                        && matches!(e.target, Some(Target::Request(_))) == request)
                        .then_some((i, w.id))
                })
                .unwrap()
        };
        let question = index(Scenario::Multiple, true);
        let completed = index(Scenario::Complete, false);
        let closed = index(Scenario::Approval, true);
        let active = data
            .entries
            .iter()
            .enumerate()
            .find_map(|(i, e)| {
                let w = ui.view.state.workers.get(&e.worker?)?;
                (w.status() == Status::WaitingApproval
                    && matches!(e.target, Some(Target::Request(_))))
                .then_some((i, w.id))
            })
            .unwrap();
        assert_eq!(ui.view.state.workers[&closed.1].status(), Status::Cancelled);
        assert_ne!(question.1, completed.1);
        assert_eq!(
            ui.view.state.workers[&question.1].config.role,
            ui.view.state.workers[&completed.1].config.role
        );
        ui.task_scroll.scroll_to_bottom();
        cx.notify();
        (question, completed, closed, active)
    });
    smoke_pause(220, cx).await;
    handle
        .update(cx, |_, w, cx| {
            let ui = entity.read(cx);
            let scroll = &ui.timeline.scroll;
            println!(
                "Task viewport {:?}, scroll width {:?}, entry overflow {:?}",
                w.viewport_size(),
                scroll.bounds().size.width,
                scroll.max_offset()
            );
            #[cfg(target_os = "macos")]
            assert_eq!(w.viewport_size(), size(px(870.), px(560.)));
            assert!(scroll.bounds().size.width > px(350.));
            assert!(
                scroll.max_offset().x <= px(1.),
                "Timeline overflows horizontally"
            );
            assert!(
                ui.task_scroll.max_offset().x <= px(1.),
                "Task page overflows horizontally"
            );
        })
        .unwrap();

    for ((index, worker), label, back_key) in [
        (question, "Open pending request", "escape"),
        (active, "Open pending request", "escape"),
        (completed, "View worker result", "enter"),
        (closed, "View past request", "escape"),
    ] {
        let origin = entity.update(cx, |ui, cx| {
            let focus = cx.focus_handle();
            ui.timeline.open.insert(index, focus.clone());
            let entries = ui.timeline.visible();
            let pos = groups(&entries)
                .position(|batch| batch[0].0 == index)
                .unwrap();
            ui.timeline.scroll.scroll_to_top_of_item(pos);
            cx.notify();
            focus
        });
        smoke_pause(150, cx).await;
        handle.update(cx, |_, w, cx| origin.focus(w, cx)).unwrap();
        smoke_pause(190, cx).await;
        let before = handle
            .update(cx, |_, w, cx| {
                check_focus(w, &format!("{label} for QA #{worker}"));
                let ui = entity.read(cx);
                (ui.task_scroll.offset(), ui.timeline.scroll.offset())
            })
            .unwrap();
        key(handle, "enter", cx).await;
        handle
            .update(cx, |_, w, cx| {
                let ui = entity.read(cx);
                let link = ui.timeline.inspection.as_ref().expect("Did not open event");
                assert_eq!(link.worker, worker);
                assert_eq!(link.source, index);
                check_focus(w, "Back to timeline");
                #[cfg(target_os = "macos")]
                if worker == closed.1 || worker == active.1 {
                    let tree: serde_json::Value =
                        serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                    let labels: Vec<_> = tree["nodes"]
                        .as_object()
                        .unwrap()
                        .values()
                        .filter_map(|node| node["aria"]["label"].as_str())
                        .filter(|label| {
                            ["Approve", "Reject", "Submit"]
                                .iter()
                                .any(|s| label.starts_with(s))
                        })
                        .collect();
                    if worker == closed.1 {
                        assert!(
                            labels.is_empty(),
                            "Closed approval exposed controls {labels:?}"
                        );
                    } else {
                        let w = &ui.view.state.workers[&worker];
                        let id = w.progress.request.as_ref().unwrap().id;
                        let project = &ui.view.state.tasks[&w.task].project_name;
                        for action in ["Approve", "Reject"] {
                            let expected = format!(
                                "{action} request #{id} · {project} · Task #{} · QA #{worker} · {}",
                                w.task, w.config.agent
                            );
                            assert!(
                                labels.contains(&expected.as_str()),
                                "Missing {expected} in {labels:?}"
                            );
                        }
                    }
                }
                assert!(ui.command.is_none());
            })
            .unwrap();
        key(handle, back_key, cx).await;
        smoke_pause(120, cx).await;
        handle
            .update(cx, |_, w, cx| {
                let ui = entity.read(cx);
                assert!(!ui.timeline.inspecting());
                assert!(origin.is_focused(w));
                assert_eq!(
                    (ui.task_scroll.offset(), ui.timeline.scroll.offset()),
                    before
                );
                check_focus(w, label);
            })
            .unwrap();
    }
    #[cfg(target_os = "macos")]
    println!("Verified focused button roles and labels through the AppKit accessibility tree");
    handle.update(cx, |_, w, _| w.resize(original)).unwrap();
    println!(
        "Verified request and result links for separate workers, keyboard return and scroll restoration"
    );
}

/// Exercise GPUI layout and scrolling with a long, entirely local event list.
#[cfg(debug_assertions)]
pub(in crate::ui) async fn smoke(handle: AnyWindowHandle, entity: &Entity<Ui>, cx: &mut AsyncApp) {
    let (size_before, mode_before) = handle
        .update(cx, |_, window, cx| {
            let before = (window.viewport_size(), cx.theme().mode);
            window.resize(size(px(870.), px(560.)));
            before
        })
        .unwrap();
    smoke_pause(220, cx).await;
    let (original, mut sample) = entity.update(cx, |ui, cx| {
        let original = std::mem::take(&mut ui.timeline);
        let mut sample = original.data.clone().unwrap();
        let event = sample.entries.first().unwrap().clone();
        let first = sample.bars[0].clone();
        sample.bars = (0..20)
            .map(|i| Bar {
                worker: first.worker + i,
                name: format!("Quality Assurance Specialist #{}", first.worker + i),
                spans: first.spans.clone(),
            })
            .collect();
        sample.entries = (0..500)
            .map(|i| {
                let mut row = event.clone();
                row.event = i + 1;
                // Include a long quiet interval within the most recent page.
                if i >= 470 {
                    row.at += 360_000;
                }
                row.text = format!("Entry {i} from a long task");
                row.worker = Some(first.worker + i % 20);
                row.kind = if i == 4 {
                    Kind::Problem
                } else {
                    Kind::Progress
                };
                row
            })
            .collect();
        for event in &mut sample.entries[445..450] {
            event.text = "Repeated progress".into();
            event.worker = Some(first.worker);
        }
        ui.timeline.receive(sample.clone(), cx);
        ui.timeline.large_text = true;
        assert_eq!(groups(&ui.timeline.visible()).count(), 496);
        ui.task_scroll.scroll_to_bottom();
        cx.notify();
        (original, sample)
    });
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        handle
            .update(cx, |_, w, cx| Theme::change(mode, Some(w), cx))
            .unwrap();
        for by_time in [false, true] {
            entity.update(cx, |ui, cx| {
                ui.timeline.by_time = by_time;
                cx.notify();
            });
            smoke_pause(350, cx).await;
            handle
            .update(cx, |_, w, cx| {
                let ui = entity.read(cx);
                let view = &ui.timeline;
                assert_eq!(cx.theme().mode, mode);
                assert!(view.scale(cx) >= 1.5);
                assert!(ui.task_scroll.max_offset().x <= px(1.));
                assert!(view.scroll.max_offset().x <= px(1.));
                assert!(view.scroll.bounds().size.width > px(350.));
                assert_eq!(view.data.as_ref().unwrap().bars.len(), 20);
                println!(
                    "Verified {mode:?} timeline (by_time={by_time}) at {:?}, 20 workers, 500 entries and 150% text",
                    w.viewport_size()
                );
            })
            .unwrap();
        }
    }
    entity.update(cx, |ui, cx| {
        let v = &mut ui.timeline;
        assert!(
            v.scroll.max_offset().y > px(100.) && v.at_end(),
            "Timeline with {} entries at {:?} of {:?}",
            v.visible().len(),
            v.scroll.offset(),
            v.scroll.max_offset()
        );
        assert!(!v.copy_loaded().contains("Entry 439 "));
        assert_eq!(v.copy_loaded().matches("Repeated progress").count(), 5);
        v.scroll.scroll_to_top_of_item(25);
        cx.notify();
    });
    smoke_pause(190, cx).await;
    let position = entity.update(cx, |ui, cx| {
        let v = &mut ui.timeline;
        assert!(!v.at_end());
        let position = v.scroll.offset();
        let mut new = sample.entries.last().unwrap().clone();
        new.text = "Unseen update".into();
        new.event += 1;
        sample.entries.push(new);
        v.receive(sample, cx);
        cx.notify();
        position
    });
    smoke_pause(190, cx).await;
    entity.update(cx, |ui, cx| {
        let v = &mut ui.timeline;
        assert_eq!(v.scroll.offset(), position);
        assert_eq!(v.frozen, Some(500));
        assert!(!v.copy_loaded().contains("Unseen update"));
        v.problem(4);
        cx.notify();
    });
    smoke_pause(240, cx).await;
    entity.update(cx, |ui, cx| {
        let v = &mut ui.timeline;
        assert!(v.scroll.offset().y >= -px(1.));
        assert!(v.copy_loaded().contains("Entry 4 "));
        v.latest();
        cx.notify();
    });
    smoke_pause(220, cx).await;
    entity.update(cx, |ui, cx| {
        let v = &ui.timeline;
        assert!(v.at_end() && v.frozen.is_none());
        assert!(v.copy_loaded().contains("Unseen update"));
        ui.timeline = original;
        cx.notify();
    });
    handle
        .update(cx, |_, w, cx| {
            Theme::change(mode_before, Some(w), cx);
            w.resize(size_before);
        })
        .unwrap();
    smoke_pause(150, cx).await;
    println!("Verified 501 events, stable reading position, first problem and latest in GPUI");
}

/// The private test clipboard never writes to the desktop.
pub(super) struct Probe {
    pub(super) copied: Option<ClipboardItem>,
}

async fn activate(handle: AnyWindowHandle, entity: &Entity<Ui>, id: String, cx: &mut AsyncApp) {
    entity.update(cx, |ui, _| {
        ui.timeline.probe = Some(Probe { copied: None });
        ui.task_scroll.scroll_to_bottom();
    });
    crate::ui::smoke_flow::activate_button(handle, entity, id, cx).await;
}

pub(in crate::ui) async fn smoke_handoffs(
    handle: AnyWindowHandle,
    entity: &Entity<Ui>,
    previous: &str,
    cx: &mut AsyncApp,
) {
    #[cfg(target_os = "macos")]
    cx.update(|_| activate_accessibility());
    for _ in 0..100 {
        if entity.read_with(cx, |ui, _| {
            ui.timeline.due(&ui.page, ui.view.state.revision).is_none()
        }) {
            break;
        }
        smoke_pause(80, cx).await;
    }
    let (failed, sender, receiver, handoff, earlier, later, latest) =
        entity.read_with(cx, |ui, _| {
            let data = ui.timeline.data.as_ref().unwrap();
            let task = &ui.view.state.tasks[&data.task];
            let failed = task.workers[0];
            let sender = ui.view.state.workers[&failed].replaced_by.unwrap();
            let receiver = task.workers[1];
            let handoff = data
                .entries
                .iter()
                .position(|e| {
                    e.worker == Some(receiver)
                        && e.reason
                            .as_ref()
                            .is_some_and(|r| r.received_from == [sender])
                })
                .unwrap();
            let latest = task.combined.as_ref().unwrap().tip.clone();
            assert_ne!(previous, latest);
            let revision = |hash: &str| {
                data.entries
                    .iter()
                    .position(|e| matches!(&e.target, Some(Target::Revision(tip)) if tip==hash))
                    .unwrap()
            };
            (
                failed,
                sender,
                receiver,
                handoff,
                revision(previous),
                revision(&latest),
                latest,
            )
        });
    let replacement = entity.read_with(cx, |ui, _| {
        ui.timeline
            .data
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.worker == Some(sender) && e.replaces == Some(failed))
            .unwrap()
    });
    for id in [failed, sender, receiver] {
        activate(handle, entity, format!("timeline-worker-{id}"), cx).await;
        let before = entity.read_with(cx, |ui, _| {
            let v = &ui.timeline;
            assert_eq!(v.worker, Some(id));
            assert_eq!(v.visible().iter().any(|(i, _)| *i == handoff), id != failed);
            assert_eq!(
                v.visible().iter().any(|(i, _)| *i == replacement),
                id != receiver
            );
            v.copy_loaded()
        });
        if id == failed {
            for (label, expected) in [("By time", true), ("By phase", false)] {
                activate(handle, entity, label.into(), cx).await;
                entity.read_with(cx, |ui, _| {
                    let v = &ui.timeline;
                    assert_eq!(v.by_time, expected);
                    assert_eq!(v.worker, Some(id));
                    assert_eq!(v.copy_loaded(), before);
                });
            }
        }
        for (index, target, label) in [
            (replacement, sender, "View replacement worker"),
            (handoff, receiver, "View receiving worker"),
        ] {
            if (index == replacement && id == receiver) || (index == handoff && id == failed) {
                continue;
            }
            activate(handle, entity, format!("timeline-row-{index}"), cx).await;
            assert!(entity.read_with(cx, |ui, _| ui.timeline.open.contains_key(&index)));
            key(handle, "tab", cx).await;
            handle
                .update(cx, |_, w, cx| {
                    check_focus(w, &format!("{label} for QA #{target}"));
                    assert!(
                        entity.read(cx).timeline.open[&index].is_focused(w),
                        "Missing link from {id} to {target} at row {index}"
                    );
                })
                .unwrap();
            key(handle, "enter", cx).await;
            entity.read_with(cx, |ui, _| {
                let inspected = ui.timeline.inspection.as_ref().unwrap();
                assert_eq!(inspected.worker, target);
                assert_eq!(inspected.source, index);
            });
            key(handle, "escape", cx).await;
            assert_eq!(entity.read_with(cx, |ui, _| ui.timeline.worker), Some(id));
            activate(handle, entity, format!("timeline-row-{index}"), cx).await;
        }
    }
    println!(
        "Verified chart switching, replacement links and result handoffs under both worker filters"
    );
    activate(handle, entity, format!("timeline-worker-{receiver}"), cx).await;
    assert!(entity.read_with(cx, |ui, _| ui.timeline.worker.is_none()));
    for (index, expected) in [(earlier, previous), (later, latest.as_str())] {
        activate(handle, entity, format!("timeline-row-{index}"), cx).await;
        key(handle, "tab", cx).await;
        handle
            .update(cx, |_, w, _| check_focus(w, "View combined revision"))
            .unwrap();
        key(handle, "enter", cx).await;
        key(handle, "tab", cx).await;
        handle
            .update(cx, |_, w, _| check_focus(w, "Copy commit ID"))
            .unwrap();
        key(handle, "enter", cx).await;
        entity.read_with(cx, |ui, _| {
            let view = &ui.timeline;
            assert_eq!(view.inspection.as_ref().unwrap().source, index);
            let item = view.probe.as_ref().unwrap().copied.as_ref().unwrap();
            assert_eq!(item.text().unwrap(), expected);
        });
        key(handle, "escape", cx).await;
        assert!(entity.read_with(cx, |ui, _| !ui.timeline.inspecting()));
    }
    entity.update(cx, |ui, _| ui.timeline.probe = None);
    println!(
        "Verified the earlier and current Git commit IDs via keyboard copy to a test clipboard"
    );
}
