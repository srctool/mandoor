//! The runtime log: one line per problem, with its time in UTC. It never holds
//! prompts or answers. Well-known key formats are removed here and from agent
//! output before it reaches the journal.
use std::{fmt, fs, io, path::Path};

/// Checked when a runtime starts. One older file is kept.
const LIMIT: u64 = 1024 * 1024;
const REMOVED: &str = "[key removed]";
/// Each prefix and how many characters must follow before it counts as a key.
const KEYS: [(&str, usize); 12] = [
    ("sk-", 20),
    ("ghp_", 30),
    ("gho_", 30),
    ("ghu_", 30),
    ("ghs_", 30),
    ("ghr_", 30),
    ("github_pat_", 30),
    ("glpat-", 20),
    ("xoxb-", 20),
    ("xoxp-", 20),
    ("AKIA", 16),
    ("AIza", 30),
];

/// Replace well-known key formats. It cannot recognize every secret.
pub(crate) fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut previous = ' ';
    while let Some(c) = rest.chars().next() {
        if !previous.is_ascii_alphanumeric()
            && let Some(len) = private_key(rest).or_else(|| key(rest))
        {
            out.push_str(REMOVED);
            rest = &rest[len..];
            previous = ' ';
            continue;
        }
        out.push(c);
        previous = c;
        rest = &rest[c.len_utf8()..];
    }
    out
}
fn key(text: &str) -> Option<usize> {
    KEYS.iter().find_map(|(prefix, min)| {
        let body = text.strip_prefix(prefix)?;
        let len = body
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
            .unwrap_or(body.len());
        // Names such as `sk-learn-compatible-estimators` have no digit.
        let found = len >= *min && body[..len].contains(|c: char| c.is_ascii_digit());
        found.then_some(prefix.len() + len)
    })
}
/// A key block without its end is removed up to the end of the text.
fn private_key(text: &str) -> Option<usize> {
    let (kind, _) = text.strip_prefix("-----BEGIN ")?.split_once("-----")?;
    if !kind.ends_with("PRIVATE KEY") {
        return None;
    }
    let end = format!("-----END {kind}-----");
    Some(text.find(&end).map_or(text.len(), |at| at + end.len()))
}

fn line(now: u64, text: &str) -> String {
    let text = clean(text).replace(['\n', '\r'], " ");
    format!("{} {text}", crate::history::timestamp(now))
}
/// The standard error of a background runtime is its log file.
pub fn note(text: fmt::Arguments) {
    eprintln!("{}", line(crate::runtime::now(), &text.to_string()));
}
pub fn record_panics() {
    std::panic::set_hook(Box::new(|panic| {
        note(format_args!("Panic: {panic}"));
    }));
}
/// Open the log for a new runtime and set a large one aside.
pub(crate) fn open(path: &Path) -> io::Result<fs::File> {
    if fs::metadata(path).is_ok_and(|m| m.len() > LIMIT) {
        fs::rename(path, path.with_extension("old.log"))?;
    }
    fs::OpenOptions::new().create(true).append(true).open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_keys_are_removed_and_other_text_stays() {
        // Built here so that no key-like text is in the repository.
        for (prefix, min) in KEYS {
            let key = format!("{prefix}{}", "A1b2".repeat(min / 4 + 1));
            let text = format!("Use `{key}`, then é");
            assert_eq!(clean(&text), format!("Use `{REMOVED}`, then é"));
        }
        let block = ["-----BEGIN RSA PRIVATE", " KEY-----\nabc\n"].concat();
        assert_eq!(clean(&format!("a {block}")), format!("a {REMOVED}"));
        let whole = [&block, "-----END RSA PRIVATE", " KEY----- b"].concat();
        assert_eq!(clean(&whole), format!("{REMOVED} b"));
        for text in [
            "sk-learn-compatible-estimators-everywhere",
            "task-1234567890123456789012345",
            "-----BEGIN CERTIFICATE-----",
            "commit 2832bec7532cc18cba34b7168025676c6e6b9660",
        ] {
            assert_eq!(clean(text), text);
        }
    }

    #[test]
    fn lines_carry_a_time_and_a_large_log_is_set_aside() {
        let text = line(0, "first\nsecond");
        assert!(text.starts_with("1970-01-01") && text.ends_with("first second"));
        assert!(!text.contains('\n'));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("runtime.log");
        fs::write(&path, vec![b'x'; LIMIT as usize + 1]).unwrap();
        open(&path).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().len(), 0);
        let old = fs::metadata(dir.path().join("runtime.old.log")).unwrap();
        assert_eq!(old.len(), LIMIT + 1);
    }
}
