//! Decoder fuzz target (task 2.2): `cargo +nightly fuzz run decode`.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    rbuild_proto::fuzz::decode_stream(data);
});
