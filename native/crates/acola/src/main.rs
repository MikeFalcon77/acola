use std::path::{Path, PathBuf};
use std::process::ExitCode;

use acola_link::bench;
use acola_link::cipher::HostCpus;
use acola_link::settings::{self, Sources};
use acola_link::ssh::Launcher;

const USAGE: &str = "usage: acola --version
       acola bench-link [--ssh CMD | --connect CMD] [--agent PATH] [--secs N] [--idle-secs N] HOST
       acola-agent --bench-link | --bench-sink | --bench-source SECS";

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
            _ => return usage(),
        };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail("acola-agent", e),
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
    let args: Vec<String> = std::env::args().collect();
    let argv0 = args
        .first()
        .and_then(|a| Path::new(a).file_name())
        .and_then(|n| n.to_str());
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
        _ => usage(),
    }
}
