//! Which Tasks a filter selects.

use std::collections::HashSet;

use chrono::{DateTime, Local};
use taskchampion::Uuid;

use crate::modification::Target;
use crate::store::{Map, Tasks, dependencies, is_open};

use super::{DateTest, Expr, Field, Filter, Order, Test, Virtual, unquote};

/// One Task, and what is known of all of them.
struct Task<'a> {
    uuid: Uuid,
    map: &'a Map,
    id: Option<usize>,
    now: i64,
    blocked: &'a HashSet<Uuid>,
    blocking: &'a HashSet<Uuid>,
}

impl Filter {
    /// The Tasks that the filter selects, in no order.
    pub fn select(&self, tasks: &Tasks) -> Vec<Uuid> {
        // A Task is blocked while it and one it depends on are both open.
        let (mut blocked, mut blocking) = (HashSet::new(), HashSet::new());
        for (&uuid, map) in tasks.all.iter().filter(|(_, map)| is_open(map)) {
            for other in dependencies(map) {
                if tasks.all.get(&other).is_some_and(is_open) {
                    blocked.insert(uuid);
                    blocking.insert(other);
                }
            }
        }
        tasks
            .all
            .iter()
            .filter(|&(&uuid, _)| !self.working_set_only || tasks.id(uuid).is_some())
            .filter(|&(&uuid, map)| {
                let task = Task {
                    uuid,
                    map,
                    id: tasks.id(uuid),
                    now: self.now,
                    blocked: &blocked,
                    blocking: &blocking,
                };
                task.matches(&self.expr)
            })
            .map(|(&uuid, _)| uuid)
            .collect()
    }
}

impl Task<'_> {
    fn matches(&self, expr: &Expr) -> bool {
        match expr {
            Expr::And(a, b) => self.matches(a) && self.matches(b),
            Expr::Or(a, b) => self.matches(a) || self.matches(b),
            Expr::Xor(a, b) => self.matches(a) != self.matches(b),
            Expr::Not(a) => !self.matches(a),
            Expr::Tasks(targets) => targets.iter().any(|target| match target {
                Target::Ids(from, to) => self
                    .id
                    .is_some_and(|id| (*from as usize..=*to as usize).contains(&id)),
                Target::Uuid(prefix) => self.uuid.to_string().starts_with(prefix.as_str()),
            }),
            Expr::Tag(name) => self.map.contains_key(&format!("tag_{name}")),
            Expr::Virtual(tag) => self.is(*tag),
            Expr::Text(field, test) => self.text(*field, test),
            Expr::Date(name, test) => self.date(name, test),
        }
    }

    fn time(&self, name: &str) -> Option<i64> {
        self.map.get(name)?.parse().ok().filter(|&time| time != 0)
    }

    fn stored_status(&self) -> &str {
        self.map.get("status").map_or("pending", String::as_str)
    }

    fn is_waiting(&self) -> bool {
        ["pending", "iterative"].contains(&self.stored_status())
            && self.time("wait").is_some_and(|wait| wait > self.now)
    }

    /// Pending, or waiting, which is not stored.
    fn status(&self) -> &str {
        match self.stored_status() {
            "pending" if self.is_waiting() => "waiting",
            status => status,
        }
    }

    fn is(&self, tag: Virtual) -> bool {
        let has = |name: &str| self.map.contains_key(name);
        let any = |prefix: &str| self.map.keys().any(|key| key.starts_with(prefix));
        let pending =
            || ["pending", "iterative"].contains(&self.stored_status()) && !self.is_waiting();
        match tag {
            Virtual::Pending => pending(),
            Virtual::Waiting => self.is_waiting(),
            Virtual::Completed => self.stored_status() == "completed",
            Virtual::Deleted => self.stored_status() == "deleted",
            Virtual::Active => has("start"),
            Virtual::Blocked => self.blocked.contains(&self.uuid),
            Virtual::Blocking => self.blocking.contains(&self.uuid),
            Virtual::Unblocked => !self.blocked.contains(&self.uuid),
            Virtual::Tagged => any("tag_"),
            Virtual::Annotated => any("annotation_"),
            Virtual::Overdue => {
                !["completed", "deleted", "recurring"].contains(&self.stored_status())
                    && self.time("due").is_some_and(|due| due < self.now)
            }
            Virtual::Ready => {
                pending()
                    && !self.blocked.contains(&self.uuid)
                    && self.time("scheduled").is_none_or(|time| time < self.now)
            }
            Virtual::Scheduled => has("scheduled"),
            Virtual::Project => has("project"),
            Virtual::Priority => has("priority"),
        }
    }

    fn text(&self, field: Field, test: &Test) -> bool {
        let property = |name: &str| self.map.get(name).map_or("", String::as_str);
        let tags;
        let value = match field {
            Field::Project => property("project"),
            Field::Priority => property("priority"),
            Field::Description => property("description"),
            Field::Status => self.status(),
            Field::Tags => {
                let names: Vec<&str> = self
                    .map
                    .keys()
                    .filter_map(|key| key.strip_prefix("tag_"))
                    .collect();
                tags = names.join(",");
                &tags
            }
        };
        let value = unquote(value);
        // A status is compared without regard to case.
        let same = |other: &str| {
            if field == Field::Status {
                value.eq_ignore_ascii_case(other)
            } else {
                value == other
            }
        };
        match test {
            Test::Is(other) => same(other),
            Test::Starts(other) if field == Field::Status => same(other),
            Test::Starts(other) if other.is_empty() => value.is_empty(),
            Test::Starts(other) => value.starts_with(other.as_str()),
            Test::Match(pattern) => {
                pattern.is_in(value)
                    || field == Field::Description
                        && self.map.iter().any(|(key, note)| {
                            key.starts_with("annotation_") && pattern.is_in(note)
                        })
            }
            Test::Order(order, other) => {
                let (value, other) = if field == Field::Priority {
                    let rank = |p: &str| ["", "L", "M", "H"].iter().position(|&r| r == p);
                    let rank = |p: &str| rank(p).unwrap_or(4).to_string();
                    (rank(value), rank(other))
                } else if value.is_empty() {
                    return false;
                } else {
                    (value.to_owned(), other.clone())
                };
                match order {
                    Order::Before => value < other,
                    Order::After => value > other,
                    Order::By => value <= other,
                }
            }
        }
    }

    fn date(&self, name: &str, test: &DateTest) -> bool {
        let value = self.time(name);
        match test {
            DateTest::Is(time) => value == *time,
            DateTest::Day(time) => {
                let day = |time: i64| {
                    DateTime::from_timestamp(time, 0).map(|t| t.with_timezone(&Local).date_naive())
                };
                value.and_then(day) == time.and_then(day)
            }
            DateTest::Order(order, time) => value.is_some_and(|value| match order {
                Order::Before => value < *time,
                Order::After => value > *time,
                Order::By => value <= *time,
            }),
        }
    }
}
