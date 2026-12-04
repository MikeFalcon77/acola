use hello_derive::Hello;

#[derive(Hello)]
struct Smoke;

fn main() {
    println!("{} {}", greet::greeting(), Smoke::hello());
}
