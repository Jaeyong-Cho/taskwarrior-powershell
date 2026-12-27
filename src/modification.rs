//! What follows a command: tags, attributes and text.

use chrono::{DateTime, Local};

use crate::config::Config;
use crate::date;
use crate::error::{Result, fail};

/// What the official program calls its attributes, so that a short name means the same here.
const ATTRIBUTES: [&str; 25] = [
    "depends",
    "description",
    "due",
    "end",
    "entry",
    "id",
    "imask",
    "last",
    "limit",
    "mask",
    "modified",
    "parent",
    "priority",
    "project",
    "recur",
    "rtype",
    "scheduled",
    "start",
    "status",
    "tags",
    "template",
    "until",
    "urgency",
    "uuid",
    "wait",
];

/// The attributes that hold a date and can be set.
pub const DATE_ATTRIBUTES: [&str; 7] =
    ["due", "scheduled", "wait", "until", "entry", "start", "end"];

const VIRTUAL_TAGS: [&str; 33] = [
    "ACTIVE",
    "ANNOTATED",
    "BLOCKED",
    "BLOCKING",
    "CHILD",
    "COMPLETED",
    "DELETED",
    "DUE",
    "DUETODAY",
    "INSTANCE",
    "ITERATIVE",
    "LATEST",
    "MONTH",
    "ORPHAN",
    "OVERDUE",
    "PARENT",
    "PENDING",
    "PRIORITY",
    "PROJECT",
    "QUARTER",
    "READY",
    "SCHEDULED",
    "TAGGED",
    "TEMPLATE",
    "TODAY",
    "TOMORROW",
    "UDA",
    "UNBLOCKED",
    "UNTIL",
    "WAITING",
    "WEEK",
    "YEAR",
    "YESTERDAY",
];

/// Tasks named by ID or UUID.
#[derive(Debug, PartialEq, Eq)]
pub enum Target {
    /// The IDs from the first to the last of them.
    Ids(u32, u32),
    /// A whole UUID or its first 8 characters, in lower case.
    Uuid(String),
}

impl Target {
    /// An ID, or a UUID or its first 8 characters.
    pub fn parse(text: &str) -> Option<Target> {
        if let Some(id) = parse_id(text) {
            return Some(Target::Ids(id, id));
        }
        let uuid = matches!(text.len(), 8 | 36)
            && text.bytes().enumerate().all(|(i, c)| match i {
                8 | 13 | 18 | 23 => c == b'-',
                _ => c.is_ascii_hexdigit(),
            });
        uuid.then(|| Target::Uuid(text.to_ascii_lowercase()))
    }
}

pub fn parse_id(text: &str) -> Option<u32> {
    let digits = (1..=7).contains(&text.len()) && text.bytes().all(|c| c.is_ascii_digit());
    digits.then(|| text.parse().ok()).flatten()
}

/// One item of `depends:`.
pub struct Dependency {
    pub remove: bool,
    /// As typed, without the `-`.
    pub written: String,
    /// `None` when what was typed names no Task.
    pub target: Option<Target>,
}

pub enum Change {
    Tag {
        name: String,
        add: bool,
    },
    /// `None` removes the attribute.
    Set {
        name: &'static str,
        value: Option<String>,
    },
    Depends(Vec<Dependency>),
    ClearDepends,
}

/// The changes in the order typed, and the other words as one text.
#[derive(Default)]
pub struct Modification {
    pub changes: Vec<Change>,
    pub text: String,
}

/// Reads the words after a command. `new_task` is for `add`, where `-word` is text, since a new
/// Task has no tag to remove.
pub fn parse(
    words: &[String],
    new_task: bool,
    config: &Config,
    now: DateTime<Local>,
) -> Result<Modification> {
    let mut changes = Vec::new();
    let mut text = Vec::new();
    let mut literal = false;
    for word in words {
        if !literal {
            if word == "--" {
                literal = true;
                continue;
            }
            if let Some((name, add)) = tag(word)
                && (add || !new_task)
            {
                if VIRTUAL_TAGS.contains(&name) {
                    return fail(format!(
                        "Virtual tags (including '{name}') are reserved and may not be added or removed."
                    ));
                }
                changes.push(Change::Tag {
                    name: name.into(),
                    add,
                });
                continue;
            }
            if let Some(change) = attribute(word, config, now)? {
                changes.push(change);
                continue;
            }
            if is_substitution(word) {
                return fail(format!(
                    "'{word}': substitution is not supported. Put -- before text that looks like it."
                ));
            }
        }
        if !word.trim().is_empty() {
            text.push(word.trim());
        }
    }
    Ok(Modification {
        changes,
        text: unquote(&text.join(" ")).into(),
    })
}

/// Whether `modify` could mean `word` as a tag or as text: it starts with `-` and a letter, and
/// is no tag name. Taken as text, it would replace the description.
pub fn is_doubtful_removal(word: &str) -> bool {
    let letter = |rest: &str| rest.starts_with(char::is_alphabetic);
    word.strip_prefix('-').is_some_and(letter) && tag(word).is_none()
}

/// `+name` or `-name`, and whether it adds the tag.
fn tag(word: &str) -> Option<(&str, bool)> {
    let (add, name) = match word.split_at_checked(1)? {
        ("+", name) => (true, name),
        ("-", name) => (false, name),
        _ => return None,
    };
    let mut characters = name.chars();
    let first = characters.next()?;
    let rest = |c: char| !c.is_whitespace() && !"+-*/()<>^!%=~:".contains(c);
    ((first.is_alphabetic() || first == '_') && characters.all(rest)).then_some((name, add))
}

/// The attribute, or user defined one, that `written` is or alone starts.
pub fn attribute_name<'a>(written: &str, config: &'a Config) -> Option<&'a str> {
    let names = || {
        ATTRIBUTES
            .into_iter()
            .chain(config.udas().filter(|uda| *uda != "priority"))
    };
    let mut found: Vec<&str> = names().filter(|name| *name == written).collect();
    if found.is_empty() && written.len() >= 2 {
        found = names().filter(|name| name.starts_with(written)).collect();
    }
    let [found] = found[..] else { return None };
    Some(found)
}

/// Whether the official program would read `word` as a value it looks up, not as text.
pub fn is_reference(word: &str, config: &Config) -> bool {
    let attribute = |name: &str| ATTRIBUTES.contains(&name) || config.udas().any(|uda| uda == name);
    match word.split_once('.') {
        None => attribute(word),
        Some((first, _)) => {
            attribute(first)
                || ["annotations", "rc", "tw", "context", "system"].contains(&first)
                || Target::parse(first).is_some()
        }
    }
}

pub fn is_attribute(name: &str) -> bool {
    ATTRIBUTES.contains(&name)
}

pub fn is_virtual(name: &str) -> bool {
    VIRTUAL_TAGS.contains(&name)
}

/// `name:value`, when `name` is an attribute or the start of one.
fn attribute(word: &str, config: &Config, now: DateTime<Local>) -> Result<Option<Change>> {
    let Some(end) = word.find(|c: char| !c.is_ascii_alphabetic() && c != '_') else {
        return Ok(None);
    };
    let (written, mut rest) = word.split_at(end);
    let mut modifier = "";
    if let Some(after) = rest.strip_prefix('.') {
        let length = after.len()
            - after
                .trim_start_matches(|c: char| c.is_ascii_alphabetic())
                .len();
        if length == 0 {
            return Ok(None);
        }
        (modifier, rest) = rest.split_at(length + 1);
    }
    let Some(value) = ["::", ":=", ":", "="]
        .iter()
        .find_map(|separator| rest.strip_prefix(separator))
    else {
        return Ok(None);
    };
    if written.is_empty() {
        return Ok(None);
    }

    let Some(found) = attribute_name(written, config) else {
        return Ok(None);
    };

    let supported = ["depends", "priority", "project"]
        .into_iter()
        .chain(DATE_ATTRIBUTES)
        .find(|name| *name == found);
    let Some(name) = supported.filter(|_| modifier.is_empty()) else {
        return fail(format!(
            "'{word}': the attribute '{found}{modifier}' is not supported. Put -- before text that looks like it."
        ));
    };

    let value = unquote(value);
    if name == "depends" {
        return Ok(Some(depends(value)));
    }
    let value = if value.is_empty() {
        if name == "entry" {
            return fail("A task must have an entry date.");
        }
        None
    } else if DATE_ATTRIBUTES.contains(&name) {
        let Some(time) = date::parse(value, now) else {
            return fail(format!(
                "'{value}' is not a supported date. Use an ISO date, now, today, tomorrow, a weekday, eom, eoy, or an offset such as 3d or 2w."
            ));
        };
        Some(time.to_string())
    } else {
        if name == "priority" && !["H", "M", "L"].contains(&value) {
            return fail(format!(
                "The 'priority' attribute does not allow a value of '{value}'."
            ));
        }
        Some(value.into())
    };
    Ok(Some(Change::Set { name, value }))
}

fn depends(value: &str) -> Change {
    if value.is_empty() {
        return Change::ClearDepends;
    }
    let items = value
        .split(',')
        .filter(|item| !item.is_empty())
        .map(|item| {
            let written = item.strip_prefix('-').unwrap_or(item);
            Dependency {
                remove: written.len() < item.len(),
                written: written.into(),
                target: Target::parse(written),
            }
        });
    Change::Depends(items.collect())
}

/// `/from/to/`, with `g` after it or not.
fn is_substitution(word: &str) -> bool {
    let body = word.strip_suffix('g').unwrap_or(word);
    body.len() >= 3
        && body.starts_with('/')
        && body.ends_with('/')
        && body.matches('/').count() == 3
}

/// Takes off the quotes around the whole text.
fn unquote(text: &str) -> &str {
    ['"', '\'']
        .iter()
        .find_map(|&quote| text.strip_prefix(quote)?.strip_suffix(quote))
        .unwrap_or(text)
}
