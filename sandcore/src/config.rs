//! `~/.config/sandcore/config.toml` and one `instances/<name>.toml` per instance.
use crate::Result;
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Client,
    Server,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    /// The player's own settings are left alone.
    #[default]
    Normal,
    /// Low frame rate, short distances and no sound, written to `options.txt` before each start.
    Background,
}

fn latest() -> String {
    "latest".into()
}
const fn default_weight() -> u32 {
    100
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Instance {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: Kind,
    /// An installed Horizon tag, or "latest" for the one the launcher picks.
    #[serde(default = "latest")]
    pub version: String,
    /// Name or UUID of an account signed in to the launcher. Clients only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// Hard limit (`memory.max`) for every process of the instance together.
    pub memory_mb: u64,
    /// Swap the instance may use on top (`memory.swap.max`).
    #[serde(default)]
    pub swap_mb: u64,
    /// Video memory set aside for a client in the VRAM budget. The kernel does not enforce it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vram_mb: Option<u64>,
    /// `cpu.weight`, 1 to 10000.
    #[serde(default = "default_weight")]
    pub cpu_weight: u32,
    /// CPUs the instance may run on, for example "0-3,8".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_pinning: Option<String>,
    /// Extra game arguments. Clients only: the launcher's `server` command takes none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub launch_args: Vec<String>,
    /// Started by `sandcore start-all --autostart` when the session opens.
    #[serde(default)]
    pub autostart: bool,
    #[serde(default)]
    pub profile: Profile,
    /// Server a client joins at start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connect: Option<String>,
    /// Port of a server, written to `server.properties`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// The owner agreed to <https://aka.ms/MinecraftEULA> for this server.
    #[serde(default)]
    pub accept_eula: bool,
}

/// First guesses, not measurements: replace them with what `sandcore-measure` shows.
const NORMAL_VRAM_MB: u64 = 1536;
const BACKGROUND_VRAM_MB: u64 = 768;

impl Instance {
    pub fn validate(&self) -> Result<()> {
        valid_name(&self.name)?;
        let bad = |why: String| Err(format!("{}: {why}", self.name));
        if self.memory_mb < 256 {
            return bad("memory_mb must be at least 256".into());
        }
        if !(1..=10_000).contains(&self.cpu_weight) {
            return bad(format!(
                "cpu_weight {} is not in 1..=10000",
                self.cpu_weight
            ));
        }
        if self.version.is_empty() || self.version.starts_with('-') {
            return bad("version must be an installed tag or \"latest\"".into());
        }
        if let Some(cpus) = &self.cpu_pinning {
            parse_cpus(cpus).map_err(|e| format!("{}: cpu_pinning: {e}", self.name))?;
        }
        match self.kind {
            Kind::Client => {
                if self.account.as_deref().is_none_or(str::is_empty) {
                    return bad("a client needs an account".into());
                }
                if self.port.is_some() || self.accept_eula {
                    return bad("port and accept_eula are for servers".into());
                }
            }
            Kind::Server => {
                if self.account.is_some() || self.connect.is_some() || self.vram_mb.is_some() {
                    return bad("account, connect and vram_mb are for clients".into());
                }
                if !self.launch_args.is_empty() {
                    return bad(
                        "launch_args are for clients: `horizon-launcher server` takes none".into(),
                    );
                }
                if self.profile != Profile::Normal {
                    return bad("the background profile is for clients".into());
                }
                if !self.accept_eula {
                    return bad(
                        "a server needs accept_eula = true (https://aka.ms/MinecraftEULA)".into(),
                    );
                }
            }
        }
        Ok(())
    }

    /// Video memory this instance counts for.
    pub fn vram(&self) -> u64 {
        match (self.kind, self.vram_mb, self.profile) {
            (Kind::Server, ..) => 0,
            (_, Some(mb), _) => mb,
            (_, None, Profile::Normal) => NORMAL_VRAM_MB,
            (_, None, Profile::Background) => BACKGROUND_VRAM_MB,
        }
    }
}

/// Names become unit names, file names and launcher instance names.
pub fn valid_name(name: &str) -> Result<()> {
    let ok = (1..=32).contains(&name.len())
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if ok {
        Ok(())
    } else {
        Err(format!(
            "\"{name}\" is not a valid name: use 1 to 32 of a-z, 0-9 and -, not starting with -"
        ))
    }
}

/// Reads a CPU list such as "0-3,8", sorted and without repeats.
pub fn parse_cpus(list: &str) -> Result<Vec<u32>> {
    let number = |s: &str| {
        s.trim()
            .parse::<u32>()
            .ok()
            .filter(|n| *n < 8192)
            .ok_or_else(|| format!("\"{list}\" is not a CPU list like 0-3,8"))
    };
    let mut cpus = Vec::new();
    for part in list.split(',') {
        if let Some((from, to)) = part.split_once('-') {
            let (from, to) = (number(from)?, number(to)?);
            if from > to {
                return Err(format!("\"{part}\" runs backwards"));
            }
            cpus.extend(from..=to);
        } else {
            cpus.push(number(part)?);
        }
    }
    cpus.sort_unstable();
    cpus.dedup();
    Ok(cpus)
}

/// How much video memory there is to hand out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VramMode {
    /// Ask the driver.
    #[default]
    Auto,
    /// The GPU uses system memory: clients' `vram_mb` counts against RAM.
    Shared,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Global {
    /// The launcher program.
    pub launcher: PathBuf,
    /// RAM kept for the system and desktop.
    pub reserve_ram_mb: u64,
    /// VRAM kept for the compositor.
    pub reserve_vram_mb: u64,
    pub vram_mode: VramMode,
    /// Overrides the driver's figure for a dedicated GPU.
    pub vram_total_mb: Option<u64>,
}

impl Default for Global {
    fn default() -> Self {
        Self {
            launcher: "horizon-launcher".into(),
            reserve_ram_mb: 2048,
            reserve_vram_mb: 512,
            vram_mode: VramMode::Auto,
            vram_total_mb: None,
        }
    }
}

/// Where Sandcore keeps its files.
#[derive(Clone, Debug)]
pub struct Paths {
    pub config: PathBuf,
    pub data: PathBuf,
}

impl Paths {
    pub fn from_env() -> Result<Self> {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let dir = |var: &str, fallback: &str| {
            std::env::var_os(var)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .or_else(|| home.as_ref().map(|h| h.join(fallback)))
                .map(|p| p.join("sandcore"))
                .ok_or_else(|| "HOME is not set".to_string())
        };
        Ok(Self {
            config: dir("XDG_CONFIG_HOME", ".config")?,
            data: dir("XDG_DATA_HOME", ".local/share")?,
        })
    }

    pub fn instance(&self, name: &str) -> PathBuf {
        self.config.join("instances").join(format!("{name}.toml"))
    }

    pub fn server_dir(&self, name: &str) -> PathBuf {
        self.data.join("servers").join(name)
    }

    pub fn global(&self) -> Result<Global> {
        let path = self.config.join("config.toml");
        match fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Global::default()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    pub fn load(&self, name: &str) -> Result<Instance> {
        valid_name(name)?;
        let path = self.instance(name);
        let text = fs::read_to_string(&path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                format!("There is no instance \"{name}\". See `sandcore list`.")
            } else {
                format!("{}: {e}", path.display())
            }
        })?;
        parse(&text, name).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Every configured name, sorted. Files that are not `<valid name>.toml` are skipped.
    pub fn names(&self) -> Result<Vec<String>> {
        let dir = self.config.join("instances");
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        };
        let mut names: Vec<String> = entries
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter_map(|f| f.strip_suffix(".toml").map(str::to_owned))
            .filter(|n| valid_name(n).is_ok())
            .collect();
        names.sort();
        Ok(names)
    }

    /// Writes a new instance; an existing one is never replaced.
    pub fn create(&self, instance: &Instance) -> Result<PathBuf> {
        instance.validate()?;
        let path = self.instance(&instance.name);
        let fail = |e: std::io::Error| format!("{}: {e}", path.display());
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(fail)?;
        }
        let text = toml::to_string(instance).map_err(|e| e.to_string())?;
        fs::File::create_new(&path)
            .and_then(|mut f| f.write_all(text.as_bytes()))
            .map_err(fail)?;
        Ok(path)
    }
}

fn parse(text: &str, name: &str) -> Result<Instance> {
    let instance: Instance = toml::from_str(text).map_err(|e| e.to_string())?;
    if instance.name != name {
        return Err(format!(
            "name is \"{}\" but the file is {name}.toml",
            instance.name
        ));
    }
    instance.validate()?;
    Ok(instance)
}

/// Replaces `path` in one step, so a crash never leaves half a file.
pub fn replace_file(path: &Path, text: &str) -> Result<()> {
    let mut name = path.as_os_str().to_owned();
    name.push(".sandcore-tmp");
    let temp = PathBuf::from(name);
    fs::write(&temp, text)
        .and_then(|()| fs::rename(&temp, path))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Sets `key=value` in a Java properties file and keeps every other line.
pub fn set_property(text: &str, key: &str, value: &str) -> String {
    let mut out = String::new();
    let mut done = false;
    for line in text.lines() {
        if line.split_once('=').is_some_and(|(k, _)| k.trim() == key) {
            if !done {
                let _ = writeln!(out, "{key}={value}");
                done = true;
            }
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if !done {
        let _ = writeln!(out, "{key}={value}");
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn client(name: &str) -> Instance {
        parse(
            &format!("name=\"{name}\"\ntype=\"client\"\naccount=\"Alex\"\nmemory_mb=2048\n"),
            name,
        )
        .unwrap()
    }
    pub(crate) fn server(name: &str) -> Instance {
        parse(
            &format!("name=\"{name}\"\ntype=\"server\"\nmemory_mb=2048\naccept_eula=true\n"),
            name,
        )
        .unwrap()
    }

    #[test]
    fn defaults_are_filled_in() {
        let c = client("a");
        assert_eq!(
            (c.version.as_str(), c.cpu_weight, c.swap_mb),
            ("latest", 100, 0)
        );
        assert!(!c.autostart);
        assert_eq!(server("s").vram(), 0);
    }

    #[test]
    fn names_that_could_escape_are_refused() {
        for bad in [
            "",
            "-a",
            "../x",
            "a/b",
            "A",
            "a b",
            "a.b",
            "a%i",
            &"x".repeat(33),
        ] {
            assert!(valid_name(bad).is_err(), "{bad}");
        }
        assert!(valid_name("bot-01").is_ok());
    }

    #[test]
    fn cpu_lists() {
        assert_eq!(parse_cpus("0-2,8,1").unwrap(), [0, 1, 2, 8]);
        for bad in ["", "a", "3-1", "1,", "0-99999999"] {
            assert!(parse_cpus(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn wrong_fields_for_the_type_are_refused() {
        let mut c = client("a");
        c.account = None;
        assert!(c.validate().unwrap_err().contains("account"));
        let mut s = server("s");
        s.launch_args = vec!["--x".into()];
        assert!(s.validate().unwrap_err().contains("takes none"));
        let mut s = server("s");
        s.accept_eula = false;
        assert!(s.validate().unwrap_err().contains("EULA"));
        assert!(parse("name=\"a\"\ntype=\"client\"\nmemroy_mb=1\n", "a").is_err());
        assert!(parse(
            "name=\"b\"\ntype=\"client\"\naccount=\"x\"\nmemory_mb=999\n",
            "a"
        )
        .is_err());
    }

    #[test]
    fn create_never_overwrites_and_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            config: dir.path().join("c"),
            data: dir.path().join("d"),
        };
        assert_eq!(paths.names().unwrap(), Vec::<String>::new());
        let mut c = client("a");
        c.launch_args = vec!["--width".into(), "640".into()];
        c.cpu_pinning = Some("0-3".into());
        paths.create(&c).unwrap();
        assert_eq!(paths.load("a").unwrap(), c);
        assert!(paths.create(&c).is_err());
        assert_eq!(paths.names().unwrap(), ["a"]);
        assert!(paths.load("b").unwrap_err().contains("no instance"));
    }

    #[test]
    fn properties_keep_other_lines() {
        let text = "#hi\nserver-port=25565\nmotd=a=b\n";
        assert_eq!(
            set_property(text, "server-port", "3"),
            "#hi\nserver-port=3\nmotd=a=b\n"
        );
        assert_eq!(set_property("", "server-port", "3"), "server-port=3\n");
    }
}
