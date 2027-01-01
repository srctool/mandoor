//! Standalone provider fixture. It never connects to a provider. Prompts choose
//! a behavior with `fixture:<name>` and must carry the reviewed context.
use std::{
    env, fs,
    io::{self, Read, Write},
    path::Path,
    process, thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

fn main() {
    let exe = env::current_exe().unwrap();
    let root = exe.parent().unwrap();
    let claude = exe.file_stem().unwrap() == "claude";
    assert_ne!(env::current_dir().unwrap(), root);
    for key in [
        "CODEX_HOME",
        "ANTHROPIC_API_KEY",
        "OPENAI_API_KEY",
        "HERMES_HOME",
        "MANDOOR_DATA_DIR",
    ] {
        assert!(env::var_os(key).is_none());
    }
    let args: Vec<_> = env::args().skip(1).collect();
    if args == ["descendant"] {
        // The OS releases the lock when this process ends.
        let lock = fs::File::create(root.join("claude-descendant.lock")).unwrap();
        lock.lock().unwrap();
        fs::write(root.join("descendant-started"), "").unwrap();
        thread::sleep(Duration::from_secs(30));
        return;
    }
    let prompt_run = if claude {
        args.first().is_some_and(|arg| arg == "--print")
    } else {
        args.len() > 2 && args[0] == "chat"
    };
    if prompt_run {
        return run(claude, root, &args);
    }
    assert_eq!(io::stdin().bytes().next().transpose().unwrap(), None);
    let mode = fs::read_to_string(root.join("mode")).unwrap_or_default();
    if mode == if claude { "hang" } else { "hang-hermes" } {
        // One lock each, since a check can outlive its runtime.
        let name = if claude { "checking" } else { "checking-hermes" };
        let lock = fs::File::create(root.join(name)).unwrap();
        lock.lock().unwrap();
        fs::write(root.join("waiting"), "").unwrap();
        wait_for(root, "never");
        return;
    }
    if mode == "excess" {
        println!("{}", "z".repeat(350_000));
        return;
    }
    if mode == "failed" {
        eprintln!("PRIVATE-DIAGNOSTIC-DETAIL");
        process::exit(1);
    }
    if args == ["--version"] {
        if claude != (mode == "wrong") {
            println!("2.1.358 (Claude Code)");
        } else {
            println!("Hermes Agent v1.1.1 (test)\nInstall directory: PRIVATE-DIAGNOSTIC-DETAIL");
        }
    } else if claude && args == ["--help"] {
        println!(
            "--print --model --output-format stream-json --verbose --tools --restricted --safe-mode --strict-mcp-config --no-session-persistence --disable-slash-commands --permission-mode --permission-prompts"
        );
        println!(
            "{}",
            if mode == "missing" {
                "--no-chrome-extra"
            } else {
                "--no-chrome"
            }
        );
    } else if !claude && args == ["chat", "--help"] {
        println!(
            "--query-file --oneshot --format stream-json --model --provider --toolsets --ignore-rules"
        );
        println!(
            "{}",
            if mode == "missing" {
                "--safe-mode-disabled"
            } else {
                "--safe-mode"
            }
        );
    } else if args == ["auth", "status", "--help"] {
        println!("{}", if claude { "--json" } else { "provider" });
    } else if (claude && args == ["auth", "status", "--json"])
        || (!claude && args == ["auth", "status", "demo"])
    {
        fs::write(root.join("status-ran"), "").unwrap();
        if mode == "ambiguous" {
            println!("{{\"loggedIn\":true,\"loggedIn\":false}}\ndemo: logged in\ndemo: logged out");
        } else if claude {
            println!(
                "{{\"loggedIn\":{},\"email\":\"PRIVATE-DIAGNOSTIC-DETAIL\"}}",
                mode != "off"
            );
        } else {
            println!(
                "demo: logged {}\n  client_id: PRIVATE-DIAGNOSTIC-DETAIL",
                if mode == "off" { "out" } else { "in" }
            );
        }
    } else {
        fs::write(root.join("unexpected-command"), "").unwrap();
        process::exit(2);
    }
}

/// Ends early once the test has removed its folder, so nothing is left behind.
fn wait_for(root: &Path, name: &str) {
    for _ in 0..800 {
        if root.join(name).exists() || !root.exists() {
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }
}

fn run(claude: bool, root: &Path, args: &[String]) {
    let expected: &[&str] = if claude {
        &[
            "--print",
            "--output-format",
            "stream-json",
            "--verbose",
            "--tools",
            "",
            "--restricted",
            "--safe-mode",
            "--strict-mcp-config",
            "--no-session-persistence",
            "--disable-slash-commands",
            "--no-chrome",
            "--permission-mode",
            "dontAsk",
            "--permission-prompts",
            "none",
            "--model",
            "lab-claude-1",
        ]
    } else {
        &[
            "chat",
            "--query-file",
            "-",
            "--oneshot",
            "--format",
            "stream-json",
            "--toolsets",
            "none",
            "--ignore-rules",
            "--safe-mode",
            "--model",
            "lab/hermes-1",
            "--provider",
            "demo",
        ]
    };
    assert_eq!(args, expected);
    assert!(fs::read_dir(".").unwrap().next().is_none());
    let prompt = io::read_to_string(io::stdin()).unwrap();
    // A launch that was never recorded closes the pipe without a prompt.
    if prompt.is_empty() {
        process::exit(3);
    }
    assert!(prompt.starts_with("Read-only Ask") || prompt.starts_with("Read-only Plan"));
    assert!(prompt.contains("Scoped context") && prompt.contains("Reference example"));
    let mode = prompt
        .split_once("fixture:")
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .unwrap();
    let id = if claude { "claude" } else { "hermes" };
    // One write per line, because both providers can log at the same time.
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join("sent"))
        .unwrap()
        .write_all(format!("{id} {mode}\n").as_bytes())
        .unwrap();
    let lock = fs::File::create(root.join(format!("{id}-{mode}.lock"))).unwrap();
    lock.lock().unwrap();
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let session = format!("{id}-{}-{}", process::id(), nanos.as_nanos());
    let model = match mode {
        "mismatch" => "unknown",
        _ => args[args.iter().position(|a| a == "--model").unwrap() + 1].as_str(),
    };
    eprintln!("PRIVATE-STDERR");
    if claude {
        println!(
            r#"{{"type":"system","subtype":"init","session_id":"{session}","tools":[],"mcp_servers":[],"model":"{model}"}}"#
        );
    } else {
        // The client writes this line before its gateway assigns a session.
        println!(
            r#"{{"type":"system","subtype":"init","model":"{model}","session_id":"","timestamp":1}}"#
        );
    }
    io::stdout().flush().unwrap();
    match mode {
        "incomplete" => return,
        "tool" => println!(r#"{{"type":"tool_use","name":"x","input":"PRIVATE-TOOL"}}"#),
        "held" => wait_for(root, "finish"),
        "family" => {
            let child = process::Command::new(env::current_exe().unwrap())
                .arg("descendant")
                .spawn();
            child.unwrap().wait().unwrap();
        }
        _ => {}
    }
    if claude {
        println!(
            r#"{{"type":"assistant","session_id":"{session}","message":{{"role":"assistant","content":[{{"type":"text","text":"PRIVATE-INTERIM"}}]}}}}"#
        );
        println!(
            r#"{{"type":"result","subtype":"success","session_id":"{session}","is_error":false,"result":"Answer from {id}","usage":{{"input_tokens":9,"output_tokens":1}},"permission_denials":[]}}"#
        );
    } else {
        println!(r#"{{"type":"text","text":"PRIVATE-INTERIM"}}"#);
        println!(
            r#"{{"type":"result","session_id":"{session}","exit_code":0,"text":"Answer from {id}","tokens":{{"input":9,"output":1}}}}"#
        );
    }
    io::stdout().flush().unwrap();
    match mode {
        "late-failure" => process::exit(5),
        "stall" => {
            fs::write(root.join(format!("{id}-emitted")), "").unwrap();
            wait_for(root, "never");
        }
        _ => {}
    }
}
