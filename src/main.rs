#![cfg_attr(all(windows, feature = "desktop"), windows_subsystem = "windows")]
#[cfg(feature = "desktop")]
extern crate gpui_kit as gpui;
#[cfg(feature = "desktop")]
mod ui;
use anyhow::{Result, bail};
use mandoor::{
    paths::{NAME, Paths},
    runtime::{self, Action},
};

fn main() -> Result<()> {
    let paths = Paths::for_user()?;
    match std::env::args().nth(1).as_deref() {
        Some("--version") => println!("{NAME} {}", env!("CARGO_PKG_VERSION")),
        #[cfg(all(feature = "desktop", target_os = "macos"))]
        Some("--verify-release-archive") => {
            let path = std::env::args_os()
                .nth(2)
                .ok_or_else(|| anyhow::anyhow!("Supply a release archive"))?;
            mandoor::updates::verify_release_archive(std::path::Path::new(&path))?;
        }
        #[cfg(feature = "desktop")]
        Some("--package-name") => println!("{}", mandoor::updates::package_name()),
        #[cfg(feature = "desktop")]
        Some("--verify-desktop") => {
            if std::env::args().nth(2).as_deref() != Some(mandoor::paths::APP_ID) {
                bail!("Unexpected desktop flavor for {NAME}");
            }
            if let Some(name) = std::env::args().nth(3) {
                anyhow::ensure!(
                    name == mandoor::updates::package_name(),
                    "Package name mismatch"
                );
            }
        }
        Some("--runtime") => {
            mandoor::logs::record_panics();
            if let Err(err) = runtime::serve(paths) {
                mandoor::logs::note(format_args!("The runtime stopped: {err:#}"));
                std::process::exit(1);
            }
        }
        Some("--merge-check") => {
            let mut ids = std::env::args().skip(2);
            let mut next = || {
                ids.next()
                    .ok_or_else(|| anyhow::anyhow!("Missing merge ID"))?
                    .parse::<u64>()
                    .map_err(anyhow::Error::from)
            };
            mandoor::workspace::check_merge(&paths, next()?, next()?)?;
        }
        Some("--base-check") => {
            let task = std::env::args().nth(2);
            let task = task.ok_or_else(|| anyhow::anyhow!("Missing task ID"))?;
            mandoor::workspace::check_base(&paths, task.parse()?)?;
        }
        Some("--status") => {
            let view = runtime::connect(&paths)?.view.unwrap();
            println!(
                "{NAME} · {} · {} projects · {} tasks · revision {}",
                view.coordinator.map_or("No coordinator".into(), |v| v.name),
                view.state.projects.len(),
                view.state.tasks.len(),
                view.state.revision
            );
            if let Some(message) = view.warning {
                bail!(message)
            }
        }
        Some("--check-codex") => {
            let cli = std::env::args_os()
                .nth(2)
                .map(std::path::PathBuf::from)
                .or(mandoor::config::Settings::codex(&paths)?)
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "Configure Codex in Settings or supply an absolute executable path"
                    )
                })?;
            mandoor::codex::inspect(&cli)?;
            println!("{NAME} · Codex CLI flags and login checked locally. No prompt sent.");
        }
        Some("--check-provider") => {
            use mandoor::providers::{Installation, Provider};
            let mut args = std::env::args_os().skip(2);
            let name = args.next().unwrap_or_default();
            let provider = Provider::ALL
                .into_iter()
                .find(|p| p.id() == name)
                .ok_or_else(|| anyhow::anyhow!("Choose claude or hermes"))?;
            let path = args
                .next()
                .ok_or_else(|| anyhow::anyhow!("Supply a trusted absolute CLI path"))?
                .into();
            anyhow::ensure!(
                args.next().is_none(),
                "Expected a provider and executable path only"
            );
            let version = provider.inspect(&Installation {
                path,
                ..Default::default()
            })?;
            println!(
                "{NAME} · {} {version} · CLI options found. Sign-in and execution untested. {}",
                provider.label(),
                provider.run_limit()
            );
        }
        Some(command @ ("--check-coordinator" | "--simulate-workflow")) => {
            use mandoor::config::{Coordinator, Project};
            use std::io::Read;
            let mut args = std::env::args_os().skip(2);
            let mut folder = || -> Result<std::path::PathBuf> {
                let dir = args.next().ok_or_else(|| {
                    anyhow::anyhow!("Supply a coordinator folder and a project for simulation")
                })?;
                Ok(std::path::Path::new(&dir).canonicalize()?)
            };
            let c = Coordinator::load(&folder()?)?;
            println!(
                "{NAME} · {} · {} roles · {} profiles · {} skills · {} workflows",
                c.name,
                c.roles.len(),
                c.agents.len(),
                c.catalog.skill_count(),
                c.catalog.presets().count()
            );
            if command == "--simulate-workflow" {
                let mut project = Project {
                    root: folder()?,
                    name: "Simulation".into(),
                    agent: Some(mandoor::config::MOCK.into()),
                    ..Default::default()
                };
                project.validate()?;
                use mandoor::{evidence::Technology, workflow::ModuleSelection};
                let mut choice = None;
                let mut selected = ModuleSelection::new();
                while let Some(arg) = args.next() {
                    let option = arg
                        .to_str()
                        .ok_or_else(|| anyhow::anyhow!("Expected a workflow ID or module flag"))?;
                    if !option.starts_with('-') && choice.is_none() {
                        choice = Some(option.to_owned());
                        continue;
                    }
                    let tech = Technology::ALL.into_iter().find(|t| t.flag() == option)
                        .ok_or_else(|| anyhow::anyhow!("Supply one optional workflow ID and --flutter, --go, --rust or --node folders"))?;
                    let folder = args
                        .next()
                        .ok_or_else(|| anyhow::anyhow!("Missing folder after {option}"))?;
                    anyhow::ensure!(
                        selected.insert(tech, folder.into()).is_none(),
                        "Choose {option} once"
                    );
                }
                let mut text = String::new();
                std::io::stdin()
                    .take(64 * 1024 + 1)
                    .read_to_string(&mut text)?;
                let result =
                    c.simulate_with_modules(&project, &text, choice.as_deref(), &selected)?;
                println!("{}", result.summary);
            } else {
                anyhow::ensure!(args.next().is_none(), "Expected one coordinator folder");
                for (id, name) in c.catalog.presets() {
                    println!("{id} · {name}");
                }
            }
        }
        Some("--check-config") => {
            let c = mandoor::config::Coordinator::selected(&paths)?
                .ok_or_else(|| anyhow::anyhow!("No coordinator selected"))?;
            println!(
                "{NAME}: {} · {} roles · {} profiles",
                c.name,
                c.roles.len(),
                c.agents.len()
            );
        }
        Some("--request") => {
            let action: Action = serde_json::from_reader(std::io::stdin())?;
            runtime::connect(&paths)?;
            let response = runtime::send(&paths, &action)?;
            if let Some(err) = response.error {
                bail!(err)
            }
            serde_json::to_writer(std::io::stdout(), &response)?;
        }
        #[cfg(feature = "desktop")]
        None => ui::run(paths),
        #[cfg(feature = "desktop")]
        Some("--smoke") => ui::smoke(paths),
        _ => bail!(
            "Usage: mandoor [--status | --check-config | --check-coordinator <folder> | --simulate-workflow <coordinator> <project> [id] [--flutter <folder>] [--go <folder>] [--rust <folder>] [--node <folder>] | --check-provider <claude|hermes> <path> | --check-codex [path] | --version | --request]"
        ),
    }
    Ok(())
}
