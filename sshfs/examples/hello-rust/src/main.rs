fn main() {
    let mut buf = itoa::Buffer::new();
    println!("hello from {} {}, 6*7={}", std::env::consts::OS, std::env::consts::ARCH, buf.format(6 * 7));
}
