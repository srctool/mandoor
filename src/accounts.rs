//! Only the local settings file and the Settings view contain labels and
//! provider paths. Work items refer to an immutable, opaque selection.
use crate::{config::Settings, paths::Paths};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

pub const DEFAULT: &str = "default";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Account {
    pub label: String,
    pub home: PathBuf,
}

impl Account {
    // Changing either field invalidates a previous review. No account path or
    // display label travels to the journal, coordinator or export.
    pub fn id(&self) -> String {
        let mut digest = Sha256::new();
        digest.update(self.label.as_bytes());
        digest.update([0]);
        digest.update(self.home.as_os_str().as_encoded_bytes());
        digest
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }
    pub fn new(label: &str, home: &Path) -> Result<Self> {
        ensure!(
            home.is_absolute() && home.is_dir(),
            "Choose an existing absolute Codex home folder"
        );
        let home = home
            .canonicalize()
            .context("Cannot open the selected Codex home")?;
        let account = Self {
            label: label.trim().to_owned(),
            home,
        };
        validate(std::slice::from_ref(&account))?;
        Ok(account)
    }
}

/// Only opaque choices may enter project or assignment records. In
/// particular an IPC client cannot store a login name in this field.
pub(crate) fn validate_choice(choice: Option<&str>) -> Result<()> {
    ensure!(
        choice.is_none_or(|id| id == DEFAULT
            || id.len() == 64
                && id
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())),
        "Choose a registered account or the CLI default"
    );
    Ok(())
}

pub fn validate(accounts: &[Account]) -> Result<()> {
    let mut names = BTreeSet::new();
    let mut homes = BTreeSet::new();
    for a in accounts {
        let name = a.label.to_lowercase();
        ensure!(
            !name.is_empty()
                && name.trim() == name
                && name.chars().count() <= 48
                && !name.chars().any(char::is_control)
                && name != DEFAULT
                && name != "cli default",
            "Give the Codex account a short, nonempty label other than Default"
        );
        ensure!(names.insert(name), "Codex account labels must be unique");
        ensure!(
            a.home.is_absolute() && a.home.to_str().is_some(),
            "A Codex home must be an absolute UTF-8 path"
        );
        ensure!(
            homes.insert(&a.home),
            "Each account needs its own Codex home"
        );
    }
    Ok(())
}
pub fn find<'a>(accounts: &'a [Account], id: Option<&str>) -> Result<Option<&'a Account>> {
    let Some(key) = id else { return Ok(None) };
    let a = accounts.iter().find(|a| a.id() == key).context(
        "The reviewed Codex account is missing or changed. Check Settings and review again.",
    )?;
    ensure!(
        a.home.is_dir()
            && a.home.canonicalize().is_ok_and(|path| path == a.home
                || cfg!(windows)
                    && crate::platform::command_path(&path).is_ok_and(|p| Path::new(p) == a.home)),
        "The Codex home is unavailable or moved. Check Settings and review again."
    );
    Ok(Some(a))
}
pub fn label(accounts: &[Account], id: Option<&str>) -> String {
    match id {
        None | Some(DEFAULT) => "CLI default".into(),
        Some(id) => accounts
            .iter()
            .find(|a| a.id() == id)
            .map(|a| a.label.clone())
            .unwrap_or_else(|| {
                format!(
                    "Unavailable profile · {}",
                    id.chars().take(8).collect::<String>()
                )
            }),
    }
}

pub(crate) fn update(paths: &Paths, add: Option<Account>, remove: Option<&str>) -> Result<()> {
    let (file, mut settings) = Settings::load(paths)?.context("Select a coordinator first")?;
    if let Some(account) = add {
        let account = Account::new(&account.label, &account.home)?;
        settings.codex_accounts.push(account);
        validate(&settings.codex_accounts)?;
    } else if let Some(id) = remove {
        let list = &mut settings.codex_accounts;
        let index = list
            .iter()
            .position(|a| a.id() == id)
            .context("Account was already removed")?;
        list.remove(index);
    }
    settings.save(paths, file)
}
