//! The launcher's command line: `docs/launcher-commands.md` at the pinned commit.
use crate::config::{Instance, Kind};
use crate::Result;
use serde::Deserialize;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct Launcher<'a> {
    pub program: &'a Path,
}

#[derive(Debug, Deserialize)]
struct LauncherInstance {
    name: String,
    home: PathBuf,
}

#[derive(Debug, Deserialize)]
struct Installed {
    installed: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct Accounts {
    accounts: Vec<Account>,
    /// False when the launcher was built without `HORIZON_MSA_CLIENT_ID`.
    #[serde(default)]
    sign_in_configured: bool,
}

#[derive(Debug, Deserialize)]
struct Account {
    name: String,
    uuid: String,
}

impl Accounts {
    /// The account's UUID, or what to do about its absence.
    pub fn find(&self, who: &str) -> Result<&str> {
        let plain = |s: &str| s.replace('-', "").to_lowercase();
        if let Some(a) = self
            .accounts
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(who) || plain(&a.uuid) == plain(who))
        {
            return Ok(&a.uuid);
        }
        Err(if self.sign_in_configured {
            format!("account \"{who}\" is not signed in: run `horizon-launcher account sign-in`")
        } else {
            format!(
                "account \"{who}\" is not signed in, and this launcher was built without a \
                 Microsoft client ID (HORIZON_MSA_CLIENT_ID), so it can't sign anyone in"
            )
        })
    }
}

impl Launcher<'_> {
    fn json<T: for<'d> Deserialize<'d>>(&self, args: &[&str]) -> Result<T> {
        let shown = format!("{} {}", self.program.display(), args.join(" "));
        let out = Command::new(self.program)
            .arg("--json")
            .args(args)
            .output()
            .map_err(|e| format!("{shown}: {e}"))?;
        if !out.status.success() {
            let why = String::from_utf8_lossy(&out.stderr);
            return Err(format!("{shown}: {}", why.trim()));
        }
        serde_json::from_slice(&out.stdout).map_err(|e| format!("{shown}: unexpected reply: {e}"))
    }

    pub fn accounts(&self) -> Result<Accounts> {
        self.json(&["account", "list"])
    }

    pub fn require_version(&self, version: &str) -> Result<()> {
        let have: Installed = self.json(&["versions", "--installed"])?;
        if have.installed.is_empty() {
            return Err(
                "no Horizon version is installed: run `horizon-launcher install latest`, \
                        then `horizon-launcher prepare --download`"
                    .into(),
            );
        }
        if version == "latest" || have.installed.iter().any(|v| v == version) {
            return Ok(());
        }
        Err(format!(
            "Horizon {version} is not installed (installed: {}): run `horizon-launcher install {version}`",
            have.installed.join(", ")
        ))
    }

    /// The game folder of the launcher instance called `name`, if there is one.
    pub fn home(&self, name: &str) -> Result<Option<PathBuf>> {
        let all: Vec<LauncherInstance> = self.json(&["instance", "list"])?;
        Ok(all.into_iter().find(|i| i.name == name).map(|i| i.home))
    }

    /// Makes sure the launcher has its own instance for this client, so saves, options and logs
    /// are never shared between clients.
    pub fn ensure_instance(&self, name: &str) -> Result<PathBuf> {
        if let Some(home) = self.home(name)? {
            return Ok(home);
        }
        let made: LauncherInstance = self.json(&["instance", "create", name])?;
        Ok(made.home)
    }
}

/// What the instance's unit runs. `--account` picks the account for this launch only, so the
/// launcher's global selection is neither used nor changed.
pub fn command(program: &Path, instance: &Instance, server_dir: &Path) -> Vec<OsString> {
    let mut cmd: Vec<OsString> = vec![program.into()];
    let version = (instance.version != "latest").then_some(instance.version.as_str());
    match instance.kind {
        Kind::Client => {
            cmd.extend(["play", "--instance"].map(Into::into));
            cmd.push((&instance.name).into());
            if let Some(account) = &instance.account {
                cmd.extend(["--account".into(), account.into()]);
            }
            if let Some(version) = version {
                cmd.extend(["--version", version].map(Into::into));
            }
            if let Some(server) = &instance.connect {
                cmd.extend(["--server".into(), server.into()]);
            }
            cmd.extend(
                instance
                    .launch_args
                    .iter()
                    .map(|a| format!("--arg={a}").into()),
            );
        }
        Kind::Server => {
            cmd.extend(["server".into(), "--dir".into(), server_dir.into()]);
            if let Some(version) = version {
                cmd.extend(["--version", version].map(Into::into));
            }
            if instance.accept_eula {
                cmd.push("--accept-eula".into());
            }
        }
    }
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::tests::{client, server};

    #[test]
    fn client_command_names_its_own_account() {
        let mut c = client("bot");
        c.version = "v2026.10.23".into();
        c.connect = Some("localhost:25566".into());
        c.launch_args = vec!["--width".into(), "640".into()];
        let cmd = command(Path::new("hl"), &c, Path::new("/unused"));
        assert_eq!(
            cmd,
            [
                "hl",
                "play",
                "--instance",
                "bot",
                "--account",
                "Alex",
                "--version",
                "v2026.10.23",
                "--server",
                "localhost:25566",
                "--arg=--width",
                "--arg=640"
            ]
        );
    }

    #[test]
    fn server_command() {
        let cmd = command(Path::new("hl"), &server("s"), Path::new("/srv/s"));
        assert_eq!(cmd, ["hl", "server", "--dir", "/srv/s", "--accept-eula"]);
    }

    #[test]
    fn accounts_by_name_or_uuid() {
        let a: Accounts = serde_json::from_str(
            r#"{"accounts":[{"name":"Alex","uuid":"069a79f4-44e9-4726-a5be-fca90e38aaf5","selected":true}],
                "sign_in_configured":true,"owner":true}"#,
        )
        .unwrap();
        assert!(a.find("alex").is_ok());
        assert!(a.find("069a79f444e94726a5befca90e38aaf5").is_ok());
        assert!(a.find("Steve").unwrap_err().contains("sign-in"));
        let none: Accounts = serde_json::from_str(r#"{"accounts":[]}"#).unwrap();
        assert!(none
            .find("Alex")
            .unwrap_err()
            .contains("HORIZON_MSA_CLIENT_ID"));
    }
}
