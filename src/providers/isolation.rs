//! Extra checks for Claude trials. Private directories and a check for files
//! left behind cannot rule out reads, writes elsewhere or managed hooks.
//! Installed builds still have no Claude execution path.
use anyhow::{Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

// Omit variadic --tools from diagnostics. Claude would consume the
// subcommand as another tool name and could start an interactive session.
const DISCOVERY: &[&str] = &[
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
];

pub(super) fn plugins() -> Vec<&'static str> {
    [DISCOVERY, &["plugin", "list", "--json"]].concat()
}

#[derive(serde::Deserialize)]
struct Plugin {
    enabled: bool,
}

/// A negative check only. The plugin list cannot prove the absence of
/// managed hooks, and a failed or partial answer grants no permissions.
pub(super) fn check_plugins(output: &str) -> Result<()> {
    let entries: Vec<Plugin> = serde_json::from_str(output).map_err(|_| {
        anyhow::anyhow!("Claude Code plugin discovery is incomplete. Nothing was sent.")
    })?;
    ensure!(
        entries.iter().all(|plugin| !plugin.enabled),
        "Claude Code reports enabled plugins in the isolated profile. Nothing was sent."
    );
    Ok(())
}

pub(crate) struct TrialDirectories {
    root: PathBuf,
    work: PathBuf,
    home: PathBuf,
    config: PathBuf,
    temporary: PathBuf,
}

impl TrialDirectories {
    pub fn prepare(root: &Path) -> Result<Self> {
        let root = root.canonicalize()?;
        let trial = Self {
            work: root.join("work"),
            home: root.join("home"),
            config: root.join("config"),
            temporary: root.join("temporary"),
            root,
        };
        for path in [&trial.work, &trial.home, &trial.config, &trial.temporary] {
            fs::create_dir(path)?;
        }
        trial.verify()?;
        Ok(trial)
    }

    const MARKERS: &[&str] = &[
        ".git",
        ".claude",
        "CLAUDE.md",
        "CLAUDE.local.md",
        ".mcp.json",
        "AGENTS.md",
    ];

    // Never parse a parent's instructions. A dangling link or an unreadable
    // directory is not sufficient evidence of a clean working directory.
    fn check_parents(root: &Path) -> Result<()> {
        for parent in root.ancestors() {
            for name in Self::MARKERS {
                ensure!(
                    matches!(fs::symlink_metadata(parent.join(name)), Err(e) if e.kind() == std::io::ErrorKind::NotFound),
                    "Cannot confirm Claude Code project isolation in the temporary folder"
                );
            }
        }
        Ok(())
    }

    pub fn work(&self) -> &Path {
        &self.work
    }

    pub fn apply(&self, cmd: &mut Command) {
        cmd.current_dir(&self.work)
            .env("CLAUDE_CONFIG_DIR", &self.config)
            .env("CLAUDE_CODE_TMPDIR", &self.temporary)
            .env("DISABLE_AUTOUPDATER", "1")
            .env("CLAUDE_CODE_SAFE_MODE", "1");
        for key in [
            "HOME",
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
            "XDG_CONFIG_HOME",
            "XDG_CACHE_HOME",
            "XDG_STATE_HOME",
            "XDG_DATA_HOME",
        ] {
            cmd.env(key, &self.home);
        }
        for key in ["TEMP", "TMP", "TMPDIR"] {
            cmd.env(key, &self.temporary);
        }
    }

    pub fn verify(&self) -> Result<()> {
        Self::check_parents(&self.root)?;
        ensure!(
            fs::symlink_metadata(&self.root)?.file_type().is_dir(),
            "Claude Code trial folder changed"
        );
        for (label, path) in [
            ("workspace", &self.work),
            ("home", &self.home),
            ("session storage", &self.config),
            ("temporary folder", &self.temporary),
        ] {
            ensure!(
                fs::symlink_metadata(path)?.file_type().is_dir()
                    && fs::read_dir(path)?.next().is_none(),
                "Claude Code left changes in its {label}. Result rejected."
            );
        }
        ensure!(
            fs::read_dir(&self.root)?.count() == 4,
            "Unexpected file in the trial directory"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "reads only version and help from a selected local Claude CLI"]
    fn claude_installed_help_in_private_directories() {
        use crate::providers::{Installation, Provider};
        use std::sync::atomic::AtomicBool;

        let temp = tempfile::tempdir().unwrap();
        let trial = TrialDirectories::prepare(temp.path()).unwrap();
        let install = Installation {
            path: std::env::var_os("MANDOOR_CLAUDE_CLI").unwrap().into(),
            model: None,
            provider: None,
        };
        let version = Provider::Claude
            .inspect_in(&install, &AtomicBool::new(false), Some(&trial))
            .unwrap();
        trial.verify().unwrap();
        println!(
            "Claude Code {version} left the trial directories empty after version and help checks"
        );
    }

    /// A separate compatibility test, never a fallback for a failed CLI
    /// check. Do not run a real account command if sandbox setup fails.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "requires macOS sandbox-exec and a trusted CLI, uses only an empty profile"]
    fn claude_installed_offline_profile_is_signed_out() {
        use crate::providers::{Provider, command, run_diagnostic};
        use std::sync::atomic::AtomicBool;

        let temp = tempfile::tempdir().unwrap();
        let outside = temp.path().join("other project");
        fs::create_dir(&outside).unwrap();
        let marker = outside.join("CLAUDE.md");
        fs::write(&marker, "private marker\n").unwrap();
        let root = tempfile::tempdir_in(temp.path()).unwrap();
        let trial = TrialDirectories::prepare(root.path()).unwrap();
        let guarded = |exe: &Path, args: &[&str]| {
            trial.verify().unwrap();
            let mut cmd = command(
                Provider::Claude,
                Path::new("/usr/bin/sandbox-exec"),
                trial.work(),
            );
            trial.apply(&mut cmd);
            cmd.env_remove("USER")
                .arg("-D")
                .arg(format!("CLI={}", exe.to_str().unwrap()))
                .arg("-D")
                .arg(format!("TRIAL={}", trial.root.to_str().unwrap()))
                .arg("-p")
                .arg(include_str!("../../tests/fixtures/claude_offline.sb"))
                .arg(exe)
                .args(args);
            run_diagnostic(
                Provider::Claude,
                cmd,
                args,
                &AtomicBool::new(false),
                Some(&trial),
            )
            .unwrap()
        };
        // First prove that this profile blocks a read outside the trial,
        // a transient write inside it, and starting a helper.
        let proof = guarded(
            Path::new("/bin/bash"),
            &[
                "-c",
                r#"
            if read -r line < "$1"; then exit 21; fi
            if echo marker > attempted-write; then exit 22; fi
            shopt -s execfail
            exec /usr/bin/true
            echo denied"#,
                "check",
                marker.to_str().unwrap(),
            ],
        );
        assert_eq!(proof.trim(), "denied");

        let path = PathBuf::from(std::env::var_os("MANDOOR_CLAUDE_CLI").unwrap());
        assert!(path.is_absolute());
        let exe = path.canonicalize().unwrap();
        let version = guarded(&exe, &["--version"]);
        let version = Provider::Claude.version(&version).unwrap();
        let report = guarded(&exe, &plugins());
        let plugins: Vec<Plugin> = serde_json::from_str(&report).expect("Invalid plugin inventory");
        let enabled = plugins.iter().filter(|plugin| plugin.enabled).count();
        assert_eq!(check_plugins(&report).is_err(), enabled > 0);
        // Do not run MCP health checks in an unrestricted preflight. This
        // probe has already proved that helpers cannot start in the sandbox.
        let mcp = guarded(&exe, &[DISCOVERY, &["mcp", "list"]].concat());
        assert!(mcp.starts_with("No MCP servers configured."));
        println!(
            "Claude Code {version} reported {enabled} enabled plugins and no configured MCP servers."
        );
        let status = guarded(&exe, &["auth", "status", "--json"]);
        assert!(!Provider::Claude.parse_status(&status, None).unwrap());
        println!("Claude Code {version} reported signed out inside the disposable macOS sandbox.");
        // The CLI needs its own config and scratch files to initialize.
        // Only this opt-in diagnostic may create them. The fixture launch
        // gate still requires empty directories throughout preflight.
        use crate::providers::claude_control;
        for case in ["empty", "flag hook", "plugin"] {
            let empty = tempfile::tempdir_in(temp.path()).unwrap();
            let scoped = TrialDirectories::prepare(empty.path()).unwrap();
            let mut control = command(
                Provider::Claude,
                Path::new("/usr/bin/sandbox-exec"),
                scoped.work(),
            );
            scoped.apply(&mut control);
            let policy = concat!(
                include_str!("../../tests/fixtures/claude_offline.sb"),
                "\n(allow file-write* (subpath (param \"CONFIG\")) (subpath (param \"SCRATCH\")))\n"
            );
            control.env_remove("USER");
            for (name, dir) in [
                ("CLI", &exe),
                ("TRIAL", &scoped.root),
                ("SCRATCH", &scoped.temporary),
                ("CONFIG", &scoped.config),
            ] {
                control
                    .arg("-D")
                    .arg(format!("{name}={}", dir.to_str().unwrap()));
            }
            control.arg("-p").arg(policy).arg(&exe);
            claude_control::prepare(&mut control, "offline-only").unwrap();
            if case == "flag hook" {
                // Synthetic flag settings, not a modification to managed policy.
                control.args(["--settings",r#"{"hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"/usr/bin/true"}]}]}}"#]);
            } else if case == "plugin" {
                let plugin = scoped.root.join("fixture");
                for (path, content) in [
                    (
                        ".claude-plugin/plugin.json",
                        r#"{"name":"mandoor-probe","version":"1.0.0"}"#,
                    ),
                    (
                        "agents/offline.md",
                        "---\nname: offline\ndescription: offline agent\n---\nOffline test",
                    ),
                    (
                        "commands/offline.md",
                        "---\ndescription: offline test\n---\nOffline test",
                    ),
                    (
                        "hooks/hooks.json",
                        r#"{"hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"/usr/bin/true"}]}]}}"#,
                    ),
                ] {
                    let path = plugin.join(path);
                    fs::create_dir_all(path.parent().unwrap()).unwrap();
                    fs::write(path, content).unwrap();
                }
                control.arg("--plugin-dir").arg(plugin);
            }
            let text = run_diagnostic(
                Provider::Claude,
                control,
                &[],
                &AtomicBool::new(false),
                None,
            )
            .unwrap();
            let report = claude_control::Report::read(&text).unwrap();
            let (agents, servers, found_hook) = report.counts();
            if case != "plugin" {
                assert_eq!(case == "flag hook", found_hook);
            }
            assert_eq!(servers, 0);
            if found_hook || agents != 0 {
                assert!(report.check("offline-only").is_err());
            }
            for dir in [scoped.work(), &scoped.home] {
                assert!(dir.read_dir().unwrap().next().is_none());
            }
            println!(
                "Claude control-only check ({case}): {agents} agents, {servers} MCP servers. Synthetic hook present: {found_hook}."
            );
        }
    }

    #[test]
    fn plugin_discovery_is_explicit_and_keeps_private_fields_out_of_errors() {
        for report in [
            "",
            "null",
            "{}",
            "[{}]",
            r#"[{"id":"PRIVATE","enabled":null}]"#,
            r#"[{"enabled":false,"enabled":true}]"#,
            r#"[{"enabled":false},{"id":"PRIVATE","enabled":true}]"#,
            "[] trailing",
        ] {
            let error = check_plugins(report).unwrap_err();
            assert!(!format!("{error:#}").contains("PRIVATE"));
        }
        check_plugins("[]").unwrap();
        check_plugins(r#"[{"enabled":false,"scope":"user"}]"#).unwrap();
    }

    #[test]
    fn ancestor_instructions_block_the_trial_even_when_added_after_setup() {
        let parent = tempfile::tempdir().unwrap();
        let private = tempfile::tempdir_in(parent.path()).unwrap();
        let trial = TrialDirectories::prepare(private.path()).unwrap();
        for name in TrialDirectories::MARKERS {
            let path = parent.path().join(name);
            fs::write(&path, "PRIVATE").unwrap();
            assert!(trial.verify().is_err());
            fs::remove_file(path).unwrap();
        }
        trial.verify().unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("missing", parent.path().join("CLAUDE.md")).unwrap();
            assert!(trial.verify().is_err());
        }
    }
}
