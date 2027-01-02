//! Earlier versions of one role in a project. Every saved project is already
//! in the journal, so nothing else has to be stored. Only the user saves them.
use crate::{
    config::{Coordinator, LocalRole, Project},
    engine::{Change, Event, Id},
};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Revision {
    /// The journal event that saved it.
    pub id: Id,
    pub at: u64,
    /// The name stays empty for a shared role.
    pub role: LocalRole,
    /// The project had no settings for the role before.
    pub added: bool,
    /// What this save changed, in words.
    pub changed: Vec<String>,
    /// Broader roles this project has changed since.
    pub parents: Vec<String>,
    /// Rules of the coordinator that changed since, or nothing if that save is
    /// too old to tell.
    #[serde(default)]
    pub shared: Option<Vec<String>>,
}

/// The name for the rules that every worker of the coordinator gets.
pub const EVERYONE: &str = "all workers";

/// What `Project::rules` keeps, without the text itself.
pub fn digests(c: &Coordinator) -> BTreeMap<String, String> {
    let short = |parts: &[&str]| {
        let hash = Sha256::digest(parts.join("\0").as_bytes());
        hash.iter().take(6).map(|b| format!("{b:02x}")).collect()
    };
    let roles = (c.roles.iter()).map(|(id, role)| {
        let parent = role.special.parent.as_deref().unwrap_or_default();
        (id.clone(), short(&[&role.instructions, parent]))
    });
    let everyone = (String::new(), short(&[&c.shared]));
    std::iter::once(everyone).chain(roles).collect()
}

/// The rules a role gets from broader roles, the broadest first. Settings of
/// the project follow the shared text of each role.
pub fn inherited(project: &Project, c: &Coordinator, role: &str) -> Result<Vec<(String, String)>> {
    let mut path = project.lineage(c, role)?;
    path.pop();
    let mut found = vec![(EVERYONE.to_owned(), c.shared.clone())];
    for id in path {
        let (role, settings) = project.role(c, &id)?;
        found.push((
            role.name,
            [role.instructions, settings.instructions].join("\n"),
        ));
    }
    found.retain(|(_, text)| !text.trim().is_empty());
    Ok(found)
}

/// What the project itself stores about a role.
pub fn read(project: &Project, role: &str) -> Option<LocalRole> {
    match role.strip_prefix("local:") {
        Some(key) => project.local.get(key).cloned(),
        None => project.overrides.get(role).map(|settings| LocalRole {
            settings: settings.clone(),
            ..Default::default()
        }),
    }
}
/// The names of the fields that differ.
pub fn differences(a: &LocalRole, b: &LocalRole) -> Vec<String> {
    let (x, y) = (&a.settings, &b.settings);
    [
        ("name", a.name != b.name),
        ("parent", a.special.parent != b.special.parent),
        ("suggested folders", a.special.files != b.special.files),
        (
            "required technology",
            a.special.requires != b.special.requires,
        ),
        ("instructions", x.instructions != y.instructions),
        ("reference files", x.references != y.references),
        ("agent", x.agent != y.agent),
        ("model", x.model != y.model),
        ("account", x.account != y.account),
        ("write access", x.writes != y.writes),
        ("availability", x.disabled != y.disabled),
    ]
    .into_iter()
    .filter(|(_, differs)| *differs)
    .map(|(field, _)| field.into())
    .collect()
}

/// Newest first. Saves that left the role alone are not listed.
pub fn list(events: &[Event], c: &Coordinator, project: Id, role: &str) -> Vec<Revision> {
    let saves: Vec<_> = (events.iter())
        .filter_map(|event| match &event.change {
            Change::Project(saved) if saved.id == project => Some((event, saved)),
            _ => None,
        })
        .collect();
    let today = saves.last().map(|(_, saved)| *saved);
    let rules = digests(c);
    let mut found: Vec<Revision> = vec![];
    let mut previous: Option<LocalRole> = None;
    for (event, saved) in &saves {
        let now = read(saved, role);
        let changed = match (&previous, &now) {
            (Some(old), Some(new)) => differences(old, new),
            _ => vec![],
        };
        let added = previous.is_none();
        if let Some(role_then) = &now
            && (added || !changed.is_empty())
        {
            let parents = saved.lineage(c, role).unwrap_or_default();
            let shared = (!saved.rules.is_empty()).then(|| {
                let used = std::iter::once("").chain(parents.iter().map(String::as_str));
                used.filter(|id| saved.rules.get(*id) != rules.get(*id))
                    .map(|id| if id.is_empty() { EVERYONE } else { id }.to_owned())
                    .collect()
            });
            found.push(Revision {
                id: event.id,
                at: event.at,
                role: role_then.clone(),
                added,
                changed,
                shared,
                parents: (parents.into_iter())
                    .filter(|id| id != role)
                    .filter(|id| {
                        let then = read(saved, id).unwrap_or_default();
                        let now = today.and_then(|p| read(p, id)).unwrap_or_default();
                        !differences(&then, &now).is_empty()
                    })
                    .collect(),
            });
        }
        previous = now;
    }
    found.reverse();
    found
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Same,
    Removed,
    Added,
}
/// Compares two texts line by line, keeping as many lines as possible.
pub fn compare<'a>(old: &'a str, new: &'a str) -> Vec<(Line, &'a str)> {
    let (old, new): (Vec<_>, Vec<_>) = (old.lines().collect(), new.lines().collect());
    let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let (a, b) = (&old[start..], &new[start..]);
    let end = (a.iter().rev().zip(b.iter().rev()))
        .take_while(|(a, b)| a == b)
        .count();
    let (a, b) = (&a[..a.len() - end], &b[..b.len() - end]);
    let mut out: Vec<_> = old[..start].iter().map(|l| (Line::Same, *l)).collect();
    // Two very long texts are shown as a whole instead of taking seconds.
    if a.len() * b.len() <= 1_000_000 {
        let width = b.len() + 1;
        let mut kept = vec![0u32; (a.len() + 1) * width];
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                kept[i * width + j] = if a[i] == b[j] {
                    kept[(i + 1) * width + j + 1] + 1
                } else {
                    kept[(i + 1) * width + j].max(kept[i * width + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < a.len() && j < b.len() {
            if a[i] == b[j] {
                out.push((Line::Same, a[i]));
                (i, j) = (i + 1, j + 1);
            } else if kept[(i + 1) * width + j] >= kept[i * width + j + 1] {
                out.push((Line::Removed, a[i]));
                i += 1;
            } else {
                out.push((Line::Added, b[j]));
                j += 1;
            }
        }
        out.extend(a[i..].iter().map(|l| (Line::Removed, *l)));
        out.extend(b[j..].iter().map(|l| (Line::Added, *l)));
    } else {
        out.extend(a.iter().map(|l| (Line::Removed, *l)));
        out.extend(b.iter().map(|l| (Line::Added, *l)));
    }
    out.extend(old[old.len() - end..].iter().map(|l| (Line::Same, *l)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Specialization, WorkerSettings};

    #[test]
    fn saves_become_revisions_of_the_role_they_changed() {
        let settings = |text: &str| WorkerSettings {
            instructions: text.into(),
            ..Default::default()
        };
        let local = |parent: Option<&str>, text: &str| LocalRole {
            name: "Riverpod".into(),
            special: Specialization {
                parent: parent.map(Into::into),
                ..Default::default()
            },
            settings: settings(text),
        };
        let mut project = Project {
            id: 4,
            ..Default::default()
        };
        let mut c = Coordinator::default();
        c.roles.insert("go".into(), Default::default());
        let mut events = vec![];
        let mut save = |project: &Project| {
            let id = events.len() as Id + 10;
            events.push(Event {
                integration: None,
                id,
                at: id * 1000,
                change: Change::Project(project.clone()),
            });
        };
        save(&project);
        project
            .overrides
            .insert("go".into(), settings("Use tables"));
        save(&project);
        project
            .local
            .insert("riverpod".into(), local(None, "Write tests"));
        save(&project);
        project
            .local
            .insert("riverpod".into(), local(Some("go"), "Write more tests"));
        save(&project);
        project.local.clear();
        save(&project);
        project
            .local
            .insert("riverpod".into(), local(Some("go"), "Write more tests"));
        save(&project);
        // The broader role gets stricter afterwards.
        project.overrides.insert("go".into(), settings("Read only"));
        save(&project);
        save(&Project {
            id: 5,
            ..project.clone()
        });
        let found = list(&events, &c, 4, "local:riverpod");
        let ids: Vec<_> = found.iter().map(|r| r.id).collect();
        assert_eq!(ids, [15, 13, 12]);
        assert_eq!(found[1].changed, ["parent", "instructions"]);
        assert!(found[0].added && found[0].changed.is_empty() && !found[1].added);
        assert_eq!(list(&events, &c, 4, "go").len(), 2);
        // Only versions that followed the broader role mention its change.
        let followed: Vec<_> = found.iter().map(|r| r.parents.len()).collect();
        assert_eq!(followed, [1, 1, 0]);
        assert!(list(&events, &c, 4, "flutter").is_empty());
        // Older saves did not record the shared rules.
        assert!(found.iter().all(|r| r.shared.is_none()));

        project.rules = digests(&c);
        let entry = project.local.get_mut("riverpod").unwrap();
        entry.settings.instructions = "Write no tests".into();
        let change = Change::Project(project.clone());
        events.push(Event {
            integration: None,
            id: 30,
            at: 30_000,
            change,
        });
        let latest = |c: &Coordinator| list(&events, c, 4, "local:riverpod")[0].shared.clone();
        assert_eq!(latest(&c), Some(vec![]));
        c.roles.get_mut("go").unwrap().instructions = "Use modules".into();
        c.roles.insert("rust".into(), Default::default());
        assert_eq!(latest(&c), Some(vec!["go".into()]));
        c.shared = "Be brief".into();
        assert_eq!(latest(&c), Some(vec![EVERYONE.into(), "go".into()]));
        let rules = inherited(&project, &c, "local:riverpod").unwrap();
        let text: Vec<_> = rules.iter().map(|(_, text)| text.as_str()).collect();
        assert_eq!(text, ["Be brief", "Use modules\nRead only"]);
    }

    #[test]
    fn lines_are_compared_without_losing_any() {
        use Line::{Added, Removed, Same};
        let found = compare("a\nb\nc\nd", "a\nc\nx\nd\ne");
        assert_eq!(
            found,
            [
                (Same, "a"),
                (Removed, "b"),
                (Same, "c"),
                (Added, "x"),
                (Same, "d"),
                (Added, "e")
            ]
        );
        assert_eq!(compare("", "a"), [(Added, "a")]);
        assert_eq!(compare("a\na", "a"), [(Same, "a"), (Removed, "a")]);
        let long = |word: &str| format!("first\n{}last", format!("{word}\n").repeat(1_500));
        let (old, new) = (long("x"), long("y"));
        let found = compare(&old, &new);
        assert_eq!(found.len(), 3_002);
        assert_eq!(found.last(), Some(&(Same, "last")));
    }
}
