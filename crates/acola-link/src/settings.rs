//! How to reach a host (D26): the ssh command or a connect command, from `--ssh` / `--connect`,
//! `ACOLA_SSH` / `ACOLA_CONNECT`, or the host's entry in `~/.config/acola/config.toml`, in that
//! order of precedence.
//!
//! ```toml
//! [hosts.vm1]
//! connect = ["virtctl", "ssh", "-n", "builds", "vmi/vm1", "--local-ssh=false", "--command"]
//!
//! [hosts.build]
//! ssh_command = "ssh -F ~/.ssh/build_config"   # a string is split into words
//! ```

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::words;
use crate::{Error, Result};

/// A command: a list of words, or a string split like a shell would.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged, expecting = "a command: a string or a list of words")]
pub enum Command {
    Words(Vec<String>),
    Line(String),
}

impl Command {
    fn words(&self, home: Option<&str>) -> Result<Vec<String>> {
        match self {
            Command::Words(w) if w.is_empty() => Err(Error::Launch("empty command".into())),
            Command::Words(w) => Ok(w.clone()),
            Command::Line(s) => words::split(s, home),
        }
    }
}

/// A host's entry; other keys are ignored, and `Config::unknown` lists them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct HostSettings {
    pub ssh_command: Option<Command>,
    pub connect: Option<Command>,
}

/// `~/.config/acola/config.toml`, the parts the link reads.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub hosts: BTreeMap<String, HostSettings>,
    /// Keys the link does not read, as paths like `hosts.vm1.address`; they are ignored, not
    /// refused, so a file written for another acola version still works (D5).
    #[serde(skip)]
    pub unknown: Vec<String>,
}

/// A key as a path segment: bare if it is a TOML bare key, else quoted, so `hosts."my.host".x`
/// cannot be read as another path and no control character is printed raw.
fn segment(k: &str) -> String {
    if !k.is_empty()
        && k.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        k.to_string()
    } else {
        format!("{k:?}")
    }
}

/// The key paths of `table` other than the top-level `hosts` and, inside it, each host's
/// `ssh_command` and `connect`. An unknown table is named once, not walked.
fn unknown_keys(table: &toml::Table) -> Vec<String> {
    let mut out = Vec::new();
    for (k, v) in table {
        match (k.as_str(), v.as_table()) {
            ("hosts", Some(hosts)) => {
                for (name, host) in hosts {
                    let Some(host) = host.as_table() else {
                        continue;
                    };
                    for key in host
                        .keys()
                        .filter(|k| !matches!(k.as_str(), "ssh_command" | "connect"))
                    {
                        out.push(format!("hosts.{}.{}", segment(name), segment(key)));
                    }
                }
            }
            _ => out.push(segment(k)),
        }
    }
    out
}

impl Config {
    pub fn parse(text: &str) -> Result<Config> {
        let mut config: Config =
            toml::from_str(text).map_err(|e| Error::Launch(format!("config: {e}")))?;
        let table: toml::Table = text
            .parse()
            .map_err(|e| Error::Launch(format!("config: {e}")))?;
        config.unknown = unknown_keys(&table);
        Ok(config)
    }

    /// Reads the file; a missing file is an empty configuration.
    pub fn load(path: &Path) -> Result<Config> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                Config::parse(&text).map_err(|e| Error::Launch(format!("{}: {e}", path.display())))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(Error::Launch(format!("{}: {e}", path.display()))),
        }
    }

    pub fn host(&self, name: &str) -> HostSettings {
        self.hosts.get(name).cloned().unwrap_or_default()
    }
}

/// acola's configuration and state directory: `~/.config/acola`.
pub fn config_dir(home: &Path) -> PathBuf {
    home.join(".config/acola")
}

/// The configuration file.
pub fn config_path(home: &Path) -> PathBuf {
    config_dir(home).join("config.toml")
}

/// What acola remembers of build hosts' CPUs (D20).
pub fn host_cpus_path(home: &Path) -> PathBuf {
    config_dir(home).join("host-cpus")
}

/// How the session reaches the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Via {
    /// An ssh-compatible client and its own options; acola adds its options and the host.
    Ssh(Vec<String>),
    /// A command that gives a shell on the host; acola appends the agent's command line.
    Connect(Vec<String>),
}

/// The values each source gives.
#[derive(Debug, Clone, Default)]
pub struct Sources {
    pub cli: HostSettings,
    pub env: HostSettings,
    pub host: HostSettings,
}

impl Sources {
    /// The command line's values, the environment's (`ACOLA_SSH`, `ACOLA_CONNECT`, empty counts
    /// as unset), and the host's entry.
    pub fn new(
        cli_ssh: Option<String>,
        cli_connect: Option<String>,
        env: impl Fn(&str) -> Option<String>,
        host: HostSettings,
    ) -> Sources {
        let var = |k| {
            env(k)
                .filter(|v: &String| !v.trim().is_empty())
                .map(Command::Line)
        };
        Sources {
            cli: HostSettings {
                ssh_command: cli_ssh.map(Command::Line),
                connect: cli_connect.map(Command::Line),
            },
            env: HostSettings {
                ssh_command: var("ACOLA_SSH"),
                connect: var("ACOLA_CONNECT"),
            },
            host,
        }
    }

    /// The first source that sets either command wins; one source setting both is an error.
    pub fn resolve(&self, home: Option<&str>) -> Result<Via> {
        let levels = [
            ("the command line", &self.cli, "--ssh", "--connect"),
            ("the environment", &self.env, "ACOLA_SSH", "ACOLA_CONNECT"),
            ("the host's settings", &self.host, "ssh_command", "connect"),
        ];
        for (from, s, a, b) in levels {
            match (&s.ssh_command, &s.connect) {
                (Some(_), Some(_)) => {
                    return Err(Error::Launch(format!("{from} sets both {a} and {b}")));
                }
                (Some(c), None) => return Ok(Via::Ssh(c.words(home)?)),
                (None, Some(c)) => return Ok(Via::Connect(c.words(home)?)),
                (None, None) => {}
            }
        }
        Ok(Via::Ssh(vec!["ssh".into()]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(toml: &str) -> HostSettings {
        Config::parse(toml).unwrap().host("h")
    }

    fn s(v: &str) -> Option<String> {
        Some(v.into())
    }

    #[test]
    fn precedence_cli_then_env_then_host() {
        let h = host("[hosts.h]\nssh_command = [\"ssh\", \"-F\", \"host_config\"]\n");
        let env = |k: &str| (k == "ACOLA_SSH").then(|| "ssh -F env_config".to_string());
        let all = Sources::new(s("ssh -F cli_config"), None, env, h.clone());
        assert_eq!(
            all.resolve(None).unwrap(),
            Via::Ssh(vec!["ssh".into(), "-F".into(), "cli_config".into()])
        );
        let no_cli = Sources::new(None, None, env, h.clone());
        assert_eq!(
            no_cli.resolve(None).unwrap(),
            Via::Ssh(vec!["ssh".into(), "-F".into(), "env_config".into()])
        );
        let only_host = Sources::new(None, None, |_| None, h);
        assert_eq!(
            only_host.resolve(None).unwrap(),
            Via::Ssh(vec!["ssh".into(), "-F".into(), "host_config".into()])
        );
        let none = Sources::new(None, None, |_| None, HostSettings::default());
        assert_eq!(none.resolve(None).unwrap(), Via::Ssh(vec!["ssh".into()]));
    }

    #[test]
    fn connect_at_a_higher_level_wins_over_ssh_below() {
        let h = host("[hosts.h]\nssh_command = \"ssh -p 2222\"\n");
        let env = |k: &str| (k == "ACOLA_CONNECT").then(|| "kubectl exec -i pod --".to_string());
        let src = Sources::new(None, None, env, h.clone());
        assert_eq!(
            src.resolve(None).unwrap(),
            Via::Connect(vec![
                "kubectl".into(),
                "exec".into(),
                "-i".into(),
                "pod".into(),
                "--".into()
            ])
        );
        let src = Sources::new(s("ssh"), None, env, h);
        assert_eq!(src.resolve(None).unwrap(), Via::Ssh(vec!["ssh".into()]));
        let both = Sources::new(s("ssh"), s("sh -c"), |_| None, HostSettings::default());
        assert!(both.resolve(None).is_err());
        let empty_env = Sources::new(None, None, |_| Some(" ".into()), HostSettings::default());
        assert_eq!(
            empty_env.resolve(None).unwrap(),
            Via::Ssh(vec!["ssh".into()])
        );
    }

    #[test]
    fn unknown_keys_are_listed_not_refused() {
        let c = Config::parse(
            "[hosts.h]\nssh_command = \"ssh\"\nssh_comand = \"x\"\n\n[daemon]\nport = 1\n\n[hosts.h.extra]\na = 1\n",
        )
        .unwrap();
        assert_eq!(c.unknown, ["daemon", "hosts.h.extra", "hosts.h.ssh_comand"]);
        assert_eq!(c.host("h").ssh_command, Some(Command::Line("ssh".into())));
        assert!(Config::parse("").unwrap().unknown.is_empty());
        let odd = Config::parse("[hosts.\"my.host\"]\n\"a b\" = 1\n\"q\\\"\" = 2\n").unwrap();
        assert_eq!(
            odd.unknown,
            [r#"hosts."my.host"."a b""#, r#"hosts."my.host"."q\"""#]
        );
        let top = Config::parse("verbose = true\n").unwrap();
        assert_eq!(top.unknown, ["verbose"]);
    }

    #[test]
    fn a_bad_command_says_what_is_expected() {
        let e = Config::parse("[hosts.h]\nconnect = 3\n")
            .unwrap_err()
            .to_string();
        assert!(e.contains("a string or a list of words"), "{e}");
    }

    #[test]
    fn config_file() {
        let c = Config::parse(
            "[hosts.vm1]\nconnect = [\"virtctl\", \"ssh\", \"--command\"]\naddress = \"127.0.0.1:7700\"\n\n[hosts.b]\nssh_command = \"ssh -i ~/k\"\n",
        )
        .unwrap();
        assert_eq!(
            c.host("vm1").connect,
            Some(Command::Words(vec![
                "virtctl".into(),
                "ssh".into(),
                "--command".into()
            ]))
        );
        let b = Sources::new(None, None, |_| None, c.host("b"));
        assert_eq!(
            b.resolve(Some("/h")).unwrap(),
            Via::Ssh(vec!["ssh".into(), "-i".into(), "/h/k".into()])
        );
        assert_eq!(c.host("unknown"), HostSettings::default());
        assert_eq!(c.unknown, ["hosts.vm1.address"]);
        assert!(
            Config::parse("[hosts.x]\nconnect = []\n")
                .unwrap()
                .host("x")
                .connect
                .unwrap()
                .words(None)
                .is_err()
        );
        assert!(Config::parse("hosts = 3").is_err());
        let dir = tempfile::tempdir().unwrap();
        assert!(
            Config::load(&dir.path().join("missing.toml"))
                .unwrap()
                .hosts
                .is_empty()
        );
    }
}
