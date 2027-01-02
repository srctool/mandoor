//! Single selection from a coordinator's suggestions. A configured model is
//! a hint, never proof of provider access. Keep arbitrary model IDs editable.
use super::*;
use gpui::component::{
    searchable_list::{SearchableListItem, SearchableVec},
    select::{Select, SelectEvent, SelectState},
};

#[derive(Clone, PartialEq, Eq)]
enum Value {
    Inherit,
    Id(String),
    Custom,
}

#[derive(Clone, PartialEq, Eq)]
struct Model {
    value: Value,
    title: String,
    icon: Icon,
}
impl Model {
    fn icon(adapter: &str, id: &str) -> Icon {
        match (adapter, id) {
            (MOCK, "simulation") => Icon::Bot,
            (CODEX, "default") => Icon::Terminal,
            _ => Icon::Cpu,
        }
    }
    fn label(&self) -> Div {
        row().min_w_0().gap_2().child(self.icon).child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(self.title.clone()),
        )
    }
}
impl SearchableListItem for Model {
    type Value = Value;
    fn title(&self) -> SharedString {
        self.title.clone().into()
    }
    fn matches(&self, query: &str) -> bool {
        // Searching an exact model ID should pick the explicit override,
        // even when the inherited value currently happens to be the same.
        let name = if self.value == Value::Inherit {
            "Inherit"
        } else {
            &self.title
        };
        name.to_lowercase().contains(&query.to_lowercase())
    }
    fn value(&self) -> &Value {
        &self.value
    }
    fn display_title(&self) -> Option<AnyElement> {
        Some(self.label().into_any_element())
    }
    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.label()
    }
}

type List = SearchableVec<Model>;
pub(super) struct Picker {
    items: Vec<Model>,
    selection: Entity<SelectState<List>>,
    custom: Entity<InputState>,
}
impl Picker {
    pub(super) fn value(&self, cx: &App) -> String {
        match self.selection.read(cx).selected_value() {
            Some(Value::Id(id)) => id.clone(),
            Some(Value::Custom) => self.custom.read(cx).value().to_string(),
            _ => String::new(),
        }
    }

    #[cfg(debug_assertions)]
    pub(super) fn focus(&self, w: &mut Window, cx: &mut App) {
        self.selection.update(cx, |state, cx| state.focus(w, cx));
    }

    #[cfg(debug_assertions)]
    pub(super) fn check_model(&self, model: &str, cx: &App) {
        let value = self.selection.read(cx).selected_value().unwrap();
        assert_eq!(self.value(cx), model);
        let item = self.items.iter().find(|i| &i.value == value).unwrap();
        assert_eq!(item.title, model);
        assert!(item.display_title().is_some());
        match model {
            "simulation" => assert!(matches!(item.icon, Icon::Bot)),
            _ => assert!(matches!(item.icon, Icon::Cpu)),
        }
    }

    #[cfg(debug_assertions)]
    pub(super) fn type_custom(&self, text: &str, w: &mut Window, cx: &mut App) {
        self.selection
            .update(cx, |s, cx| s.set_selected_value(&Value::Custom, w, cx));
        self.custom
            .update(cx, |s, cx| s.set_value(text.to_owned(), w, cx));
    }
}

pub(super) enum Slot {
    Project,
    Worker,
    Work(usize),
}

impl Ui {
    pub(super) fn model_field(
        &mut self,
        slot: Slot,
        seed: &str,
        window: &mut Window,
        cx: &mut Ctx,
    ) -> Div {
        let (key, agent, inherited, label) = match slot {
            Slot::Project => (
                "model".to_string(),
                self.val("agent", cx),
                String::new(),
                "Default model",
            ),
            Slot::Worker => {
                let agent = tasks::optional(self.val("role-agent", cx))
                    .unwrap_or_else(|| self.val("agent", cx));
                (
                    "role-model".into(),
                    agent,
                    self.val("model", cx),
                    "Worker model",
                )
            }
            Slot::Work(i) => (
                format!("model{i}"),
                self.val(&format!("agent{i}"), cx),
                seed.to_owned(),
                "Model",
            ),
        };
        let profile = self
            .view
            .coordinator
            .as_ref()
            .and_then(|c| c.agents.get(&agent));
        let adapter = profile.map_or(agent.as_str(), |a| a.adapter.as_str());
        let fallback = if adapter == MOCK {
            "simulation"
        } else {
            "default"
        };
        let default = profile
            .and_then(|a| a.model.as_deref())
            .or_else(|| {
                mandoor::providers::Provider::from_adapter(adapter)
                    .and_then(|p| self.view.provider_clis.get(&p))
                    .and_then(|s| s.model.as_deref())
            })
            .unwrap_or(fallback);
        let initial = match slot {
            Slot::Work(i) => self.work[i]
                .assignment
                .model
                .clone()
                .map_or(Value::Inherit, Value::Id),
            _ if seed.is_empty() => Value::Inherit,
            _ => Value::Id(seed.to_owned()),
        };
        let selected = match self.fields.get(&key) {
            Some(Field::Model(p)) => p
                .selection
                .read(cx)
                .selected_value()
                .cloned()
                .unwrap_or(Value::Inherit),
            _ => initial,
        };
        let resolve = if inherited.is_empty() {
            default
        } else {
            &inherited
        };
        let mut items = vec![Model {
            value: Value::Inherit,
            title: format!("Inherit · {resolve}"),
            icon: Model::icon(adapter, resolve),
        }];
        let mut ids = std::collections::BTreeSet::new();
        for id in std::iter::once(default)
            .chain(
                profile
                    .into_iter()
                    .flat_map(|p| p.models.iter().map(String::as_str)),
            )
            .chain([fallback])
            .chain(match &selected {
                Value::Id(id) => Some(id.as_str()),
                _ => None,
            })
        {
            if ids.insert(id) {
                items.push(Model {
                    value: Value::Id(id.into()),
                    title: id.into(),
                    icon: Model::icon(adapter, id),
                });
            }
        }
        items.push(Model {
            value: Value::Custom,
            title: "Custom model ID".into(),
            icon: Icon::Cpu,
        });
        let focus = self.focus_input.as_ref() == Some(&key);
        let field = self.fields.entry(key).or_insert_with(|| {
            let selection = cx.new(|cx| {
                let mut select =
                    SelectState::new(SearchableVec::new(items.clone()), None, window, cx)
                        .searchable(true);
                select.set_selected_value(&selected, window, cx);
                select
            });
            cx.subscribe(&selection, |_, _, _: &SelectEvent<List>, cx| cx.notify())
                .detach();
            let custom = cx.new(|cx| InputState::new(window, cx));
            cx.subscribe(&custom, |_, _, _: &InputEvent, cx| cx.notify())
                .detach();
            Field::Model(Picker {
                items: items.clone(),
                selection,
                custom,
            })
        });
        let Field::Model(picker) = field else {
            unreachable!()
        };
        if picker.items != items {
            picker.items = items;
            picker.selection.update(cx, |s, cx| {
                s.set_items(SearchableVec::new(picker.items.clone()), window, cx);
                s.set_selected_value(&selected, window, cx);
            });
        }
        if focus {
            self.focus_input = None;
            let state = picker.selection.clone();
            window.defer(cx, move |w, cx| state.update(cx, |s, cx| s.focus(w, cx)));
        }
        review::reveal(
            col().gap_1().flex_1().min_w_0().child(hint(label, cx)),
            focus,
            &self.editor_scroll,
        )
        .child(
            Select::new(&picker.selection)
                .accessibility_label(label)
                .search_placeholder("Search models")
                .menu_max_h(px(240.)),
        )
        .when(selected == Value::Custom, |d| {
            d.child(Input::new(&picker.custom))
        })
    }
}
