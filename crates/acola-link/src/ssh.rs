//! The launcher (D4, D20, D26): starts the agent on the host through ssh, with acola's own master
//! socket, `ControlPersist=10m`, `Compression=no`, no tty and D20's cipher order, or through a
//! connect command.

use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use crate::cipher;
use crate::settings::{self, Via};
use crate::{Error, Result};

/// The master stays this long after the last session (D4).
pub const PERSIST: &str = "10m";
/// A master log above this size is cut down to its last cipher line.
const LOG_MAX: u64 = 1 << 20;

/// acola's master socket and its log for one ssh command and host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Control {
    pub socket: PathBuf,
    pub log: PathBuf,
}

impl Control {
    /// Named by a hash of the ssh command and the host, so another `--ssh` gets its own master.
    /// The directory stays short: macOS limits socket paths to 104 bytes.
    pub fn new(dir: &Path, ssh: &[String], host: &str) -> Control {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in ssh
            .iter()
            .flat_map(|w| w.bytes().chain([0]))
            .chain(host.bytes())
        {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        let socket = dir.join(format!("{h:016x}"));
        Control {
            log: socket.with_extension("log"),
            socket,
        }
    }
}

/// Where acola keeps its master sockets: `~/.config/acola/ssh`.
pub fn control_dir(home: &Path) -> PathBuf {
    settings::config_dir(home).join("ssh")
}

fn control_path(control: &Control) -> String {
    format!("ControlPath={}", control.socket.display())
}

/// The ssh options acola adds (D4, D20): before the host, after the user's own words, so options
/// the user gives win (ssh takes the first value of an option).
pub fn ssh_options(control: &Control, ciphers: Option<&[String]>) -> Vec<String> {
    let mut opts = vec![
        "ControlMaster=auto".to_string(),
        control_path(control),
        format!("ControlPersist={PERSIST}"),
        "Compression=no".to_string(),
    ];
    if let Some(c) = ciphers {
        opts.push(format!("Ciphers={}", c.join(",")));
    }
    // No tty and no X11: the agent's stdin and stdout are the lane.
    let mut o = vec!["-T".to_string(), "-x".to_string()];
    for opt in opts {
        o.push("-o".into());
        o.push(opt);
    }
    o.push("-v".into());
    o.push("-E".into());
    o.push(control.log.to_string_lossy().into_owned());
    o
}

/// How the agent is reached, with what each way needs.
#[derive(Debug, Clone)]
pub(crate) enum Route {
    /// ssh with acola's master.
    Ssh {
        /// The user's ssh command.
        words: Vec<String>,
        control: Control,
        ciphers: Option<Vec<String>>,
        /// The local ssh's version line, for `--stats`.
        version: String,
    },
    /// A command that gives a shell on the host.
    Connect { words: Vec<String> },
}

/// The command line that runs `remote` (the agent's command line) on `host`.
pub(crate) fn plan(route: &Route, host: &str, remote: &str) -> Vec<String> {
    match route {
        Route::Ssh {
            words,
            control,
            ciphers,
            ..
        } => {
            let mut argv = words.clone();
            argv.extend(ssh_options(control, ciphers.as_deref()));
            argv.push(host.to_string());
            argv.push(remote.to_string());
            argv
        }
        Route::Connect { words } => {
            let mut argv = words.clone();
            argv.push(remote.to_string());
            argv
        }
    }
}

fn command(argv: &[String]) -> Command {
    let mut c = Command::new(&argv[0]);
    c.args(&argv[1..]);
    c
}

fn launch_error(argv: &[String]) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |e| Error::Launch(format!("{}: {e}", argv[0]))
}

fn output(argv: &[String], extra: &[&str]) -> Result<std::process::Output> {
    command(argv)
        .args(extra)
        .stdin(Stdio::null())
        .output()
        .map_err(launch_error(argv))
}

/// The local ssh's version line (`ssh -V` prints it on stderr).
pub fn version(ssh: &[String]) -> Result<String> {
    let o = output(&ssh[..1], &["-V"])?;
    let text = String::from_utf8_lossy(&o.stderr);
    Ok(text.lines().next().unwrap_or_default().to_string())
}

/// The host's effective configuration under the user's ssh command (`ssh -G`).
pub fn effective_config(ssh: &[String], host: &str) -> Result<String> {
    let o = output(ssh, &["-G", host])?;
    if !o.status.success() {
        return Err(Error::Launch(format!(
            "{} -G {host}: {}",
            ssh.join(" "),
            String::from_utf8_lossy(&o.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

/// The `SendEnv` patterns of `ssh -G` output (D21).
pub fn send_env(config: &str) -> Vec<String> {
    config
        .lines()
        .filter_map(|l| l.strip_prefix("sendenv "))
        .flat_map(|v| v.split_whitespace().map(str::to_string))
        .collect()
}

/// Whether `name` matches an ssh pattern of `*` and `?`.
pub fn pattern_matches(pattern: &str, name: &str) -> bool {
    fn go(p: &[u8], n: &[u8]) -> bool {
        match (p.first(), n.first()) {
            (None, None) => true,
            (Some(b'*'), _) => go(&p[1..], n) || (!n.is_empty() && go(p, &n[1..])),
            (Some(b'?'), Some(_)) => go(&p[1..], &n[1..]),
            (Some(a), Some(b)) => a == b && go(&p[1..], &n[1..]),
            _ => false,
        }
    }
    go(pattern.as_bytes(), name.as_bytes())
}

/// The master's process id when it runs (`ssh -O check`).
pub fn master_pid(ssh: &[String], control: &Control, host: &str) -> Option<u32> {
    let o = output(ssh, &["-o", &control_path(control), "-O", "check", host]).ok()?;
    if !o.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&o.stderr);
    let pid = text.split("pid=").nth(1)?;
    pid.trim_end_matches(|c: char| !c.is_ascii_digit())
        .split(')')
        .next()?
        .parse()
        .ok()
}

/// Prepares the master's directory and log: with no master running a new one logs from an
/// empty file; a long log is cut to its last cipher line.
pub fn prepare(control: &Control, running: bool) -> Result<()> {
    if let Some(dir) = control.socket.parent() {
        std::fs::create_dir_all(dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        }
    }
    let size = std::fs::metadata(&control.log).map_or(0, |m| m.len());
    if !running {
        std::fs::write(&control.log, "")?;
    } else if size > LOG_MAX {
        let text = std::fs::read_to_string(&control.log).unwrap_or_default();
        let keep = cipher::negotiated(&text)
            .map(|c| format!("debug1: kex: server->client cipher: {c} (kept by acola)\n"))
            .unwrap_or_default();
        std::fs::write(&control.log, keep)?;
    }
    Ok(())
}

/// The cipher in use, from the master's log.
pub fn cipher_in_use(control: &Control) -> Option<String> {
    cipher::negotiated(&std::fs::read_to_string(&control.log).ok()?)
}

/// A started agent: its stdin and stdout are lane 0.
pub struct Session {
    pub child: Child,
    pub stdin: ChildStdin,
    pub stdout: ChildStdout,
    /// Copies the command's stderr to acola's (`Terminal::Session`); see [`stderr_done`].
    pub stderr: Option<std::thread::JoinHandle<()>>,
}

/// Waits up to a second, once the command has exited, for the rest of its stderr.
pub fn stderr_done(copy: Option<std::thread::JoinHandle<()>>) {
    let Some(t) = copy else { return };
    let end = std::time::Instant::now() + std::time::Duration::from_secs(1);
    while !t.is_finished() && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    if t.is_finished() {
        let _ = t.join();
    }
}

/// How the launched command shares the terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Terminal {
    /// stderr stays the user's, and Ctrl-C ends it with acola.
    Shared,
    /// A build session (D21): Ctrl-C is acola's to forward, so the command ignores SIGINT and
    /// SIGQUIT (OpenSSH keeps an ignored signal), and its stderr is copied to acola's through a
    /// pipe, so it cannot make a descriptor acola writes the build's output to non-blocking.
    Session,
}

/// Runs `argv` with piped stdin and stdout.
pub fn spawn(argv: &[String], terminal: Terminal) -> Result<Session> {
    let mut cmd = command(argv);
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped());
    if terminal == Terminal::Session {
        cmd.stderr(Stdio::piped());
        // SAFETY: signal is async-signal-safe.
        unsafe {
            cmd.pre_exec(|| {
                libc::signal(libc::SIGINT, libc::SIG_IGN);
                libc::signal(libc::SIGQUIT, libc::SIG_IGN);
                Ok(())
            });
        }
    }
    let mut child = cmd.spawn().map_err(launch_error(argv))?;
    let stderr = child.stderr.take().map(|mut err| {
        std::thread::spawn(move || {
            let _ = std::io::copy(&mut err, &mut std::io::stderr());
        })
    });
    let stdin = child.stdin.take().expect("piped");
    let stdout = child.stdout.take().expect("piped");
    Ok(Session {
        child,
        stdin,
        stdout,
        stderr,
    })
}

/// Everything about reaching one host, resolved once per run.
#[derive(Debug, Clone)]
pub struct Launcher {
    route: Route,
    pub host: String,
    /// The variables RUN carries: ssh's `SendEnv` patterns, or LANG and LC_* for a connect
    /// command (D21).
    pub send_env: Vec<String>,
}

impl Launcher {
    /// Resolves the ssh options for `host`: the effective ciphers from `ssh -G` reordered by
    /// D20's table and what is known of the host's CPU. A connect command needs nothing.
    /// A host that starts with `-` is refused: ssh would take it as an option, and a host can
    /// come from a tree's `.acola`.
    pub fn new(via: Via, host: &str, home: &Path, host_aes: bool) -> Result<Launcher> {
        if host.is_empty() || host.starts_with('-') {
            return Err(Error::Launch(format!("{host:?} is not a host name")));
        }
        let (route, send_env) = match via {
            Via::Ssh(words) => {
                let control = Control::new(&control_dir(home), &words, host);
                let version = version(&words)?;
                let local = cipher::Local::this(&version);
                let config = effective_config(&words, host)?;
                let effective = cipher::effective(&config);
                let ciphers = cipher::order(&effective, cipher::table(&local), host_aes);
                let route = Route::Ssh {
                    words,
                    control,
                    ciphers,
                    version,
                };
                (route, self::send_env(&config))
            }
            Via::Connect(words) => (Route::Connect { words }, vec!["LANG".into(), "LC_*".into()]),
        };
        Ok(Launcher {
            route,
            host: host.to_string(),
            send_env,
        })
    }

    /// `ssh` or `connect`, for `--stats`.
    pub fn transport(&self) -> &'static str {
        match self.route {
            Route::Ssh { .. } => "ssh",
            Route::Connect { .. } => "connect",
        }
    }

    /// The local ssh's version line; none for a connect command.
    pub fn ssh_version(&self) -> Option<&str> {
        match &self.route {
            Route::Ssh { version, .. } => Some(version),
            Route::Connect { .. } => None,
        }
    }

    /// Starts `remote` on the host: lane 0, or another lane (each runs the command again; over
    /// ssh it shares the master).
    pub fn spawn(&self, remote: &str, terminal: Terminal) -> Result<Session> {
        if let Route::Ssh { control, .. } = &self.route {
            prepare(control, self.master_pid().is_some())?;
        }
        spawn(&plan(&self.route, &self.host, remote), terminal)
    }

    /// The cipher the master negotiated, once it is up.
    pub fn cipher(&self) -> Option<String> {
        match &self.route {
            Route::Ssh { control, .. } => cipher_in_use(control),
            Route::Connect { .. } => None,
        }
    }

    /// The master's process id, for its CPU time.
    pub fn master_pid(&self) -> Option<u32> {
        match &self.route {
            Route::Ssh { words, control, .. } => master_pid(words, control, &self.host),
            Route::Connect { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(s: &[&str]) -> Vec<String> {
        s.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn send_env_patterns() {
        let config = "user x\nsendenv LANG\nsendenv LC_* XMODIFIERS\n";
        let p = send_env(config);
        assert_eq!(p, ["LANG", "LC_*", "XMODIFIERS"]);
        let m = |n| p.iter().any(|p| pattern_matches(p, n));
        assert!(m("LANG") && m("LC_ALL") && m("LC_") && m("XMODIFIERS"));
        assert!(!m("LANGUAGE") && !m("PATH") && !m("XLC_ALL"));
        assert!(pattern_matches("A?C*", "ABCDE") && !pattern_matches("A?C", "AC"));
    }

    #[test]
    fn ssh_plan_keeps_the_users_words_and_adds_acolas_options() {
        let ssh = words(&["ssh", "-F", "build_config"]);
        let c = Control::new(Path::new("/h/.config/acola/ssh"), &ssh, "box");
        let route = |ciphers| Route::Ssh {
            words: ssh.clone(),
            control: c.clone(),
            ciphers,
            version: "OpenSSH_9.9".into(),
        };
        let p = plan(
            &route(Some(words(&[cipher::AES256_GCM, cipher::CHACHA20]))),
            "box",
            "acola-agent --x",
        );
        let a = p.join(" ");
        assert!(
            a.starts_with(
                "ssh -F build_config -T -x -o ControlMaster=auto -o ControlPath=/h/.config/acola/ssh/"
            ),
            "{a}"
        );
        assert!(a.contains(" -o ControlPersist=10m -o Compression=no -o Ciphers=aes256-gcm@openssh.com,chacha20-poly1305@openssh.com -v -E "));
        assert_eq!(p[p.len() - 2..], words(&["box", "acola-agent --x"])[..]);
        assert_eq!(c.log, c.socket.with_extension("log"));
        // Another command or host gets another master.
        assert_ne!(
            Control::new(Path::new("/d"), &ssh, "box"),
            Control::new(Path::new("/d"), &ssh, "box2")
        );
        assert_ne!(
            Control::new(Path::new("/d"), &ssh, "box"),
            Control::new(Path::new("/d"), &words(&["ssh"]), "box")
        );
        let none = plan(&route(None), "box", "a");
        assert!(!none.join(" ").contains("Ciphers"));
    }

    #[test]
    fn connect_plan_appends_only_the_agent() {
        let p = plan(
            &Route::Connect {
                words: words(&["virtctl", "ssh", "vmi/vm1", "--command"]),
            },
            "vm1",
            "acola-agent --x",
        );
        assert_eq!(
            p,
            words(&["virtctl", "ssh", "vmi/vm1", "--command", "acola-agent --x"])
        );
    }

    #[test]
    fn logs_are_reset_or_cut() {
        let dir = tempfile::tempdir().unwrap();
        let c = Control::new(&dir.path().join("ssh"), &words(&["ssh"]), "h");
        prepare(&c, false).unwrap();
        assert_eq!(std::fs::read_to_string(&c.log).unwrap(), "");
        let mut big =
            "debug1: kex: server->client cipher: aes128-gcm@openssh.com MAC: x\n".to_string();
        big.push_str(&"debug1: noise\n".repeat(100_000));
        std::fs::write(&c.log, &big).unwrap();
        prepare(&c, true).unwrap();
        assert_eq!(cipher_in_use(&c).as_deref(), Some(cipher::AES128_GCM));
        assert!(std::fs::metadata(&c.log).unwrap().len() < 200);
    }

    /// The launcher runs the commands it is given: `sh` stands in for a connect command.
    #[test]
    fn spawns_a_connect_command() {
        use std::io::{Read, Write};
        let l = Launcher::new(
            Via::Connect(words(&["sh", "-c"])),
            "h",
            Path::new("/nonexistent"),
            true,
        )
        .unwrap();
        let mut s = l.spawn("tr a-z A-Z", Terminal::Session).unwrap();
        s.stdin.write_all(b"lane\n").unwrap();
        drop(s.stdin);
        let mut out = String::new();
        s.stdout.read_to_string(&mut out).unwrap();
        assert_eq!(out, "LANE\n");
        assert!(s.child.wait().unwrap().success());
        assert_eq!(l.cipher(), None);
        assert_eq!((l.transport(), l.ssh_version()), ("connect", None));
    }

    #[test]
    fn a_host_that_looks_like_an_option_is_refused() {
        for host in ["", "-oProxyCommand=touch x", "-F/dev/null"] {
            for via in [
                Via::Ssh(words(&["ssh"])),
                Via::Connect(words(&["sh", "-c"])),
            ] {
                let e = Launcher::new(via, host, Path::new("/nonexistent"), false);
                assert!(e.is_err(), "{host:?}");
            }
        }
    }
}
