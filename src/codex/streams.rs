//! Saved synthetic protocol samples. Rows 1–3 form a complete stream.
//! The remaining rows are independent rejection probes, including synthetic
//! envelopes for categories a particular CLI may never emit in practice.
use super::*;

const STREAMS: [(Option<Provider>, &str); 3] = [
    (
        None,
        include_str!("../../tests/fixtures/streams/codex.jsonl"),
    ),
    (
        Some(Provider::Claude),
        include_str!("../../tests/fixtures/streams/claude.jsonl"),
    ),
    (
        Some(Provider::Hermes),
        include_str!("../../tests/fixtures/streams/hermes.jsonl"),
    ),
];

fn replay(provider: Option<Provider>, data: &str) -> (Result<String>, Vec<Signal>) {
    let (tx, rx) = mpsc::sync_channel(12);
    let answer = decode(
        provider,
        "fixture",
        None,
        data.as_bytes(),
        &tx,
        &Monitor::new(),
    );
    (answer, rx.try_iter().collect())
}

#[test]
fn every_decoder_reports_the_same_session_usage_and_final_answer() {
    for (provider, data) in STREAMS {
        let rows = data.lines().take(3).collect::<Vec<_>>();
        let (answer, events) = replay(provider, &rows.join("\r\n"));
        assert_eq!(answer.unwrap(), "answer");
        assert!(matches!(events.first(), Some(Signal::Ready(id)) if id == "demo"));
        assert!(
            matches!(events.last(), Some(Signal::Usage(u)) if u.input_tokens == 4 && u.output_tokens == 1)
        );
        for invalid in [
            rows[..2].join("\n"),
            rows[1..].join("\n"),
            format!("{}\n{}", rows.join("\n"), rows[2]),
            format!("{}\n{}", rows[0], rows.join("\n")),
            format!(
                "{}\n{{\"type\":\"unrecognized\",\"raw\":\"PRIVATE\"}}\n{}",
                rows[0], rows[2]
            ),
        ] {
            let (answer, _) = replay(provider, &invalid);
            assert!(!format!("{:#}", answer.unwrap_err()).contains("PRIVATE"));
        }
    }
}

#[test]
fn read_only_interactions_stop_before_a_later_success_without_copying_arguments() {
    use Interaction::*;
    for (provider, data) in STREAMS {
        let rows: Vec<_> = data.lines().collect();
        assert_eq!(rows.len(), 7);
        for (probe, expected) in
            rows[3..]
                .iter()
                .zip([InputRequest, ApprovalRequest, ToolUse, FileChange])
        {
            let stream = [rows[0], probe, rows[1], rows[2]].join("\n");
            let (answer, events) = replay(provider, &stream);
            let failure = answer.unwrap_err();
            assert_eq!(failure.downcast_ref::<Interaction>(), Some(&expected));
            assert!(!format!("{failure:#}").contains("PRIVATE"));
            assert!(
                matches!(&events[..], [Signal::Ready(_), Signal::Interaction(found)] if *found == expected)
            );
        }
    }
}

#[test]
fn duplicate_json_discriminators_cannot_hide_actions() {
    for (provider, data) in STREAMS {
        let rows: Vec<_> = data.lines().collect();
        let hidden = rows[1].replacen('{', "{\"type\":\"file_change\",", 1);
        let stream = [rows[0], &hidden, rows[2]].join("\n");
        assert!(replay(provider, &stream).0.is_err());
    }
}
