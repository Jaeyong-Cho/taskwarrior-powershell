//! The command line: `rc.` arguments, IDs and UUIDs, a command, and what follows it.

use std::collections::BTreeMap;

use chrono::{DateTime, Local};

use crate::config::Config;
use crate::error::{Result, fail};
use crate::modification::{self, Modification, Target, parse_id};

const COMMANDS: [&str; 10] = [
    "add", "modify", "start", "stop", "done", "delete", "annotate", "denotate", "undo", "export",
];

/// What a command does to each Task it is given.
pub enum Action {
    Modify,
    Start,
    Stop,
    Done,
    Delete,
    Annotate,
    /// Removes the annotation that matches this text.
    Denotate(String),
}

pub enum Command {
    Add(Modification),
    Edit {
        targets: Vec<Target>,
        action: Action,
        modification: Modification,
    },
    Undo,
    /// Every Task when there are no targets.
    Export(Vec<Target>),
}

/// The arguments, apart from their meaning.
pub struct Line {
    pub overrides: BTreeMap<String, String>,
    name: &'static str,
    targets: Vec<Target>,
    words: Vec<String>,
}

/// Splits off the `rc.` arguments, then finds the command and its targets.
pub fn split(arguments: Vec<String>) -> Result<Line> {
    let mut overrides = BTreeMap::new();
    let mut rest = Vec::new();
    let mut literal = false;
    for argument in arguments {
        match rc_argument(&argument).filter(|_| !literal) {
            Some((name, value)) => {
                overrides.insert(name.into(), value.into());
            }
            None => {
                literal |= argument == "--";
                rest.push(argument);
            }
        }
    }
    let found = rest.iter().enumerate().find_map(|(position, argument)| {
        let name = COMMANDS.into_iter().find(|name| name == argument)?;
        Some((position, name))
    });
    let Some((position, name)) = found else {
        return fail(format!(
            "No supported command. The commands are: {}.",
            COMMANDS.join(", ")
        ));
    };
    let words = rest.split_off(position + 1);
    rest.pop();
    let mut targets = Vec::new();
    for argument in &rest {
        for item in argument.split(',') {
            let range = item
                .split_once('-')
                .and_then(|(from, to)| Some((parse_id(from)?, parse_id(to)?)));
            let target = match range {
                Some((from, to)) => Target::Ids(from.min(to), from.max(to)),
                None => match Target::parse(item) {
                    Some(target) => target,
                    None => {
                        return fail(format!(
                            "'{argument}' is not an ID or a UUID. Filters are not supported yet."
                        ));
                    }
                },
            };
            targets.push(target);
        }
    }
    Ok(Line {
        overrides,
        name,
        targets,
        words,
    })
}

/// `rc.name=value`, `rc.name:value`, or `rc:path`, which is named `rc`.
fn rc_argument(argument: &str) -> Option<(&str, &str)> {
    let separator = argument.find([':', '='])?;
    let (name, value) = (&argument[..separator], &argument[separator + 1..]);
    match name.strip_prefix("rc")? {
        "" => Some(("rc", value)),
        rest => {
            let name = rest.strip_prefix('.').filter(|name| !name.is_empty())?;
            Some((name, value))
        }
    }
}

/// Reads what the command takes. An unsupported form is refused here.
pub fn parse(line: Line, config: &Config, now: DateTime<Local>) -> Result<Command> {
    let Line {
        name,
        targets,
        words,
        ..
    } = line;
    let modification = |words: &[String]| modification::parse(words, name == "add", config, now);
    let action = match name {
        "add" => {
            let modification = modification(&words)?;
            if modification.text.is_empty() {
                return fail("Additional text must be provided.");
            }
            if !targets.is_empty() {
                return fail("add takes no ID or UUID before it.");
            }
            return Ok(Command::Add(modification));
        }
        "undo" => {
            if !targets.is_empty() || !words.is_empty() {
                return fail("undo takes no arguments.");
            }
            return Ok(Command::Undo);
        }
        "export" => {
            if !words.is_empty() {
                return fail("export takes no arguments after it.");
            }
            return Ok(Command::Export(targets));
        }
        "modify" => Action::Modify,
        "start" => Action::Start,
        "stop" => Action::Stop,
        "done" => Action::Done,
        "delete" => Action::Delete,
        "annotate" => Action::Annotate,
        "denotate" => Action::Denotate(words.join(" ")),
        _ => unreachable!("split finds only the commands"),
    };
    if targets.is_empty() {
        return fail(format!("Say which tasks to {name}, by ID or UUID."));
    }
    let modification = match action {
        Action::Denotate(_) => Modification::default(),
        _ => modification(&words)?,
    };
    if matches!(action, Action::Annotate)
        && modification.text.is_empty()
        && modification.changes.is_empty()
    {
        return fail("Additional text must be provided.");
    }
    Ok(Command::Edit {
        targets,
        action,
        modification,
    })
}
