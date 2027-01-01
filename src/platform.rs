//! Native differences stay here. Transport is AF_UNIX on all three systems.
use anyhow::{Context, Result, ensure};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

#[cfg(unix)]
pub use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(windows)]
pub use uds_windows::{UnixListener, UnixStream};

pub fn data_parent() -> Result<PathBuf> {
    if let Some(path) = env::var_os("MANDOOR_DATA_DIR") {
        return Ok(path.into());
    }
    #[cfg(windows)]
    return Ok(env::var_os("LOCALAPPDATA")
        .context("LOCALAPPDATA unavailable")?
        .into());
    #[cfg(target_os = "macos")]
    return Ok(env::home_dir()
        .context("Home directory unavailable")?
        .join("Library/Application Support"));
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(path) = env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
        {
            return Ok(path);
        }
        Ok(env::home_dir()
            .context("Home directory unavailable")?
            .join(".config"))
    }
}

pub fn private_directory(path: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(path)?;
    ensure!(
        !path.is_symlink(),
        "Refusing linked data directory {}",
        path.display()
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}
pub fn detach(command: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP
        command.creation_flags(0x0800_0200);
    }
}

/// Ask for the local hour cycle once per app launch without modifying the
/// process locale (other threads may be parsing settings and provider data).
pub fn twelve_hour_clock() -> bool {
    static TWELVE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *TWELVE.get_or_init(local_hour_cycle)
}

#[cfg(target_os = "macos")]
fn local_hour_cycle() -> bool {
    use objc2_foundation::{NSDateFormatter, NSLocale, NSString};
    NSDateFormatter::dateFormatFromTemplate_options_locale(
        &NSString::from_str("jms"),
        0,
        Some(&NSLocale::currentLocale()),
    )
    .is_some_and(|pattern| pattern.to_string().contains(['h', 'K']))
}
#[cfg(windows)]
fn local_hour_cycle() -> bool {
    use windows_sys::Win32::Globalization::{GetLocaleInfoEx, LOCALE_ITIME};
    let mut result = [0u16; 2];
    // SAFETY: a null locale selects the user's default. The result holds a
    // single ASCII digit followed by the terminating wide NUL.
    let n = unsafe { GetLocaleInfoEx(std::ptr::null(), LOCALE_ITIME, result.as_mut_ptr(), 2) };
    n == 2 && result[0] == b'0' as u16
}
#[cfg(target_os = "linux")]
fn local_hour_cycle() -> bool {
    // SAFETY: this creates a private locale. Its borrowed string is inspected
    // before freeing the locale and never escapes this function.
    unsafe {
        let locale = libc::newlocale(libc::LC_TIME_MASK, c"".as_ptr(), std::ptr::null_mut());
        if locale.is_null() {
            return false;
        }
        let pattern = libc::nl_langinfo_l(libc::T_FMT, locale);
        let twelve = !pattern.is_null()
            && std::ffi::CStr::from_ptr(pattern)
                .to_bytes()
                .windows(2)
                .any(|p| matches!(p, b"%I" | b"%l" | b"%r" | b"%p" | b"%P"));
        libc::freelocale(locale);
        twelve
    }
}
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn local_hour_cycle() -> bool {
    false
}

/// Git for Windows expects drive paths in its arguments. Rust canonicalizes
/// those paths with a verbatim prefix that is meaningful only to Win32.
pub fn command_path(path: &Path) -> Result<&str> {
    let path = path.to_str().context("Unsupported path")?;
    #[cfg(windows)]
    if let Some(drive) = path.strip_prefix(r"\\?\")
        && drive.as_bytes().get(1) == Some(&b':')
    {
        return Ok(drive);
    }
    Ok(path)
}
