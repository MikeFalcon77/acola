// Generates greeting.rs from data/greeting.txt.
use std::{env, fs, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=data/greeting.txt");
    let text = fs::read_to_string("data/greeting.txt").expect("data/greeting.txt");
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join("greeting.rs");
    fs::write(
        out,
        format!("pub const GREETING: &str = {:?};\n", text.trim()),
    )
    .unwrap();
}
