//! Downloads a Git coordinator into an immutable folder per commit. An update
//! is another folder, so the selected one keeps working until the new version
//! passes validation. Only fetches run here. Nothing is committed or pushed.
use crate::{config::Coordinator, paths::Paths};
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(90);

/// Accept explicit network or file addresses. Git also understands local
/// paths, options and helper programs, none of which belong in this field.
pub fn check_url(url: &str) -> Result<()> {
    ensure!(
        !url.is_empty()
            && url.len() <= 2048
            && !url.chars().any(|c| c.is_whitespace() || c.is_control()),
        "Enter a repository address without spaces"
    );
    let authority = if let Some((scheme, rest)) = url.split_once("://") {
        ensure!(
            matches!(scheme, "https" | "ssh" | "file"),
            "Use an https, ssh or file address"
        );
        rest.split('/').next().unwrap_or_default()
    } else {
        let (host, path) = url
            .split_once(':')
            .context("Use an https, ssh or file address")?;
        ensure!(
            host.contains('@')
                && !host.contains('/')
                && !path.is_empty()
                && !path.starts_with([':', '-']),
            "Use an https, ssh or file address"
        );
        host
    };
    ensure!(!authority.starts_with('-'), "Invalid repository host");
    if let Some((user, _)) = authority.rsplit_once('@') {
        ensure!(
            !user.starts_with('-') && !user.contains(':') && !url.starts_with("https:"),
            "Remove the credentials from this address. Use your Git credential helper or SSH key."
        );
    }
    Ok(())
}

pub(crate) fn git(args: &[&str], dir: &Path, timeout: Duration) -> Result<String> {
    let mut cmd = Command::new("git");
    cmd.current_dir(dir)
        // A repository must not run programs on this computer while it is read.
        .args(["-c", "core.hooksPath=/dev/null"])
        .args(["-c", "protocol.allow=never"])
        .args(["-c", "protocol.https.allow=always"])
        .args(["-c", "protocol.ssh.allow=always"])
        .args(["-c", "protocol.file.allow=always"])
        .args(["-c", "core.fsmonitor=false"])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
    ] {
        cmd.env_remove(key);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd.spawn().context("Install Git to use a repository")?;
    // A long answer would otherwise fill the pipe and stop Git.
    let mut stdout = child.stdout.take().context("Missing Git output")?;
    let output = std::thread::spawn(move || {
        let mut bytes = vec![];
        std::io::Read::read_to_end(&mut stdout, &mut bytes).map(|_| bytes)
    });
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait()? {
            ensure!(status.success(), "Git exited unsuccessfully");
            let bytes = output
                .join()
                .map_err(|_| anyhow::anyhow!("Cannot read Git output"))??;
            return Ok(String::from_utf8_lossy(&bytes).trim().to_owned());
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("Git did not finish in time");
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

pub fn directory(paths: &Paths) -> PathBuf {
    paths.0.join("coordinators")
}

/// Returns a validated folder for the default branch's latest commit.
pub fn fetch(paths: &Paths, url: &str) -> Result<PathBuf> {
    check_url(url)?;
    let parent = directory(paths);
    crate::platform::private_directory(&parent)?;
    let staging = tempfile::Builder::new()
        .prefix(".fetch-")
        .tempdir_in(&parent)?;
    git(
        &[
            "clone",
            "--quiet",
            "--depth=1",
            "--single-branch",
            "--no-tags",
            "--no-recurse-submodules",
            "--template=",
            "--",
            url,
            "checkout",
        ],
        staging.path(),
        TIMEOUT,
    )
    .context("Cannot fetch the repository. Check the address, your access and the connection")?;
    let clone = staging.path().join("checkout");
    let commit = git(&["rev-parse", "HEAD"], &clone, TIMEOUT)?;
    ensure!(
        commit.len() >= 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()),
        "The repository has no commits"
    );
    // Validate before publishing the folder under its permanent name.
    Coordinator::load(&clone).context("This repository is not a valid coordinator")?;
    let target = parent.join(format!(
        "{:08x}-{}",
        crc32fast::hash(url.as_bytes()),
        &commit[..40]
    ));
    if target.exists() {
        // A local edit would make the folder differ from the reviewed commit.
        ensure!(
            git(&["rev-parse", "HEAD"], &target, TIMEOUT)? == commit
                && git(&["status", "--porcelain", "--ignored"], &target, TIMEOUT)?.is_empty(),
            "The saved copy at {} was modified. Move it away and fetch again",
            target.display()
        );
    } else {
        fs::rename(&clone, &target).context("Cannot save the fetched coordinator")?;
    }
    Ok(target.canonicalize()?)
}

#[cfg(test)]
mod tests {
    use super::check_url;

    #[test]
    fn only_plain_repository_addresses_are_accepted() {
        for url in [
            "https://github.com/team/rules",
            "ssh://git@github.com/team/rules.git",
            "git@github.com:team/rules.git",
            "file:///srv/rules",
        ] {
            check_url(url).unwrap();
        }
        for url in [
            "",
            "--upload-pack=touch",
            "ext::sh -c id",
            "ext::id",
            "http://example.invalid/rules",
            "/srv/rules",
            "https://user:secret@example.invalid/rules",
            "https://token@example.invalid/rules",
            "ssh://-oProxyCommand=id/rules",
            "git@host:-option",
            "https://example.invalid/a b",
        ] {
            assert!(check_url(url).is_err(), "{url}");
        }
    }
}
