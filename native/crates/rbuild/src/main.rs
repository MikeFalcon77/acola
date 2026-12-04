use std::process::ExitCode;

fn version() -> String {
    // Hashing an empty input runs AWS-LC, so a broken crypto link fails here, not mid-session.
    let digest = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, b"");
    let ok = digest.as_ref()[..4] == [0xe3, 0xb0, 0xc4, 0x42];
    format!(
        "rbuild {} (protocol {}, {}-{}, aws-lc-rs {})",
        env!("CARGO_PKG_VERSION"),
        rbuild_proto::PROTOCOL_VERSION,
        std::env::consts::OS,
        std::env::consts::ARCH,
        if ok { "ok" } else { "FAILED" },
    )
}

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some("--version" | "-V") => {
            println!("{}", version());
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("usage: rbuild --version");
            ExitCode::from(64)
        }
    }
}
