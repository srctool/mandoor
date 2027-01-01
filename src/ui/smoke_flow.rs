//! Only for the isolated IPC test fixture in a debug build.
use super::*;

async fn settle(cx: &mut AsyncApp) {
    smoke_pause(90, cx).await;
}
async fn key(handle: AnyWindowHandle, key: &'static str, cx: &mut AsyncApp) {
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

// Select options in the temporary test task. Never submit a response.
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
    for _ in 0..40 {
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
            handle
                .update(cx, |_, w, cx| {
                    entity.update(cx, |ui, cx| {
                        let Field::Line(model) = &ui.fields["model2"] else {
                            panic!()
                        };
                        model.update(cx, |s, cx| s.set_value("second-model", w, cx));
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
            entity.update(cx, |ui, cx| {
                let task = awaiting(ui).unwrap();
                assert!(ui.view.state.matches(&task, Status::WaitingApproval));
                let candidate = ui.view.state.candidate(&task).unwrap();
                ui.send(Cmd::Release {
                    task: task.id,
                    candidate,
                    approved: true,
                });
                cx.notify();
            });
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
                }
                cx.notify();
            });
        }
    }
    println!("Verified edited Ask to Plan to reviewed Task via IPC");
    // The test builds a fresh provider substitute beside the isolated test
    // executable. Never probe an automatically suggested Codex installation.
    let dir = std::env::current_exe()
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
    handle
        .update(cx, |_, w, cx| {
            entity.update(cx, |ui, cx| {
                let Field::Line(input) = &ui.fields["codex-cli"] else {
                    panic!()
                };
                input.update(cx, |s, cx| s.set_value(cli.display().to_string(), w, cx));
                ui.check_codex(cx);
                cx.notify();
            });
        })
        .unwrap();
    wait(entity, cx, |ui| ui.view.codex_cli.as_ref() == Some(&cli)).await;
    entity.update(cx, |ui, cx| {
        ui.go(Page::New);
        ui.choose_mode(RunMode::Ask);
        ui.assignments_open = true;
        ui.prompt_seed = "Check scoped context".into();
        cx.notify();
    });
    wait(entity, cx, |ui| ui.fields.contains_key("model0")).await;
    handle
        .update(cx, |_, w, cx| {
            entity.update(cx, |ui, cx| {
                for (key, value) in [("model0", "fixture"), ("agent0", CODEX)] {
                    let Field::Line(input) = &ui.fields[key] else {
                        panic!()
                    };
                    input.update(cx, |s, cx| s.set_value(value, w, cx));
                }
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
        ui.view.state.tasks.len() == 4 && ui.view.state.idle()
    })
    .await;
    entity.read_with(cx, |ui, _| {
        let external = ui.view.state.workers.values().next_back().unwrap();
        assert_eq!(external.progress.message, "Final result");
        assert!(external.backend_session.is_some());
        assert_eq!(external.config.writes, Policy::Deny);
    });
    println!("Verified CLI fixture activation, preflight, review and result in GPUI");
    let source = dir.join("rules").display().to_string().replace('\\', "/");
    let url = format!("file:///{}", source.trim_start_matches('/'));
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
