//! `@` references in the prompt. The prompt text is the only source: a file
//! counts as referenced while its `@path` matches the selected project.
use super::*;
use std::{ops::Range, path::Path};

/// Enough for large repositories while keeping each lookup immediate.
const MAX_FILES: usize = 20_000;
const SHOWN: usize = 8;

#[derive(Default)]
pub(super) struct Mentions {
    /// Files of one project, listed after the first `@`.
    files: Option<(Id, Vec<String>)>,
    loading: Option<Id>,
    picked: usize,
    /// Start of the `@` whose list was closed with Escape.
    closed: Option<usize>,
}

/// Hidden and ignored files stay out. Links are not followed.
fn list(root: &Path) -> Vec<String> {
    ignore::WalkBuilder::new(root)
        .require_git(false)
        .sort_by_file_name(|a, b| a.cmp(b))
        .build()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_some_and(|t| t.is_file()))
        .filter_map(|entry| {
            let path = entry.path().strip_prefix(root).ok()?.to_str()?;
            Some(path.replace(std::path::MAIN_SEPARATOR, "/"))
        })
        .take(MAX_FILES)
        .collect()
}

/// An `@` inside a word, such as an email address, is ordinary text.
fn starts(text: &str) -> impl Iterator<Item = usize> + '_ {
    text.match_indices('@').map(|(at, _)| at).filter(|at| {
        text[..*at]
            .chars()
            .next_back()
            .is_none_or(|c| c.is_whitespace() || "([{\"'`,;:".contains(c))
    })
}
fn ends(rest: &str) -> bool {
    let mut next = rest.chars();
    match next.next() {
        Some('.') => next.next().is_none_or(|c| !c.is_alphanumeric()),
        Some(c) => !c.is_alphanumeric() && !"_-/\\".contains(c),
        None => true,
    }
}
fn matched<'a>(rest: &str, files: &'a [String]) -> Option<&'a String> {
    files
        .iter()
        .filter(|file| rest.strip_prefix(file.as_str()).is_some_and(ends))
        .max_by_key(|file| file.len())
}
/// Referenced files in prompt order, each once.
fn find(text: &str, files: &[String]) -> Vec<String> {
    let mut found: Vec<String> = vec![];
    for file in starts(text).filter_map(|at| matched(&text[at + 1..], files)) {
        if !found.contains(file) {
            found.push(file.clone());
        }
    }
    found
}
/// Words that look like a path but match no file. Other uses of `@` are common
/// in prompts, so this only informs.
fn unknown(text: &str, files: &[String]) -> Vec<String> {
    starts(text)
        .filter(|at| matched(&text[at + 1..], files).is_none())
        .filter_map(|at| {
            let word = text[at..].split_whitespace().next()?;
            let word = word.trim_end_matches(|c: char| !c.is_alphanumeric());
            word.contains(['/', '.']).then(|| word.to_owned())
        })
        .collect()
}
/// The `@word` being typed directly before the cursor.
fn typed(text: &str, cursor: usize) -> Option<Range<usize>> {
    let before = text.get(..cursor)?;
    let at = starts(before).last()?;
    (!before[at..].contains(char::is_whitespace)).then_some(at..cursor)
}
fn suggest<'a>(files: &'a [String], query: &str) -> Vec<&'a String> {
    let query = query.to_lowercase();
    let mut ranked: Vec<_> = files
        .iter()
        .filter_map(|file| {
            let path = file.to_lowercase();
            let name = path.rsplit('/').next().unwrap_or(&path);
            let rank = if name.starts_with(&query) {
                0
            } else if name.contains(&query) {
                1
            } else if path.contains(&query) {
                2
            } else {
                return None;
            };
            Some((rank, file))
        })
        .collect();
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked
        .into_iter()
        .take(SHOWN)
        .map(|(_, file)| file)
        .collect()
}
/// Keep the words and drop the reference.
fn unlink(text: &str, file: &str, files: &[String]) -> String {
    let mut out = String::new();
    let mut from = 0;
    for at in starts(text) {
        if matched(&text[at + 1..], files).is_some_and(|f| f == file) {
            out.push_str(&text[from..at]);
            from = at + 1;
        }
    }
    out.push_str(&text[from..]);
    out
}

impl Ui {
    // There is only one open composer. An update or follow-up belongs
    // to the original task, even when New Task last used another project.
    fn mention_target(&self) -> (&'static str, Option<Id>) {
        match &self.steering {
            Some(open) => (
                "steer-text",
                self.view.state.tasks.get(&open.task).map(|t| t.project),
            ),
            None => ("description", Some(self.new_project)),
        }
    }
    pub(super) fn prompt_state(&self) -> Option<Entity<TextareaState>> {
        match self.fields.get(self.mention_target().0)? {
            Field::Multi(state) => Some(state.clone()),
            Field::Line(_) | Field::Model(_) => None,
        }
    }
    pub(super) fn project_files(&self) -> Option<&[String]> {
        self.mentions
            .files
            .as_ref()
            .filter(|(id, _)| Some(*id) == self.mention_target().1)
            .map(|(_, files)| files.as_slice())
    }
    /// Files to send with the prompt. Err while the list is still loading.
    pub(super) fn references(&self, cx: &App) -> Result<Vec<std::path::PathBuf>> {
        let text = self.val(self.mention_target().0, cx);
        if starts(&text).next().is_none() {
            return Ok(vec![]);
        }
        let files = self
            .project_files()
            .context("Project files are still loading. Try again in a moment.")?;
        Ok(find(&text, files).into_iter().map(Into::into).collect())
    }
    fn load_files(&mut self, cx: &mut Ctx) {
        let Some(id) = self.mention_target().1 else {
            return;
        };
        if self.project_files().is_some() || self.mentions.loading == Some(id) {
            return;
        }
        let Some(root) = self.view.state.projects.get(&id).map(|p| p.root.clone()) else {
            return;
        };
        self.mentions.loading = Some(id);
        cx.spawn(async move |this, cx| {
            let files = cx.background_spawn(async move { list(&root) }).await;
            let _ = this.update(cx, |ui, cx| {
                if ui.mentions.loading == Some(id) {
                    ui.mentions.loading = None;
                    ui.mentions.files = Some((id, files));
                    cx.notify();
                }
            });
        })
        .detach();
    }
    /// The open list: the typed range and its suggestions.
    pub(super) fn open_mention(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<(Range<usize>, Vec<String>)> {
        let state = self.prompt_state()?;
        let state = state.read(cx);
        if !state.focus_handle(cx).is_focused(window) {
            return None;
        }
        let text = state.value();
        let range = typed(&text, state.cursor())?;
        if self.mentions.closed == Some(range.start) {
            return None;
        }
        let found = suggest(self.project_files()?, &text[range.start + 1..range.end]);
        (!found.is_empty()).then(|| (range, found.into_iter().cloned().collect()))
    }
    fn insert_mention(&mut self, file: Option<String>, window: &mut Window, cx: &mut Ctx) {
        let Some((range, found)) = self.open_mention(window, cx) else {
            return;
        };
        let picked = self.mentions.picked.min(found.len() - 1);
        let file = file.unwrap_or_else(|| found[picked].clone());
        self.mentions.picked = 0;
        if let Some(state) = self.prompt_state() {
            state.update(cx, |state, cx| {
                state.set_selected_range(range, cx);
                state.replace(format!("@{file} "), window, cx);
            });
        }
        cx.notify();
    }
    /// The prompt with its file list, references and keyboard handling.
    pub(super) fn prompt_field(&mut self, window: &mut Window, cx: &mut Ctx) -> Div {
        let seed = self.prompt_seed.clone();
        self.reference_field("Prompt", &seed, window, cx)
    }
    pub(super) fn reference_field(
        &mut self,
        label: &str,
        seed: &str,
        window: &mut Window,
        cx: &mut Ctx,
    ) -> Div {
        let (field, _) = self.mention_target();
        let input = self.field(field, label, seed, true, window, cx);
        let text = self.val(field, cx);
        if starts(&text).next().is_none() {
            self.mentions.closed = None;
            return input;
        }
        self.load_files(cx);
        let mut body = col().gap_1();
        let Some((range, found)) = self.open_mention(window, cx) else {
            return body.child(input).child(self.reference_list(&text, cx));
        };
        let last = found.len() - 1;
        let picked = self.mentions.picked.min(last);
        let start = range.start;
        let mut menu = panel(cx).p_1().gap_0();
        for (i, file) in found.into_iter().enumerate() {
            let t = cx.theme();
            let label = file.clone();
            menu = menu.child(
                div()
                    .id(("mention", i))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .text_size(px(12.))
                    .cursor_pointer()
                    .when(i == picked, |d| {
                        d.bg(t.accent).text_color(t.accent_foreground)
                    })
                    .hover(|d| d.bg(t.accent))
                    .child(label)
                    // Mouse down would otherwise move focus and close the list.
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |ui, _, window, cx| {
                            cx.stop_propagation();
                            window.prevent_default();
                            ui.insert_mention(Some(file.clone()), window, cx)
                        }),
                    ),
            );
        }
        body = body
            .key_context(MENTIONS)
            .on_action(cx.listener(move |ui, _: &NextFile, _, cx| {
                ui.mentions.picked = if picked == last { 0 } else { picked + 1 };
                cx.notify();
            }))
            .on_action(cx.listener(move |ui, _: &PreviousFile, _, cx| {
                ui.mentions.picked = picked.checked_sub(1).unwrap_or(last);
                cx.notify();
            }))
            .on_action(
                cx.listener(|ui, _: &InsertFile, window, cx| ui.insert_mention(None, window, cx)),
            )
            .on_action(cx.listener(move |ui, _: &CloseFiles, _, cx| {
                ui.mentions.closed = Some(start);
                cx.notify();
            }));
        body.child(input)
            .child(menu)
            .child(self.reference_list(&text, cx))
    }
    fn reference_list(&self, text: &str, cx: &Ctx) -> Div {
        let Some(files) = self.project_files() else {
            return row().child(hint("Loading project files…", cx));
        };
        let mut list = row().flex_wrap();
        for file in find(text, files) {
            let label = format!("Remove reference {file}");
            list = list.child(
                control(format!("reference-{file}"), label, cx)
                    .px_2()
                    .h(px(24.))
                    .gap_1()
                    .rounded_md()
                    .text_size(px(12.))
                    .bg(cx.theme().secondary)
                    .child(file.clone())
                    .child("×")
                    .on_click(cx.listener(move |ui, _, window, cx| {
                        let (Some(state), Some(files)) = (ui.prompt_state(), ui.project_files())
                        else {
                            return;
                        };
                        let text = unlink(&state.read(cx).value(), &file, files);
                        state.update(cx, |state, cx| state.set_value(text, window, cx));
                        cx.notify();
                    })),
            );
        }
        let missing = unknown(text, files);
        if !missing.is_empty() {
            list = list.child(
                hint(
                    format!("No project file matches {}", missing.join(", ")),
                    cx,
                )
                .text_color(cx.theme().warning),
            );
        }
        if files.len() == MAX_FILES {
            list = list.child(hint(
                format!("Only the first {MAX_FILES} files are listed"),
                cx,
            ));
        }
        list
    }
}

#[cfg(test)]
mod tests {
    use super::{find, list, suggest, typed, unknown, unlink};
    use std::fs;

    #[test]
    fn references_follow_the_prompt_text() {
        let files = ["src/main.rs", "src/main.rs.bak", "two words.md", "a.md"]
            .map(String::from)
            .to_vec();
        let text = "Fix @src/main.rs. Compare (@two words.md) and @src/main.rs.bak, not me@a.md \
                    or @src/main.rs again. See @src/gone.rs and @Override";
        assert_eq!(
            find(text, &files),
            ["src/main.rs", "two words.md", "src/main.rs.bak"]
        );
        assert_eq!(unknown(text, &files), ["@src/gone.rs"]);
        let text = unlink("@a.md then @src/main.rs, @a.md", "a.md", &files);
        assert_eq!(text, "a.md then @src/main.rs, a.md");
        assert_eq!(find(&text, &files), ["src/main.rs"]);
    }

    #[test]
    fn the_list_opens_only_for_the_word_at_the_cursor() {
        assert_eq!(typed("Fix @ma", 7), Some(4..7));
        assert_eq!(typed("é @", "é @".len()), Some(3..4));
        for (text, cursor) in [("me@ma", 5), ("@ma then", 8), ("Fix @ma", 3), ("é@", 1)] {
            assert_eq!(typed(text, cursor), None, "{text}");
        }
        let files = ["docs/main.md", "lib/remain.rs", "main/a.rs", "src/Main.rs"]
            .map(String::from)
            .to_vec();
        assert_eq!(
            suggest(&files, "main"),
            ["docs/main.md", "src/Main.rs", "lib/remain.rs", "main/a.rs"]
        );
        assert!(suggest(&files, "zzz").is_empty());
    }

    #[test]
    fn listing_skips_ignored_hidden_and_linked_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir(root.join("build")).unwrap();
        fs::write(dir.path().join("outside.md"), "secret").unwrap();
        for (file, text) in [
            (".gitignore", "build\n"),
            (".env", "TOKEN=example"),
            ("build/out.txt", ""),
            ("src/main.rs", ""),
            ("notes.md", ""),
        ] {
            fs::write(root.join(file), text).unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.path().join("outside.md"), root.join("link.md")).unwrap();
        assert_eq!(list(&root), ["notes.md", "src/main.rs"]);
    }
}
