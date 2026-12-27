//! The command line: `rc.` arguments, a filter, a command, and what follows it.

use std::collections::BTreeMap;

use chrono::{DateTime, Local};

use crate::config::Config;
use crate::context;
use crate::error::{Result, fail};
use crate::filter::Filter;
use crate::modification::{self, Modification, Target};
use crate::report::{self, Report};

const COMMANDS: [&str; 14] = [
    "add", "modify", "start", "stop", "done", "delete", "annotate", "denotate", "undo", "export",
    "next", "context", "_show", "_uuids",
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
    Add {
        modification: Modification,
        by_context: bool,
    },
    Edit {
        filter: Filter,
        action: Action,
        modification: Modification,
        /// Whether a Context narrowed the filter.
        by_context: bool,
    },
    Next(Report),
    Context(context::Command),
    /// The settings, for a program to read.
    Show,
    /// The UUIDs that the filter selects, or of every Task, for a program to read.
    Uuids(Option<Filter>),
    Undo,
    /// Every Task when there is no filter.
    Export(Option<Filter>),
}

/// The arguments, apart from their meaning.
pub struct Line {
    pub overrides: BTreeMap<String, String>,
    rest: Vec<String>,
}

/// Splits off the `rc.` arguments.
pub fn split(arguments: Vec<String>) -> Line {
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
    Line { overrides, rest }
}

/// The place and name of the first argument that is a command.
fn find_command(arguments: &[String]) -> Option<(usize, &'static str)> {
    arguments
        .iter()
        .enumerate()
        .find_map(|(position, argument)| {
            let name = COMMANDS.into_iter().find(|name| name == argument)?;
            Some((position, name))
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
    let mut rest = line.rest;
    let mut found = find_command(&rest);
    if found.is_none() {
        // Without a command, `default.command` goes before the arguments. With an ID or a UUID
        // the official program shows that Task instead.
        let named = Filter::parse(&rest, config, now)?.is_some_and(|filter| filter.has_targets);
        let default = config.text("default.command").split_whitespace();
        if !named {
            rest.splice(..0, default.map(String::from));
        }
        found = find_command(&rest);
    }
    let Some((position, name)) = found else {
        return fail(format!(
            "No supported command. The commands are: {}.",
            COMMANDS.join(", ")
        ));
    };
    let mut words = rest.split_off(position + 1);
    rest.pop();
    let mut filter = rest;
    let modification = |words: &[String]| modification::parse(words, name == "add", config, now);
    let action = match name {
        "add" => {
            if !filter.is_empty() {
                return fail("add takes no filter before it.");
            }
            if modification(&words)?.text.is_empty() {
                return fail("Additional text must be provided.");
            }
            let context = config.context_filter("write");
            if let Some(context) = context {
                words.splice(..0, context::words(context)?);
            }
            return Ok(Command::Add {
                modification: modification(&words)?,
                by_context: context.is_some(),
            });
        }
        "undo" => {
            if !filter.is_empty() || !words.is_empty() {
                return fail("undo takes no arguments.");
            }
            return Ok(Command::Undo);
        }
        "context" => {
            if !filter.is_empty() {
                return fail("context takes no filter before it.");
            }
            return Ok(Command::Context(context::parse(&words)?));
        }
        "next" => {
            filter.append(&mut words);
            return Ok(Command::Next(report::parse(config, &filter, now)?));
        }
        "_show" => {
            if !filter.is_empty() || !words.is_empty() {
                return fail("_show takes no arguments.");
            }
            return Ok(Command::Show);
        }
        "_uuids" => {
            filter.append(&mut words);
            let filter = Filter::parse(&filter, config, now)?;
            refuse_limit(filter.as_ref())?;
            return Ok(Command::Uuids(filter));
        }
        "export" => {
            if !words.is_empty() {
                return fail("export takes no arguments after it.");
            }
            if !config.flag("json.array") {
                return fail("The setting 'json.array=0' is not supported.");
            }
            let filter = Filter::parse(&filter, config, now)?;
            refuse_limit(filter.as_ref())?;
            return Ok(Command::Export(filter));
        }
        "modify" => Action::Modify,
        "start" => Action::Start,
        "stop" => Action::Stop,
        "done" => Action::Done,
        "delete" => Action::Delete,
        "annotate" => Action::Annotate,
        "denotate" => Action::Denotate(words.join(" ")),
        _ => unreachable!("find_command finds only the commands"),
    };
    let filter = Filter::parse(&filter, config, now)?;
    refuse_limit(filter.as_ref())?;
    let Some(mut filter) = filter else {
        return fail(format!(
            "Say which tasks to {name}, by ID, UUID or another filter."
        ));
    };
    // The official program narrows these commands by the Context, unless an ID or a UUID is
    // among the arguments.
    let named = filter.has_targets || words.iter().any(|word| Target::parse(word).is_some());
    let context = config
        .context_filter("read")
        .filter(|_| !named && !matches!(action, Action::Modify | Action::Annotate));
    if let Some(context) = context {
        filter.narrow(context, config)?;
    }
    if let Some(doubt) = &filter.doubt {
        return fail(doubt.clone());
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
        by_context: context.is_some(),
    })
}

fn refuse_limit(filter: Option<&Filter>) -> Result<()> {
    if filter.is_some_and(|filter| filter.limit.is_some()) {
        return fail("'limit:' is supported for next only.");
    }
    Ok(())
}
