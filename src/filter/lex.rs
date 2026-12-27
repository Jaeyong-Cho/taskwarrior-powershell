//! Splits the arguments of a filter into terms and operators, as the official program's lexer
//! does. A form that it would read as arithmetic, a date or a command is refused.

use crate::config::Config;
use crate::error::{Result, fail};
use crate::modification::{self, Target, parse_id};

pub enum Token {
    Open,
    Close,
    Not,
    And,
    Or,
    Xor,
    Term(Term),
}

pub enum Term {
    /// `number` when it was written as one ID alone.
    Targets {
        targets: Vec<Target>,
        number: bool,
    },
    Tag {
        name: String,
        has: bool,
    },
    /// A word or a `/pattern/` to search for.
    Word(String),
    Pair {
        name: String,
        modifier: String,
        value: String,
    },
}

/// The characters that are operators to the official program wherever they stand.
const OPERATORS: &str = "+-*/()<>^!%=~";

fn is_boundary(c: char) -> bool {
    c.is_whitespace() || c == '(' || c == ')'
}

/// Whether a word may start so: not with a digit, an operator or other punctuation.
fn starts_name(c: char) -> bool {
    !c.is_whitespace() && !c.is_ascii_digit() && (!c.is_ascii_punctuation() || "@#$_".contains(c))
}

pub fn tokens(arguments: &[String], config: &Config) -> Result<Vec<Token>> {
    let mut tokens = Vec::new();
    for argument in arguments {
        let argument = argument.trim_matches(' ');
        match whole_pair(argument)? {
            Some(term) => tokens.push(Token::Term(term)),
            None => expression(argument, config, &mut tokens)?,
        }
    }
    Ok(tokens)
}

/// The text of a setting, which is always an expression, never one attribute.
pub fn setting(text: &str, config: &Config) -> Result<Vec<Token>> {
    let mut tokens = Vec::new();
    expression(text, config, &mut tokens)?;
    Ok(tokens)
}

/// `name[.modifier]<separator>` at the start of the text: the name, the modifier, and what is left.
fn pair_start(text: &str) -> Option<(&str, &str, &str)> {
    if !text.starts_with(starts_name) {
        return None;
    }
    let end = text.find(|c: char| c.is_whitespace() || c == ':' || OPERATORS.contains(c))?;
    let (name, rest) = text.split_at(end);
    let value = ["::", ":=", ":", "="]
        .iter()
        .find_map(|separator| rest.strip_prefix(separator))?;
    let (name, modifier) = name.split_once('.').unwrap_or((name, ""));
    Some((name, modifier, value))
}

/// An argument that starts as an attribute is that attribute with all the rest as its value, when
/// it holds what a shell must quote, or ends there. So `description.contains:a or b` as one
/// argument searches for "a or b".
fn whole_pair(argument: &str) -> Result<Option<Term>> {
    let Some((name, modifier, value)) = pair_start(argument) else {
        return Ok(None);
    };
    let quoted_by_shell = argument.contains([' ', '\t', '(', ')', '<', '>', '&', '~']);
    if !quoted_by_shell && value_end(value).is_none_or(|end| end < value.len()) {
        return Ok(None);
    }
    let description = "description".starts_with(name) && name.len() >= 2;
    let mut words = value.split_whitespace();
    let like_a_filter = words.next().is_some()
        && !value.starts_with(['"', '\''])
        && value.contains(char::is_whitespace)
        && (value.contains(['(', ')'])
            || words.any(|w| {
                ["and", "or", "xor", "!"].contains(&w)
                    || w.starts_with(['+', '-'])
                    || w.contains(':')
            }));
    if like_a_filter && !description {
        return fail(format!(
            "'{argument}' is one argument, so all of it after ':' is one value, but it reads as a filter. Pass the terms as separate arguments, put parentheses around all of it, or quote the value."
        ));
    }
    Ok(Some(Term::Pair {
        name: name.into(),
        modifier: modifier.into(),
        value: value.into(),
    }))
}

/// Where the value of an attribute ends inside an expression. `None` when a quote is not closed.
fn value_end(text: &str) -> Option<usize> {
    let mut characters = text.char_indices();
    match characters.next() {
        Some((_, quote @ ('"' | '\''))) => {
            while let Some((at, c)) = characters.next() {
                if c == quote {
                    return Some(at + 1);
                }
                if c == '\\' {
                    characters.next();
                }
            }
            None
        }
        Some((_, c)) if !c.is_whitespace() => Some(
            characters
                .find(|&(_, c)| is_boundary(c))
                .map_or(text.len(), |(at, _)| at),
        ),
        _ => Some(0),
    }
}

fn expression(text: &str, config: &Config, tokens: &mut Vec<Token>) -> Result<()> {
    let mut rest = text;
    loop {
        rest = rest.trim_start();
        let Some(first) = rest.chars().next() else {
            return Ok(());
        };
        let before = &text[..text.len() - rest.len()];
        let after = &rest[first.len_utf8()..];
        let word_end = rest.find(is_boundary).unwrap_or(rest.len());
        let word = &rest[..word_end];
        let (token, length) = match first {
            '(' => (Token::Open, 1),
            ')' => (Token::Close, 1),
            // Not the `!=` and `!~` of arithmetic. The parser sees to what follows.
            '!' if !after.starts_with(['=', '~']) => (Token::Not, 1),
            '+' | '-'
                if (before.is_empty() || before.ends_with(is_boundary))
                    && after.starts_with(starts_name) =>
            {
                if word.contains('\\') {
                    return fail(format!("'{word}': a backslash in a tag is not supported."));
                }
                let term = Term::Tag {
                    name: word[1..].into(),
                    has: first == '+',
                };
                (Token::Term(term), word.len())
            }
            '/' => {
                let Some(end) = after.find('/').filter(|&end| {
                    after[end + 1..].is_empty() || after[end + 1..].starts_with(char::is_whitespace)
                }) else {
                    return fail(format!(
                        "'{text}': write a pattern as /text/, with a space or nothing after it."
                    ));
                };
                if after[..end].contains(['\\', '"', '\'']) {
                    return fail(format!(
                        "'{text}': a backslash or a quote in /text/ is not supported. Use description.contains:text."
                    ));
                }
                (Token::Term(Term::Word(after[..end].into())), end + 2)
            }
            _ => {
                if let Some((name, modifier, value)) = pair_start(rest) {
                    let at = rest.len() - value.len();
                    let end = value_end(value).filter(|&end| {
                        value[end..].chars().next().is_none_or(is_boundary)
                            && !value.starts_with(['(', ')'])
                    });
                    let Some(end) = end else {
                        return fail(format!(
                            "'{text}': cannot tell where the value after '{name}' ends. Put a space there, or quote the whole value."
                        ));
                    };
                    let term = Term::Pair {
                        name: name.into(),
                        modifier: modifier.into(),
                        value: value[..end].into(),
                    };
                    (Token::Term(term), at + end)
                } else {
                    (word_token(word, config)?, word.len())
                }
            }
        };
        tokens.push(token);
        rest = &rest[length..];
    }
}

/// A word on its own: an operator, IDs, a UUID, or a word to search for.
fn word_token(word: &str, config: &Config) -> Result<Token> {
    match word {
        "and" => return Ok(Token::And),
        "or" => return Ok(Token::Or),
        "xor" => return Ok(Token::Xor),
        "not" => {
            return fail(
                "The official program has no 'not': it searches for the word. Use '! (...)', -tag or a .not modifier.",
            );
        }
        _ => {}
    }
    if let Some(term) = targets(word) {
        return Ok(Token::Term(term));
    }
    // There it is a word to search for, which finds nothing that was meant.
    if word.contains(',')
        && word
            .split(',')
            .any(|item| matches!(Target::parse(item), Some(Target::Uuid(_))))
    {
        return fail(format!(
            "'{word}': only IDs can be joined by commas. Pass each UUID on its own."
        ));
    }
    // `or2` and `and_x` are split there.
    let split = ["and", "or", "xor"].iter().any(|operator| {
        word.strip_prefix(operator)
            .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphabetic()))
    });
    let plain = word.starts_with(starts_name)
        && !split
        && !word.contains(|c: char| OPERATORS.contains(c) || c == ':');
    if !plain || modification::is_reference(word, config) || is_command_or_date(word, config) {
        return fail(format!(
            "'{word}' in a filter is not a word the official program would search for: it may be an ID, arithmetic, a date, an attribute or a command. To search for it, use /{word}/ or description.contains:{word}."
        ));
    }
    Ok(Token::Term(Term::Word(word.into())))
}

/// `3`, `1,3-5`, or a UUID or its first 8 characters.
fn targets(word: &str) -> Option<Term> {
    // ID 0 is every Task that has no ID, in the official program.
    let number = |text: &str| parse_id(text).filter(|_| !text.starts_with('0'));
    if matches!(Target::parse(word), Some(Target::Uuid(_))) {
        // The official program does not find a UUID written in capitals, so it is kept as typed.
        return Some(Term::Targets {
            targets: vec![Target::Uuid(word.into())],
            number: false,
        });
    }
    let targets = word
        .split(',')
        .map(|item| match item.split_once('-') {
            Some((from, to)) => {
                let (from, to) = (number(from)?, number(to)?);
                Some(Target::Ids(from.min(to), from.max(to)))
            }
            None => number(item).map(|id| Target::Ids(id, id)),
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Term::Targets {
        targets,
        number: !word.contains([',', '-']),
    })
}

const COMMANDS: &str = "_aliases _columns _commands _config _context _get _ids _projects _show \
    _tags _udas _unique _urgency _uuids _version _zshattributes _zshcommands _zshids _zshuuids \
    active add all annotate append blocked blocking burndown calc calendar colors columns commands \
    completed config context count delete denotate diagnostics done duplicate edit execute export \
    ghistory help history ids import information list log logo long ls minimal modify newest news \
    next oldest overdue prepend projects purge ready recurring reports rm show start stats stop \
    summary synchronize tags timesheet udas unblocked undo uuids version waiting";

/// Names that the official program reads as a date from three characters on.
const DATE_NAMES: &str = "monday tuesday wednesday thursday friday saturday sunday january \
    february march april may june july august september october november december yesterday \
    today tomorrow later someday";

/// Names of dates and durations that it reads in full.
const DATE_WORDS: &str = "now sod eod sopd eopd sond eond sow eow sopw eopw sonw eonw soww eoww \
    sopww eopww sonww eonww som eom sopm eopm sonm eonm soq eoq sopq eopq sonq eonq soy eoy sopy \
    eopy sony eony easter eastermonday ascension pentecost goodfriday midsommar midsommarafton \
    juhannus annual biannual bimonthly biweekly biyearly daily days day d fortnight hours hour hrs \
    hr h minutes minute mins min monthly months month mnths mths mth mos mo m quarterly quarters \
    quarter qrtrs qrtr qtrs qtr q semiannual sennight seconds second secs sec s weekdays weekly \
    weeks week wks wk w yearly years year yrs yr y";

fn is_command_or_date(word: &str, config: &Config) -> bool {
    let command = |name: &str| word.len() >= 2 && name.starts_with(word);
    let start = word
        .split(|c: char| !c.is_alphanumeric())
        .next()
        .unwrap_or(word);
    let period = start
        .strip_prefix('P')
        .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit() || c == 'T'));
    COMMANDS.split_whitespace().any(command)
        || config.command_names().any(command)
        || DATE_NAMES
            .split_whitespace()
            .any(|name| start.len() >= 3 && name.starts_with(start))
        || DATE_WORDS.split_whitespace().any(|name| name == start)
        || ["true", "false", "pi"].contains(&word)
        || period
}
