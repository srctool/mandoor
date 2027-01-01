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
