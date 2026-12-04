use std::process::ExitCode;

/// The version line, or None when the crypto self-test fails.
fn version() -> Option<String> {
    // Hashing an empty input runs AWS-LC, so a broken crypto build fails here, not mid-session.
    let digest = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, b"");
    if digest.as_ref()[..4] != [0xe3, 0xb0, 0xc4, 0x42] {
        return None;
    }
    Some(format!(
        "rbuild {} (protocol {}, {}-{}, aws-lc-rs)",
        env!("CARGO_PKG_VERSION"),
        rbuild_proto::PROTOCOL_VERSION,
        std::env::consts::OS,
        std::env::consts::ARCH,
    ))
}

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some("--version" | "-V") => match version() {
            Some(line) => {
                println!("{line}");
                ExitCode::SUCCESS
            }
            None => {
                eprintln!("rbuild: crypto self-test failed (aws-lc-rs)");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!("usage: rbuild --version");
            ExitCode::from(64)
        }
    }
}
