//! One transient user service per instance, and its limits read back from the kernel.
use crate::config::{parse_cpus, Instance, Kind};
use crate::Result;
use serde::Serialize;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;

const CGROUP: &str = "/sys/fs/cgroup";
const MIB: u64 = 1024 * 1024;

pub fn unit(name: &str) -> String {
    format!("sandcore-{name}.service")
}

/// `systemd-run`'s arguments. A service's cgroup holds every process it ever starts, whatever
/// process group or session they move to, so the limits cover the launcher, the game and helpers.
pub fn run_args(
    instance: &Instance,
    environment: &[(String, String)],
    command: &[OsString],
) -> Vec<OsString> {
    // A server saves its world after SIGTERM.
    let stop_seconds = match instance.kind {
        Kind::Client => 30,
        Kind::Server => 120,
    };
    let mut properties = vec![
        format!("MemoryMax={}M", instance.memory_mb),
        format!("MemorySwapMax={}M", instance.swap_mb),
        format!("CPUWeight={}", instance.cpu_weight),
        "CPUAccounting=yes".into(),
        "MemoryAccounting=yes".into(),
        "TasksAccounting=yes".into(),
        // One process over the limit ends the instance instead of leaving half of it.
        "OOMPolicy=kill".into(),
        // The launcher and the game both get SIGTERM; the game saves and leaves.
        "KillMode=control-group".into(),
        format!("TimeoutStopSec={stop_seconds}"),
    ];
    if let Some(cpus) = &instance.cpu_pinning {
        properties.push(format!("AllowedCPUs={cpus}"));
    }
    let mut args: Vec<OsString> = [
        "--user",
        "--quiet",
        "--slice=sandcore.slice",
        "--service-type=exec",
    ]
    .map(Into::into)
    .into();
    args.push(format!("--unit={}", unit(&instance.name)).into());
    args.push(format!("--description=Sandcore instance {}", instance.name).into());
    args.extend(
        properties
            .into_iter()
            .map(|p| format!("--property={p}").into()),
    );
    args.extend(
        environment
            .iter()
            .map(|(k, v)| format!("--setenv={k}={v}").into()),
    );
    args.push("--".into());
    args.extend(command.iter().cloned());
    args
}

/// Runs a program and returns what it printed; its own error text otherwise.
pub fn output<S: AsRef<OsStr>>(program: &str, args: &[S]) -> Result<String> {
    let out = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let why = String::from_utf8_lossy(&out.stderr);
        Err(format!("{program}: {}", why.trim()))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct State {
    pub active: String,
    pub sub: String,
    pub result: String,
    pub main_pid: u32,
    #[serde(skip)]
    pub cgroup: String,
}

impl State {
    pub fn is_running(&self) -> bool {
        matches!(
            self.active.as_str(),
            "active" | "activating" | "reloading" | "deactivating"
        )
    }
}

fn parse_state(text: &str) -> State {
    let mut state = State::default();
    for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
        match key {
            "ActiveState" => state.active = value.into(),
            "SubState" => state.sub = value.into(),
            "Result" => state.result = value.into(),
            "MainPID" => state.main_pid = value.parse().unwrap_or(0),
            "ControlGroup" => state.cgroup = value.into(),
            _ => {}
        }
    }
    state
}

pub fn state(name: &str) -> Result<State> {
    let text = output(
        "systemctl",
        &[
            "--user",
            "show",
            "--property=ActiveState,SubState,Result,MainPID,ControlGroup",
            &unit(name),
        ],
    )?;
    Ok(parse_state(&text))
}

/// What the kernel enforces and counts for one cgroup. `None` where the file is missing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Limits {
    pub memory_max_mb: Option<u64>,
    pub memory_swap_max_mb: Option<u64>,
    pub memory_current_mb: Option<u64>,
    pub memory_peak_mb: Option<u64>,
    pub cpu_weight: Option<u32>,
    pub cpus: Option<String>,
    pub cpu_usage_usec: Option<u64>,
    pub processes: Option<usize>,
}

pub fn read_limits(cgroup: &Path) -> Limits {
    let read = |file: &str| {
        std::fs::read_to_string(cgroup.join(file))
            .ok()
            .map(|t| t.trim().to_owned())
    };
    let mib = |file: &str| read(file)?.parse::<u64>().ok().map(|b| b / MIB);
    Limits {
        memory_max_mb: mib("memory.max"),
        memory_swap_max_mb: mib("memory.swap.max"),
        memory_current_mb: mib("memory.current"),
        memory_peak_mb: mib("memory.peak"),
        cpu_weight: read("cpu.weight").and_then(|t| t.parse().ok()),
        cpus: read("cpuset.cpus"),
        cpu_usage_usec: read("cpu.stat").and_then(|t| {
            t.lines()
                .find_map(|l| l.strip_prefix("usage_usec "))?
                .parse()
                .ok()
        }),
        processes: read("cgroup.procs").map(|t| t.lines().count()),
    }
}

pub fn limits(state: &State) -> Option<Limits> {
    let relative = state.cgroup.strip_prefix('/').filter(|p| !p.is_empty())?;
    Some(read_limits(&PathBuf::from(CGROUP).join(relative)))
}

/// Compares the kernel's limits with the configuration.
pub fn verify(instance: &Instance, limits: &Limits) -> Result<()> {
    let mut wrong = Vec::new();
    if limits.memory_max_mb != Some(instance.memory_mb) {
        wrong.push(format!("memory.max is {:?} MiB", limits.memory_max_mb));
    }
    // The file is missing on a kernel without swap accounting; then there is no swap to limit.
    if limits
        .memory_swap_max_mb
        .is_some_and(|mb| mb != instance.swap_mb)
    {
        wrong.push(format!(
            "memory.swap.max is {:?} MiB",
            limits.memory_swap_max_mb
        ));
    }
    if limits.cpu_weight != Some(instance.cpu_weight) {
        wrong.push(format!("cpu.weight is {:?}", limits.cpu_weight));
    }
    if let Some(wanted) = &instance.cpu_pinning {
        let have = limits.cpus.as_deref().and_then(|c| parse_cpus(c).ok());
        if have != Some(parse_cpus(wanted)?) {
            wrong.push(format!(
                "cpuset.cpus is {:?} (is cpuset delegated to user@.service?)",
                limits.cpus
            ));
        }
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(format!("limits are not enforced: {}", wrong.join(", ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::tests::{client, server};

    #[test]
    fn every_limit_is_on_the_command_line() {
        let mut c = client("bot");
        c.cpu_pinning = Some("0-3".into());
        c.cpu_weight = 50;
        let args = run_args(
            &c,
            &[("WAYLAND_DISPLAY".into(), "wayland-1".into())],
            &["hl".into()],
        );
        for wanted in [
            "--user",
            "--unit=sandcore-bot.service",
            "--property=MemoryMax=2048M",
            "--property=MemorySwapMax=0M",
            "--property=CPUWeight=50",
            "--property=AllowedCPUs=0-3",
            "--property=KillMode=control-group",
            "--setenv=WAYLAND_DISPLAY=wayland-1",
        ] {
            assert!(args.iter().any(|a| a == wanted), "{wanted}");
        }
        assert_eq!(args[args.len() - 2..], ["--", "hl"]);
        let s = run_args(&server("s"), &[], &[]);
        assert!(s.iter().any(|a| a == "--property=TimeoutStopSec=120"));
        assert!(!s
            .iter()
            .any(|a| a.to_string_lossy().contains("AllowedCPUs")));
    }

    #[test]
    fn state_from_systemctl() {
        let s =
            parse_state("ActiveState=active\nSubState=running\nMainPID=42\nControlGroup=/a/b\n");
        assert!(s.is_running());
        assert_eq!((s.main_pid, s.cgroup.as_str()), (42, "/a/b"));
        assert!(!parse_state("ActiveState=failed\n").is_running());
    }

    #[test]
    fn limits_are_read_and_compared() {
        let dir = tempfile::tempdir().unwrap();
        let put = |f: &str, t: &str| std::fs::write(dir.path().join(f), t).unwrap();
        put("memory.max", "2147483648\n");
        put("memory.swap.max", "0\n");
        put("cpu.weight", "100\n");
        put("cpu.stat", "usage_usec 123\nuser_usec 1\n");
        put("cgroup.procs", "1\n2\n3\n");
        let mut c = client("bot");
        let l = read_limits(dir.path());
        assert_eq!((l.processes, l.cpu_usage_usec), (Some(3), Some(123)));
        verify(&c, &l).unwrap();
        c.cpu_pinning = Some("0,1".into());
        assert!(verify(&c, &l).unwrap_err().contains("cpuset"));
        put("cpuset.cpus", "0-1\n");
        verify(&c, &read_limits(dir.path())).unwrap();
        put("memory.max", "max\n");
        assert!(verify(&c, &read_limits(dir.path()))
            .unwrap_err()
            .contains("memory.max"));
    }
}
