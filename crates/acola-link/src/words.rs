//! Splitting a command setting into words as a POSIX shell would, without running one (D26):
//! blanks separate words; single quotes keep everything; double quotes keep everything but `\"`,
//! `\\`, `\$` and `` \` ``; a backslash outside quotes keeps the next character; an unquoted `~`
//! or `~/` at the start of a word is the home directory. Nothing else is expanded.

use crate::{Error, Result};

/// Quotes `s` as one word for the host's shell; `split` reads it back unchanged.
pub fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// A command line for the host's shell: `path` quoted as one word, then `args` as written.
pub fn command(path: &str, args: &str) -> String {
    format!("{} {args}", quote(path))
}

pub fn split(s: &str, home: Option<&str>) -> Result<Vec<String>> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' | '\n' => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                    in_word = false;
                }
            }
            '\'' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(c) => word.push(c),
                        None => return Err(unclosed(s, '\'')),
                    }
                }
            }
            '"' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(c @ ('"' | '\\' | '$' | '`')) => word.push(c),
                            Some('\n') => {}
                            Some(c) => {
                                word.push('\\');
                                word.push(c);
                            }
                            None => return Err(unclosed(s, '"')),
                        },
                        Some(c) => word.push(c),
                        None => return Err(unclosed(s, '"')),
                    }
                }
            }
            '\\' => {
                in_word = true;
                match chars.next() {
                    Some('\n') => {}
                    Some(c) => word.push(c),
                    None => return Err(Error::Launch(format!("trailing backslash in `{s}`"))),
                }
            }
            '~' if !in_word && matches!(chars.peek(), None | Some('/' | ' ' | '\t' | '\n')) => {
                in_word = true;
                match home {
                    Some(h) => word.push_str(h),
                    None => word.push('~'),
                }
            }
            c => {
                in_word = true;
                word.push(c);
            }
        }
    }
    if in_word {
        words.push(word);
    }
    if words.is_empty() {
        return Err(Error::Launch("empty command".into()));
    }
    Ok(words)
}

fn unclosed(s: &str, q: char) -> Error {
    Error::Launch(format!("unclosed {q} in `{s}`"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &str) -> Vec<String> {
        split(s, Some("/home/u")).unwrap()
    }

    #[test]
    fn splits_like_a_shell() {
        assert_eq!(w("ssh -T host"), ["ssh", "-T", "host"]);
        assert_eq!(
            w("  ssh\t-F  ~/.ssh/cfg "),
            ["ssh", "-F", "/home/u/.ssh/cfg"]
        );
        assert_eq!(
            w("ssh -o 'ProxyCommand=nc %h %p'"),
            ["ssh", "-o", "ProxyCommand=nc %h %p"]
        );
        assert_eq!(w(r#"a "b \"c\" \$d \x" e"#), ["a", r#"b "c" $d \x"#, "e"]);
        assert_eq!(w(r"a\ b c\\d"), ["a b", r"c\d"]);
        assert_eq!(w("a'b'\"c\" ''"), ["abc", ""]);
        assert_eq!(
            w("x ~ a~ '~/q' ~user"),
            ["x", "/home/u", "a~", "~/q", "~user"]
        );
        assert_eq!(split("~/x", None).unwrap(), ["~/x"]);
        assert_eq!(w("a $HOME `id` ;|&"), ["a", "$HOME", "`id`", ";|&"]);
    }

    #[test]
    fn command_quotes_only_the_path() {
        assert_eq!(command("my dir/a", "--x 1"), "'my dir/a' --x 1");
    }

    #[test]
    fn quote_round_trips() {
        for s in ["a b", "it's", "$HOME", "~/x", "", "a\"b\\c `d`"] {
            assert_eq!(split(&quote(s), None).unwrap(), [s], "{s:?}");
            assert_eq!(split(&quote(s), Some("/home/u")).unwrap(), [s], "{s:?}");
        }
    }

    #[test]
    fn refuses_unclosed_quotes_and_empty_commands() {
        for bad in ["'a", "\"a", "a\\", "", "  ", "\"a\\"] {
            assert!(split(bad, None).is_err(), "{bad:?}");
        }
    }
}
