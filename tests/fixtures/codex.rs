//! A standalone process for the CLI boundary test. Never connects to a provider.
use std::{
    env, fs,
    io::{self, Read, Write},
    process, thread,
    time::Duration,
};

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let exe = env::current_exe().unwrap();
    if args == ["login", "status"] {
        if exe.with_extension("offline").exists() {
            process::exit(1)
        }
        return;
    }
    if args == ["descendant"] {
        thread::sleep(Duration::from_secs(8));
        fs::write(exe.with_extension("escaped"), "leaked").unwrap();
        return;
    }
    for pair in [
        ["--ask-for-approval", "never"],
        ["--sandbox", "read-only"],
        ["--web-search", "disabled"],
        ["--disable", "shell_tool"],
        ["--disable", "plugins"],
        ["--disable", "apps"],
        ["--disable", "hooks"],
    ] {
        assert!(args.windows(2).any(|s| s == pair));
    }
    for flag in [
        "exec",
        "--json",
        "--ephemeral",
        "--ignore-user-config",
        "--no-subagents",
    ] {
        assert!(args.iter().any(|a| a == flag));
    }
    if args.last().unwrap() == "--version" {
        return;
    }
    assert_eq!(args.last().unwrap(), "-");
    assert!(args.windows(2).any(|s| s == ["--model", "fixture"]));
    assert!(env::var_os("MANDOOR_DATA_DIR").is_none());
    assert!(env::var_os("OPENAI_API_KEY").is_none());
    assert!(fs::read_dir(".").unwrap().next().is_none());
    let mut prompt = String::new();
    io::stdin().read_to_string(&mut prompt).unwrap();
    assert!(prompt.contains("Scoped context") && prompt.contains("Reference example"));
    assert!(prompt.starts_with("Read-only Ask") || prompt.starts_with("Read-only Plan"));
    assert_eq!(
        prompt.contains("```mandoor-work") && prompt.contains("Available roles: "),
        prompt.starts_with("Read-only Plan")
    );
    assert!(!args.iter().any(|v| v.contains("Scoped context")));
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(exe.with_extension("runs"))
        .unwrap()
        .write_all(b"run\n")
        .unwrap();
    eprintln!("{}", "private-stderr".repeat(32000));
    if prompt.ends_with("cancel") {
        let _child = process::Command::new(&exe)
            .arg("descendant")
            .spawn()
            .unwrap();
    }
    let session = if prompt.ends_with("test") || prompt.ends_with("duplicate") {
        "shared-id".to_owned()
    } else {
        format!(
            "run-{}-{}",
            process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )
    };
    println!(r#"{{"type":"thread.started","thread_id":"{session}"}}"#);
    println!(r#"{{"type":"turn.started"}}"#);
    println!(
        r#"{{"type":"item.completed","item":{{"type":"reasoning","text":"private-reasoning"}}}}"#
    );
    println!(
        r#"{{"type":"item.completed","item":{{"type":"agent_message","text":"Interim result"}}}}"#
    );
    io::stdout().flush().unwrap();
    if prompt.ends_with("finish while away") {
        thread::sleep(Duration::from_secs(6));
    }
    if prompt.ends_with("cancel") {
        thread::sleep(Duration::from_secs(10));
    }
    if prompt.ends_with("malformed") {
        println!("bad event private-data");
        io::stdout().flush().unwrap();
        thread::sleep(Duration::from_secs(15));
        return;
    }
    let cleanup_delay = if prompt.ends_with("test") { 2500 } else { 1200 };
    thread::sleep(Duration::from_millis(cleanup_delay));
    println!(
        r#"{{"type":"item.completed","item":{{"type":"agent_message","text":"Final result"}}}}"#
    );
    println!(r#"{{"type":"turn.completed","usage":{{"input_tokens":12,"output_tokens":5}}}}"#);
    #[cfg(unix)]
    if prompt.ends_with("test") {
        io::stdout().flush().unwrap();
        use std::os::fd::FromRawFd;
        // Simulate a CLI doing local cleanup after closing its output pipe.
        unsafe { drop(fs::File::from_raw_fd(1)) };
        thread::sleep(Duration::from_millis(550));
    }
}
