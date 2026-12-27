//! Contexts: the `context` command, which writes the taskrc, and what an active one adds to `add`.

use std::collections::BTreeSet;
use std::io::{IsTerminal, Write, stdout};

use chrono::{DateTime, Local};

use crate::Outcome;
use crate::config::Config;
use crate::edit::ask;
use crate::error::{Result, fail};
use crate::filter::{self, Filter};
use crate::store;
use crate::table::{self, Column, Table, longest_word};
use crate::taskrc;

pub enum Command {
    /// `context` alone.
    Overview,
    Define {
        name: String,
        filter: String,
    },
    Delete(String),
    List,
    Show,
    None,
    Set(String),
}

pub fn parse(words: &[String]) -> Result<Command> {
    let Some((first, rest)) = words.split_first() else {
        return Ok(Command::Overview);
    };
    Ok(match (first.as_str(), rest) {
        ("define", [name, filter @ ..]) if !filter.is_empty() => Command::Define {
            name: name.clone(),
            filter: filter.join(" "),
        },
        ("define", _) => return fail("Both context name and its definition must be provided."),
        ("delete", [name]) => Command::Delete(name.clone()),
        ("delete", _) => return fail("Context name needs to be specified."),
        ("list", []) => Command::List,
        ("show", []) => Command::Show,
        ("none", []) => Command::None,
        (name, []) => Command::Set(name.into()),
        _ => return fail("context takes the name of one Context."),
    })
}

/// The footnote of a command that a Context narrowed or added to.
pub fn announce(config: &Config) {
    if config.verbose("context") {
        eprintln!(
            "Context '{}' set. Use 'task context none' to remove.",
            config.text("context")
        );
    }
}

/// The words that the Context gives `add` before its own, as the official program adds them.
pub fn words(definition: &str) -> Result<Vec<String>> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    for c in definition.chars() {
        match c {
            _ if quote == Some(c) => quote = None,
            '"' | '\'' if quote.is_none() => quote = Some(c),
            '(' | ')' if quote.is_none() => {
                return fail(format!(
                    "The write filter '{definition}' of the Context has parentheses, which add does not support. Pass rc.context= to leave it out."
                ));
            }
            _ if c.is_whitespace() && quote.is_none() => {
                words.extend((!word.is_empty()).then(|| std::mem::take(&mut word)));
                continue;
            }
            _ => {}
        }
        word.push(c);
    }
    words.extend((!word.is_empty()).then_some(word));
    // `project.is:x` sets what `project:x` sets.
    for word in &mut words {
        for modifier in [".is:", ".equals:"] {
            if let Some((name, value)) = word.split_once(modifier)
                && name.chars().all(|c| c.is_ascii_alphabetic())
            {
                *word = format!("{name}:{value}");
                break;
            }
        }
    }
    Ok(words)
}

/// The names of the Contexts that the settings define.
fn names(config: &Config) -> BTreeSet<&str> {
    config
        .names()
        .into_iter()
        .filter_map(|name| name.strip_prefix("context."))
        .map(|rest| rest.split_once('.').map_or(rest, |(name, _)| name))
        .collect()
}

pub async fn run(
    config: &Config,
    command: Command,
    now: DateTime<Local>,
    out: &mut dyn Write,
) -> Result<Outcome> {
    let path = config.path();
    match command {
        Command::Overview => {
            list(config, out)?;
            writeln!(out, "Use 'task context none' to unset the current context.")?;
        }
        Command::List => list(config, out)?,
        Command::Define { name, filter } => define(config, &name, &filter, now, out).await?,
        Command::Delete(name) => {
            let question = format!("Do you want to delete context '{name}'?");
            if config.confirmation() && ask(&question, &["yes", "no"], out)? != "yes" {
                return fail(format!("Context '{name}' not deleted."));
            }
            let mut removed = false;
            for suffix in ["", ".read", ".write"] {
                removed |= taskrc::unset(path, &format!("context.{name}{suffix}"))?;
            }
            if config.text("context") == name {
                taskrc::unset(path, "context")?;
            }
            if !removed {
                return fail(format!("Context '{name}' not found."));
            }
            writeln!(out, "Context '{name}' deleted.")?;
        }
        Command::Show => match config.text("context") {
            "" => writeln!(out, "No context is currently applied.")?,
            name => {
                let read = config.context_filter("read").unwrap_or_default();
                let write = config.context_filter("write").unwrap_or_default();
                writeln!(
                    out,
                    "Context '{name}' with \n\n* read filter: '{read}'\n* write filter: '{write}'\n\nis currently applied."
                )?;
            }
        },
        Command::None => {
            if !taskrc::unset(path, "context")? {
                return fail("Context not unset.");
            }
            writeln!(out, "Context unset.")?;
        }
        Command::Set(name) => {
            if !names(config).contains(name.as_str()) {
                return fail(format!("Context '{name}' not found."));
            }
            taskrc::set(path, "context", &name)?;
            writeln!(
                out,
                "Context '{name}' set. Use 'task context none' to remove."
            )?;
        }
    }
    Ok(Outcome::Done)
}

async fn define(
    config: &Config,
    name: &str,
    definition: &str,
    now: DateTime<Local>,
    out: &mut dyn Write,
) -> Result<()> {
    if ["none", "list", "show"].contains(&name) {
        return fail(format!(
            "The name '{name}' is reserved and not allowed to use as a context name."
        ));
    }
    if name.is_empty() || name.contains(|c: char| c.is_whitespace() || ".=#".contains(c)) {
        return fail(format!("'{name}' is not a context name that is supported."));
    }
    // The rest of the line would be lost as a comment, or become a line of its own.
    if definition.contains(['#', '\n', '\r']) {
        return fail("A context definition cannot hold '#' or a line break.");
    }
    let mut filter = Filter::all(config, now);
    filter
        .narrow(definition, config)
        .or_else(|error| fail(format!("Filter validation failed: {error}")))?;
    let problem = filter::write_problem(definition, config)?;

    let tasks = store::unchanged(config).await?;
    let matches = filter.select(&tasks);
    if !matches.iter().any(|&uuid| tasks.id(uuid).is_some()) && config.confirmation() {
        let question =
            format!("The filter '{definition}' matches 0 pending tasks. Do you wish to continue?");
        if ask(&question, &["yes", "no"], out)? != "yes" {
            return fail("Context definition aborted.");
        }
    }
    if let Some(reason) = &problem {
        writeln!(
            out,
            "The filter '{definition}' is not a valid modification string, because it {reason}.\nAs such, value for the write context cannot be set (context will not apply on task add / task log).\n\nPlease set 'context.{name}.write' in the taskrc to set default attribute values for new tasks in this context manually.\n"
        )?;
    }

    let key = format!("context.{name}");
    let read = change(config, &format!("{key}.read"), definition, out)?;
    let write = problem.is_none() && change(config, &format!("{key}.write"), definition, out)?;
    if read && config.get(&key).is_some() {
        taskrc::unset(config.path(), &key)?;
    }
    let what = match (read, write) {
        (true, true) => "read, write",
        (true, false) => "read only",
        (false, true) => "write only",
        (false, false) => return fail(format!("Context '{name}' not defined.")),
    };
    writeln!(
        out,
        "Context '{name}' defined ({what}). Use 'task context {name}' to activate."
    )?;
    Ok(())
}

/// Sets `name` in the taskrc, once confirmed. Returns whether it did.
fn change(config: &Config, name: &str, value: &str, out: &mut dyn Write) -> Result<bool> {
    if config.confirmation() {
        let question = match config.get(name) {
            Some(old) => format!(
                "Are you sure you want to change the value of '{name}' from '{old}' to '{value}'?"
            ),
            None => format!("Are you sure you want to add '{name}' with a value of '{value}'?"),
        };
        if ask(&question, &["yes", "no"], out)? != "yes" {
            return Ok(false);
        }
    }
    taskrc::set(config.path(), name, value)?;
    Ok(true)
}

fn list(config: &Config, out: &mut dyn Write) -> Result<()> {
    let names = names(config);
    if names.is_empty() {
        return fail("No contexts defined.");
    }
    let mut rows = Vec::new();
    for name in names {
        let active = if name == config.text("context") {
            "yes"
        } else {
            "no"
        };
        let read = config
            .get(&format!("context.{name}.read"))
            .or_else(|| config.get(&format!("context.{name}")));
        let write = config.get(&format!("context.{name}.write"));
        for (name, kind, definition) in [(name, "read", read), ("", "write", write)] {
            rows.push([name, kind, definition.unwrap_or_default(), active].map(String::from));
        }
    }
    let columns = ["Name", "Type", "Definition", "Active"]
        .into_iter()
        .enumerate()
        .map(|(at, label)| Column {
            label: label.into(),
            min: rows
                .iter()
                .map(|row| longest_word(&row[at]))
                .max()
                .unwrap_or(0),
            ideal: rows
                .iter()
                .map(|row| table::width(&row[at]))
                .max()
                .unwrap_or(0),
            right: false,
        })
        .collect();
    let terminal = terminal_size::terminal_size().filter(|_| stdout().is_terminal());
    let table = Table {
        width: terminal.map_or(80, |(width, _)| usize::from(width.0)),
        indent: 0,
        row_padding: 0,
        column_padding: 1,
        labels: true,
        empty_columns: true,
        hyphenate: true,
        max_rows: 0,
        max_lines: 0,
    };
    let cell = |row: usize, column: usize, width: usize| table.wrap(&rows[row][column], width);
    let rendered = table.render(columns, rows.len(), cell, |_| false)?;
    write!(out, "\n{rendered}\n")?;
    Ok(())
}
