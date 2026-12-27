//! The urgency of a Task, as the official program computes it: in single precision, with the
//! `urgency.*` coefficients added in the order it adds them.

use std::collections::HashMap;

use taskchampion::Uuid;

use crate::config::Config;
use crate::error::{Result, fail};
use crate::filter::eval::Task;
use crate::filter::{VIRTUAL, Virtual};
use crate::modification;
use crate::store::{Graph, Map, Tasks};

/// The attributes of a Task that have a coefficient of their own, in the order of the sum.
const TERMS: [&str; 10] = [
    "project",
    "active",
    "scheduled",
    "waiting",
    "blocked",
    "annotations",
    "tags",
    "due",
    "blocking",
    "age",
];

/// What an `urgency.user.` or `urgency.uda.` coefficient is added for.
enum Rule {
    Project(String),
    Tag(String),
    Virtual(Virtual),
    Keyword(String),
    Has(String),
    Value(String, String),
}

pub struct Urgency<'a> {
    tasks: &'a Tasks,
    graph: Graph,
    now: i64,
    terms: [f32; 10],
    rules: Vec<(Rule, f32)>,
    age_max: f32,
    inherit: bool,
    known: HashMap<Uuid, f32>,
}

impl<'a> Urgency<'a> {
    pub fn new(config: &Config, tasks: &'a Tasks, now: i64) -> Result<Urgency<'a>> {
        let number = |name: &str| -> Result<f32> {
            let value = config.text(name);
            if value.is_empty() {
                return Ok(0.0);
            }
            match value.parse::<f64>() {
                Ok(number) => Ok(number as f32),
                Err(_) => fail(format!("{name}: '{value}' is not a number.")),
            }
        };
        let mut terms = [0.0; 10];
        for (term, name) in terms.iter_mut().zip(TERMS) {
            *term = number(&format!("urgency.{name}.coefficient"))?;
        }
        let mut rules = Vec::new();
        for name in config.names() {
            if let Some(rule) = rule(name)? {
                rules.push((rule, number(name)?));
            }
        }
        Ok(Urgency {
            tasks,
            graph: tasks.graph(),
            now,
            terms,
            rules,
            age_max: number("urgency.age.max")?,
            inherit: config.flag("urgency.inherit"),
            known: HashMap::new(),
        })
    }

    pub fn of(&mut self, uuid: Uuid) -> f32 {
        if let Some(&value) = self.known.get(&uuid) {
            return value;
        }
        let Some(map) = self.tasks.all.get(&uuid) else {
            return 0.0;
        };
        let mut value = self.own(uuid, map);
        // Set before the dependents are looked at, so that a circle of dependencies ends.
        self.known.insert(uuid, value);
        if self.inherit
            && let Some(dependents) = self.graph.dependents.get(&uuid).cloned()
        {
            let highest = dependents
                .into_iter()
                .map(|other| self.of(other))
                .fold(f32::MIN, f32::max);
            let own = value;
            value = own.max(highest);
            // So that a Task sorts above the Tasks that wait for it.
            if own <= value {
                value = (f64::from(value) + 0.01) as f32;
            }
            self.known.insert(uuid, value);
        }
        value
    }

    fn own(&self, uuid: Uuid, map: &Map) -> f32 {
        let task = Task {
            uuid,
            map,
            id: self.tasks.id(uuid),
            now: self.now,
            graph: &self.graph,
        };
        let count = |prefix: &str| map.keys().filter(|key| key.starts_with(prefix)).count();
        let yes = |is: bool| if is { 1.0 } else { 0.0 };
        let scales: [f32; 10] = [
            yes(map.contains_key("project")),
            yes(map.contains_key("start")),
            yes(task.time("scheduled").is_some_and(|time| time < self.now)),
            yes(task.is_waiting()),
            yes(task.is(Virtual::Blocked)),
            match count("annotation_") {
                0 => 0.0,
                1 => 0.8,
                2 => 0.9,
                _ => 1.0,
            },
            match count("tag_") {
                0 => 0.0,
                1 => 0.8,
                2 => 0.9,
                _ => 1.0,
            },
            task.time("due").map_or(0.0, |due| self.due(due)),
            yes(task.is(Virtual::Blocking)),
            self.age(task.time("entry")),
        ];
        let mut value = 0.0_f32;
        for (scale, coefficient) in scales.into_iter().zip(self.terms) {
            if coefficient.abs() > 0.000001 {
                value = (f64::from(value) + f64::from(scale * coefficient)) as f32;
            }
        }
        let property = |name: &str| map.get(name).map_or("", String::as_str);
        for (rule, coefficient) in &self.rules {
            let applies = match rule {
                Rule::Project(project) => property("project")
                    .strip_prefix(project.as_str())
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('.')),
                Rule::Tag(tag) => map.contains_key(&format!("tag_{tag}")),
                Rule::Virtual(tag) => task.is(*tag),
                Rule::Keyword(keyword) => property("description").contains(keyword.as_str()),
                Rule::Has(name) => map.contains_key(name),
                Rule::Value(name, expected) => property(name) == expected,
            };
            if applies && coefficient.abs() > 0.000001 {
                value += coefficient;
            }
        }
        value
    }

    /// From 0.2 two weeks ahead of the due date, rising to 1 a week after it.
    fn due(&self, due: i64) -> f32 {
        let overdue = ((self.now - due) as f64 / 86400.0) as f32;
        if overdue >= 7.0 {
            1.0
        } else if overdue >= -14.0 {
            ((f64::from(overdue) + 14.0) * 0.8 / 21.0 + 0.2) as f32
        } else {
            0.2
        }
    }

    /// The age in whole days, as a part of `urgency.age.max`.
    fn age(&self, entry: Option<i64>) -> f32 {
        let Some(entry) = entry else {
            return 1.0;
        };
        let days = (self.now - entry) / 86400;
        if self.age_max == 0.0 || days as f32 > self.age_max {
            1.0
        } else {
            (days as f64 / f64::from(self.age_max)) as f32
        }
    }
}

/// The rule that the name of a setting stands for.
fn rule(name: &str) -> Result<Option<Rule>> {
    let part = |prefix: &str| {
        let rest = name.strip_prefix(prefix)?;
        Some(rest.split_once(".coefficient")?.0.to_owned())
    };
    if let Some(project) = part("urgency.user.project.") {
        return Ok(Some(Rule::Project(project)));
    }
    if let Some(keyword) = part("urgency.user.keyword.") {
        return Ok(Some(Rule::Keyword(keyword)));
    }
    if let Some(tag) = part("urgency.user.tag.") {
        if let Some(&(_, known)) = VIRTUAL.iter().find(|(known, _)| *known == tag) {
            return Ok(Some(Rule::Virtual(known)));
        }
        if modification::is_virtual(&tag) {
            return fail(format!("{name}: the virtual tag '{tag}' is not supported."));
        }
        return Ok(Some(Rule::Tag(tag)));
    }
    let Some(uda) = part("urgency.uda.") else {
        return Ok(None);
    };
    let (attribute, value) = match uda.split_once('.') {
        Some((attribute, value)) => (attribute, Some(value)),
        None => (uda.as_str(), None),
    };
    // Not for an attribute that is built in, which `priority` is not.
    if attribute != "priority" && modification::is_attribute(attribute) {
        return Ok(None);
    }
    Ok(Some(match value {
        Some(value) => Rule::Value(attribute.into(), value.into()),
        None => Rule::Has(attribute.into()),
    }))
}

/// A number as C++ writes it to a stream: `precision` significant digits, without trailing zeros.
pub fn number(value: f64, precision: usize) -> String {
    let scientific = format!("{value:.*e}", precision - 1);
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i64 = exponent.parse().unwrap_or(0);
    let trim = |text: &str| {
        if text.contains('.') {
            text.trim_end_matches('0').trim_end_matches('.').to_owned()
        } else {
            text.to_owned()
        }
    };
    if exponent < -4 || exponent >= precision as i64 {
        let sign = if exponent < 0 { '-' } else { '+' };
        format!("{}e{sign}{:02}", trim(mantissa), exponent.abs())
    } else {
        let decimals = (precision as i64 - 1 - exponent).max(0) as usize;
        trim(&format!("{value:.decimals$}"))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn numbers_are_written_as_cpp_writes_them() {
        for (value, precision, written) in [
            (0.0, 6, "0"),
            (14.7, 6, "14.7"),
            (15.800001, 6, "15.8"),
            (-5.0, 6, "-5"),
            (0.00273973, 6, "0.00273973"),
            (1234567.0, 6, "1.23457e+06"),
            (12.34, 3, "12.3"),
            (99.96, 3, "100"),
            (1000.0, 3, "1e+03"),
        ] {
            assert_eq!(super::number(value, precision), written, "{value}");
        }
    }
}
