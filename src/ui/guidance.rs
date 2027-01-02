//! Hints for the mode selector. Never change the mode or plan from a guess.
use super::{CODEX, MOCK, RunMode};

fn suggestion(brief: &str) -> Option<RunMode> {
    let first_line = brief.trim().lines().next()?;
    let first = first_line
        .split_whitespace()
        .next()?
        .trim_end_matches([':', ',', '?'])
        .to_ascii_lowercase();
    match first.as_str() {
        "plan" | "outline" | "propose" | "rencanakan" | "rencana" | "susun" => Some(RunMode::Plan),
        "why" | "what" | "where" | "how" | "explain" | "apa" | "apakah" | "kenapa" | "mengapa"
        | "bagaimana" | "jelaskan" => Some(RunMode::Ask),
        "fix" | "implement" | "add" | "update" | "perbaiki" | "tambahkan" | "terapkan" | "ubah"
            if !first_line.ends_with('?') =>
        {
            Some(RunMode::Task)
        }
        _ => None,
    }
}

pub(super) fn mode_hint(mode: RunMode, brief: &str) -> String {
    let description = match mode {
        RunMode::Ask => "Ask a read-only question. A live Codex request needs your review.",
        RunMode::Plan => "Draft steps and checks without making project changes.",
        RunMode::Task => {
            "Review the simulation before starting. Edit scenarios can write in Git worktrees."
        }
    };
    match suggestion(brief).filter(|&proposed| proposed != mode) {
        Some(RunMode::Ask) => format!("{description} For an explanation, consider Ask."),
        Some(RunMode::Plan) => format!("{description} For a proposal, consider Plan."),
        Some(RunMode::Task) => {
            format!("{description} To try the change in simulation, consider Task.")
        }
        None => description.into(),
    }
}

pub(super) fn execution_label<'a>(adapters: impl Iterator<Item = &'a str>) -> &'static str {
    let (mut live, mut simulated) = (false, false);
    for adapter in adapters {
        match adapter {
            MOCK => simulated = true,
            CODEX => live = true,
            _ => return "Unknown execution mode",
        }
    }
    match (live, simulated) {
        (true, true) => "Live Codex and simulation",
        (true, false) => "Live Codex",
        (false, true) => "Simulation",
        _ => "No assignments",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn suggestions_are_conservative_and_local_to_the_brief() {
        assert_eq!(
            suggestion("Bagaimana cara menguji login?"),
            Some(RunMode::Ask)
        );
        assert_eq!(
            suggestion("  Plan: export CSV\nImplement this later"),
            Some(RunMode::Plan)
        );
        assert_eq!(suggestion("Tambahkan pencarian"), Some(RunMode::Task));
        assert_eq!(suggestion("Update this?"), None);
        assert_eq!(suggestion("Customer CSV\nAdd rows"), None);
        assert!(!mode_hint(RunMode::Plan, "Outline workflow").contains("consider"));
        assert_eq!(
            execution_label([MOCK, CODEX].into_iter()),
            "Live Codex and simulation"
        );
        assert_eq!(
            execution_label(["other"].into_iter()),
            "Unknown execution mode"
        );
        assert_eq!(execution_label([MOCK].into_iter()), "Simulation");
    }
}
