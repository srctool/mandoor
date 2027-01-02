//! Suggests an enabled, more fitting role from files in the folder that a work
//! item changes. It only looks for names the coordinator or project declared,
//! optionally verifies a manifest and never changes an assignment by itself.
use crate::{
    config::{Coordinator, Project},
    engine::Work,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suggestion {
    /// Position of the work item in the draft.
    pub work: usize,
    pub role: String,
    pub name: String,
    /// The file that was found, relative to the project.
    pub evidence: PathBuf,
}

pub(crate) fn suggest(project: &Project, c: &Coordinator, work: &[Work]) -> Vec<Suggestion> {
    let signals: Vec<_> = project
        .enabled_roles(c)
        .into_iter()
        .filter_map(|id| {
            let role = project.role(c, &id).ok()?.0;
            let path = project.lineage(c, &id).ok()?;
            (!role.special.files.is_empty() || role.special.requires.is_some())
                .then_some((id, role, path))
        })
        .collect();
    let find = |item: &Work| {
        let assigned = project.lineage(c, &item.assignment.role).ok()?;
        // The nearest folder with a declared file decides for each module.
        let near = |module: &Path| {
            module.ancestors().find_map(|dir| {
                let mut found: Vec<_> = signals
                    .iter()
                    // A tester stays a tester, whatever the module contains.
                    .filter(|(_, _, path)| path[0] == assigned[0])
                    .filter_map(|signal| {
                        if let Some(tech) = signal.1.special.requires {
                            let evidence = crate::evidence::inspect(&project.root, dir, tech)?;
                            return Some((signal, evidence.file));
                        }
                        let file = signal.1.special.files.iter().find_map(|file| {
                            let file = dir.join(file);
                            crate::evidence::visible(&project.root, &file).then_some(file)
                        })?;
                        Some((signal, file))
                    })
                    .collect();
                // Flutter wins over Mobile when both name the same folder.
                let all = found.clone();
                found.retain(|((id, _, _), _)| {
                    !all.iter()
                        .any(|((other, _, path), _)| other != id && path.contains(id))
                });
                (!found.is_empty()).then_some(found)
            })
        };
        let modules = match item.scope.is_empty() {
            true => vec![PathBuf::new()],
            false => item.scope.iter().map(PathBuf::from).collect(),
        };
        let found: BTreeMap<_, _> = modules
            .iter()
            .filter_map(|module| near(module))
            .flatten()
            .map(|((id, role, _), file)| (id.clone(), (role.name.clone(), file)))
            .collect();
        // Two different answers are no answer. The current role stays.
        if found.len() != 1 {
            return None;
        }
        let (role, (name, evidence)) = found.into_iter().next()?;
        (!assigned.contains(&role)).then_some((role, name, evidence))
    };
    work.iter()
        .enumerate()
        .filter_map(|(index, item)| {
            let (role, name, evidence) = find(item)?;
            Some(Suggestion {
                work: index,
                role,
                name,
                evidence,
            })
        })
        .collect()
}
