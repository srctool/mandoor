//! The running bundle and the candidate must both belong to the expected team.
//! Never run a downloaded executable before authentication and notarization checks.
use super::{INSTALLED, TARGET, Update, Version, client};
use crate::{
    engine::Engine,
    paths::{APP_ID, NAME, Paths},
    runtime::{self, Action},
};
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{
    ffi::CString,
    fs::{self, File},
    io::{self, Read, Write},
    os::unix::{ffi::OsStrExt, fs::PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::Duration,
};

const MAX_ARCHIVE: u64 = 256 * 1024 * 1024;
const MAX_BINARY: u64 = 512 * 1024 * 1024;
const MAX_RESOURCE: u64 = 8 * 1024 * 1024;

fn team() -> Result<&'static str> {
    let id = option_env!("MANDOOR_TEAM_ID").unwrap_or_default();
    ensure!(
        id.len() == 10
            && id
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()),
        "In-app installation requires a Developer ID distribution build."
    );
    Ok(id)
}

fn installed_app() -> Result<PathBuf> {
    let exe = std::env::current_exe()?.canonicalize()?;
    let app = exe
        .ancestors()
        .nth(3)
        .context("Launch Mandoor from its installed app bundle.")?;
    ensure!(
        exe == app.join("Contents/MacOS/mandoor") && app.extension().is_some_and(|s| s == "app"),
        "Launch Mandoor from its installed app bundle."
    );
    Ok(app.to_owned())
}

pub fn install_support(update: &Update) -> Result<()> {
    team()?;
    ensure!(
        Version::parse(&update.tag).context("Invalid update tag")?
            > Version::parse(&format!("v{INSTALLED}")).context("Invalid installed version")?,
        "Update must be newer than the installed version"
    );
    ensure!(
        update.asset == TARGET.asset(&update.tag),
        "Wrong release package"
    );
    ensure!(
        (1..=MAX_ARCHIVE).contains(&update.size),
        "Invalid release package size"
    );
    let hash = update
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .unwrap_or("");
    ensure!(
        hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
        "Release lacks a valid SHA-256 digest."
    );
    Ok(())
}

fn checked(cmd: &mut Command) -> Result<String> {
    let output = cmd
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("Cannot run {}", cmd.get_program().to_string_lossy()))?;
    ensure!(
        output.status.success(),
        "{} failed. {}",
        cmd.get_program().to_string_lossy(),
        String::from_utf8_lossy(&output.stderr)
            .chars()
            .take(300)
            .collect::<String>()
    );
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn verify(app: &Path, version: &str, team: &str) -> Result<()> {
    let plist = app.join("Contents/Info.plist");
    for (key, expected) in [
        ("CFBundleIdentifier", APP_ID),
        ("CFBundleShortVersionString", version),
        ("CFBundleVersion", version),
        ("CFBundleExecutable", "mandoor"),
    ] {
        let actual = checked(
            Command::new("/usr/bin/plutil")
                .args(["-extract", key, "raw"])
                .arg(&plist),
        )?;
        ensure!(actual == expected, "Unexpected {key} in update");
    }
    let requirement = format!(
        "anchor apple generic and identifier \"{APP_ID}\" and certificate leaf[subject.OU] = \"{team}\" and certificate leaf[field.1.2.840.113635.100.6.1.13] exists"
    );
    checked(
        Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict", "-R", &requirement])
            .arg(app),
    )?;
    checked(
        Command::new("/usr/bin/xcrun")
            .args(["stapler", "validate"])
            .arg(app),
    )?;
    checked(
        Command::new("/usr/sbin/spctl")
            .args(["--assess", "--type", "execute"])
            .arg(app),
    )?;
    let exe = app.join("Contents/MacOS/mandoor");
    let arch = checked(Command::new("/usr/bin/lipo").arg("-archs").arg(&exe))?;
    let expected = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        std::env::consts::ARCH
    };
    ensure!(arch == expected, "Incompatible CPU architecture");
    checked(Command::new(&exe).args(["--verify-desktop", APP_ID]))?;
    ensure!(
        checked(Command::new(&exe).arg("--version"))? == format!("{NAME} {version}"),
        "Executable version mismatch"
    );
    Ok(())
}

fn save_verified(mut source: impl Read, path: &Path, expected: u64, digest: &str) -> Result<()> {
    let mut destination = File::create_new(path)?;
    let mut hash = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    let mut total = 0;
    loop {
        let n = source.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        ensure!(total <= expected, "Download exceeds advertised size");
        hash.update(&buffer[..n]);
        destination.write_all(&buffer[..n])?;
    }
    ensure!(total == expected, "Incomplete download");
    use std::fmt::Write as _;
    let mut actual = String::from("sha256:");
    for byte in hash.finalize() {
        write!(actual, "{byte:02x}")?;
    }
    ensure!(
        digest.eq_ignore_ascii_case(&actual),
        "Download failed SHA-256 verification"
    );
    destination.sync_all()?;
    Ok(())
}

// Only the fixed files produced by package-macos.sh and stapler are accepted.
// Stream file contents into freshly created regular files. Archive paths,
// symlinks and permissions are never applied to the destination filesystem.
fn unpack(zip: &Path, stage: &Path) -> Result<PathBuf> {
    let name = format!("{NAME}.app");
    let app = stage.join(&name);
    for entry in [
        "Info.plist",
        "MacOS/mandoor",
        "Resources/AppIcon.icns",
        "_CodeSignature/CodeResources",
        "CodeResources",
    ] {
        let dest = app.join("Contents").join(entry);
        fs::create_dir_all(dest.parent().unwrap())?;
        let mut file = File::create_new(&dest)?;
        let binary = entry == "MacOS/mandoor";
        let max = if binary { MAX_BINARY } else { MAX_RESOURCE };
        let mut child = Command::new("/usr/bin/unzip")
            .arg("-p")
            .arg(zip)
            .arg(format!("{name}/Contents/{entry}"))
            .env_remove("UNZIP")
            .env_remove("UNZIPOPT")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let source = child.stdout.take().context("No unzip stream")?;
        let bytes = io::copy(&mut source.take(max + 1), &mut file);
        let status = child.wait()?;
        let bytes = bytes?;
        ensure!(
            status.success() && bytes > 0 && bytes <= max,
            "Missing or invalid {entry} in update"
        );
        if binary {
            file.set_permissions(fs::Permissions::from_mode(0o755))?;
        }
        file.sync_all()?;
    }
    Ok(app)
}

fn swap(a: &Path, b: &Path) -> Result<()> {
    let a = CString::new(a.as_os_str().as_bytes())?;
    let b = CString::new(b.as_os_str().as_bytes())?;
    // SAFETY: both NUL-terminated strings remain valid for this synchronous call.
    let status = unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) };
    if status != 0 {
        return Err(io::Error::last_os_error()).context("Cannot exchange app bundles");
    }
    Ok(())
}

fn idle_lock(paths: &Paths) -> Result<File> {
    // The idle runtime can exit on its own during a long download.
    if let Ok(lock) = runtime::runtime_lock(paths) {
        ensure!(
            Engine::load(paths)?.state.idle(),
            "Runtime has unfinished work"
        );
        return Ok(lock);
    }
    let response = runtime::send(paths, &Action::ExitIfIdle)?;
    if let Some(message) = response.error {
        bail!(message)
    }
    for _ in 0..40 {
        if let Ok(lock) = runtime::runtime_lock(paths) {
            ensure!(
                Engine::load(paths)?.state.idle(),
                "Runtime has unfinished work"
            );
            return Ok(lock);
        }
        thread::sleep(Duration::from_millis(50));
    }
    bail!("Runtime still in use. Close other Mandoor windows and retry.")
}

/// Release CI uses the actual installer's extraction and trust checks.
/// No runtime connection, application replacement, or download.
pub fn verify_release_archive(path: &Path) -> Result<()> {
    let team = team()?;
    let stage = tempfile::tempdir()?;
    let archive = path.canonicalize()?;
    ensure!(
        archive.metadata()?.len() <= MAX_ARCHIVE,
        "Release archive too large"
    );
    let app = unpack(&archive, stage.path())?;
    verify(&app, INSTALLED, team)
}

pub fn install(paths: &Paths, update: &Update, progress: impl Fn(&'static str)) -> Result<()> {
    install_support(update)?;
    let current = installed_app()?;
    let team = team()?;
    verify(&current, INSTALLED, team).context("Could not verify the installed app")?;
    let stage = tempfile::Builder::new()
        .prefix(".mandoor-update-")
        .tempdir_in(current.parent().context("Missing installation directory")?)
        .context("Update requires write access beside the installed application")?;
    let zip = stage.path().join("update.zip");
    let view = runtime::send(paths, &Action::Get)?
        .view
        .context("Runtime unavailable")?;
    ensure!(
        view.state.idle(),
        "Finish or cancel outstanding work before updating."
    );
    progress("Downloading update…");
    let url = format!(
        "https://github.com/srctool/mandoor/releases/download/{}/{}",
        update.tag, update.asset
    );
    let response = client()?
        .get(url)
        .timeout(Duration::from_secs(180))
        .send()?
        .error_for_status()?;
    save_verified(
        response,
        &zip,
        update.size,
        update.digest.as_deref().unwrap(),
    )?;
    progress("Verifying signature and notarization…");
    let candidate = unpack(&zip, stage.path())?;
    verify(&candidate, &update.tag[1..], team).context("Could not verify the downloaded app")?;
    fs::remove_file(&zip)?;
    progress("Checking runtime and installing…");
    let _lock = idle_lock(paths)?;
    verify(&current, INSTALLED, team).context("Installed app changed during download")?;
    swap(&current, &candidate)?;
    // Retain the old application even if launching the new process fails.
    let backup = stage.keep();
    if let Err(err) = Command::new(current.join("Contents/MacOS/mandoor")).spawn() {
        swap(&current, &candidate)
            .with_context(|| format!("Previous app preserved at {}", backup.display()))?;
        return Err(err).context("Launch failed. The previous version was restored.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn installer_can_lock_an_already_exited_idle_runtime() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths(dir.path().join(NAME));
        paths.prepare().unwrap();
        let _guard = idle_lock(&paths).unwrap();
        assert!(runtime::runtime_lock(&paths).is_err());
    }

    #[test]
    fn reject_corrupt_and_incomplete_downloads() {
        let dir = tempfile::tempdir().unwrap();
        let digest = "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let save = |data: &[u8], name: &str| save_verified(data, &dir.path().join(name), 3, digest);
        save(b"abc", "ok").unwrap();
        assert!(save(b"abd", "tampered").is_err());
        assert!(save(b"ab", "short").is_err());
        assert!(save(b"abcd", "long").is_err());
    }

    #[test]
    fn only_expected_regular_files_are_extracted_and_unsigned_bundles_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let name = format!("{NAME}.app");
        let contents = dir.path().join(&name).join("Contents");
        for file in [
            "MacOS/mandoor",
            "_CodeSignature/CodeResources",
            "CodeResources",
            "Resources/AppIcon.icns",
            "unexpected",
        ] {
            let path = contents.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"fixture").unwrap();
        }
        let plist = contents.join("Info.plist");
        fs::write(plist,format!("<plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>{APP_ID}</string><key>CFBundleVersion</key><string>2.0.0</string><key>CFBundleShortVersionString</key><string>2.0.0</string><key>CFBundleExecutable</key><string>mandoor</string></dict></plist>")).unwrap();
        let zip = dir.path().join("update.zip");
        checked(
            Command::new("/usr/bin/ditto")
                .args(["-c", "-k", "--keepParent"])
                .arg(dir.path().join(name))
                .arg(&zip),
        )
        .unwrap();
        let app = unpack(&zip, &dir.path().join("private stage")).unwrap();
        assert!(!app.join("Contents/unexpected").exists());
        let reason = |v| verify(&app, v, "XXXXXXXXXX").unwrap_err().to_string();
        assert!(reason("1.0.0").contains("CFBundleShortVersionString"));
        assert!(reason("2.0.0").contains("codesign"));
    }

    #[test]
    fn atomic_exchange_and_rollback_preserve_the_working_bundle() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = |name: &str, version: &str| {
            let path = dir.path().join(name);
            fs::create_dir(&path).unwrap();
            fs::write(path.join("version"), version).unwrap();
            path
        };
        let current = bundle("installed.app", "1.9.0");
        let new = bundle("staged.app", "1.10.0");
        let version = || fs::read_to_string(current.join("version")).unwrap();
        assert!(swap(&current, &dir.path().join("missing")).is_err());
        assert_eq!(version(), "1.9.0");
        swap(&current, &new).unwrap();
        assert_eq!(version(), "1.10.0");
        swap(&current, &new).unwrap();
        assert_eq!(version(), "1.9.0");
    }
}
