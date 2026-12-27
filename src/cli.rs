//! The command line: `rc.` arguments, a filter, a command, and what follows it.

use std::collections::BTreeMap;

use chrono::{DateTime, Local};

use crate::config::Config;
use crate::error::{Result, fail};
use crate::filter::Filter;
use crate::modification::{self, Modification, Target};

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
        filter: Filter,
        action: Action,
        modification: Modification,
    },
    Undo,
    /// Every Task when there is no filter.
    Export(Option<Filter>),
}

/// The arguments, apart from their meaning.
pub struct Line {
    pub overrides: BTreeMap<String, String>,
    name: &'static str,
    filter: Vec<String>,
    words: Vec<String>,
}

/// Splits off the `rc.` arguments, then finds the command and the filter before it.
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
    Ok(Line {
        overrides,
        name,
        filter: rest,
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
        filter,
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
            if !filter.is_empty() {
                return fail("add takes no filter before it.");
            }
            return Ok(Command::Add(modification));
        }
        "undo" => {
            if !filter.is_empty() || !words.is_empty() {
                return fail("undo takes no arguments.");
            }
            return Ok(Command::Undo);
        }
        "export" => {
            if !words.is_empty() {
                return fail("export takes no arguments after it.");
            }
            return Ok(Command::Export(Filter::parse(&filter, config, now)?));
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
    let Some(filter) = Filter::parse(&filter, config, now)? else {
        return fail(format!(
            "Say which tasks to {name}, by ID, UUID or another filter."
        ));
    };
    if let Some(doubt) = &filter.doubt {
        return fail(doubt.clone());
    }
    // The official program narrows these commands by the Context, which is not supported.
    let by_context = !matches!(action, Action::Modify | Action::Annotate);
    if let Some(context) = config
        .context()
        .filter(|_| by_context && !filter.has_targets)
    {
        return fail(format!(
            "The Context '{context}' is active, which is not supported yet. Pass rc.context= to leave it out."
        ));
    }
    // It takes a UUID after the command for part of the filter, when the filter has none.
    let typed = words.iter().take_while(|word| *word != "--");
    for word in typed {
        if !filter.has_targets && matches!(Target::parse(word), Some(Target::Uuid(_))) {
            return fail(format!(
                "'{word}' after the command: put a UUID before it, or -- before text."
            ));
        }
        if matches!(action, Action::Modify) && modification::is_doubtful_removal(word) {
            return fail(format!(
                "'{word}' is not a tag name, and versions of the official program differ on it. Put -- before it to make it the text."
            ));
        }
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
        filter,
        action,
        modification,
    })
}
