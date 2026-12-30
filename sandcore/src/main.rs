use clap::{Args, Parser, Subcommand};
use sandcore::app::{App, Status};
use sandcore::config::{Instance, Kind, Profile};
use sandcore::{grid, Result};
use std::process::ExitCode;

/// Runs many Horizon clients and servers at once, each inside its own memory and CPU limits.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Write the configuration file of a new instance
    Create(Create),
    /// List the configured instances
    List {
        #[arg(long)]
        json: bool,
    },
    /// Start an instance, if the memory and VRAM budgets allow it
    Start { name: String },
    /// Stop an instance and wait until all its processes are gone
    Stop { name: String },
    /// Stop an instance, then start it
    Restart { name: String },
    /// Show state, usage and the limits the kernel enforces
    Status {
        names: Vec<String>,
        #[arg(long, conflicts_with = "brief")]
        json: bool,
        /// One line, for the status bar
        #[arg(long)]
        brief: bool,
    },
    /// Show an instance's output
    Logs {
        name: String,
        #[arg(short = 'n', long, default_value_t = 100)]
        lines: u32,
        #[arg(short, long)]
        follow: bool,
    },
    /// Start every instance that is not running
    StartAll {
        /// Only those with autostart = true
        #[arg(long)]
        autostart: bool,
    },
    /// Stop every running instance
    StopAll,
    /// Tile the game windows on Sway's "games" workspace
    Grid {
        /// Keep tiling as windows open and close
        #[arg(long)]
        watch: bool,
    },
}

#[derive(Args)]
struct Create {
    name: String,
    #[arg(long = "type", value_enum, default_value = "client")]
    kind: Kind,
    /// An installed Horizon tag, or "latest"
    #[arg(long, default_value = "latest")]
    version: String,
    /// Signed-in account (name or UUID) a client plays as
    #[arg(long)]
    account: Option<String>,
    #[arg(long, default_value_t = 3072)]
    memory_mb: u64,
    #[arg(long, default_value_t = 0)]
    swap_mb: u64,
    #[arg(long)]
    vram_mb: Option<u64>,
    #[arg(long, default_value_t = 100)]
    cpu_weight: u32,
    /// CPUs to run on, such as 0-3,8
    #[arg(long)]
    cpu_pinning: Option<String>,
    /// Extra game argument (repeatable), such as --launch-arg=--fullscreen
    #[arg(long = "launch-arg", allow_hyphen_values = true)]
    launch_args: Vec<String>,
    #[arg(long)]
    autostart: bool,
    #[arg(long, value_enum, default_value = "normal")]
    profile: Profile,
    /// Server a client joins at start
    #[arg(long)]
    connect: Option<String>,
    /// Port of a server
    #[arg(long)]
    port: Option<u16>,
    /// Agree to the Minecraft EULA (<https://aka.ms/MinecraftEULA>) for a server
    #[arg(long)]
    accept_eula: bool,
}

impl From<Create> for Instance {
    fn from(c: Create) -> Self {
        Self {
            name: c.name,
            kind: c.kind,
            version: c.version,
            account: c.account,
            memory_mb: c.memory_mb,
            swap_mb: c.swap_mb,
            vram_mb: c.vram_mb,
            cpu_weight: c.cpu_weight,
            cpu_pinning: c.cpu_pinning,
            launch_args: c.launch_args,
            autostart: c.autostart,
            profile: c.profile,
            connect: c.connect,
            port: c.port,
            accept_eula: c.accept_eula,
        }
    }
}

fn json<T: serde::Serialize>(value: &T) -> Result<()> {
    println!(
        "{}",
        serde_json::to_string_pretty(value).map_err(|e| e.to_string())?
    );
    Ok(())
}

fn list(app: &App, as_json: bool) -> Result<()> {
    let all = app
        .paths
        .names()?
        .iter()
        .map(|n| app.paths.load(n))
        .collect::<Result<Vec<_>>>()?;
    if as_json {
        return json(&all);
    }
    println!(
        "{:<20} {:<7} {:<16} {:<16} {:>7} {:>6}  AUTOSTART",
        "NAME", "TYPE", "VERSION", "ACCOUNT", "MEM MB", "WEIGHT"
    );
    for i in all {
        println!(
            "{:<20} {:<7} {:<16} {:<16} {:>7} {:>6}  {}",
            i.name,
            if i.kind == Kind::Client {
                "client"
            } else {
                "server"
            },
            i.version,
            i.account.as_deref().unwrap_or("-"),
            i.memory_mb,
            i.cpu_weight,
            if i.autostart { "yes" } else { "no" }
        );
    }
    Ok(())
}

fn show<T: ToString>(value: Option<T>) -> String {
    value.map_or_else(|| "-".into(), |v| v.to_string())
}

fn status(all: &[Status], as_json: bool, brief: bool) -> Result<()> {
    if as_json {
        return json(&all);
    }
    if brief {
        let running = all.iter().filter(|s| s.state.is_running()).count();
        let memory: u64 = all
            .iter()
            .filter_map(|s| s.limits.as_ref()?.memory_current_mb)
            .sum();
        println!("{running}/{} running, {memory} MiB", all.len());
        return Ok(());
    }
    println!(
        "{:<20} {:<12} {:>8} {:>8} {:>6} {:<12} {:>5}  LIMITS",
        "NAME", "STATE", "MEM MB", "MAX MB", "WEIGHT", "CPUS", "PROCS"
    );
    for s in all {
        let l = s.limits.clone().unwrap_or_default();
        let cpus = l.cpus.filter(|c| !c.is_empty());
        println!(
            "{:<20} {:<12} {:>8} {:>8} {:>6} {:<12} {:>5}  {}",
            s.name,
            // "oom-kill" and the like say more than "failed".
            if s.state.active == "failed" {
                &s.state.result
            } else {
                &s.state.active
            },
            show(l.memory_current_mb),
            show(l.memory_max_mb),
            show(l.cpu_weight),
            cpus.as_deref().unwrap_or("all"),
            show(l.processes),
            match s.limits_enforced {
                Some(true) => "enforced",
                Some(false) => "DIFFERENT FROM CONFIG",
                None => "-",
            }
        );
    }
    Ok(())
}

fn run(command: Cmd) -> Result<()> {
    let app = App::new()?;
    match command {
        Cmd::Create(new) => app.create(&new.into()),
        Cmd::List { json } => list(&app, json),
        Cmd::Start { name } => app.start(&name),
        Cmd::Stop { name } => app.stop(&name),
        Cmd::Restart { name } => app.stop(&name).and_then(|()| app.start(&name)),
        Cmd::Status { names, json, brief } => status(&app.statuses(&names)?, json, brief),
        Cmd::Logs {
            name,
            lines,
            follow,
        } => app.logs(&name, lines, follow),
        Cmd::StartAll { autostart } => app.start_all(autostart),
        Cmd::StopAll => app.stop_all(),
        Cmd::Grid { watch: true } => grid::watch(),
        Cmd::Grid { watch: false } => grid::arrange(),
    }
}

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn command_line_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn create_takes_hyphenated_game_arguments() {
        let cli = Cli::try_parse_from([
            "sandcore",
            "create",
            "a",
            "--account",
            "Alex",
            "--launch-arg=--width",
            "--launch-arg",
            "640",
            "--profile",
            "background",
        ])
        .unwrap();
        let Cmd::Create(new) = cli.command else {
            panic!("not create")
        };
        let i = Instance::from(new);
        i.validate().unwrap();
        assert_eq!(i.launch_args, ["--width", "640"]);
        assert_eq!(i.profile, Profile::Background);
    }
}
