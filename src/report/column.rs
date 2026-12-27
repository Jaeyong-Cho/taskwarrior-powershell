//! The columns of a report: what `name.style` shows of a Task, and how wide it is.

use chrono::Local;
use taskchampion::Uuid;

use crate::config::Config;
use crate::date;
use crate::error::{Result, fail};
use crate::store::{Map, Tasks, dependencies, is_open};
use crate::table::{self, Column, Table, longest_word};
use crate::urgency::number;

use super::sort::Key;

/// One Task of the report.
pub struct Row<'a> {
    pub uuid: Uuid,
    pub map: &'a Map,
    pub id: Option<usize>,
    pub urgency: f32,
}

/// What a user defined attribute holds.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Type {
    Text,
    Number,
    Date,
    Duration,
}

impl Type {
    pub fn of(config: &Config, name: &str) -> Result<Type> {
        match config.get(&format!("uda.{name}.type")) {
            Some("string") => Ok(Type::Text),
            Some("numeric") => Ok(Type::Number),
            Some("date") => Ok(Type::Date),
            Some("duration") => Ok(Type::Duration),
            _ => fail(format!("The column '{name}' is not supported.")),
        }
    }
}

#[derive(Clone, Copy)]
enum When {
    Formatted,
    Epoch,
    Iso,
    Age,
    Relative,
    Remaining,
    Countdown,
}

#[derive(Clone, Copy)]
enum Listed {
    List,
    Count,
    Indicator,
}

#[derive(Clone, Copy)]
enum Text {
    /// The description, with each annotation on a line of its own.
    Combined,
    Alone,
    OneLine,
    Count,
}

enum Kind {
    Id,
    Uuid { short: bool },
    Status { short: bool },
    Project { parent: bool },
    Tags(Listed),
    Depends(Listed),
    Description(Text),
    Date(String, When),
    Active,
    Urgency { integer: bool },
    Recur { indicator: bool },
    Uda(String, Type),
    UdaIndicator(String),
}

pub struct Shown {
    name: String,
    kind: Kind,
    label: String,
}

impl Shown {
    pub fn new(config: &Config, written: &str, label: &str) -> Result<Shown> {
        let (name, style) = written.split_once('.').unwrap_or((written, "default"));
        let unsupported = || fail(format!("The column '{written}' is not supported."));
        let listed = |style| match style {
            "default" | "list" => Some(Listed::List),
            "count" => Some(Listed::Count),
            "indicator" => Some(Listed::Indicator),
            _ => None,
        };
        let kind = match (name, style) {
            ("id", "default" | "number") => Kind::Id,
            ("uuid", "default" | "long" | "short") => Kind::Uuid {
                short: style == "short",
            },
            ("status", "default" | "long" | "short") => Kind::Status {
                short: style == "short",
            },
            ("project", "default" | "full" | "parent") => Kind::Project {
                parent: style == "parent",
            },
            ("tags", _) => match listed(style) {
                Some(listed) => Kind::Tags(listed),
                None => return unsupported(),
            },
            ("depends", _) => match listed(style) {
                Some(listed) => Kind::Depends(listed),
                None => return unsupported(),
            },
            ("description", "default" | "combined") => Kind::Description(Text::Combined),
            ("description", "desc") => Kind::Description(Text::Alone),
            ("description", "oneline") => Kind::Description(Text::OneLine),
            ("description", "count") => Kind::Description(Text::Count),
            ("urgency", "default" | "real" | "integer") => Kind::Urgency {
                integer: style == "integer",
            },
            ("recur", "default" | "duration" | "indicator") => Kind::Recur {
                indicator: style == "indicator",
            },
            ("start", "active") => Kind::Active,
            (
                "entry" | "start" | "end" | "due" | "scheduled" | "wait" | "until" | "modified",
                _,
            ) => {
                let when = match style {
                    "default" | "formatted" => When::Formatted,
                    "epoch" => When::Epoch,
                    "iso" => When::Iso,
                    "age" => When::Age,
                    "relative" => When::Relative,
                    "remaining" => When::Remaining,
                    "countdown" => When::Countdown,
                    _ => return unsupported(),
                };
                Kind::Date(name.into(), when)
            }
            (_, "default") => Kind::Uda(name.into(), Type::of(config, name)?),
            (_, "indicator") => {
                Type::of(config, name)?;
                Kind::UdaIndicator(name.into())
            }
            _ => return unsupported(),
        };
        Ok(Shown {
            name: name.into(),
            kind,
            label: label.into(),
        })
    }

    fn is_right(&self) -> bool {
        match &self.kind {
            Kind::Id | Kind::Urgency { .. } | Kind::Recur { .. } | Kind::Active => true,
            Kind::Tags(listed) | Kind::Depends(listed) => !matches!(listed, Listed::List),
            Kind::Date(_, when) => !matches!(when, When::Formatted | When::Iso),
            Kind::Uda(_, kind) => matches!(kind, Type::Number | Type::Duration),
            Kind::UdaIndicator(_) => true,
            _ => false,
        }
    }
}

/// What is needed to show a cell, beside the column and the Task.
struct Cells<'a> {
    config: &'a Config,
    tasks: &'a Tasks,
    table: &'a Table,
    now: i64,
    date_format: &'a str,
    annotation_format: &'a str,
    monday: bool,
}

pub fn render(
    config: &Config,
    table: &Table,
    columns: &[Shown],
    order: &[Key],
    tasks: &Tasks,
    rows: &[Row],
) -> Result<String> {
    let first = |names: &[&str]| {
        let set = names.iter().map(|name| config.text(name));
        set.into_iter()
            .find(|value| !value.is_empty())
            .unwrap_or("")
    };
    let cells = Cells {
        config,
        tasks,
        table,
        now: Local::now().timestamp(),
        date_format: first(&["report.next.dateformat", "dateformat.report", "dateformat"]),
        annotation_format: first(&["dateformat.annotation", "dateformat"]),
        monday: config.text("weekstart").eq_ignore_ascii_case("monday"),
    };
    // Only the rows that can be shown decide the widths.
    let limit = [table.max_rows, table.max_lines];
    let measured = limit.into_iter().filter(|&limit| limit > 0).min();
    let measured = &rows[..measured.unwrap_or(rows.len()).min(rows.len())];
    let layout = columns
        .iter()
        .map(|column| {
            let (min, ideal) = measured
                .iter()
                .map(|row| cells.measure(column, row))
                .fold((0, 0), |(a, b), (c, d)| (a.max(c), b.max(d)));
            Column {
                label: column.label.clone(),
                min,
                ideal,
                right: column.is_right(),
            }
        })
        .collect();
    let breaks: Vec<&str> = order.iter().filter_map(Key::break_on).collect();
    table.render(
        layout,
        rows.len(),
        |row, column, width| cells.lines(&columns[column], &rows[row], width),
        |row| {
            let value = |row: &Row, name: &str| row.map.get(name).cloned();
            breaks
                .iter()
                .any(|name| value(&rows[row - 1], name) != value(&rows[row], name))
        },
    )
}

impl Cells<'_> {
    /// The width of the longest word of the cell, and of all of it.
    fn measure(&self, column: &Shown, row: &Row) -> (usize, usize) {
        let value = self.value(column, row);
        if value.is_empty() {
            return (0, 0);
        }
        let all = table::width(&value);
        match &column.kind {
            Kind::Project { .. } | Kind::Tags(Listed::List) | Kind::Depends(Listed::List) => {
                (longest_word(&value), all)
            }
            Kind::Description(text) => {
                let description = self.property(row, "description");
                let word = longest_word(description);
                let notes: Vec<&String> = annotations(row.map).map(|(_, note)| note).collect();
                let date = date::format_width(self.annotation_format);
                match text {
                    Text::Alone => (word, table::width(description)),
                    // Room for the count, also where there is none to show.
                    Text::Count => {
                        let count = format!(" [{}]", notes.len());
                        (word, table::width(description) + count.len())
                    }
                    _ if notes.is_empty() => (word, table::width(description)),
                    Text::Combined => {
                        let start = self.config.number("indent.annotation") + date;
                        let longest = notes.iter().map(|n| start + 1 + table::width(n)).max();
                        (
                            word.max(start),
                            table::width(description).max(longest.unwrap_or(0)),
                        )
                    }
                    Text::OneLine => {
                        let notes = notes.iter().map(|n| date + 2 + table::width(n));
                        (word, table::width(description) + notes.sum::<usize>())
                    }
                }
            }
            Kind::Uda(_, Type::Text) => {
                let longest = value.lines().map(table::width).max();
                (longest_word(&value), longest.unwrap_or(0))
            }
            // The width that the format can take, whatever this date takes of it.
            Kind::Date(_, When::Formatted) | Kind::Uda(_, Type::Date) => {
                let width = date::format_width(self.date_format);
                (width, width)
            }
            _ => (all, all),
        }
    }

    fn property<'a>(&self, row: &Row<'a>, name: &str) -> &'a str {
        row.map.get(name).map_or("", String::as_str)
    }

    /// The text of the cell before it is wrapped. Empty when the Task has nothing to show.
    fn value(&self, column: &Shown, row: &Row) -> String {
        let property = |name: &str| self.property(row, name);
        let time = |name: &str| property(name).parse::<i64>().ok();
        let indicator = |name: &str| self.config.text(name).to_owned();
        match &column.kind {
            Kind::Id => row.id.map_or_else(|| "-".into(), |id| id.to_string()),
            Kind::Uuid { short } => {
                let mut uuid = row.uuid.to_string();
                uuid.truncate(if *short { 8 } else { 36 });
                uuid
            }
            Kind::Status { short } => {
                let waiting = property("status") == "pending"
                    && time("wait").is_some_and(|wait| wait > self.now);
                let status = match property("status") {
                    _ if waiting => "Waiting",
                    "completed" => "Completed",
                    "deleted" => "Deleted",
                    "recurring" => "Recurring",
                    "iterative" => "Iterative",
                    _ => "Pending",
                };
                status[..if *short { 1 } else { status.len() }].into()
            }
            Kind::Project { parent } => {
                let project = property(&column.name);
                match project.split_once('.') {
                    Some((first, _)) if *parent => first.into(),
                    _ => project.into(),
                }
            }
            Kind::Tags(listed) => {
                let mut tags: Vec<&str> = row
                    .map
                    .keys()
                    .filter_map(|key| key.strip_prefix("tag_"))
                    .collect();
                tags.sort_unstable();
                match listed {
                    _ if tags.is_empty() => String::new(),
                    Listed::List => tags.join(" "),
                    Listed::Count => format!("[{}]", tags.len()),
                    Listed::Indicator => indicator("tag.indicator"),
                }
            }
            Kind::Depends(listed) => {
                // The open Tasks that it waits for.
                let mut ids: Vec<usize> = dependencies(row.map)
                    .filter(|uuid| self.tasks.all.get(uuid).is_some_and(is_open))
                    .map(|uuid| self.tasks.id(uuid).unwrap_or(0))
                    .collect();
                ids.sort_unstable();
                match listed {
                    _ if ids.is_empty() => String::new(),
                    Listed::List => {
                        let ids: Vec<String> = ids.iter().map(usize::to_string).collect();
                        ids.join(" ")
                    }
                    Listed::Count => format!("[{}]", ids.len()),
                    Listed::Indicator => indicator("dependency.indicator"),
                }
            }
            Kind::Description(text) => {
                let mut description = property("description").to_owned();
                match text {
                    Text::Combined | Text::Alone => {}
                    Text::OneLine => {
                        for (time, note) in annotations(row.map) {
                            let date = self.date(time, self.annotation_format);
                            description = format!("{description} {date} {note}");
                        }
                    }
                    Text::Count => {
                        let notes = annotations(row.map).count();
                        if notes > 0 {
                            description = format!("{description} [{notes}]");
                        }
                    }
                }
                description
            }
            Kind::Date(name, when) => {
                time(name).map_or_else(String::new, |time| self.when(time, *when))
            }
            Kind::Active => {
                if row.map.contains_key("start") && !row.map.contains_key("end") {
                    indicator("active.indicator")
                } else {
                    String::new()
                }
            }
            Kind::Urgency { integer: true } => (row.urgency as i64).to_string(),
            Kind::Urgency { integer: false } => {
                let mut urgency = f64::from(row.urgency);
                if 0.0 < urgency && urgency < 1.0 {
                    urgency = (urgency * 100.0).round() / 100.0;
                }
                format!("{:>4}", number(urgency, 3))
            }
            Kind::Recur { indicator: mark } => match property("recur") {
                "" => String::new(),
                _ if *mark => indicator("recurrence.indicator"),
                recur => date::iso_duration(recur),
            },
            Kind::Uda(name, kind) => match (kind, property(name)) {
                (_, "") => String::new(),
                (Type::Date, _) => {
                    time(name).map_or_else(String::new, |time| self.date(time, self.date_format))
                }
                (Type::Duration, value) => date::iso_duration(value),
                (_, value) => value.into(),
            },
            Kind::UdaIndicator(name) => match property(name) {
                "" => String::new(),
                _ => {
                    let mark = indicator(&format!("uda.{name}.indicator"));
                    if mark.is_empty() { "U".into() } else { mark }
                }
            },
        }
    }

    fn date(&self, time: i64, format: &str) -> String {
        date::format(time, format, self.monday)
    }

    fn when(&self, time: i64, when: When) -> String {
        let now = self.now;
        // How long ago, or ahead with a `-`, and the other way round.
        match when {
            When::Formatted => self.date(time, self.date_format),
            When::Epoch => time.to_string(),
            When::Iso => chrono::DateTime::from_timestamp(time, 0)
                .map_or_else(String::new, |time| {
                    time.format("%Y%m%dT%H%M%SZ").to_string()
                }),
            When::Age if now > time => date::vague(now - time),
            When::Age => format!("-{}", date::vague(time - now)),
            When::Relative if now < time => date::vague(time - now),
            When::Relative => format!("-{}", date::vague(now - time)),
            When::Remaining if time > now => date::vague(time - now),
            When::Remaining => String::new(),
            When::Countdown => date::vague(time - now),
        }
    }

    /// The lines of the cell at this width.
    fn lines(&self, column: &Shown, row: &Row, width: usize) -> Vec<String> {
        let value = self.value(column, row);
        if value.is_empty() {
            return Vec::new();
        }
        match &column.kind {
            Kind::Description(Text::Combined) if width > 0 => {
                let notes: Vec<(i64, &String)> = annotations(row.map).collect();
                // A newline of its own keeps the empty lines at the end of the description.
                let end = if notes.is_empty() { "" } else { "\n" };
                let mut lines = self.table.wrap(&format!("{value}{end}"), width);
                let indent = self.config.number("indent.annotation").min(width - 1);
                for (at, (time, note)) in notes.iter().enumerate() {
                    let end = if at + 1 < notes.len() { "\n" } else { "" };
                    let note = format!("{} {note}{end}", self.date(*time, self.annotation_format));
                    let wrapped = self.table.wrap(&note, width - indent);
                    let indent = " ".repeat(indent);
                    lines.extend(wrapped.into_iter().map(|line| format!("{indent}{line}")));
                }
                lines
            }
            Kind::Project { .. }
            | Kind::Tags(Listed::List)
            | Kind::Depends(Listed::List)
            | Kind::Description(_)
            | Kind::Uda(_, Type::Text) => self.table.wrap(&value, width),
            _ => vec![value],
        }
    }
}

/// The annotations with their times, the oldest first.
fn annotations(map: &Map) -> impl Iterator<Item = (i64, &String)> {
    map.iter().filter_map(|(key, note)| {
        let time = key.strip_prefix("annotation_")?.parse().ok()?;
        Some((time, note))
    })
}
