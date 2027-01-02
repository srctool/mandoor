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
    if claude && args.ends_with(&["--input-format".into(), "stream-json".into()]) {
        let mode = fs::read_to_string(root.join("mode")).unwrap_or_default();
        let mut request = String::new();
        io::stdin().read_to_string(&mut request).unwrap();
        assert_eq!(request.lines().count(), 3);
        let model = args.windows(2).find(|a| a[0] == "--model").unwrap()[1].as_str();
        assert_eq!(model, "lab-claude-1");
        let send = |name: &str, body: &str| {
            let query = request
                .lines()
                .find(|l| l.contains(&format!(r#""request_id":"{name}""#)))
                .unwrap();
            assert!(query.contains(r#""type":"control_request""#) && !query.contains("fixture:"));
            println!(
                r#"{{"type":"control_response","response":{{"request_id":"{name}","subtype":"success","response":{body}}}}}"#
            );
        };
        let agents = if mode == "builtin-agent" {
            r#"["PRIVATE"]"#
        } else {
            "[]"
        };
        let busy = mode == "background-work";
        send("initialize", &format!(r#"{{
            "agents":{agents},"commands":[],"current_permission_mode":"dontAsk",
            "remote_control_auto_enable":false,"remote_control_auto_connect_default":false,
            "remote_control_auto_on_by_default":false,
            "work_in_flight":{{"background_tasks":0,"session_crons":0,"session_cron_list":[],"busy":{busy}}}
        }}"#).replace('\n', ""));
        let status = if mode == "pending-settings" {
            "pending"
        } else {
            "ineligible"
        };
        let effective = if mode == "managed-hook" {
            r#"{"hooks":{"SessionStart":["PRIVATE"]}}"#
        } else {
            "{}"
        };
        send(
            "get_settings",
            &format!(
                r#"{{"served_settings_state":"{status}","effective":{effective},"sources":[],"applied":{{"model":"lab-claude-1"}}}}"#
            ),
        );
        if mode != "no-control-reply" {
            send("mcp_status", r#"{"mcpServers":[]}"#);
        }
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
        let name = if claude {
            "checking"
        } else {
            "checking-hermes"
        };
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
            "--print --model --output-format stream-json --verbose --tools --restricted --include-hook-events --setting-sources --safe-mode --strict-mcp-config --no-session-persistence --disable-slash-commands --permission-mode --permission-prompts"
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
    } else if claude && args.first().is_some_and(|arg| arg == "--safe-mode") {
        assert_eq!(
            args,
            [
                "--safe-mode",
                "--restricted",
                "--setting-sources",
                "",
                "--strict-mcp-config",
                "--disable-slash-commands",
                "--no-chrome",
                "--permission-mode",
                "dontAsk",
                "--permission-prompts",
                "none",
                "plugin",
                "list",
                "--json",
            ]
        );
        assert_eq!(env::current_dir().unwrap().file_name().unwrap(), "work");
        assert_eq!(env::var("CLAUDE_CODE_SAFE_MODE").unwrap(), "1");
        match mode.as_str() {
            "plugin" => println!(r#"[{{"id":"PRIVATE","enabled":true}}]"#),
            "missing-plugin-status" => println!(r#"[{{"id":"PRIVATE"}}]"#),
            "plugin-error" => {
                println!("[]");
                process::exit(1);
            }
            _ => println!("[]"),
        }
    } else if args == ["auth", "status", "--help"] {
        println!("{}", if claude { "--json" } else { "provider" });
    } else if (claude && args == ["auth", "status", "--json"])
        || (!claude && args == ["auth", "status", "demo"])
    {
        fs::write(root.join("status-ran"), "").unwrap();
        if claude && env::var_os("CLAUDE_CODE_SAFE_MODE").is_some() {
            let cwd = env::current_dir().unwrap();
            assert_eq!(cwd.file_name().unwrap(), "work");
            assert_eq!(env::var("DISABLE_AUTOUPDATER").unwrap(), "1");
            let config = cwd.parent().unwrap().join("config");
            assert_eq!(
                fs::canonicalize(env::var_os("CLAUDE_CONFIG_DIR").unwrap()).unwrap(),
                fs::canonicalize(&config).unwrap()
            );
            if mode == "auth-write" {
                fs::write(config.join("PRIVATE-LOGIN"), "change").unwrap();
            }
            if mode == "isolated-off" {
                println!(r#"{{"loggedIn":false}}"#);
                process::exit(1);
            }
        }
        if mode == "ambiguous" {
            println!("{{\"loggedIn\":true,\"loggedIn\":false}}\ndemo: logged in\ndemo: logged out");
        } else if claude {
            println!(
                "{{\"loggedIn\":{},\"email\":\"PRIVATE-DIAGNOSTIC-DETAIL\"}}",
                !matches!(mode.as_str(), "off" | "signed-out" | "status-error")
            );
            match mode.as_str() {
                "signed-out" | "false-positive" => process::exit(1),
                "status-error" => process::exit(2),
                _ => {}
            }
        } else {
            println!(
                "demo: logged {}\n  client_id: PRIVATE-DIAGNOSTIC-DETAIL",
                if mode == "off" || mode == "signed-out" {
                    "out"
                } else {
                    "in"
                }
            );
            if mode == "signed-out" {
                process::exit(1);
            }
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
            "--include-hook-events",
            "--setting-sources",
            "",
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
    if claude {
        let work = env::current_dir().unwrap();
        let parent = work.parent().unwrap();
        assert_eq!(work.file_name().unwrap(), "work");
        assert_eq!(env::var("CLAUDE_CODE_SAFE_MODE").unwrap(), "1");
        for (key, leaf) in [
            ("HOME", "home"),
            ("USERPROFILE", "home"),
            ("XDG_CONFIG_HOME", "home"),
            ("CLAUDE_CONFIG_DIR", "config"),
            ("TMPDIR", "temporary"),
        ] {
            let path = fs::canonicalize(env::var_os(key).unwrap()).unwrap();
            assert_eq!(path, fs::canonicalize(parent.join(leaf)).unwrap());
            assert!(fs::read_dir(path).unwrap().next().is_none());
        }
    }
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
    assert!(!prompt.contains("PRIVATE-DISCOVERY"));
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
        let hooks = if mode == "hook" {
            r#"["PRIVATE-HOOK"]"#
        } else {
            "[]"
        };
        let cwd = if mode == "wrong-work" {
            root.to_owned()
        } else {
            env::current_dir().unwrap()
        };
        let cwd = cwd
            .to_str()
            .unwrap()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        let permission = if mode == "wrong-permission" {
            "default"
        } else {
            "dontAsk"
        };
        println!(
            r#"{{"type":"system","subtype":"init","session_id":"{session}","cwd":"{cwd}","permissionMode":"{permission}","tools":[],"mcp_servers":[],"plugins":[],"agents":[],"slash_commands":[],"skills":[],"hooks":{hooks},"model":"{model}"}}"#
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
        "workspace-write" => fs::write("PRIVATE-OUTPUT", "change").unwrap(),
        "session-write" if claude => fs::write("../config/PRIVATE-SESSION", "change").unwrap(),
        "home-write" if claude => fs::write("../home/PRIVATE-HOME", "change").unwrap(),
        "late-failure" => process::exit(5),
        "stall" => {
            fs::write(root.join(format!("{id}-emitted")), "").unwrap();
            wait_for(root, "never");
        }
        _ => {}
    }
}
