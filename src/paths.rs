use anyhow::{Context, Result, ensure};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    fs,
    io::{BufReader, Write},
    path::{Path, PathBuf},
};

pub const PRODUCTION: bool = cfg!(feature = "production");
pub const NAME: &str = if PRODUCTION { "Mandoor" } else { "Mandoor Dev" };
pub const APP_ID: &str = if PRODUCTION {
    "local.mandoor"
} else {
    "local.mandoor.dev"
};

#[derive(Clone, Debug)]
pub struct Paths(pub PathBuf);

impl Paths {
    pub fn for_user() -> Result<Self> {
        let parent = crate::platform::data_parent()?;
        ensure!(
            parent.is_absolute(),
            "Use an absolute path for MANDOOR_DATA_DIR"
        );
        Ok(Self(parent.join(NAME)))
    }

    pub fn prepare(&self) -> Result<()> {
        for path in [
            self.0.clone(),
            self.0.join("runtime"),
            self.0.join("logs"),
            self.0.join("history"),
        ] {
            crate::platform::private_directory(&path)?;
        }
        Ok(())
    }
    pub fn socket(&self) -> PathBuf {
        self.0.join("runtime/ipc.sock")
    }
    pub fn settings(&self) -> PathBuf {
        self.0.join("settings.yaml")
    }
    pub fn state(&self) -> PathBuf {
        self.0.join("runtime/state.json")
    }
}

pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let file = fs::File::open(path).with_context(|| format!("Cannot open {}", path.display()))?;
    serde_json::from_reader(BufReader::new(file))
        .with_context(|| format!("Cannot read {}", path.display()))
}
pub fn write_json(path: &Path, data: &impl Serialize) -> Result<()> {
    write_atomic(path, |file| {
        serde_json::to_writer(&mut *file, data)?;
        file.write_all(b"\n")?;
        Ok(())
    })
}
pub fn write_yaml(path: &Path, data: &impl Serialize) -> Result<()> {
    write_atomic(path, |file| {
        serde_saphyr::to_io_writer(file, data)?;
        Ok(())
    })
    .with_context(|| format!("Cannot write {}", path.display()))
}
fn write_atomic(path: &Path, write: impl FnOnce(&mut fs::File) -> Result<()>) -> Result<()> {
    let parent = path.parent().context("No parent directory")?;
    let prefix = format!(".{}-", path.file_name().unwrap().to_string_lossy());
    let mut file = tempfile::Builder::new()
        .prefix(&prefix)
        .tempfile_in(parent)?;
    write(file.as_file_mut())?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}
