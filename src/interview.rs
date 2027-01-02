//! Finds what a Plan or Task brief leaves open, so the user is asked only
//! about that. It reads explicit marks and saved open questions. It does not
//! judge the meaning of a brief, and it never answers or approves anything.
use crate::{
    engine::Id,
    memory::{Kind, Note, Recalled},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const ANSWER: &str = "Answer: ";
/// Connects a saved decision to the question it settles.
const SETTLES: &str = "Answers: ";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub text: String,
    /// What the brief says. Nothing is saved until the user starts the task.
    pub answer: Option<String>,
    /// The saved note that raised it or already settled it.
    pub note: Option<Id>,
}

/// Lines outside code blocks, with their position in the brief.
fn lines(brief: &str) -> Vec<(usize, &str)> {
    let mut code = false;
    brief
        .lines()
        .enumerate()
        .filter(|(_, line)| {
            let fence = line.trim_start().starts_with("```");
            code ^= fence;
            !code && !fence && !line.trim().is_empty()
        })
        .collect()
}
fn plain(line: &str) -> &str {
    line.trim().trim_start_matches(['-', '*', '•']).trim_start()
}
fn same(a: &str, b: &str) -> bool {
    plain(a).to_lowercase() == plain(b).to_lowercase()
}
fn marked(line: &str, request: &str) -> bool {
    // The first line is the request itself, even when it is a question. An
    // answer carried over from Ask can repeat it.
    let repeated = request.ends_with('?') && line.contains(request);
    (!repeated && line.ends_with('?'))
        || line.contains("???")
        || line
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| matches!(word, "TBD" | "TBC"))
}

/// Compare explicit values and opposite requirements. Never copy the saved value into the brief
/// or silently change the decision that supplied it.
#[derive(Default)]
pub struct Conflict {
    pub requested: Vec<String>,
    pub saved: Vec<(Id, String)>,
    /// What the instructions of single work items say, by position.
    pub assigned: Vec<(usize, String)>,
}
impl Conflict {
    /// Every value that somebody stated, with the items whose instructions
    /// say something else.
    pub fn options(&self) -> Vec<(String, Vec<usize>)> {
        let mut values: Vec<&String> = vec![];
        for value in self.shared().chain(self.assigned.iter().map(|(_, v)| v)) {
            if !values.contains(&value) {
                values.push(value);
            }
        }
        let others = |value: &String| {
            let mut items: Vec<_> = (self.assigned.iter())
                .filter(|(_, v)| v != value)
                .map(|(item, _)| *item)
                .collect();
            items.dedup();
            items
        };
        values.into_iter().map(|v| (v.clone(), others(v))).collect()
    }
    /// The one value for everybody else, and the items that differ from it.
    pub fn exceptions(&self) -> Option<(String, Vec<(usize, String)>)> {
        let value = self.shared().next()?;
        let differ: Vec<_> = (self.assigned.iter())
            .filter(|(_, v)| v != value)
            .cloned()
            .collect();
        (!differ.is_empty() && self.shared().all(|v| v == value)).then(|| (value.clone(), differ))
    }
    fn shared(&self) -> impl Iterator<Item = &String> {
        self.requested
            .iter()
            .chain(self.saved.iter().map(|(_, v)| v))
    }
    fn open(&self) -> bool {
        let differs = |v: &String| self.shared().any(|other| other != v);
        // Two items may each have their own value when nobody states a shared one.
        self.assigned.iter().any(|(_, v)| differs(v))
            || (!self.saved.is_empty() && self.shared().next().is_some_and(differs))
    }
}

/// An explicit rule at the start of a line, and its opposite.
const RULES: [(&str, &str, &str); 6] = [
    ("must not ", "No", "Must "),
    ("never ", "No", "Must "),
    ("must ", "Yes", "Never "),
    ("tidak boleh ", "No", "Harus "),
    ("jangan ", "No", "Harus "),
    ("harus ", "Yes", "Jangan "),
];
struct Statement {
    key: String,
    question: String,
    value: String,
}
/// Only compare the same named field or the same action with an explicit
/// opposite polarity. Never infer intent from shared words.
fn statement(line: &str) -> Option<Statement> {
    let text = plain(line);
    let lower = text.to_lowercase();
    for (prefix, value, _) in RULES {
        if lower.starts_with(prefix) {
            // Preserve capitalization in paths, identifiers and quoted values.
            let action = text
                .get(prefix.len()..)?
                .trim()
                .trim_end_matches('.')
                .trim_end();
            if action.is_empty() || action.len() > 160 || action.ends_with('?') {
                return None;
            }
            return Some(Statement {
                key: format!("action:{action}"),
                question: format!("Should this task {action}?"),
                value: value.into(),
            });
        }
    }
    let (key, value) = text.split_once(": ").or_else(|| text.split_once(" = "))?;
    let (key, value) = (key.trim(), value.trim());
    if key.is_empty()
        || key.len() > 64
        || value.is_empty()
        || key.eq_ignore_ascii_case("answer")
        || !key
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
    {
        return None;
    }
    Some(Statement {
        key: format!("field:{}", key.to_lowercase()),
        question: format!("Which value should this task use for {key}?"),
        value: value.into(),
    })
}

pub fn conflicts(brief: &str, items: &[&str], notes: &[Recalled]) -> BTreeMap<String, Conflict> {
    enum Source {
        Brief,
        Note(Id),
        Item(usize),
    }
    let mut fields = BTreeMap::<String, (String, Conflict)>::new();
    let mut collect = |source: Source, text: &str| {
        for (_, line) in lines(text) {
            let Some(Statement {
                key,
                question,
                value,
            }) = statement(line)
            else {
                continue;
            };
            let (_, conflict) = fields
                .entry(key)
                .or_insert_with(|| (question, Conflict::default()));
            match source {
                Source::Brief if !conflict.requested.contains(&value) => {
                    conflict.requested.push(value)
                }
                Source::Note(id) if !conflict.saved.contains(&(id, value.clone())) => {
                    conflict.saved.push((id, value))
                }
                Source::Item(item) if !conflict.assigned.contains(&(item, value.clone())) => {
                    conflict.assigned.push((item, value))
                }
                _ => {}
            }
        }
    };
    collect(Source::Brief, brief);
    for note in notes.iter().filter(|n| {
        n.used && !n.expired && matches!(n.entry.kind, Kind::Decision | Kind::Constraint)
    }) {
        collect(Source::Note(note.entry.id), &note.entry.text);
    }
    for (item, text) in items.iter().enumerate() {
        collect(Source::Item(item), text);
    }
    fields.into_values().filter(|(_, c)| c.open()).collect()
}

/// The same instructions with the chosen value wherever they answer this
/// question. Other lines and code blocks stay.
pub fn settle(instructions: &str, question: &str, value: &str) -> String {
    let places: Vec<_> = lines(instructions)
        .into_iter()
        .filter(|(_, line)| {
            statement(line).is_some_and(|s| same(&s.question, question) && s.value != value)
        })
        .map(|(at, _)| at)
        .collect();
    let rewrite = |line: &str| {
        let text = plain(line);
        let start = line.len() - line.trim_start().len();
        let start = start + line[start..].find(text).unwrap_or_default();
        let lower = text.to_lowercase();
        if let Some((prefix, _, opposite)) = RULES.iter().find(|(p, ..)| lower.starts_with(p)) {
            return format!("{}{opposite}{}", &line[..start], &text[prefix.len()..]);
        }
        let old = statement(line).map_or(0, |s| s.value.len());
        format!("{}{value}", &line[..line.trim_end().len() - old])
    };
    instructions
        .lines()
        .enumerate()
        .map(|(at, line)| {
            if places.contains(&at) {
                rewrite(line)
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Instructions that say something else than an answer and that the answer
/// does not mention. The worker would receive both.
pub(crate) fn overruled(
    draft: &crate::engine::Draft,
    questions: &[Question],
) -> Vec<(usize, String)> {
    let words = |text: &str| -> Vec<String> {
        text.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let mentions = |answer: &str, value: &str| {
        let (answer, value) = (words(answer), words(value));
        value.is_empty() || answer.windows(value.len()).any(|part| part == value)
    };
    let mut found = vec![];
    for (item, job) in draft.work.iter().enumerate() {
        for (_, line) in lines(&job.assignment.instructions) {
            let Some(said) = statement(line) else {
                continue;
            };
            let answer = questions
                .iter()
                .find(|q| same(&q.text, &said.question))
                .and_then(|q| q.answer.as_ref());
            if answer.is_some_and(|answer| !mentions(answer, &said.value)) {
                found.push((item, plain(line).to_owned()));
            }
        }
    }
    found
}

/// Everything asked about this brief, answered or not. Empty for a clear one.
pub fn questions(brief: &str, items: &[&str], notes: &[Recalled]) -> Vec<Question> {
    let lines = lines(brief);
    let request = lines.first().map_or("", |(_, line)| plain(line));
    let used = || notes.iter().filter(|n| n.used);
    let mut found: Vec<Question> = vec![];
    for (i, (_, line)) in lines.iter().enumerate() {
        let text = plain(line);
        if text.starts_with(ANSWER.trim_end()) || found.iter().any(|q| same(&q.text, text)) {
            continue;
        }
        let answer = lines
            .get(i + 1)
            .and_then(|(_, next)| plain(next).strip_prefix(ANSWER.trim_end()))
            .map(|a| a.trim().to_owned())
            .filter(|a| !a.is_empty());
        let about = |n: &&Recalled| {
            same(&n.entry.text, text)
                || n.entry
                    .why
                    .strip_prefix(SETTLES)
                    .is_some_and(|q| same(q, text))
        };
        let note = used().find(about);
        // A saved decision settles the question while its files are unchanged.
        let settled = note.is_some_and(|n| n.entry.kind != Kind::Question && n.stale.is_empty());
        if answer.is_some() || (marked(text, request) && !settled) {
            found.push(Question {
                text: text.into(),
                answer,
                note: note.map(|n| n.entry.id),
            });
        }
    }
    for note in used().filter(|n| n.entry.kind == Kind::Question) {
        let text = note.entry.text.split_whitespace().collect::<Vec<_>>();
        let text = text.join(" ");
        if !found.iter().any(|q| same(&q.text, &text)) {
            found.push(Question {
                text,
                answer: None,
                note: Some(note.entry.id),
            });
        }
    }
    for text in conflicts(brief, items, notes).into_keys() {
        if !found.iter().any(|q| same(&q.text, &text)) {
            found.push(Question {
                text,
                answer: None,
                note: None,
            });
        }
    }
    found
}

pub fn instructions(draft: &crate::engine::Draft) -> Vec<&str> {
    (draft.work.iter())
        .map(|w| w.assignment.instructions.as_str())
        .collect()
}

/// A required decision belongs to the draft. Removing its marker or
/// excluding the note that raised it is not an answer. Keep the original
/// wording as the stable key so the user can still mark it optional.
pub(crate) fn for_draft(draft: &crate::engine::Draft, notes: &[Recalled]) -> Vec<Question> {
    let mut found = questions(&draft.description, &instructions(draft), notes);
    for text in &draft.required {
        if let Some(q) = found.iter_mut().find(|q| same(&q.text, text)) {
            q.text.clone_from(text);
        } else {
            found.push(Question {
                text: text.clone(),
                answer: None,
                note: None,
            });
        }
    }
    found
}

/// Put an answer below its question, in text the user can still edit.
pub fn answer(brief: &str, question: &str, answer: &str) -> String {
    let answer = answer.split_whitespace().collect::<Vec<_>>().join(" ");
    let answer = format!("{ANSWER}{answer}");
    let at = lines(brief)
        .into_iter()
        .find(|(_, line)| same(line, question))
        .map(|(at, _)| at);
    let mut out: Vec<&str> = brief.lines().collect();
    match at {
        Some(at) => out.insert(at + 1, &answer),
        None => out.extend(["", question, &answer]),
    }
    out.join("\n")
}

/// The confirmed answers as decisions. Each replaces the note it settles.
pub(crate) fn decisions(questions: &[Question], notes: &[Recalled]) -> Vec<Note> {
    questions
        .iter()
        .filter_map(|q| {
            let old = notes.iter().find(|n| Some(n.entry.id) == q.note);
            Some(Note {
                files: old
                    .map(|n| n.entry.files.iter().map(|f| f.path.clone()).collect())
                    .unwrap_or_default(),
                id: q.note,
                text: q.answer.clone()?,
                why: format!("{SETTLES}{}", q.text),
                ..Default::default()
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::Entry;

    fn note(id: Id, kind: Kind, text: &str, why: &str) -> Recalled {
        Recalled {
            entry: Entry {
                id,
                kind,
                text: text.into(),
                why: why.into(),
                task: None,
                revision: None,
                saved: 0,
                files: vec![],
            },
            stale: vec![],
            used: true,
            expired: false,
        }
    }
    fn open(brief: &str, notes: &[Recalled]) -> Vec<String> {
        questions(brief, &[], notes)
            .into_iter()
            .filter(|q| q.answer.is_none())
            .map(|q| q.text)
            .collect()
    }

    #[test]
    fn conflicting_fields_ask_once_and_leave_the_project_decision_intact() {
        let brief =
            "Export CSV\nPagination: all matching orders\n- Pagination: all matching orders";
        let mut decision = note(7, Kind::Decision, "pagination: current page", "");
        let constraint = note(8, Kind::Constraint, "Pagination: first 100 rows", "");
        let notes = [decision.clone(), constraint];
        let questions_before = questions(brief, &[], &notes);
        assert_eq!(questions_before.len(), 1);
        let key = &questions_before[0].text;
        let conflict = &conflicts(brief, &[], &notes)[key];
        assert_eq!(conflict.requested, ["all matching orders"]);
        assert_eq!(conflict.saved.len(), 2);
        let answered = answer(brief, key, "All pages except archived orders");
        assert!(open(&answered, &notes).is_empty());
        assert!(!answered.contains("current page"));
        let saved = decisions(&questions(&answered, &[], &notes), &notes);
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].id, None);
        let fenced = "Export CSV\n```\nPagination: all\n```";
        assert!(open(fenced, &notes[..1]).is_empty());
        let unrelated = conflicts(fenced, &[], &notes);
        assert_eq!(unrelated.len(), 1);
        assert!(unrelated.values().next().unwrap().requested.is_empty());
        assert!(
            open(
                "Export CSV\nPagination: current page",
                std::slice::from_ref(&decision)
            )
            .is_empty()
        );
        decision.used = false;
        assert!(open(brief, &[decision]).is_empty());
    }

    #[test]
    fn contradictory_recalled_sources_and_opposite_rules_need_one_review() {
        let first = note(
            1,
            Kind::Decision,
            "Pagination: all pages\nMust include archived orders.",
            "",
        );
        let second = note(
            2,
            Kind::Constraint,
            "pagination = current page\nNever include archived orders.",
            "",
        );
        let notes = [first, second];
        let brief = "Export orders";
        let issues = conflicts(brief, &[], &notes);
        assert_eq!(issues.len(), 2);
        assert!(
            issues
                .values()
                .all(|c| c.requested.is_empty() && c.saved.len() == 2)
        );
        let question = "Should this task include archived orders?";
        assert_eq!(
            issues[question].saved,
            [(1, "Yes".into()), (2, "No".into())]
        );
        assert_eq!(open(&answer(brief, question, "No"), &notes).len(), 1);
        assert!(
            conflicts(
                "Export orders\nMust include archived orders.",
                &[],
                &notes[..1]
            )
            .is_empty()
        );
        assert_eq!(
            conflicts(
                "Export orders\nMust not include archived orders.",
                &[],
                &notes[..1]
            )
            .len(),
            1
        );
        let mut excluded = notes;
        excluded[1].expired = true;
        assert!(conflicts(brief, &[], &excluded).is_empty());
        assert!(
            conflicts(
                "Export orders\n```\nNever include archived orders.\n```",
                &[],
                &excluded
            )
            .is_empty()
        );
    }
    #[test]
    fn only_marked_gaps_are_asked() {
        for clear in [
            "Add rounding to invoices\nAccept: totals match the ledger",
            "How should we split this module?",
            "Fix the parser\n```\nlet x = a?\nTBD\n```",
            "Rename TBDs in the list",
            "Where are retries?\nMock answer\nQuestion · Where are retries?",
        ] {
            assert!(open(clear, &[]).is_empty(), "{clear}");
        }
        assert_eq!(
            open(
                "Add rounding\n- Accept: TBD\n* Which currency?\nKeep the API",
                &[]
            ),
            ["Accept: TBD", "Which currency?"]
        );
    }

    #[test]
    fn answers_stay_in_the_brief_and_become_linked_decisions() {
        let question = note(4, Kind::Question, "Who signs refunds?", "");
        let notes = [question];
        let brief = "Add refunds\n- Which currency?\nKeep the API";
        assert_eq!(
            open(brief, &notes),
            ["Which currency?", "Who signs refunds?"]
        );
        let brief = answer(brief, "Which currency?", " The\ncustomer's ");
        let brief = answer(&brief, "Who signs refunds?", "Finance");
        assert_eq!(
            brief,
            "Add refunds\n- Which currency?\nAnswer: The customer's\nKeep the API\n\nWho signs refunds?\nAnswer: Finance"
        );
        let all = questions(&brief, &[], &notes);
        assert!(open(&brief, &notes).is_empty());
        let saved = decisions(&all, &notes);
        assert_eq!(saved[0].id, None);
        assert_eq!(saved[0].text, "The customer's");
        assert_eq!(saved[1].id, Some(4), "The answer replaces the question");
    }

    #[test]
    fn a_saved_decision_settles_the_same_question_until_its_files_change() {
        let brief = "Add refunds\nWhich currency?";
        let mut saved = note(
            1,
            Kind::Decision,
            "The customer's",
            "Answers: which currency?",
        );
        assert!(open(brief, std::slice::from_ref(&saved)).is_empty());
        saved.stale = vec!["billing.md".into()];
        assert_eq!(
            open(brief, std::slice::from_ref(&saved)),
            ["Which currency?"]
        );
        saved.stale.clear();
        saved.used = false;
        assert_eq!(open(brief, &[saved]), ["Which currency?"]);
    }

    #[test]
    fn an_instruction_against_the_brief_is_asked_once_with_its_effects() {
        let brief = "Export orders\nPagination: all pages";
        let items = [
            "Add the endpoint",
            "Show a button\n- Pagination: current page  ",
            "pagination: current page\nColor: red",
            "Color: blue",
        ];
        let notes = [note(7, Kind::Decision, "Pagination: all pages", "")];
        let found = conflicts(brief, &items, &notes);
        // Two items may have their own color. Nobody stated a shared one.
        assert_eq!(found.len(), 1);
        let (question, conflict) = found.into_iter().next().unwrap();
        assert_eq!(
            conflict.options(),
            [
                ("all pages".into(), vec![1, 2]),
                ("current page".into(), vec![])
            ]
        );
        let (shared, exceptions) = conflict.exceptions().unwrap();
        assert_eq!(shared, "all pages");
        assert_eq!(exceptions.len(), 2);
        assert_eq!(questions(brief, &items, &notes).len(), 1);

        assert_eq!(
            settle(items[1], &question, "all pages"),
            "Show a button\n- Pagination: all pages"
        );
        assert_eq!(settle(items[3], &question, "all pages"), items[3]);
        let fenced = "```\nPagination: current page\n```";
        assert_eq!(settle(fenced, &question, "all pages"), fenced);

        let mut draft = crate::engine::Draft {
            description: answer(brief, &question, "all pages"),
            work: items
                .map(|text| crate::engine::Work {
                    assignment: crate::config::Assignment {
                        instructions: text.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                })
                .into(),
            ..Default::default()
        };
        // An answer that ignores an instruction is not silent about it.
        let asked = for_draft(&draft, &notes);
        assert!(asked.iter().all(|q| q.answer.is_some()));
        let left: Vec<_> = overruled(&draft, &asked).into_iter().map(|o| o.0).collect();
        assert_eq!(left, [1, 2]);
        draft.description = answer(
            brief,
            &question,
            "All pages. Exception for the app: current page",
        );
        assert!(overruled(&draft, &for_draft(&draft, &notes)).is_empty());
    }

    #[test]
    fn a_rule_turns_around_in_its_own_language() {
        for (line, turned, value) in [
            ("- Never include drafts.", "- Must include drafts.", "Yes"),
            ("must include drafts", "Never include drafts", "No"),
            ("  Jangan hapus arsip", "  Harus hapus arsip", "Yes"),
        ] {
            let question = statement(line).unwrap().question;
            assert_eq!(settle(line, &question, value), turned);
            assert_eq!(settle(turned, &question, value), turned);
        }
    }
}
