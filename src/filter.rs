//! The filter before a command: one expression, parsed from the arguments before the database is
//! opened, as the official program reads them. What it might read in another way is refused.

mod attribute;
pub mod eval;
mod lex;
mod pattern;

use chrono::{DateTime, Local};

use crate::config::Config;
use crate::error::{Result, fail};
use crate::modification::{self, Target};

use self::lex::{Term, Token};
use self::pattern::Pattern;

/// The virtual tags that are supported. The others are refused.
#[derive(Clone, Copy)]
pub enum Virtual {
    Pending,
    Waiting,
    Completed,
    Deleted,
    Active,
    Blocked,
    Blocking,
    Unblocked,
    Tagged,
    Annotated,
    Overdue,
    Ready,
    Scheduled,
    Project,
    Priority,
}

pub const VIRTUAL: [(&str, Virtual); 15] = [
    ("PENDING", Virtual::Pending),
    ("WAITING", Virtual::Waiting),
    ("COMPLETED", Virtual::Completed),
    ("DELETED", Virtual::Deleted),
    ("ACTIVE", Virtual::Active),
    ("BLOCKED", Virtual::Blocked),
    ("BLOCKING", Virtual::Blocking),
    ("UNBLOCKED", Virtual::Unblocked),
    ("TAGGED", Virtual::Tagged),
    ("ANNOTATED", Virtual::Annotated),
    ("OVERDUE", Virtual::Overdue),
    ("READY", Virtual::Ready),
    ("SCHEDULED", Virtual::Scheduled),
    ("PROJECT", Virtual::Project),
    ("PRIORITY", Virtual::Priority),
];

/// The attributes that are compared as text.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Project,
    Status,
    Priority,
    Description,
    Tags,
}

#[derive(Clone, Copy)]
enum Order {
    Before,
    After,
    By,
}

enum Test {
    /// `is`: all of the value.
    Is(String),
    /// `name:value`: the start of it, and an empty value only an empty one.
    Starts(String),
    /// `has`, `startswith`, `endswith` and words. In a description, the annotations too.
    Match(Pattern),
    Order(Order, String),
}

enum DateTest {
    /// `name:value`: the same day. `None` is no date.
    Day(Option<i64>),
    Is(Option<i64>),
    Order(Order, i64),
}

enum Expr {
    All,
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    Xor(Box<Expr>, Box<Expr>),
    Not(Box<Expr>),
    /// The Tasks with any of these IDs and UUIDs.
    Tasks(Vec<Target>),
    Tag(String),
    Virtual(Virtual),
    Text(Field, Test),
    Date(&'static str, DateTest),
}

fn not(expr: Expr) -> Expr {
    Expr::Not(Box::new(expr))
}

pub struct Filter {
    expr: Expr,
    now: DateTime<Local>,
    gc: bool,
    seen: Seen,
    /// Whether IDs or UUIDs are among it, which the official program takes over any Context.
    pub has_targets: bool,
    /// Why a command that writes must not go by this filter.
    pub doubt: Option<String>,
    /// The value of the first `limit:`, which a report takes.
    pub limit: Option<String>,
}

impl Filter {
    /// A filter that selects every Task.
    pub fn all(config: &Config, now: DateTime<Local>) -> Filter {
        Filter {
            expr: Expr::All,
            now,
            gc: config.gc(),
            seen: Seen::default(),
            has_targets: false,
            doubt: None,
            limit: None,
        }
    }

    /// Reads the arguments before a command. `None` when there are none.
    pub fn parse(
        arguments: &[String],
        config: &Config,
        now: DateTime<Local>,
    ) -> Result<Option<Filter>> {
        if arguments.is_empty() {
            return Ok(None);
        }
        let tokens = lex::tokens(arguments, config)?;
        let mut filter = Filter::all(config, now);
        filter.and(tokens, config)?;
        filter.has_targets = filter.seen.targets;
        Ok(Some(filter))
    }

    /// Joins the filter of a setting, such as that of a report or a Context, with "and".
    pub fn narrow(&mut self, setting: &str, config: &Config) -> Result<()> {
        let tokens = lex::setting(setting, config)?;
        self.and(tokens, config)
    }

    fn and(&mut self, tokens: Vec<Token>, config: &Config) -> Result<()> {
        let mut parser = Parser {
            config,
            now: self.now,
            tokens: merge_targets(tokens)?.into_iter().peekable(),
            doubt: None,
            limit: None,
            seen: std::mem::take(&mut self.seen),
        };
        if parser.tokens.peek().is_none() {
            return fail("The filter is empty.");
        }
        let expr = parser.xor()?;
        if parser.tokens.next().is_some() {
            return fail("The parentheses of the filter do not match.");
        }
        self.seen = parser.seen;
        self.limit = self.limit.take().or(parser.limit);
        self.doubt = self.doubt.take().or(parser.doubt);
        let all = std::mem::replace(&mut self.expr, Expr::All);
        self.expr = Expr::And(Box::new(all), Box::new(expr));
        Ok(())
    }

    /// Whether the official program would look only at the Tasks that have an ID. It then
    /// searches its working set: `status.not:pending` finds the waiting Tasks, and `!(1)` none
    /// that is finished with and has lost its ID.
    fn working_set_only(&self) -> bool {
        let seen = &self.seen;
        self.gc
            && !seen.uuid
            && !seen.or
            && (seen.pending_tag
                || if seen.status {
                    seen.pending_word
                } else {
                    seen.targets
                })
    }
}

/// What stands in the way of `add` applying the filter of a Context as words of its own.
pub fn write_problem(text: &str, config: &Config) -> Result<Option<String>> {
    Ok(lex::setting(text, config)?
        .iter()
        .find_map(|token| match token {
            Token::Or => Some("contains the 'OR' operator".into()),
            Token::Term(Term::Tag { name, has: false }) => {
                Some(format!("contains tag exclusion '-{name}'"))
            }
            Token::Term(Term::Pair { name, modifier, .. })
                if !["", "is", "equals"].contains(&modifier.as_str()) =>
            {
                Some(format!(
                    "contains an attribute modifier '{name}.{modifier}'"
                ))
            }
            _ => None,
        }))
}

/// What in the whole filter decides which Tasks the official program looks at.
#[derive(Default)]
struct Seen {
    targets: bool,
    uuid: bool,
    or: bool,
    pending_tag: bool,
    status: bool,
    pending_word: bool,
}

impl Seen {
    fn word(&mut self, word: &str) {
        self.pending_word |= ["pending", "waiting", "recurring"].contains(&word);
    }
}

/// The official program gathers all IDs and UUIDs into one set, at the place of the first. That is
/// what they mean when they are side by side, or when every term is joined by "and".
fn merge_targets(tokens: Vec<Token>) -> Result<Vec<Token>> {
    let is_target = |token: &Token| matches!(token, Token::Term(Term::Targets { .. }));
    let Some(first) = tokens.iter().position(is_target) else {
        return Ok(tokens);
    };
    // It does not take a single number after an operator for an ID.
    if matches!(
        tokens[first],
        Token::Term(Term::Targets { number: true, .. })
    ) && first > 0
        && matches!(tokens[first - 1], Token::And | Token::Or | Token::Xor)
    {
        return fail("Put IDs before 'and', 'or' and 'xor', not after them.");
    }
    let run = tokens[first..].iter().take_while(|t| is_target(t)).count();
    let apart = tokens[first + run..].iter().any(is_target);
    let plain = tokens.iter().all(|t| matches!(t, Token::Term(_)));
    if apart && !plain {
        return fail("Write all IDs and UUIDs side by side, such as '1,3 or +next'.");
    }
    let mut merged = Vec::new();
    let mut targets = Vec::new();
    let mut number = false;
    let mut rest = Vec::new();
    for token in tokens {
        match token {
            Token::Term(Term::Targets {
                targets: more,
                number: one,
            }) => {
                number |= one;
                targets.extend(more);
            }
            other if merged.len() < first => merged.push(other),
            other => rest.push(other),
        }
    }
    merged.push(Token::Term(Term::Targets { targets, number }));
    merged.extend(rest);
    Ok(merged)
}

struct Parser<'a> {
    config: &'a Config,
    now: DateTime<Local>,
    tokens: std::iter::Peekable<std::vec::IntoIter<Token>>,
    doubt: Option<String>,
    limit: Option<String>,
    seen: Seen,
}

impl Parser<'_> {
    // From loose to tight, as the official program has them: xor, or, and.
    fn xor(&mut self) -> Result<Expr> {
        let mut expr = self.or()?;
        while self.tokens.next_if(|t| matches!(t, Token::Xor)).is_some() {
            self.seen.or = true;
            expr = Expr::Xor(Box::new(expr), Box::new(self.or()?));
        }
        Ok(expr)
    }

    fn or(&mut self) -> Result<Expr> {
        let mut expr = self.and()?;
        while self.tokens.next_if(|t| matches!(t, Token::Or)).is_some() {
            self.seen.or = true;
            expr = Expr::Or(Box::new(expr), Box::new(self.and()?));
        }
        Ok(expr)
    }

    fn and(&mut self) -> Result<Expr> {
        let mut expr = self.operand()?;
        loop {
            let explicit = self.tokens.next_if(|t| matches!(t, Token::And)).is_some();
            match self.tokens.peek() {
                Some(Token::Term(_) | Token::Open) => {}
                Some(Token::Not) if explicit => {}
                Some(Token::Not) => return fail("Write 'and' before '!'."),
                _ if explicit => return fail("The filter ends after 'and'."),
                _ => return Ok(expr),
            }
            expr = Expr::And(Box::new(expr), Box::new(self.operand()?));
        }
    }

    fn operand(&mut self) -> Result<Expr> {
        match self.tokens.next() {
            Some(Token::Not) => match self.tokens.peek() {
                // Before anything else it binds to the first part of it only.
                Some(Token::Open | Token::Not) => Ok(not(self.operand()?)),
                _ => fail("'!' is supported before '(' only."),
            },
            Some(Token::Open) => {
                let expr = self.xor()?;
                match self.tokens.next() {
                    Some(Token::Close) => Ok(expr),
                    _ => fail("The parentheses of the filter do not match."),
                }
            }
            Some(Token::Term(term)) => self.term(term),
            _ => fail("A term is missing in the filter."),
        }
    }

    fn term(&mut self, term: Term) -> Result<Expr> {
        match term {
            Term::Targets { targets, .. } => {
                self.seen.targets = true;
                self.seen.uuid |= targets.iter().any(|t| matches!(t, Target::Uuid(_)));
                // Two sets of IDs are joined by "or" there.
                self.seen.or |= targets.len() > 1;
                Ok(Expr::Tasks(targets))
            }
            Term::Tag { name, has } => {
                self.seen.word(&name);
                let expr = match VIRTUAL.iter().find(|(known, _)| *known == name) {
                    Some(&(_, tag)) => {
                        self.seen.pending_tag |=
                            has && matches!(tag, Virtual::Pending | Virtual::Active);
                        Expr::Virtual(tag)
                    }
                    None if modification::is_virtual(&name) => {
                        return fail(format!("The virtual tag '{name}' is not supported."));
                    }
                    None => Expr::Tag(name),
                };
                Ok(if has { expr } else { not(expr) })
            }
            Term::Word(word) => {
                self.seen.word(&word);
                let pattern = Pattern::new(&word, self.config)?;
                Ok(Expr::Text(Field::Description, Test::Match(pattern)))
            }
            Term::Pair {
                name,
                modifier,
                value,
            } if name == "limit" && modifier.is_empty() => {
                self.limit = Some(unquote(&value).into());
                Ok(Expr::All)
            }
            Term::Pair {
                name,
                modifier,
                value,
            } => self.attribute(&name, &modifier, &value),
        }
    }
}

/// Takes off the quotes around a value, as the official program does when it compares.
fn unquote(text: &str) -> &str {
    ['"', '\'']
        .iter()
        .find_map(|&quote| text.strip_prefix(quote)?.strip_suffix(quote))
        .unwrap_or(text)
}
