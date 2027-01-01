//! Finds what a Plan or Task brief leaves open, so the user is asked only
//! about that. It reads explicit marks and saved open questions. It does not
//! judge the meaning of a brief, and it never answers or approves anything.
use crate::{
    engine::Id,
    memory::{Kind, Note, Recalled},
};
use serde::{Deserialize, Serialize};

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

/// Everything asked about this brief, answered or not. Empty for a clear one.
pub fn questions(brief: &str, notes: &[Recalled]) -> Vec<Question> {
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
                saved: 0,
                files: vec![],
            },
            stale: vec![],
            used: true,
            expired: false,
        }
    }
    fn open(brief: &str, notes: &[Recalled]) -> Vec<String> {
        questions(brief, notes)
            .into_iter()
            .filter(|q| q.answer.is_none())
            .map(|q| q.text)
            .collect()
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
        let all = questions(&brief, &notes);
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
}
