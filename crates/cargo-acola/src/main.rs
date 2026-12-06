//! `cargo acola [--host HOST] ARGS`: does what `acola HOST -- cargo ARGS` does, with acola's
//! client in-process (tool-integration design.md T12).

use std::ffi::OsString;
use std::io::Write;
use std::process::ExitCode;

const USAGE: &str = "usage: cargo acola [--host HOST] CARGO-ARG...";

/// The command line, after Cargo's own `acola`.
#[derive(Debug, PartialEq)]
struct Args {
    host: Option<String>,
    cargo: Vec<OsString>,
}

/// Parses `[acola] [--host HOST | --host=HOST] ARG...`; None when it is not that.
fn parse(mut args: &[OsString]) -> Option<Args> {
    // Cargo runs `cargo-acola acola ARGS`.
    if args.first().is_some_and(|a| a == "acola") {
        args = &args[1..];
    }
    let mut host = None;
    loop {
        match args.first().and_then(|a| a.to_str()) {
            Some("--host") => {
                host = Some(args.get(1)?.to_str()?.to_string());
                args = &args[2..];
            }
            Some(a) if a.starts_with("--host=") => {
                host = Some(a["--host=".len()..].to_string());
                args = &args[1..];
            }
            _ => break,
        }
    }
    if args.is_empty() || host.as_deref() == Some("") {
        return None;
    }
    Some(Args {
        host,
        cargo: args.to_vec(),
    })
}

/// The build host: `flag`, else `host` in the tree's `.acola`.
fn host(
    flag: Option<String>,
    config: impl FnOnce() -> Result<Option<acola_tools::Config>, acola_tools::Error>,
) -> Result<String, String> {
    if let Some(h) = flag {
        return Ok(h);
    }
    config()
        .map_err(|e| e.to_string())?
        .and_then(|c| c.host)
        .ok_or_else(|| "no build host: pass --host HOST, or set host in .acola".into())
}

/// The command for the host: `cargo ARGS`.
fn cargo_argv(args: Vec<OsString>) -> Vec<OsString> {
    std::iter::once("cargo".into()).chain(args).collect()
}

fn main() -> ExitCode {
    try_main().unwrap_or_else(|e| acola::fail("cargo-acola", e))
}

fn try_main() -> Result<ExitCode, String> {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let Some(args) = parse(&args) else {
        let _ = writeln!(std::io::stderr(), "{USAGE}");
        return Ok(ExitCode::from(64));
    };
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let host = host(args.host, || {
        acola_tools::Config::load(&acola_local::tree_root(&cwd))
    })?;
    Ok(acola::run_on(&host, &cargo_argv(args.cargo)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    fn config(text: &str) -> Result<Option<acola_tools::Config>, acola_tools::Error> {
        acola_tools::Config::parse(text).map(Some)
    }

    #[test]
    fn parse_drops_cargos_acola_and_takes_the_host() {
        let args = |host: Option<&str>, cargo: &[&str]| {
            Some(Args {
                host: host.map(str::to_string),
                cargo: os(cargo),
            })
        };
        assert_eq!(parse(&os(&["acola", "build"])), args(None, &["build"]));
        assert_eq!(
            parse(&os(&["acola", "--host", "h", "build", "--release"])),
            args(Some("h"), &["build", "--release"])
        );
        assert_eq!(
            parse(&os(&["acola", "--host=h", "test", "--host", "x"])),
            args(Some("h"), &["test", "--host", "x"])
        );
        // Run directly, without Cargo's `acola`.
        assert_eq!(parse(&os(&["build"])), args(None, &["build"]));
        for bad in [
            &["acola"][..],
            &["acola", "--host", "h"],
            &["acola", "--host"],
            &["acola", "--host=", "build"],
        ] {
            assert_eq!(parse(&os(bad)), None, "{bad:?}");
        }
    }

    #[test]
    fn the_flag_then_the_trees_acola() {
        let h = host(Some("flag".into()), || panic!(".acola is not read"));
        assert_eq!(h.unwrap(), "flag");
        assert_eq!(host(None, || config("host = \"tree\"")).unwrap(), "tree");
    }

    #[test]
    fn no_host_names_both_ways() {
        for c in [config(""), Ok(None)] {
            let e = host(None, || c).unwrap_err();
            for way in ["--host", ".acola"] {
                assert!(e.contains(way), "{e}");
            }
        }
    }

    #[test]
    fn a_broken_acola_is_reported() {
        let e = host(None, || config("hots = 1")).unwrap_err();
        assert!(e.starts_with(".acola: "), "{e}");
    }

    #[test]
    fn cargo_runs_on_the_host() {
        assert_eq!(
            cargo_argv(os(&["build", "--", "x"])),
            os(&["cargo", "build", "--", "x"])
        );
    }
}
