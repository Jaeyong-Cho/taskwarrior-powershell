//! `next`: the report of that name, with the columns, the filter and the order that
//! `report.next.*` give it.

mod column;
mod sort;

use std::io::{IsTerminal, Write, stdout};

use chrono::{DateTime, Local};

use crate::Outcome;
use crate::config::Config;
use crate::context;
use crate::error::{Result, fail};
use crate::filter::Filter;
use crate::store;
use crate::table::Table;
use crate::urgency::Urgency;

use column::{Row, Shown};
use sort::Key;

pub struct Report {
    filter: Filter,
    columns: Vec<Shown>,
    order: Vec<Key>,
    /// Whether a Context narrowed the filter.
    by_context: bool,
}

/// Reads the report and the filter before and after the command. An unsupported setting is
/// refused here.
pub fn parse(config: &Config, arguments: &[String], now: DateTime<Local>) -> Result<Report> {
    if let Some(other) = config.names().into_iter().find(|name| {
        name.strip_prefix("report.next.").is_some_and(|key| {
            ![
                "columns",
                "labels",
                "sort",
                "filter",
                "context",
                "description",
                "dateformat",
            ]
            .contains(&key)
        })
    }) {
        return fail(format!("The setting '{other}' is not supported."));
    }
    if config.flag("obfuscate") {
        return fail("The setting 'obfuscate' is not supported.");
    }

    let list = |name: &str| -> Vec<&str> {
        match config.text(name) {
            "" => Vec::new(),
            value => value.split(',').collect(),
        }
    };
    let (columns, labels) = (list("report.next.columns"), list("report.next.labels"));
    if columns.len() != labels.len() {
        return fail("There are different numbers of columns and labels for report 'next'.");
    }
    let columns = columns
        .into_iter()
        .zip(labels)
        .map(|(name, label)| Shown::new(config, name, label))
        .collect::<Result<_>>()?;
    let order = list("report.next.sort")
        .into_iter()
        .filter(|key| !key.is_empty())
        .map(|key| Key::new(config, key))
        .collect::<Result<_>>()?;

    let typed = Filter::parse(arguments, config, now)?;
    let mut filter = typed.unwrap_or_else(|| Filter::all(config, now));
    let report = config.text("report.next.filter");
    if !report.is_empty() {
        // What was typed comes first for `limit:`.
        filter.narrow(report, config)?;
    }
    let context = config
        .context_filter("read")
        .filter(|_| !filter.has_targets && config.flag("report.next.context"));
    if let Some(context) = context {
        filter.narrow(context, config)?;
    }
    Ok(Report {
        by_context: context.is_some(),
        filter,
        columns,
        order,
    })
}

pub async fn next(config: &Config, report: Report, out: &mut dyn Write) -> Result<Outcome> {
    let tasks = store::read(config).await?;
    let now = Local::now().timestamp();
    let mut urgency = Urgency::new(config, &tasks, now)?;
    let mut uuids = report.filter.select(&tasks);
    // The order before sorting, which ties keep: those with an ID first.
    uuids.sort_by_key(|&uuid| (tasks.id(uuid).unwrap_or(usize::MAX), uuid));
    let mut rows: Vec<Row> = uuids
        .into_iter()
        .map(|uuid| Row {
            uuid,
            map: &tasks.all[&uuid],
            id: tasks.id(uuid),
            urgency: urgency.of(uuid),
        })
        .collect();
    rows.sort_by(|a, b| sort::compare(&report.order, &tasks, a, b));

    let footnotes = config.verbose("footnote");
    let announce = || {
        if report.by_context {
            context::announce(config);
        }
    };
    if rows.is_empty() {
        announce();
        if footnotes {
            eprintln!("No matches.");
        }
        return Ok(Outcome::Left);
    }

    let terminal = terminal_size::terminal_size()
        .filter(|_| config.flag("detection") && stdout().is_terminal())
        .map(|(width, height)| (usize::from(width.0), usize::from(height.0)));
    let width = match terminal {
        Some((width, _)) => width.saturating_sub(config.number("avoidlastcolumn").min(1)),
        None => Some(config.number("defaultwidth"))
            .filter(|&width| width > 0)
            .unwrap_or(65536),
    };
    let labels = config.verbose("label");
    let blank = if config.verbose("blank") { "\n" } else { "" };
    let affected = config.verbose("affected");
    let (mut max_rows, mut max_lines) = (0, 0);
    match report.filter.limit.as_deref().or(config.get("limit")) {
        Some("page") => {
            let height = match (config.number("defaultheight"), terminal) {
                (0, _) => 65536,
                (_, Some((_, height))) => height,
                (height, None) => height,
            };
            // What the header, the blank line, the footer and the prompt take of the page.
            let notes = config.overridden() + usize::from(report.by_context);
            let taken = 2 * usize::from(labels)
                + blank.len()
                + if footnotes { notes } else { 0 }
                + usize::from(affected)
                + config.number("reserved.lines");
            max_lines = height.saturating_sub(taken).max(1);
        }
        Some(limit) => max_rows = limit.parse().unwrap_or(0),
        None => {}
    }
    let table = Table {
        width,
        indent: config.number("indent.report"),
        row_padding: config.number("row.padding"),
        column_padding: config.number("column.padding"),
        labels,
        empty_columns: config.flag("print.empty.columns"),
        hyphenate: config.flag("hyphenate"),
        max_rows,
        max_lines,
    };
    let rendered = column::render(
        config,
        &table,
        &report.columns,
        &report.order,
        &tasks,
        &rows,
    )?;
    write!(out, "{blank}{rendered}{blank}")?;
    if affected {
        let count = rows.len();
        let plural = if count == 1 { "task" } else { "tasks" };
        write!(out, "{count} {plural}")?;
        if max_rows != 0 && max_rows < count {
            write!(out, ", {max_rows} shown")?;
        }
        if max_lines != 0 && max_lines < count {
            let header = 2 * usize::from(labels);
            write!(
                out,
                ", truncated to {} lines",
                max_lines.saturating_sub(header)
            )?;
        }
        writeln!(out)?;
    }
    announce();
    Ok(Outcome::Done)
}
