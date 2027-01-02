//! The draft owns selections. Keep the widget alive across renders so filtering
//! and keyboard focus survive runtime polls and assignment changes.
use super::*;
use gpui::component::{
    combobox::{Combobox, ComboboxEvent, ComboboxState},
    searchable_list::{SearchableListItem, SearchableVec},
};
use std::{collections::BTreeSet, path::PathBuf};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(super) enum Field {
    Defaults,
    Platforms,
    Roles,
    SharedFiles,
    WorkerFiles,
    Answer(Id),
    /// Work items that one assignment waits for.
    Waits(usize),
}

#[derive(Clone, Eq, PartialEq)]
struct Choice {
    id: String,
    title: String,
}
impl SearchableListItem for Choice {
    type Value = String;
    fn title(&self) -> SharedString {
        self.title.clone().into()
    }
    fn value(&self) -> &String {
        &self.id
    }
}

type Choices = ComboboxState<SearchableVec<Choice>>;
pub(super) struct Picker {
    items: Vec<Choice>,
    state: Entity<Choices>,
}

fn unique(values: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    values
        .into_iter()
        .filter(|v| seen.insert(v.clone()))
        .collect()
}

impl Field {
    fn label(self) -> &'static str {
        match self {
            Self::Defaults => "Default workers",
            Self::Platforms => "Target platforms",
            Self::Roles => "Worker roles",
            Self::SharedFiles => "Shared references",
            Self::WorkerFiles => "Worker references",
            Self::Answer(_) => "Response options",
            Self::Waits(_) => "Waits for",
        }
    }
    fn files(self) -> bool {
        matches!(self, Self::SharedFiles | Self::WorkerFiles)
    }
}

fn role_options(project: &Project, coordinator: &Coordinator, selected: &[String]) -> Vec<Choice> {
    let mut ids = project.role_ids(coordinator);
    ids.extend(selected.iter().cloned());
    ids.into_iter()
        .filter_map(|id| {
            let title = match project.role(coordinator, &id) {
                Ok((role, settings)) if !settings.disabled => format!("{} · {id}", role.name),
                _ if selected.contains(&id) => format!("Unavailable · {id}"),
                _ => return None,
            };
            Some(Choice { id, title })
        })
        .collect()
}

fn relative_files(root: &std::path::Path, files: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    ensure!(
        root.is_absolute() && root.is_dir(),
        "Choose a working directory first"
    );
    let root = root.canonicalize()?;
    files
        .into_iter()
        .map(|file| {
            let file = file.canonicalize()?;
            let relative = file
                .strip_prefix(&root)
                .context("References must be inside this project")?;
            ensure!(relative.to_str().is_some(), "Use a UTF-8 reference path");
            read_reference(&root, relative)?;
            Ok(relative.to_owned())
        })
        .collect()
}

impl Ui {
    pub(super) fn drop_instance(&mut self, index: usize) {
        self.work.remove(index);
        self.forget_owner(index);
        for job in &mut self.work {
            job.after.retain(|item| *item != index);
            for item in job.after.iter_mut().filter(|item| **item > index) {
                *item -= 1;
            }
        }
        // Positions changed, so the lists must be rebuilt.
        self.pickers
            .retain(|field, _| !matches!(field, Field::Waits(_)));
        for key in ["agent", "model", "extra", "scope", "resources", "planned"] {
            self.fields.remove(&format!("{key}{index}"));
            for k in index..self.work.len() {
                if let Some(next) = self.fields.remove(&format!("{key}{}", k + 1)) {
                    self.fields.insert(format!("{key}{k}"), next);
                }
            }
        }
    }

    fn set_choices(&mut self, field: Field, values: Vec<String>) {
        match field {
            Field::Answer(_) => {} // The selected values stay local until Submit.
            Field::Waits(i) => {
                if let Some(job) = self.work.get_mut(i) {
                    job.after = values.iter().filter_map(|v| v.parse().ok()).collect();
                    job.after.sort();
                }
            }
            Field::Defaults => self.edit.defaults = values,
            Field::Platforms => self.edit.platforms = values,
            Field::Roles => {
                for i in (0..self.work.len()).rev() {
                    if !values.contains(&self.work[i].assignment.role) {
                        self.drop_instance(i)
                    }
                }
                for role in values {
                    if !self.work.iter().any(|job| job.assignment.role == role) {
                        self.work.push(Work {
                            assignment: Assignment {
                                role,
                                ..Default::default()
                            },
                            ..Default::default()
                        });
                    }
                }
            }
            Field::SharedFiles => {
                self.edit.references = values.into_iter().map(PathBuf::from).collect()
            }
            Field::WorkerFiles => {
                self.role_draft.references = values.into_iter().map(PathBuf::from).collect()
            }
        }
    }

    pub(super) fn answer_values(&self, request: Id, cx: &App) -> Vec<String> {
        self.pickers
            .get(&Field::Answer(request))
            .map(|p| p.state.read(cx).selected_values().to_vec())
            .unwrap_or_default()
    }

    pub(super) fn picker(&mut self, field: Field, window: &mut Window, cx: &mut Ctx) -> Div {
        let selected = match field {
            Field::Answer(request) => self.answer_values(request, cx),
            Field::Waits(i) => self.work[i].after.iter().map(ToString::to_string).collect(),
            Field::Defaults => unique(self.edit.defaults.clone()),
            Field::Platforms => unique(self.edit.platforms.clone()),
            Field::Roles => unique(self.work.iter().map(|job| job.assignment.role.clone())),
            Field::SharedFiles | Field::WorkerFiles => {
                let files = if field == Field::SharedFiles {
                    &self.edit.references
                } else {
                    &self.role_draft.references
                };
                unique(files.iter().map(|file| file.display().to_string()))
            }
        };
        let mut multiple = true;
        let items = if let Field::Answer(request) = field {
            let Some(prompt) = self
                .view
                .state
                .workers
                .values()
                .filter_map(|w| w.progress.request.as_ref())
                .find(|r| r.id == request)
            else {
                return col();
            };
            multiple = prompt.kind == Kind::Multiple;
            prompt
                .options
                .iter()
                .map(|value| Choice {
                    title: value.clone(),
                    id: value.clone(),
                })
                .collect()
        } else if let Field::Waits(i) = field {
            let order: Vec<_> = self.work.iter().map(|w| w.after.clone()).collect();
            // Leave out items that already wait for this one.
            (0..order.len())
                .filter(|item| *item != i && !upstream(&order, *item).contains(&i))
                .map(|item| Choice {
                    id: item.to_string(),
                    title: self.item_name(item),
                })
                .collect()
        } else if field == Field::Platforms {
            PLATFORMS
                .map(|name| Choice {
                    id: name.into(),
                    title: name.into(),
                })
                .into()
        } else if field.files() {
            // Suggest only explicitly chosen files. Never crawl a project tree.
            let prior = self
                .pickers
                .get(&field)
                .into_iter()
                .flat_map(|picker| picker.items.iter().map(|item| item.id.clone()));
            let mut files: BTreeSet<_> = prior.chain(selected.iter().cloned()).collect();
            if field == Field::WorkerFiles {
                files.extend(self.edit.references.iter().map(|p| p.display().to_string()));
            }
            files
                .into_iter()
                .map(|id| Choice {
                    title: id.clone(),
                    id,
                })
                .collect()
        } else {
            let project = if field == Field::Defaults {
                &self.edit
            } else {
                let Some(p) = self.view.state.projects.get(&self.new_project) else {
                    return col();
                };
                p
            };
            role_options(
                project,
                &self.view.coordinator.clone().unwrap_or_default(),
                &selected,
            )
        };
        let picker = self.pickers.entry(field).or_insert_with(|| {
            let state = cx.new(|cx| {
                ComboboxState::new(SearchableVec::new(items.clone()), vec![], window, cx)
                    .multiple(multiple)
                    .searchable(true)
            });
            cx.subscribe_in(&state, window, move |ui, source, event, window, cx| {
                if !ui.pickers.get(&field).is_some_and(|p| &p.state == source) {
                    return;
                }
                match event {
                    ComboboxEvent::Change(values) => {
                        ui.set_choices(field, values.clone());
                        cx.notify();
                    }
                    ComboboxEvent::Confirm(_) => {
                        source.update(cx, |state, cx| state.set_query("", window, cx))
                    }
                }
            })
            .detach();
            Picker {
                state,
                items: items.clone(),
            }
        });
        if picker.items != items {
            picker.items = items;
            picker.state.update(cx, |state, cx| {
                state.set_items(SearchableVec::new(picker.items.clone()), window, cx)
            });
        }
        if picker.state.read(cx).selected_values() != selected {
            picker.state.update(cx, |state, cx| {
                state.set_selected_values(&selected, window, cx)
            });
        }
        let mut controls = row().child(
            div().flex_1().min_w_0().child(
                Combobox::new(&picker.state)
                    .placeholder(format!("Select {}", field.label().to_lowercase()))
                    .search_placeholder(format!("Search {}", field.label().to_lowercase()))
                    .highlight_matches(true)
                    .menu_max_h(px(240.))
                    .cleanable(true),
            ),
        );
        if field.files() {
            controls = controls.child(button(
                format!("browse-{field:?}"),
                "Add files",
                false,
                cx,
                move |ui, cx| {
                    let root = PathBuf::from(ui.val("root", cx));
                    if !root.is_absolute() || !root.is_dir() {
                        ui.error = Some("Choose a working directory first".into());
                        return;
                    }
                    let source = ui.pickers[&field].state.entity_id();
                    let request = cx.prompt_for_paths(PathPromptOptions {
                        files: true,
                        directories: false,
                        multiple: true,
                        prompt: Some("Choose project files".into()),
                    });
                    cx.spawn(async move |this, cx| {
                        let result = match request.await {
                            Ok(Ok(Some(files))) => {
                                let dir = root.clone();
                                cx.background_spawn(async move { relative_files(&dir, files) })
                                    .await
                            }
                            Ok(Err(err)) => Err(err),
                            _ => return,
                        };
                        let _ = this.update(cx, |ui, cx| {
                            if !ui
                                .pickers
                                .get(&field)
                                .is_some_and(|p| p.state.entity_id() == source)
                                || std::path::Path::new(&ui.val("root", cx)) != root
                            {
                                return;
                            }
                            match result {
                                Ok(files) => {
                                    let refs = if field == Field::SharedFiles {
                                        &mut ui.edit.references
                                    } else {
                                        &mut ui.role_draft.references
                                    };
                                    for file in files {
                                        if !refs.contains(&file) {
                                            refs.push(file)
                                        }
                                    }
                                    ui.error = None;
                                }
                                Err(err) => ui.error = Some(format!("{err:#}")),
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                },
            ));
        }
        let focus = field == Field::Roles && self.focus_input.as_deref() == Some("roles");
        if focus {
            self.focus_input = None;
            let state = picker.state.clone();
            window.defer(cx, move |w, cx| state.update(cx, |s, cx| s.focus(w, cx)));
        }
        review::reveal(
            col()
                .gap_1()
                .child(hint(
                    format!("{} · {} selected", field.label(), selected.len()),
                    cx,
                ))
                .child(controls),
            focus,
            &self.editor_scroll,
        )
    }
}

#[cfg(debug_assertions)]
impl Ui {
    pub(super) fn focus_defaults(&self, window: &mut Window, cx: &mut App) {
        self.focus_picker(Field::Defaults, window, cx);
    }
    pub(super) fn focus_picker(&self, field: Field, window: &mut Window, cx: &mut App) {
        self.pickers[&field]
            .state
            .update(cx, |state, cx| state.focus(window, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::{relative_files, unique};
    use std::fs;

    #[test]
    fn file_selections_are_project_relative_and_cannot_escape() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir(&root).unwrap();
        let notes = root.join("two words.md");
        fs::write(&notes, "guidance").unwrap();
        let other = dir.path().join("other.md");
        fs::write(&other, "outside").unwrap();
        assert_eq!(
            relative_files(&root, vec![notes.clone()]).unwrap()[0].to_str(),
            Some("two words.md")
        );
        assert!(relative_files(&root, vec![notes, other]).is_err());
        assert_eq!(
            unique(["qa".into(), "local:qa".into(), "qa".into()]),
            ["qa", "local:qa"]
        );
    }
}
