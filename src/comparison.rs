//! On-demand local comparison of two recorded commits, never the checkout.
use crate::{
    checkout::git_review,
    engine::{Id, State, Task},
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Revisions {
    task: Id,
    root: PathBuf,
    base: String,
    tip: String,
    merged: Vec<(Id, String, Vec<String>)>,
}
#[derive(Debug)]
pub struct Comparison {
    /// No single recorded producer, or the final file no longer matches it.
    pub files: BTreeMap<Option<Id>, Vec<String>>,
    pub patch: Result<String>,
}
impl State {
    pub fn comparison(&self, task: &Task) -> Option<Revisions> {
        let combined = task.combined.as_ref()?;
        Some(Revisions {
            task: task.id,
            root: combined.repository.root.clone(),
            base: combined.repository.base.clone(),
            tip: combined.tip.clone(),
            merged: task
                .workers
                .iter()
                .filter_map(|id| {
                    let workspace = self.workers.get(id)?.workspace.as_ref()?;
                    if !workspace.merged {
                        return None;
                    }
                    Some((*id, workspace.head.clone()?, workspace.files.clone()))
                })
                .collect(),
        })
    }
}
fn valid(hash: &str) -> bool {
    matches!(hash.len(), 40 | 64) && hash.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Revisions {
    fn changed(&self, from: &str) -> Result<BTreeSet<String>> {
        ensure!(valid(from), "Missing recorded commit");
        let raw = git_review(
            &[
                "diff-tree",
                "--no-commit-id",
                "--no-textconv",
                "--no-ext-diff",
                "--no-renames",
                "--ignore-submodules=none",
                "-r",
                "-z",
                "--name-only",
                from,
                &self.tip,
                "--",
            ],
            &self.root,
            128 * 1024,
        )?;
        let paths =
            std::str::from_utf8(&raw).context("Some file names cannot be shown as UTF-8.")?;
        Ok(paths.split_terminator('\0').map(str::to_owned).collect())
    }

    pub fn read(&self) -> Result<Comparison> {
        ensure!(
            self.root.canonicalize().as_deref().ok() == Some(self.root.as_path()),
            "The recorded repository folder is unavailable."
        );
        let actual = git_review(&["rev-parse", "--show-toplevel"], &self.root, 32768)
            .context("The recorded repository is unavailable.")?;
        let top = std::str::from_utf8(&actual)?.trim_end_matches(['\r', '\n']);
        ensure!(
            PathBuf::from(top).canonicalize().as_ref().ok() == Some(&self.root),
            "The recorded repository is no longer at this location."
        );
        for (label, hash) in [("base", &self.base), ("combined", &self.tip)] {
            ensure!(
                valid(hash)
                    && git_review(&["cat-file", "-t", hash], &self.root, 32)
                        .is_ok_and(|kind| kind == b"commit\n"),
                "The recorded {label} commit is unavailable. Restore the original repository and try again."
            );
        }
        let changed = self.changed(&self.base)?;
        let mut owners = BTreeMap::new();
        // Compare the content as well as the path. An edited integration,
        // shared path or missing worker object has no single proven owner.
        for (index, (id, head, paths)) in self.merged.iter().enumerate() {
            let mut matches = paths
                .iter()
                .filter(|path| changed.contains(*path))
                .peekable();
            if matches.peek().is_none() {
                continue;
            }
            let different = if index < 32 {
                self.changed(head).ok()
            } else {
                None
            };
            for file in matches {
                let owner = different
                    .as_ref()
                    .filter(|diff| !diff.contains(file))
                    .map(|_| *id);
                owners
                    .entry(file.clone())
                    .and_modify(|o| *o = None)
                    .or_insert(owner);
            }
        }
        let mut files = BTreeMap::<_, Vec<String>>::new();
        for file in changed {
            let id = owners.remove(&file).flatten();
            files.entry(id).or_default().push(file);
        }
        let patch = git_review(
            &[
                "diff-tree",
                "--no-commit-id",
                "-r",
                "-p",
                "--no-color",
                "--no-textconv",
                "--no-ext-diff",
                "--no-renames",
                "--ignore-submodules=none",
                "--src-prefix=a/",
                "--dst-prefix=b/",
                &self.base,
                &self.tip,
                "--",
            ],
            &self.root,
            256 * 1024,
        )
        .and_then(|raw| {
            String::from_utf8(raw)
                .context("The patch is not UTF-8. Use Git to inspect these recorded commits.")
        });
        Ok(Comparison { files, patch })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, process::Command};

    #[test]
    fn revision_view_bypasses_external_drivers_and_limits_large_patches() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .current_dir(&root)
                .args([
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.invalid",
                    "-c",
                    "commit.gpgSign=false",
                    "-c",
                    "core.hooksPath=/dev/null",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8(out.stdout).unwrap().trim().to_owned()
        };
        git(&["init", "-q"]);
        git(&["commit", "--allow-empty", "-qm", "empty"]);
        let base = git(&["rev-parse", "HEAD"]);
        let commit = |text: &str| {
            fs::write(root.join("sample.txt"), text).unwrap();
            git(&["add", "--", "sample.txt"]);
            git(&["commit", "-qm", "sample"]);
            git(&["rev-parse", "HEAD"])
        };
        let tip = commit("line with spaces   \n");
        git(&["config", "diff.external", "missing-external-program"]);
        let mut revisions = Revisions {
            task: 1,
            root: root.clone(),
            base,
            tip: tip.clone(),
            merged: vec![(15, tip, vec!["sample.txt".into()])],
        };
        let before = revisions.read().unwrap();
        assert_eq!(before.files[&Some(15)], ["sample.txt"]);
        assert!(before.patch.unwrap().contains("+line with spaces   \n"));
        // Integration changed a file after the author's commit. Keep the
        // file list even though the patch is too large to render.
        revisions.tip = commit(&"text\n".repeat(70_000));
        let large = revisions.read().unwrap();
        assert_eq!(large.files[&None], ["sample.txt"]);
        assert!(
            large
                .patch
                .unwrap_err()
                .to_string()
                .contains("preview limit")
        );
        // A missing repository must not use the enclosing checkout.
        revisions.root = root.join("nested");
        fs::create_dir(&revisions.root).unwrap();
        assert!(
            revisions
                .read()
                .unwrap_err()
                .to_string()
                .contains("location")
        );
    }
}
