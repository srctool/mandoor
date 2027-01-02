//! Which of the coordinator's roles a project uses, and which ones fit it.
//! Suggestions come from local text and manifests. Nothing turns itself on.
use crate::{
    config::{Coordinator, Project},
    project_check::Report,
    workflow::{matches, words},
};
use std::collections::BTreeSet;

const MOST: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fit {
    pub role: String,
    pub name: String,
    pub reason: String,
}

impl Project {
    /// Turn a worker on or off. One that is off is no default either.
    pub fn enable(&mut self, id: &str, on: bool) {
        if let Some(key) = id.strip_prefix("local:") {
            let Some(role) = self.local.get_mut(key) else {
                return;
            };
            role.settings.disabled = !on;
        } else if let Some(selected) = &mut self.selected {
            if on {
                selected.insert(id.to_owned());
            } else {
                selected.remove(id);
            }
            if let Some(own) = self.overrides.get_mut(id) {
                own.disabled = !on;
            }
        } else {
            self.overrides.entry(id.to_owned()).or_default().disabled = !on;
        }
        if !on {
            self.defaults.retain(|role| role != id);
        }
    }
    /// Keep exactly what is on today. Roles that the coordinator adds later
    /// stay off until the user turns them on.
    pub fn pin_roles(&mut self, c: &Coordinator) {
        if self.selected.is_none() && !c.roles.is_empty() {
            let on = self.enabled_roles(c).into_iter();
            self.selected = Some(on.filter(|id| !id.starts_with("local:")).collect());
        }
    }
    /// What moving or changing a role does to others, before it is applied.
    /// Empty when nobody but the role's own text changes.
    pub fn role_change(
        &self,
        next: &Project,
        c: &Coordinator,
        id: &str,
    ) -> Vec<(&'static str, String)> {
        let (Ok(old), Ok(new)) = (self.lineage(c, id), next.lineage(c, id)) else {
            return vec![];
        };
        let name = |id: &String| {
            let role = next.role(c, id).or_else(|_| self.role(c, id));
            role.map_or_else(|_| id.clone(), |(role, _)| role.name)
        };
        let names = |ids: Vec<&String>| ids.into_iter().map(name).collect::<Vec<_>>().join(", ");
        let mut lines = vec![];
        if old != new {
            let path = |ids: &[String]| ids.iter().map(name).collect::<Vec<_>>().join(" → ");
            lines.push(("Path now", path(&old)));
            lines.push(("New path", path(&new)));
            let gained: Vec<_> = new.iter().filter(|id| !old.contains(id)).collect();
            let lost: Vec<_> = old.iter().filter(|id| !new.contains(id)).collect();
            if !gained.is_empty() {
                lines.push(("Adds the rules of", names(gained)));
            }
            if !lost.is_empty() {
                lines.push(("Drops the rules of", names(lost)));
            }
        }
        let writes = |p: &Project| p.flattened(c, id).map(|w| w.writes).unwrap_or_default();
        if writes(self) != writes(next) {
            let text = format!("{} → {}", writes(self).label(), writes(next).label());
            lines.push(("Write access", text));
        }
        let own = |p: &Project| {
            p.role(c, id)
                .ok()
                .map(|(_, w)| (w.instructions, w.references))
        };
        if lines.is_empty() && own(self) == own(next) {
            return lines;
        }
        let below = self.descendants(c, id);
        if !below.is_empty() {
            lines.push(("Also changes", names(below.iter().collect())));
        }
        if !lines.is_empty() && self.defaults.iter().any(|role| role == id) {
            lines.push(("Default worker", "New tasks start with this change".into()));
        }
        lines
    }
    /// A small set for this project, each with its reason.
    pub fn fitting_roles(&self, c: &Coordinator, report: Option<&Report>) -> Vec<Fit> {
        let purpose = format!("{} {}", self.name, self.context);
        let spoken = words(&purpose);
        let workflow = c.catalog.recommend(&purpose);
        let planned: BTreeSet<_> = workflow
            .map(|(id, _)| c.catalog.roles(id).into_iter().collect())
            .unwrap_or_default();
        let on: BTreeSet<_> = self.enabled_roles(c).into_iter().collect();
        let mut found = vec![];
        for (id, role) in c.roles.iter().filter(|(id, _)| !on.contains(*id)) {
            let special = &role.special;
            let module = report.and_then(|report| {
                report.findings.iter().find(|found| {
                    special.requires == Some(found.technology)
                        || (special.files.iter()).any(|file| found.file.ends_with(file))
                })
            });
            let (rank, reason) = if let Some(module) = module {
                (0, format!("Found {}", module.file.display()))
            } else if matches(&spoken, &role.name) || matches(&spoken, id) {
                (1, "Named in the project's name or context".into())
            } else if let Some((_, key)) = workflow.filter(|_| planned.contains(id)) {
                (2, format!("Its workflow fits, because you mention “{key}”"))
            } else {
                continue;
            };
            found.push((
                rank,
                Fit {
                    role: id.clone(),
                    name: role.name.clone(),
                    reason,
                },
            ));
        }
        found.sort_by_key(|(rank, _)| *rank);
        found.truncate(MOST);
        found.into_iter().map(|(_, fit)| fit).collect()
    }
}
