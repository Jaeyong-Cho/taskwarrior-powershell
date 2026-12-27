//! `task`: the commands of Taskwarrior that change and export Tasks, on the database of
//! Taskwarrior 3.

mod cli;
mod config;
mod context;
mod date;
mod edit;
mod error;
mod export;
mod filter;
mod modification;
mod report;
mod store;
mod table;
mod taskrc;
mod undo;
mod urgency;

use std::io::{self, Write};
use std::process::ExitCode;

use chrono::Local;

use cli::Command;
use config::Config;
use error::{Error, Result, fail};

/// How a command that ran went.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// A Task was left as it was.
    Left,
}

fn main() -> ExitCode {
    let mut out = io::stdout().lock();
    let result = run(&mut out).and_then(|outcome| {
        out.flush()?;
        Ok(outcome)
    });
    match result {
        Ok(Outcome::Done) | Err(Error::ClosedPipe) => ExitCode::SUCCESS,
        Ok(Outcome::Left) => ExitCode::from(1),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}

fn run(out: &mut dyn Write) -> Result<Outcome> {
    let mut arguments = Vec::new();
    for argument in std::env::args_os().skip(1) {
        match argument.into_string() {
            Ok(argument) => arguments.push(argument),
            Err(argument) => return fail(format!("{argument:?} is not valid Unicode.")),
        }
    }
    let line = cli::split(arguments);
    let config = Config::read(&line.overrides)?;
    let now = Local::now();
    // Everything on the command line is read here, before the database is opened.
    let command = cli::parse(line, &config, now)?;

    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
    runtime.block_on(async {
        match command {
            Command::Add {
                modification,
                by_context,
            } => edit::add(&config, modification, by_context, out).await,
            Command::Edit {
                filter,
                action,
                modification,
                by_context,
            } => {
                let outcome = edit::edit(&config, &filter, &action, &modification, out).await?;
                if by_context {
                    context::announce(&config);
                }
                Ok(outcome)
            }
            Command::Next(report) => report::next(&config, report, out).await,
            Command::Context(command) => context::run(&config, command, now, out).await,
            Command::Undo => undo::undo(&config, out).await,
            Command::Show => export::show(&config, out),
            Command::Uuids(filter) => export::uuids(&config, filter.as_ref(), out).await,
            Command::Export(filter) => export::export(&config, filter.as_ref(), out).await,
        }
    })
}
