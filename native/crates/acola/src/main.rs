mod session;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use acola_link::bench;
use acola_link::cipher::HostCpus;
use acola_link::settings::{self, Sources};
use acola_link::ssh::{self, Launcher};
use acola_local::{Registry, Tree, tree_root};
use acola_proto::SigNum;

const USAGE: &str = "usage: acola [--stats] [--trace-out FILE] [-R] [--ssh CMD | --connect CMD] [--agent PATH] HOST [--] CMD [ARG...]
       acola --install [--ssh CMD | --connect CMD] [--agent PATH] HOST [FILE]
       acola --forget [--ssh CMD | --connect CMD] [--agent PATH] [HOST]
       acola --version
       acola bench-link [--ssh CMD | --connect CMD] [--agent PATH] [--secs N] [--idle-secs N] HOST
       acola-agent session [--read-only] | forget TREE-ID | --bench-link | --bench-sink | --bench-source SECS";

/// The agent's default path on the host, relative to the login directory.
const AGENT: &str = ".acola/bin/acola-agent";

/// The version line, or None when the crypto self-test fails.
fn version() -> Option<String> {
    // Hashing an empty input runs AWS-LC, so a broken crypto build fails here, not mid-session.
    let digest = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, b"");
    if digest.as_ref()[..4] != [0xe3, 0xb0, 0xc4, 0x42] {
        return None;
    }
    Some(format!(
        "acola {} (protocol {}, {}-{}, aws-lc-rs)",
        env!("CARGO_PKG_VERSION"),
        acola_proto::PROTOCOL_VERSION,
        std::env::consts::OS,
        std::env::consts::ARCH,
    ))
}

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(64)
}

fn fail(prog: &str, e: impl std::fmt::Display) -> ExitCode {
    eprintln!("{prog}: {e}");
    ExitCode::from(255)
}

/// Stdout without `Stdout`'s line buffering, which would split binary writes at each newline.
fn raw_stdout() -> std::io::Result<std::fs::File> {
    use std::os::fd::AsFd;
    Ok(std::io::stdout().as_fd().try_clone_to_owned()?.into())
}

fn raw_stderr() -> std::io::Result<std::fs::File> {
    use std::os::fd::AsFd;
    Ok(std::io::stderr().as_fd().try_clone_to_owned()?.into())
}

/// A writer that waits while the descriptor is full. ssh shares our stdout or stderr when the
/// user redirects both to one place, and makes it non-blocking.
struct Waiting(std::fs::File);

impl Write for Waiting {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        use std::os::fd::AsRawFd;
        loop {
            match self.0.write(buf) {
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    let mut p = libc::pollfd {
                        fd: self.0.as_raw_fd(),
                        events: libc::POLLOUT,
                        revents: 0,
                    };
                    // SAFETY: one valid pollfd.
                    unsafe { libc::poll(&mut p, 1, -1) };
                }
                r => return r,
            }
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// `acola-agent`: the host's side.
fn agent(args: &[String]) -> ExitCode {
    let r: Result<(), Box<dyn std::error::Error>> =
        match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            ["--bench-link"] => raw_stdout()
                .map_err(Into::into)
                .and_then(|out| bench::agent(std::io::stdin(), out).map_err(Into::into)),
            ["--bench-sink"] => {
                bench::sink(std::io::stdin().lock(), std::io::stdout().lock()).map_err(Into::into)
            }
            ["--bench-source", secs] => match secs.parse() {
                Ok(s) => raw_stdout()
                    .and_then(|out| bench::source(s, out))
                    .map_err(Into::into),
                Err(_) => return usage(),
            },
            ["--version"] => {
                println!("{}", version().unwrap_or_default());
                Ok(())
            }
            ["session", ref flags @ ..] if flags.iter().all(|f| *f == "--read-only") => {
                agent_session(!flags.is_empty())
            }
            ["--mount", src] => agent_mount(Path::new(src)),
            ["forget", id] => agent_forget(id),
            _ => return usage(),
        };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail("acola-agent", e),
    }
}

#[cfg(target_os = "linux")]
fn agent_session(read_only: bool) -> Result<(), Box<dyn std::error::Error>> {
    let opts = acola_remote::agent::Options {
        home: home().ok_or("HOME is not set")?,
        agent: std::env::current_exe()?,
        read_only,
    };
    acola_remote::agent::run(opts, std::io::stdin(), raw_stdout()?)?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn agent_mount(src: &Path) -> Result<(), Box<dyn std::error::Error>> {
    Ok(acola_remote::platform::mount_helper(src)?)
}

/// `acola-agent --exec CMD...`: the build's command, as a shell would run it (126, 127).
#[cfg(target_os = "linux")]
fn agent_exec(argv: &[std::ffi::OsString]) -> ExitCode {
    let e = acola_remote::platform::exec_build(argv);
    let cmd = argv
        .first()
        .map(|c| c.to_string_lossy())
        .unwrap_or_default();
    eprintln!("acola: {cmd}: {e}");
    ExitCode::from(match e.kind() {
        std::io::ErrorKind::NotFound => 127,
        _ => 126,
    })
}

#[cfg(target_os = "linux")]
fn agent_forget(id: &str) -> Result<(), Box<dyn std::error::Error>> {
    let home = home().ok_or("HOME is not set")?;
    if !acola_remote::agent::forget(&home, id)? {
        eprintln!("acola-agent: no state for tree {id}");
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn agent_session(_: bool) -> Result<(), Box<dyn std::error::Error>> {
    Err("build hosts run Linux for now".into())
}

#[cfg(not(target_os = "linux"))]
fn agent_mount(_: &Path) -> Result<(), Box<dyn std::error::Error>> {
    agent_session(false)
}

#[cfg(not(target_os = "linux"))]
fn agent_exec(_: &[std::ffi::OsString]) -> ExitCode {
    usage()
}

#[cfg(not(target_os = "linux"))]
fn agent_forget(_: &str) -> Result<(), Box<dyn std::error::Error>> {
    agent_session(false)
}

/// How to reach the host, from the command line.
#[derive(Default)]
struct Reach {
    ssh: Option<String>,
    connect: Option<String>,
    agent: Option<String>,
}

impl Reach {
    /// Takes `--ssh CMD`, `--connect CMD` or `--agent PATH`: Some(false) if one lacks its value.
    fn take<'a>(&mut self, a: &str, it: &mut impl Iterator<Item = &'a String>) -> Option<bool> {
        let slot = match a {
            "--ssh" => &mut self.ssh,
            "--connect" => &mut self.connect,
            "--agent" => &mut self.agent,
            _ => return None,
        };
        *slot = it.next().cloned();
        Some(slot.is_some())
    }

    fn agent(&self) -> &str {
        self.agent.as_deref().unwrap_or(AGENT)
    }

    fn launcher(&self, home: &Path, host: &str) -> acola_link::Result<Launcher> {
        let config = settings::Config::load(&settings::config_path(home))?;
        let env = |k: &str| std::env::var(k).ok();
        let via = Sources::new(
            self.ssh.clone(),
            self.connect.clone(),
            env,
            config.host(host),
        )
        .resolve(home.to_str())?;
        let cpus = HostCpus::load(&settings::host_cpus_path(home));
        Launcher::new(via, host, home, cpus.aes(host))
    }
}

/// Quotes `s` for the host's shell.
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

static PENDING: AtomicI32 = AtomicI32::new(0);

extern "C" fn on_signal(sig: libc::c_int) {
    PENDING.store(sig, Ordering::SeqCst);
}

/// Ctrl-C, SIGTERM and SIGHUP are forwarded to the build (D21).
fn catch_signals() {
    for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        // SAFETY: the handler only stores to an atomic.
        unsafe { libc::signal(sig, on_signal as *const () as libc::sighandler_t) };
    }
}

fn pending_signal() -> Option<SigNum> {
    match PENDING.swap(0, Ordering::SeqCst) {
        libc::SIGINT => Some(SigNum::Int),
        libc::SIGTERM => Some(SigNum::Term),
        libc::SIGHUP => Some(SigNum::Hup),
        _ => None,
    }
}

/// `acola HOST CMD`.
fn run(args: &[String]) -> ExitCode {
    let mut reach = Reach::default();
    let (mut stats, mut trace, mut read_only) = (false, None, false);
    let mut it = args.iter();
    let host = loop {
        let Some(a) = it.next() else {
            return usage();
        };
        match reach.take(a, &mut it) {
            Some(true) => continue,
            Some(false) => return usage(),
            None => {}
        }
        match a.as_str() {
            "--stats" => stats = true,
            "-R" => read_only = true,
            "--trace-out" => match it.next() {
                Some(f) => trace = Some(f.clone()),
                None => return usage(),
            },
            h if !h.starts_with('-') => break h.to_string(),
            _ => return usage(),
        }
    };
    let mut argv: Vec<&String> = it.collect();
    if argv.first().is_some_and(|a| *a == "--") {
        argv.remove(0);
    }
    if argv.is_empty() {
        return usage();
    }
    let Some(home) = home() else {
        return fail("acola", "HOME is not set");
    };
    match run_build(&home, &host, &reach, &argv, stats, trace, read_only) {
        Ok(code) => ExitCode::from(code),
        Err(e) => fail("acola", e),
    }
}

fn run_build(
    home: &Path,
    host: &str,
    reach: &Reach,
    argv: &[&String],
    stats: bool,
    trace: Option<String>,
    read_only: bool,
) -> Result<u8, Box<dyn std::error::Error>> {
    let cwd = std::env::current_dir()?;
    let root = tree_root(&cwd);
    let rel = cwd.strip_prefix(&root)?.to_path_buf();
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let entry = Registry::at(Registry::default_dir()?).identify(&root, now)?;
    let tree = Arc::new(Tree::open(&root)?);
    let launcher = reach.launcher(home, host)?;
    let env = std::env::vars_os()
        .filter(|(k, _)| {
            k.to_str()
                .is_some_and(|k| launcher.send_env.iter().any(|p| ssh::pattern_matches(p, k)))
        })
        .collect();
    let trace = trace.map(std::fs::File::create).transpose()?;
    let remote = format!(
        "{} session{}",
        sh_quote(reach.agent()),
        if read_only { " --read-only" } else { "" }
    );
    let mut child = launcher.spawn(&remote)?;
    catch_signals();
    let params = session::Params {
        tree,
        entry,
        cwd: rel,
        argv: argv.iter().map(|a| a.into()).collect(),
        env,
        trace,
    };
    let outcome = session::run(
        params,
        child.stdout,
        child.stdin,
        Box::new(Waiting(raw_stdout()?)),
        Box::new(Waiting(raw_stderr()?)),
        pending_signal,
    )?;
    if matches!(outcome.end, session::End::Lost(_)) {
        let _ = child.child.kill();
    }
    let _ = child.child.wait();
    for f in &outcome.failures {
        eprintln!("acola: not applied: {}", f.detail);
    }
    if let session::End::Lost(why) = &outcome.end {
        eprintln!("acola: connection lost: {why}");
    }
    if stats {
        print_stats(&outcome, &launcher);
    }
    Ok(outcome.code())
}

/// `--stats` (D15), on stderr, after the build's output.
fn print_stats(o: &session::Outcome, launcher: &Launcher) {
    let stat = |name: &str| {
        o.stats
            .iter()
            .find(|(n, _)| n == name)
            .map_or(0, |&(_, v)| v)
    };
    let ms = |ns: u64| ns as f64 / 1e6;
    let mut e = std::io::stderr().lock();
    let transport = match &launcher.via {
        settings::Via::Ssh(_) => "ssh",
        settings::Via::Connect(_) => "connect",
    };
    let cipher = launcher.cipher().unwrap_or_else(|| "-".into());
    let mut lines = vec![format!("transport {transport}, cipher {cipher}")];
    let rtt = o
        .rtt
        .map_or("-".into(), |r| format!("{:.1} ms", r.as_secs_f64() * 1e3));
    // The rate of what this side sent: a build that only reads sends little.
    let rate = o
        .rate
        .map_or("-".into(), |r| format!("{:.0} kB/s", r / 1e3));
    lines.push(format!("rtt {rtt}, rate {rate}"));
    let (meta, data) = (stat("stall_meta_ns"), stat("stall_data_ns"));
    lines.push(format!(
        "stall {:.1} ms: metadata (C1) {:.1} ms, data (C2) {:.1} ms",
        ms(meta + data),
        ms(meta),
        ms(data)
    ));
    lines.push(format!(
        "requests: directories {} ({} pages), reads {}, copies {}; {} data bytes",
        stat("dir_requests"),
        stat("dir_pages"),
        stat("read_requests"),
        stat("copy_requests"),
        stat("data_bytes")
    ));
    lines.push(format!(
        "misses: directories {}, data {}; coalesced {}",
        stat("dir_misses"),
        stat("data_misses"),
        stat("coalesced")
    ));
    lines.push(format!(
        "cache hits: content store {}; metadata cache - (M2)",
        stat("store_hits")
    ));
    lines.push("push: none (M3)".into());
    lines.push(format!(
        "results: {} journal ops, {} uploads, {} bytes, {} unchanged, {} cancelled, {} not applied, {} agent errors",
        stat("journal_ops"),
        stat("uploads"),
        stat("upload_bytes"),
        stat("upload_skipped"),
        stat("upload_cancelled"),
        o.failures.len(),
        stat("errors")
    ));
    for c in &o.classes {
        lines.push(format!(
            "{:?}: sent {} msgs {} B, received {} msgs {} B",
            c.class, c.sent, c.sent_bytes, c.received, c.received_bytes
        ));
    }
    let _ = writeln!(e, "acola stats:");
    for l in lines {
        let _ = writeln!(e, "  {l}");
    }
}

/// The agent binary for a Linux x86-64 host: this one on such a client, else
/// `acola-linux-x86_64` beside it or in `dist/` (scripts/build-linux.sh).
fn linux_agent() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let exe = std::env::current_exe()?;
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        return Ok(exe);
    }
    let name = "acola-linux-x86_64";
    let dir = exe.parent().ok_or("no directory")?;
    [dir.join(name), dir.join("../../dist").join(name)]
        .into_iter()
        .find(|p| p.is_file())
        .ok_or_else(|| format!("no {name} beside {}: name the agent binary", exe.display()).into())
}

/// `acola --install HOST [FILE]`: copies the agent (this binary by default) to the host.
fn install(args: &[String]) -> ExitCode {
    let mut reach = Reach::default();
    let mut rest = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match reach.take(a, &mut it) {
            Some(true) => {}
            Some(false) => return usage(),
            None if a.starts_with('-') => return usage(),
            None => rest.push(a.clone()),
        }
    }
    let (host, file) = match &rest[..] {
        [h] => (h, None),
        [h, f] => (h, Some(PathBuf::from(f))),
        _ => return usage(),
    };
    let Some(home) = home() else {
        return fail("acola", "HOME is not set");
    };
    let r = (|| -> Result<(), Box<dyn std::error::Error>> {
        let file = match file {
            Some(f) => f,
            None => linux_agent()?,
        };
        let mut src = std::fs::File::open(&file)?;
        let agent = sh_quote(reach.agent());
        let remote = format!(
            "mkdir -p \"$(dirname {agent})\" && cat > {agent}.new && chmod 755 {agent}.new && mv -f {agent}.new {agent} && {agent} --version"
        );
        let mut s = reach.launcher(&home, host)?.spawn(&remote)?;
        std::io::copy(&mut src, &mut s.stdin)?;
        drop(s.stdin);
        std::io::copy(&mut s.stdout, &mut std::io::stdout())?;
        let status = s.child.wait()?;
        if !status.success() {
            return Err(format!("installing on {host}: {status}").into());
        }
        Ok(())
    })();
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail("acola", e),
    }
}

/// `acola --forget [HOST]`: forgets the tree of the working directory, and its state on HOST.
fn forget(args: &[String]) -> ExitCode {
    let mut reach = Reach::default();
    let mut host = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match reach.take(a, &mut it) {
            Some(true) => {}
            Some(false) => return usage(),
            None if a.starts_with('-') || host.is_some() => return usage(),
            None => host = Some(a.clone()),
        }
    }
    let Some(home) = home() else {
        return fail("acola", "HOME is not set");
    };
    let r = (|| -> Result<(), Box<dyn std::error::Error>> {
        let root = tree_root(&std::env::current_dir()?);
        let registry = Registry::at(Registry::default_dir()?);
        let id = match registry.entries()?.into_iter().find(|e| e.path == root) {
            Some(e) => e.id_hex(),
            None => return Err(format!("{}: no tree known here", root.display()).into()),
        };
        if let Some(host) = host {
            let remote = format!("{} forget {id}", sh_quote(reach.agent()));
            let mut s = reach.launcher(&home, &host)?.spawn(&remote)?;
            drop(s.stdin);
            std::io::copy(&mut s.stdout, &mut std::io::stdout())?;
            let status = s.child.wait()?;
            if !status.success() {
                return Err(format!("forgetting on {host}: {status}").into());
            }
        }
        registry.forget(&root)?;
        println!("forgot tree {id} ({})", root.display());
        Ok(())
    })();
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail("acola", e),
    }
}

fn bench_link(args: &[String]) -> ExitCode {
    let (mut ssh, mut connect, mut agent, mut host) = (None, None, AGENT.to_string(), None);
    let mut opt = bench::Options::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = || it.next().cloned();
        match a.as_str() {
            "--ssh" => ssh = value(),
            "--connect" => connect = value(),
            "--agent" => match value() {
                Some(v) => agent = v,
                None => return usage(),
            },
            "--secs" | "--idle-secs" => {
                let slot = if a == "--secs" {
                    &mut opt.secs
                } else {
                    &mut opt.idle_secs
                };
                match value().and_then(|v| v.parse::<f64>().ok()) {
                    Some(v) if v.is_finite() && v > 0.0 => *slot = v,
                    _ => return usage(),
                }
            }
            h if !h.starts_with('-') && host.is_none() => host = Some(h.to_string()),
            _ => return usage(),
        }
    }
    let (Some(host), Some(home)) = (host, home()) else {
        return usage();
    };
    let report = match run_bench(&home, &host, ssh, connect, &agent, &opt) {
        Ok(r) => r,
        Err(e) => return fail("acola", e),
    };
    let _ = report.print(&mut std::io::stdout());
    if report.verdicts().iter().all(|v| v.1) {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

/// Resolves how to reach `host` (`--ssh`/`--connect`, the environment, the configuration),
/// runs the benchmark, and remembers the host's AES flag.
fn run_bench(
    home: &Path,
    host: &str,
    ssh: Option<String>,
    connect: Option<String>,
    agent: &str,
    opt: &bench::Options,
) -> acola_link::Result<bench::Report> {
    let config = settings::Config::load(&settings::config_path(home))?;
    let env = |k: &str| std::env::var(k).ok();
    let via = Sources::new(ssh, connect, env, config.host(host)).resolve(home.to_str())?;
    let cpus_path = settings::host_cpus_path(home);
    let mut cpus = HostCpus::load(&cpus_path);
    let launcher = Launcher::new(via, host, home, cpus.aes(host))?;
    let report = bench::run(&launcher, agent, opt)?;
    if cpus.set(host, report.host_aes)
        && let Err(e) = cpus.save(&cpus_path)
    {
        eprintln!("acola: {}: {e}", cpus_path.display());
    }
    Ok(report)
}

fn main() -> ExitCode {
    let os: Vec<std::ffi::OsString> = std::env::args_os().collect();
    let argv0 = os
        .first()
        .and_then(|a| Path::new(a).file_name())
        .and_then(|n| n.to_str());
    if argv0 == Some("acola-agent") && os.get(1).is_some_and(|a| a == "--exec") {
        return agent_exec(&os[2..]);
    }
    let args: Vec<String> = std::env::args().collect();
    if argv0 == Some("acola-agent") {
        return agent(&args[1..]);
    }
    match args.get(1).map(String::as_str) {
        Some("--version" | "-V") => match version() {
            Some(line) => {
                println!("{line}");
                ExitCode::SUCCESS
            }
            None => {
                eprintln!("acola: crypto self-test failed (aws-lc-rs)");
                ExitCode::FAILURE
            }
        },
        Some("agent") => agent(&args[2..]),
        Some("bench-link") => bench_link(&args[2..]),
        Some("--install") => install(&args[2..]),
        Some("--forget") => forget(&args[2..]),
        Some(_) => run(&args[1..]),
        None => usage(),
    }
}
