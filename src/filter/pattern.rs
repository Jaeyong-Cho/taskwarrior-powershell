//! What `~` looks for. With `rc.regex` on, the official program compiles it with C++'s
//! `std::regex`, which works on bytes. Only what Rust's `regex` reads the same way is taken.

use regex::bytes::{Regex, RegexBuilder};

use crate::config::Config;
use crate::error::{Result, fail};

pub enum Pattern {
    Regex(Regex),
    /// `rc.regex=0`. Both are lower case when the search ignores case.
    Text {
        text: String,
        caseless: bool,
    },
}

impl Pattern {
    pub fn new(text: &str, config: &Config) -> Result<Pattern> {
        let caseless = !config.case_sensitive();
        if !config.regex() {
            let mut text = text.to_owned();
            if caseless {
                text.make_ascii_lowercase();
            }
            return Ok(Pattern::Text { text, caseless });
        }
        let refused = || {
            fail(format!(
                "'{text}' is not a regular expression that is supported. Pass rc.regex=0 to search for the text as it is."
            ))
        };
        let Some(translated) = translate(text) else {
            return refused();
        };
        match RegexBuilder::new(&translated)
            .unicode(false)
            .case_insensitive(caseless)
            .build()
        {
            Ok(regex) => Ok(Pattern::Regex(regex)),
            Err(_) => refused(),
        }
    }

    pub fn is_in(&self, value: &str) -> bool {
        match self {
            Pattern::Regex(regex) => regex.is_match(value.as_bytes()),
            Pattern::Text { text, caseless } => {
                let lower;
                let value = if *caseless {
                    lower = value.to_ascii_lowercase();
                    &lower
                } else {
                    value
                };
                // As the official program: `^` anchors at the start, and `$` at the end when the
                // first place where the text stands is the end.
                text.strip_prefix('^')
                    .is_some_and(|rest| value.starts_with(rest))
                    || text.strip_suffix('$').is_some_and(|rest| {
                        value.find(rest) == (value.len() + 1).checked_sub(text.len())
                            && value.ends_with(rest)
                    })
                    || value.contains(text.as_str())
            }
        }
    }
}

/// The pattern for Rust, or `None` when the two could read it differently.
fn translate(pattern: &str) -> Option<String> {
    let mut translated = String::new();
    let mut characters = pattern.chars().peekable();
    // Whether the last thing can be repeated, and whether it was repeated.
    let (mut atom, mut repeated) = (false, false);
    while let Some(c) = characters.next() {
        match c {
            '\\' => {
                let next = characters.next()?;
                if !"dDwWsSbB.^$*+?()[]{}|\\/-".contains(next) {
                    return None;
                }
                translated.push('\\');
                translated.push(next);
                (atom, repeated) = (!"bB".contains(next), false);
            }
            // ECMAScript's `.` matches no carriage return either.
            '.' => {
                translated.push_str("[^\\n\\r]");
                (atom, repeated) = (true, false);
            }
            '[' => {
                translated.push('[');
                if let Some(negation) = characters.next_if_eq(&'^') {
                    translated.push(negation);
                }
                let mut last = None;
                loop {
                    let inside = characters.next()?;
                    // Rust has set operations and nesting. A byte of a longer character would
                    // be a member on its own there.
                    if !inside.is_ascii()
                        || inside == '['
                        || (last == Some(inside) && "&-~".contains(inside))
                        || (inside == ']' && last.is_none())
                    {
                        return None;
                    }
                    translated.push(inside);
                    if inside == ']' {
                        break;
                    }
                    if inside == '\\' {
                        let next = characters.next()?;
                        if !"dDwWsS.^$*+?()[]{}|\\/-".contains(next) {
                            return None;
                        }
                        translated.push(next);
                    }
                    last = Some(inside);
                }
                (atom, repeated) = (true, false);
            }
            '(' => {
                translated.push('(');
                if characters.next_if_eq(&'?').is_some() {
                    characters.next_if_eq(&':')?;
                    translated.push_str("?:");
                }
                (atom, repeated) = (false, false);
            }
            '*' | '+' | '?' | '{' => {
                // A `?` after a repetition makes it lazy, which finds the same Tasks.
                if repeated && c == '?' {
                    translated.push(c);
                    repeated = false;
                    continue;
                }
                if !atom {
                    return None;
                }
                translated.push(c);
                if c == '{' {
                    loop {
                        let inside = characters.next()?;
                        translated.push(inside);
                        match inside {
                            '}' => break,
                            '0'..='9' | ',' => {}
                            _ => return None,
                        }
                    }
                }
                (atom, repeated) = (false, true);
            }
            _ => {
                translated.push(c);
                // Repeating a character of several bytes repeats its last byte there.
                (atom, repeated) = (c.is_ascii() && !"^$|".contains(c), false);
                if c == ')' {
                    atom = true;
                }
            }
        }
    }
    Some(translated)
}
