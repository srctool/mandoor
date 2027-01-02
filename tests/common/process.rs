//! Keep a runtime and every restart on the binary verified for this fixture.
use mandoor::{
    paths::Paths,
    runtime::{self, Action, Response},
};
use std::{
    fs,
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};

pub fn prepare_executable(paths: &Paths) {
    // Cargo reuses target/debug/mandoor for both flavors. Keep every runtime
    // restart and every window in this test on the original executable.
    let binary = test_executable(paths);
    let cargo_exe = std::path::PathBuf::from(env!("CARGO_BIN_EXE_mandoor"));
    #[cfg(not(feature = "desktop"))]
    let cargo_exe = option_env!("MANDOOR_TEST_BIN_DIR").map_or(cargo_exe, |dir| {
        let root = std::path::Path::new(dir);
        assert!(root.is_absolute());
        root.join(format!("mandoor{}", std::env::consts::EXE_SUFFIX))
    });
    fs::copy(cargo_exe, &binary).unwrap();
    #[cfg(feature = "desktop")]
    assert!(
        Command::new(&binary)
            .args(["--verify-desktop", mandoor::paths::APP_ID])
            .env("MANDOOR_DATA_DIR", paths.0.parent().unwrap())
            .status()
            .unwrap()
            .success(),
        "Wrong test executable. Run the two flavor builds in sequence."
    );
}
pub struct Process(pub Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
pub fn test_executable(paths: &Paths) -> std::path::PathBuf {
    paths
        .0
        .parent()
        .unwrap()
        .join(format!("mandoor-fixture{}", std::env::consts::EXE_SUFFIX))
}
pub fn start(paths: &Paths) -> Process {
    let mut child = Process(
        Command::new(test_executable(paths))
            .arg("--runtime")
            .env("MANDOOR_DATA_DIR", paths.0.parent().unwrap())
            .spawn()
            .unwrap(),
    );
    let since = Instant::now();
    loop {
        if runtime::send(paths, &Action::Get).is_ok() {
            return child;
        }
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "Runtime exited during startup"
        );
        assert!(
            since.elapsed() < Duration::from_secs(8),
            "Runtime startup timed out"
        );
        thread::sleep(Duration::from_millis(50));
    }
}
#[track_caller]
pub fn ask(paths: &Paths, action: Action) -> Response {
    let reply = runtime::send(paths, &action).unwrap();
    assert!(reply.error.is_none(), "{:?}", reply.error);
    reply
}
