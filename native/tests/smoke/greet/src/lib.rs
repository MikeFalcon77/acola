include!(concat!(env!("OUT_DIR"), "/greeting.rs"));

pub fn greeting() -> &'static str {
    GREETING
}
