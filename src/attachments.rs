//! Private copies of files and images added to a prompt. Each copy is named by
//! its SHA-256, so a launch can prove that the reviewed content is unchanged.
use crate::{engine::State, paths::Paths};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

pub const MAX_COUNT: usize = 10;
pub const MAX_BYTES: u64 = 10 * 1024 * 1024;
/// Long enough to finish writing a prompt.
const KEEP: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub name: String,
    pub sha256: String,
    pub bytes: u64,
}
impl Attachment {
    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(
            self.sha256.len() == 64
                && self.sha256.bytes().all(|b| b.is_ascii_hexdigit())
                && !self.name.is_empty()
                && self.name.len() <= 255
                && !self.name.chars().any(char::is_control)
                && self.bytes <= MAX_BYTES,
            "Invalid attachment"
        );
        Ok(())
    }
    pub fn path(&self, paths: &Paths) -> PathBuf {
        folder(paths).join(&self.sha256)
    }
    pub fn label(&self) -> String {
        match self.bytes {
            n if n < 1024 => format!("{} ({n} B)", self.name),
            n if n < 1024 * 1024 => format!("{} ({} KB)", self.name, n / 1024),
            n => format!("{} ({:.1} MB)", self.name, n as f64 / 1_048_576.),
        }
    }
}
fn folder(paths: &Paths) -> PathBuf {
    paths.0.join("attachments")
}
pub(crate) fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
// A private copy must not redirect reads or startup cleanup outside the
// attachment directory. Windows junctions may appear to be directories.
fn unlinked(path: &Path) -> std::io::Result<std::fs::Metadata> {
    let meta = path.symlink_metadata()?;
    #[cfg(windows)]
    let linked = {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    };
    #[cfg(not(windows))]
    let linked = meta.is_symlink();
    if linked {
        return Err(std::io::Error::other("Refusing linked attachment storage"));
    }
    Ok(meta)
}

fn read(path: &Path, name: &str, private: bool) -> Result<Vec<u8>> {
    let meta = if private {
        unlinked(path)
    } else {
        path.metadata()
    }
    .with_context(|| format!("Cannot open {name}"))?;
    ensure!(
        meta.is_file(),
        "{name} is not a file. Attach files one by one."
    );
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // A FIFO substituted between stat and open must never stall a worker.
        options.custom_flags(libc::O_NONBLOCK | if private { libc::O_NOFOLLOW } else { 0 });
    }
    let file = options
        .open(path)
        .with_context(|| format!("Cannot open {name}"))?;
    ensure!(
        file.metadata()?.is_file(),
        "{name} is not a file. Attach files one by one."
    );
    let mut bytes = vec![];
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Copy content into private storage. Equal content shares one copy.
pub fn store(paths: &Paths, name: &str, bytes: &[u8]) -> Result<Attachment> {
    ensure!(!bytes.is_empty(), "{name} is empty");
    ensure!(
        bytes.len() as u64 <= MAX_BYTES,
        "{name} is larger than {} MB",
        MAX_BYTES / 1024 / 1024
    );
    let item = Attachment {
        name: name.to_owned(),
        sha256: digest(bytes),
        bytes: bytes.len() as u64,
    };
    item.validate()?;
    let folder = folder(paths);
    if folder.try_exists()? {
        ensure!(unlinked(&folder)?.is_dir(), "Invalid attachment directory");
    }
    crate::platform::private_directory(&folder)?;
    let mut file = tempfile::Builder::new()
        .prefix(".new-")
        .tempfile_in(&folder)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    // Replacing an equal copy also restarts its retention period.
    file.persist(item.path(paths))?;
    Ok(item)
}
pub fn import(paths: &Paths, file: &Path) -> Result<Attachment> {
    let name = file
        .file_name()
        .and_then(|name| name.to_str())
        .context("Use a UTF-8 file name")?;
    store(paths, name, &read(file, name, false)?)
}
pub fn verify(paths: &Paths, items: &[Attachment]) -> Result<()> {
    for item in items {
        item.validate()?;
        ensure!(
            unlinked(&folder(paths)).is_ok_and(|m| m.is_dir())
                && read(&item.path(paths), &item.name, true).is_ok_and(|bytes| !bytes.is_empty()
                    && bytes.len() as u64 == item.bytes
                    && digest(&bytes) == item.sha256),
            "The copy of {} is missing or changed. Attach it again.",
            item.name
        );
    }
    Ok(())
}
/// Delete old copies that no unfinished task needs. Recent ones may belong to
/// a prompt that is still being written.
pub fn clean(paths: &Paths, state: &State) -> Result<()> {
    let folder = folder(paths);
    match unlinked(&folder) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        info => ensure!(info?.is_dir(), "Invalid attachment directory"),
    }
    let needed: std::collections::BTreeSet<_> = state
        .tasks
        .values()
        .filter(|task| !state.settled(task))
        .flat_map(|task| {
            task.attachments
                .iter()
                .chain(task.updates.iter().flat_map(|u| &u.attachments))
        })
        .map(|item| item.sha256.as_str())
        .chain(
            state
                .drafts
                .values()
                .flat_map(|d| d.attachments.iter().map(String::as_str)),
        )
        .collect();
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let old = entry.metadata()?.modified()?.elapsed().unwrap_or_default() > KEEP;
        let used = entry
            .file_name()
            .to_str()
            .is_some_and(|n| needed.contains(n));
        if old && !used && entry.file_type()?.is_file() {
            std::fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn private_copies_and_cleanup_refuse_links() {
        let temp = tempfile::tempdir().unwrap();
        let paths = Paths(temp.path().join("data"));
        let item = store(&paths, "example", b"example").unwrap();
        let elsewhere = temp.path().join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        let other = elsewhere.join(&item.sha256);
        fs::write(&other, b"example").unwrap();
        let old = std::time::SystemTime::now() - KEEP - Duration::from_secs(30);
        fs::File::options()
            .write(true)
            .open(&other)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let file = item.path(&paths);
        fs::remove_file(&file).unwrap();
        symlink(&other, &file).unwrap();
        assert!(verify(&paths, std::slice::from_ref(&item)).is_err());
        fs::remove_file(file).unwrap();
        fs::remove_dir(folder(&paths)).unwrap();
        symlink(&elsewhere, folder(&paths)).unwrap();
        assert!(verify(&paths, &[item]).is_err());
        assert!(store(&paths, "other", b"other").is_err());
        assert!(clean(&paths, &State::default()).is_err());
        assert_eq!(fs::read(other).unwrap(), b"example");
    }

    #[test]
    fn an_unopened_fifo_cannot_block_an_attachment_import() {
        use std::{ffi::CString, os::unix::ffi::OsStrExt, sync::mpsc};
        let temp = tempfile::tempdir().unwrap();
        let pipe = temp.path().join("input");
        let path = CString::new(pipe.as_os_str().as_bytes()).unwrap();
        // SAFETY: a NUL-terminated path in this test's private directory.
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            tx.send(read(&pipe, "input", false).is_err()).unwrap();
        });
        assert!(rx.recv_timeout(Duration::from_secs(2)).unwrap());
    }
}
