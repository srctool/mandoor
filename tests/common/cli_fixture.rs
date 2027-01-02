//! Standalone test CLIs. A cross-compiled test bundle may run on a host
//! without Cargo or rustc. Its directory is fixed at compile time.
use std::{env::consts::EXE_SUFFIX, fs, path::Path, process::Command};

pub fn install(name: &str, target: &Path) {
    if let Some(dir) = option_env!("MANDOOR_TEST_BIN_DIR") {
        let root = Path::new(dir);
        assert!(root.is_absolute());
        fs::copy(root.join(format!("{name}{EXE_SUFFIX}")), target).unwrap();
        return;
    }
    assert!(
        Command::new("rustc")
            .arg("--edition=2024")
            .arg(format!("tests/fixtures/{name}.rs"))
            .arg("-o")
            .arg(target)
            .status()
            .unwrap()
            .success()
    );
}
