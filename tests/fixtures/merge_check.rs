//! Executed only by worktree tests, in their temporary combined checkout.
use std::{
    env, fs,
    io::Write,
    path::Path,
    process, thread,
    time::{Duration, Instant},
};

fn main() {
    let mut args = env::args().skip(1);
    match args.next().as_deref() {
        Some("hang") => {
            let mut child = process::Command::new(env::current_exe().unwrap())
                .arg("descendant")
                .spawn()
                .unwrap();
            child.wait().unwrap();
            process::exit(1);
        }
        Some("descendant") => {
            // The OS releases the lock when this process terminates.
            let lock = fs::File::create("../descendant.lock").unwrap();
            lock.lock().unwrap();
            fs::write("../started", b"").unwrap();
            thread::sleep(Duration::from_secs(30));
        }
        Some("wait") => {
            // Exercise both quoting and metacharacters in cmd.exe and sh.
            assert_eq!(args.next().as_deref(), Some("check & report"));
            let code: i32 = args.next().unwrap().parse().unwrap();
            assert!(args.next().is_none());
            fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open("../calls")
                .unwrap()
                .write_all(b"check\n")
                .unwrap();
            let start = Instant::now();
            while !Path::new("../resume").exists() {
                assert!(start.elapsed() < Duration::from_secs(45));
                thread::sleep(Duration::from_millis(40));
            }
            process::exit(code);
        }
        _ => panic!("Unknown check"),
    }
}
