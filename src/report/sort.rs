//! The order of a report: the keys of `report.next.sort`, each `name`, `+` or `-`, and `/` for a
//! blank line where the value changes.

use std::cmp::Ordering;

use taskchampion::Uuid;

use crate::config::Config;
use crate::date;
use crate::error::{Result, fail};
use crate::store::{Tasks, dependencies};

use super::column::{Row, Type};

enum Field {
    Urgency,
    Id,
    /// Compared byte by byte, as it is stored.
    Stored,
    /// Those without it go last, in either direction.
    Date,
    Depends,
    /// By the order of `uda.<name>.values`, the first of them highest.
    Listed(Vec<String>),
    /// Those without it go last, in either direction.
    Text,
    Number,
    Duration,
}

pub struct Key {
    name: String,
    field: Field,
    ascending: bool,
    breaks: bool,
}

impl Key {
    pub fn new(config: &Config, written: &str) -> Result<Key> {
        let (key, breaks) = match written.strip_suffix('/') {
            Some(key) => (key, true),
            None => (written, false),
        };
        let (name, ascending) = match key.strip_suffix('-') {
            Some(name) => (name, false),
            None => (key.strip_suffix('+').unwrap_or(key), true),
        };
        let field = match name {
            "urgency" => Field::Urgency,
            "id" => Field::Id,
            "description" | "project" | "status" | "tags" | "uuid" => Field::Stored,
            "due" | "end" | "entry" | "start" | "until" | "wait" | "modified" | "scheduled" => {
                Field::Date
            }
            "depends" => Field::Depends,
            _ => match Type::of(config, name) {
                Ok(Type::Number) => Field::Number,
                Ok(Type::Date) => Field::Date,
                Ok(Type::Duration) => Field::Duration,
                Ok(Type::Text) => match config.get(&format!("uda.{name}.values")) {
                    // The last of them is the lowest.
                    Some(values) if !values.is_empty() => {
                        Field::Listed(values.split(',').rev().map(String::from).collect())
                    }
                    _ => Field::Text,
                },
                Err(_) => return fail(format!("'{written}' is not a supported sort field.")),
            },
        };
        Ok(Key {
            name: name.into(),
            field,
            ascending,
            breaks,
        })
    }

    /// The attribute whose change puts a blank line between two Tasks.
    pub fn break_on(&self) -> Option<&str> {
        self.breaks.then_some(&self.name)
    }

    fn compare(&self, tasks: &Tasks, a: &Row, b: &Row) -> Ordering {
        let directed = |order: Ordering| {
            if self.ascending {
                order
            } else {
                order.reverse()
            }
        };
        fn text<'a>(row: &Row<'a>, name: &str) -> &'a str {
            row.map.get(name).map_or("", String::as_str)
        }
        let value = |row| text(row, &self.name);
        let (left, right) = (value(a), value(b));
        // Those with a value first, in either direction.
        let missing_last = || match (left.is_empty(), right.is_empty()) {
            (false, false) => directed(left.cmp(right)),
            (a, b) => a.cmp(&b),
        };
        match &self.field {
            Field::Urgency => directed(a.urgency.total_cmp(&b.urgency)),
            Field::Id => directed(a.id.unwrap_or(0).cmp(&b.id.unwrap_or(0))),
            Field::Stored if self.name == "uuid" => directed(a.uuid.cmp(&b.uuid)),
            Field::Stored => directed(left.cmp(right)),
            Field::Date | Field::Text => missing_last(),
            Field::Listed(values) => {
                let rank = |v: &str| {
                    values
                        .iter()
                        .position(|one| one == v)
                        .unwrap_or(values.len())
                };
                directed(rank(left).cmp(&rank(right)))
            }
            Field::Number => {
                let number = |v: &str| v.parse::<f32>().unwrap_or(0.0);
                directed(number(left).total_cmp(&number(right)))
            }
            Field::Duration => directed(date::duration(left).cmp(&date::duration(right))),
            Field::Depends => {
                let all = |row: &Row| {
                    let mut all: Vec<Uuid> = dependencies(row.map).collect();
                    all.sort_unstable();
                    all
                };
                let (a, b) = (all(a), all(b));
                if a == b {
                    return Ordering::Equal;
                }
                match (a.first(), b.first()) {
                    (Some(&a), Some(&b)) => directed(tasks.id(a).cmp(&tasks.id(b))),
                    // Those without go first when ascending.
                    (a, b) => directed(a.is_some().cmp(&b.is_some())),
                }
            }
        }
    }
}

pub fn compare(order: &[Key], tasks: &Tasks, a: &Row, b: &Row) -> Ordering {
    order
        .iter()
        .map(|key| key.compare(tasks, a, b))
        .find(|order| order.is_ne())
        .unwrap_or(Ordering::Equal)
}
