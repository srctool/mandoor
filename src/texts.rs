//! Workers of one role share the same long instructions. The journal saves each
//! text once, under its SHA-256, and events refer to it. Everywhere else the
//! text stays in place.
use anyhow::{Result, ensure};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
use sha2::{Digest, Sha256};
use std::{cell::RefCell, collections::BTreeMap};

pub(crate) type Texts = BTreeMap<String, String>;

thread_local! {
    /// serde passes no context to a field, so the table of the journal that
    /// this thread reads or writes is kept here for the length of one call.
    static TABLE: RefCell<Option<Texts>> = const { RefCell::new(None) };
}
/// Clears the table even if the call panics.
struct Scope;
impl Drop for Scope {
    fn drop(&mut self) {
        TABLE.take();
    }
}

fn key(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Run `f` and return the texts that it left out.
pub(crate) fn collect<T>(f: impl FnOnce() -> T) -> (T, Texts) {
    let _scope = Scope;
    TABLE.set(Some(Texts::new()));
    let result = f();
    (result, TABLE.take().unwrap_or_default())
}
/// Run `f` with these texts in reach, after checking each one.
pub(crate) fn supply<T>(texts: Texts, f: impl FnOnce() -> T) -> Result<T> {
    for (id, text) in &texts {
        ensure!(
            key(text) == *id,
            "A saved context does not match its checksum"
        );
    }
    let _scope = Scope;
    TABLE.set(Some(texts));
    Ok(f())
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Saved {
    Text(String),
    Shared { sha256: String },
}
pub(crate) fn serialize<S: Serializer>(text: &str, out: S) -> Result<S::Ok, S::Error> {
    let shared = TABLE.with_borrow_mut(|table| {
        let table = table.as_mut()?;
        let id = key(text);
        // A short text is smaller than its reference.
        (text.len() > 128).then(|| {
            table.entry(id.clone()).or_insert_with(|| text.to_owned());
            id
        })
    });
    match shared {
        Some(sha256) => Saved::Shared { sha256 }.serialize(out),
        None => out.serialize_str(text),
    }
}
pub(crate) fn deserialize<'a, D: Deserializer<'a>>(input: D) -> Result<String, D::Error> {
    match Saved::deserialize(input)? {
        Saved::Text(text) => Ok(text),
        Saved::Shared { sha256 } => TABLE
            .with_borrow(|table| table.as_ref()?.get(&sha256).cloned())
            .ok_or_else(|| D::Error::custom("A saved context is missing")),
    }
}
