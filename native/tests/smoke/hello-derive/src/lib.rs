//! `#[derive(Hello)]`: adds `fn hello() -> &'static str` naming the type.
//! Parses tokens by hand, so no syn or quote.
use proc_macro::TokenStream;

#[proc_macro_derive(Hello)]
pub fn derive_hello(input: TokenStream) -> TokenStream {
    let name = input
        .into_iter()
        .map(|t| t.to_string())
        .skip_while(|t| t != "struct" && t != "enum")
        .nth(1)
        .expect("derive(Hello): no struct or enum");
    format!("impl {name} {{ pub fn hello() -> &'static str {{ \"from derive({name})\" }} }}")
        .parse()
        .unwrap()
}
