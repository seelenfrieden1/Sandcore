//! What each command does.
use crate::budget::{self, Load, Ram};
use crate::config::{replace_file, set_property, Global, Instance, Kind, Paths, Profile};
use crate::launcher::{self, Launcher};
use crate::systemd::{self, Limits, State};
use crate::{gpu, options, Result};
use serde::Serialize;
use std::fs;
use std::process::Command;
use std::time::Duration;

pub struct App {
    pub paths: Paths,
    pub global: Global,
}

#[derive(Debug, Serialize)]
pub struct Status {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: Kind,
    pub account: Option<String>,
    pub state: State,
    pub limits: Option<Limits>,
    /// Whether the kernel's limits are the configured ones. `None` while stopped.
    pub limits_enforced: Option<bool>,
}

impl App {
    pub fn new() -> Result<Self> {
        let paths = Paths::from_env()?;
        let global = paths.global()?;
        Ok(Self { paths, global })
    }

    fn launcher(&self) -> Launcher<'_> {
        Launcher {
            program: &self.global.launcher,
        }
    }

    pub fn create(&self, instance: &Instance) -> Result<()> {
        let path = self.paths.create(instance)?;
        println!("Created {}: {}", instance.name, path.display());
        Ok(())
    }

    pub fn status(&self, name: &str) -> Result<Status> {
        let instance = self.paths.load(name)?;
        let state = systemd::state(name)?;
        let limits = state
            .is_running()
            .then(|| systemd::limits(&state))
            .flatten();
        Ok(Status {
            name: instance.name.clone(),
            kind: instance.kind,
            account: instance.account.clone(),
            limits_enforced: limits
                .as_ref()
                .map(|l| systemd::verify(&instance, l).is_ok()),
            state,
            limits,
        })
    }

    pub fn statuses(&self, names: &[String]) -> Result<Vec<Status>> {
        let names = if names.is_empty() {
            self.paths.names()?
        } else {
            names.to_vec()
        };
        names.iter().map(|n| self.status(n)).collect()
    }

    /// Running instances' budgets. The limit counted is the kernel's, since the file may have
    /// been edited after the start.
    fn running(&self, except: &str) -> Result<Vec<(Instance, Load)>> {
        let mut running = Vec::new();
        for name in self.paths.names()?.iter().filter(|n| *n != except) {
            let state = systemd::state(name)?;
            if !state.is_running() {
                continue;
            }
            let instance = self.paths.load(name)?;
            let limits = systemd::limits(&state).unwrap_or_default();
            let load = Load {
                ram_limit: limits.memory_max_mb.unwrap_or(instance.memory_mb),
                ram_used: limits.memory_current_mb.unwrap_or(0),
                vram: instance.vram(),
            };
            running.push((instance, load));
        }
        Ok(running)
    }

    pub fn start(&self, name: &str) -> Result<()> {
        let instance = self.paths.load(name)?;
        fs::create_dir_all(&self.paths.data)
            .map_err(|e| format!("{}: {e}", self.paths.data.display()))?;
        // Two starts at once must not both take the last free memory.
        let lock_path = self.paths.data.join("start.lock");
        let lock = fs::File::create(&lock_path)
            .and_then(|f| f.lock().map(|()| f))
            .map_err(|e| format!("{}: {e}", lock_path.display()))?;
        self.start_locked(&instance)
            .map_err(|e| format!("{name} was not started: {e}"))?;
        drop(lock);
        println!("Started {name}");
        Ok(())
    }

    fn start_locked(&self, instance: &Instance) -> Result<()> {
        let name = &instance.name;
        if systemd::state(name)?.is_running() {
            return Err("it is already running".into());
        }
        let launcher = self.launcher();
        launcher.require_version(&instance.version)?;
        let running = self.running(name)?;
        let mut environment = Vec::new();
        if let (Kind::Client, Some(account)) = (instance.kind, &instance.account) {
            let accounts = launcher.accounts()?;
            let uuid = accounts.find(account)?;
            for (other, _) in &running {
                if other.account.as_deref().and_then(|a| accounts.find(a).ok()) == Some(uuid) {
                    eprintln!(
                        "warning: {} already plays as {account}; a server keeps only one of them",
                        other.name
                    );
                }
            }
            environment = display()?;
        }
        self.check_budget(instance, &running)?;
        match instance.kind {
            Kind::Client => {
                let home = launcher.ensure_instance(name)?;
                if instance.profile == Profile::Background {
                    edit(&home.join("options.txt"), |text| {
                        options::merge(text, options::BACKGROUND)
                    })?;
                }
            }
            Kind::Server => {
                let dir = self.paths.server_dir(name);
                fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
                if let Some(port) = instance.port {
                    edit(&dir.join("server.properties"), |text| {
                        set_property(text, "server-port", &port.to_string())
                    })?;
                }
            }
        }
        // A failed unit of the last run would keep its name taken; there may be none.
        let unit = systemd::unit(name);
        let _ = systemd::output("systemctl", &["--user", "reset-failed", &unit]);
        let command = launcher::command(
            &self.global.launcher,
            instance,
            &self.paths.server_dir(name),
        );
        systemd::output(
            "systemd-run",
            &systemd::run_args(instance, &environment, &command),
        )?;
        self.confirm(instance)
    }

    fn check_budget(&self, instance: &Instance, running: &[(Instance, Load)]) -> Result<()> {
        let meminfo =
            fs::read_to_string("/proc/meminfo").map_err(|e| format!("/proc/meminfo: {e}"))?;
        let (total, available) = budget::parse_meminfo(&meminfo)?;
        let loads: Vec<Load> = running.iter().map(|(_, load)| *load).collect();
        budget::check(
            Ram {
                total,
                available,
                reserve: self.global.reserve_ram_mb,
            },
            gpu::vram(&self.global),
            &loads,
            Load {
                ram_limit: instance.memory_mb,
                ram_used: 0,
                vram: instance.vram(),
            },
        )
    }

    /// Reads the limits back, and catches a launcher that gives up at once.
    fn confirm(&self, instance: &Instance) -> Result<()> {
        let name = &instance.name;
        let ended =
            || format!("it ended right after starting. `sandcore logs {name}` has its output");
        let state = systemd::state(name)?;
        if !state.is_running() {
            return Err(ended());
        }
        let limits = systemd::limits(&state).unwrap_or_default();
        if let Err(e) = systemd::verify(instance, &limits) {
            // It may have ended between the two reads, which empties the cgroup.
            if !systemd::state(name)?.is_running() {
                return Err(ended());
            }
            self.stop(name)?;
            return Err(e);
        }
        std::thread::sleep(Duration::from_secs(2));
        if systemd::state(name)?.is_running() {
            Ok(())
        } else {
            Err(ended())
        }
    }

    pub fn stop(&self, name: &str) -> Result<()> {
        self.paths.load(name)?;
        systemd::output("systemctl", &["--user", "stop", &systemd::unit(name)]).map(drop)
    }

    /// Starts every instance, or only those with `autostart`. One refusal does not stop the rest.
    pub fn start_all(&self, only_autostart: bool) -> Result<()> {
        let mut failed = Vec::new();
        for name in self.paths.names()? {
            let started = self.paths.load(&name).and_then(|instance| {
                let wanted = instance.autostart || !only_autostart;
                if wanted && !systemd::state(&name)?.is_running() {
                    self.start(&name)
                } else {
                    Ok(())
                }
            });
            if let Err(e) = started {
                eprintln!("error: {e}");
                failed.push(name);
            }
        }
        if failed.is_empty() {
            Ok(())
        } else {
            Err(format!("not started: {}", failed.join(", ")))
        }
    }

    /// Stops all at once: `systemctl` sends every unit its SIGTERM before it waits.
    pub fn stop_all(&self) -> Result<()> {
        let mut args = vec!["--user".to_owned(), "stop".to_owned()];
        for name in self.paths.names()? {
            if systemd::state(&name)?.is_running() {
                args.push(systemd::unit(&name));
            }
        }
        if args.len() > 2 {
            systemd::output("systemctl", &args)?;
        }
        println!("Stopped {}", args.len() - 2);
        Ok(())
    }

    pub fn logs(&self, name: &str, lines: u32, follow: bool) -> Result<()> {
        self.paths.load(name)?;
        let mut command = Command::new("journalctl");
        command
            .arg(format!("--user-unit={}", systemd::unit(name)))
            .arg(format!("--lines={lines}"))
            .arg("--no-pager");
        if follow {
            command.arg("--follow");
        }
        let status = command.status().map_err(|e| format!("journalctl: {e}"))?;
        // Ctrl+C is how a follow ends.
        if status.success() || follow {
            Ok(())
        } else {
            Err(format!("journalctl: {status}"))
        }
    }
}

/// The compositor's address, from this process or from the user manager (over SSH, for example).
fn display() -> Result<Vec<(String, String)>> {
    const NAMES: [&str; 2] = ["WAYLAND_DISPLAY", "XDG_CURRENT_DESKTOP"];
    let mut found: Vec<(String, String)> = NAMES
        .iter()
        .filter_map(|n| Some(((*n).to_owned(), std::env::var(n).ok()?)))
        .collect();
    if !found.iter().any(|(n, _)| n == "WAYLAND_DISPLAY") {
        let manager = systemd::output("systemctl", &["--user", "show-environment"])?;
        found = manager
            .lines()
            .filter_map(|l| l.split_once('='))
            .filter(|(n, _)| NAMES.contains(n))
            .map(|(n, v)| (n.to_owned(), v.to_owned()))
            .collect();
    }
    if found.iter().any(|(n, _)| n == "WAYLAND_DISPLAY") {
        Ok(found)
    } else {
        Err("a client needs the desktop session: WAYLAND_DISPLAY is not set".into())
    }
}

/// Rewrites a text file that may not exist yet.
fn edit(path: &std::path::Path, change: impl FnOnce(&str) -> String) -> Result<()> {
    let old = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let new = change(&old);
    if new == old {
        return Ok(());
    }
    replace_file(path, &new)
}
