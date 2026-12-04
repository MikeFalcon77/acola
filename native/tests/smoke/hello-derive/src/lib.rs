//! `#[derive(Hello)]`: adds `fn hello() -> &'static str` returning the type's name.
//! Parses tokens by hand, so no syn or quote.
use proc_macro::{TokenStream, TokenTree};

#[proc_macro_derive(Hello)]
pub fn derive_hello(input: TokenStream) -> TokenStream {
    let mut tokens = input.into_iter();
    let name = loop {
        match tokens.next() {
            Some(TokenTree::Ident(i)) if matches!(i.to_string().as_str(), "struct" | "enum") => {
                match tokens.next() {
                    Some(TokenTree::Ident(n)) => break n.to_string(),
                    _ => panic!("derive(Hello): expected a type name"),
                }
            }
            Some(_) => {}
            None => panic!("derive(Hello): no struct or enum"),
        }
    };
    format!("impl {name} {{ pub fn hello() -> &'static str {{ \"from derive({name})\" }} }}")
        .parse()
        .unwrap()
}
