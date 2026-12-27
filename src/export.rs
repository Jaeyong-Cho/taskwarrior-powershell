//! What other programs read: `export`, the Tasks as a JSON array, one Task per line, and `_show`
//! and `_uuids`.

use std::io::Write;

use chrono::{DateTime, Utc};
use taskchampion::Uuid;

use crate::Outcome;
use crate::config::Config;
use crate::error::Result;
use crate::filter::Filter;
use crate::modification::DATE_ATTRIBUTES;
use crate::store::{self, Map};
use crate::urgency::{Urgency, number};

pub async fn export(
    config: &Config,
    filter: Option<&Filter>,
    out: &mut dyn Write,
) -> Result<Outcome> {
    let tasks = store::read(config).await?;
    let mut urgency = Urgency::new(config, &tasks, Utc::now().timestamp())?;
    let mut uuids = match filter {
        Some(filter) => filter.select(&tasks),
        None => tasks.all.keys().copied().collect(),
    };
    uuids.sort_by_key(|&uuid| (tasks.id(uuid).unwrap_or(0), uuid));

    let lines: Vec<String> = uuids
        .iter()
        .map(|&uuid| {
            let id = tasks.id(uuid).unwrap_or(0);
            line(uuid, &tasks.all[&uuid], id, urgency.of(uuid))
        })
        .collect();
    let separator = if lines.is_empty() { "" } else { "\n" };
    write!(out, "[\n{}{separator}]\n", lines.join(",\n"))?;
    Ok(Outcome::Done)
}

/// Every setting that has a value, `name=value` on a line.
pub fn show(config: &Config, out: &mut dyn Write) -> Result<Outcome> {
    for name in config.names().into_iter().filter(|&name| name != "rc") {
        writeln!(out, "{name}={}", config.text(name))?;
    }
    Ok(Outcome::Done)
}

/// The UUIDs in order, one on a line. An empty line when there are none.
pub async fn uuids(
    config: &Config,
    filter: Option<&Filter>,
    out: &mut dyn Write,
) -> Result<Outcome> {
    let tasks = store::read(config).await?;
    let mut uuids = match filter {
        Some(filter) => filter.select(&tasks),
        None => tasks.all.keys().copied().collect(),
    };
    uuids.sort_unstable();
    let uuids: Vec<String> = uuids.iter().map(Uuid::to_string).collect();
    writeln!(out, "{}", uuids.join("\n"))?;
    Ok(Outcome::Done)
}

fn line(uuid: Uuid, task: &Map, id: usize, urgency: f32) -> String {
    let mut task = task.clone();
    task.insert("uuid".into(), uuid.to_string());
    let mut fields = vec![format!("\"id\":{id}")];
    let mut annotations = Vec::new();
    let mut tags = Vec::new();
    let mut depends = Vec::new();
    for (key, value) in &task {
        if let Some(entry) = key.strip_prefix("annotation_") {
            annotations.push(format!(
                "{{\"entry\":\"{}\",\"description\":{}}}",
                iso(entry),
                json(value)
            ));
        } else if let Some(tag) = key.strip_prefix("tag_") {
            tags.push(json(tag));
        } else if let Some(other) = key.strip_prefix("dep_") {
            depends.push(json(other));
        } else if key != "tags" && key != "depends" && !value.is_empty() {
            let date = DATE_ATTRIBUTES.contains(&key.as_str()) || key == "modified";
            let value = if date {
                json(&iso(value))
            } else if ["imask", "iter_count"].contains(&key.as_str())
                && value.bytes().all(|c| c.is_ascii_digit())
            {
                value.clone()
            } else {
                json(value)
            };
            fields.push(format!("{}:{value}", json(key)));
        }
    }
    for (name, values) in [
        ("annotations", annotations),
        ("tags", tags),
        ("depends", depends),
    ] {
        if !values.is_empty() {
            fields.push(format!("\"{name}\":[{}]", values.join(",")));
        }
    }
    fields.push(format!("\"urgency\":{}", number(f64::from(urgency), 6)));
    format!("{{{}}}", fields.join(","))
}

fn json(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

/// Seconds since 1970 as `20270105T000000Z`. Anything else is shown as it is.
fn iso(epoch: &str) -> String {
    epoch
        .parse()
        .ok()
        .and_then(|seconds| DateTime::from_timestamp(seconds, 0))
        .map_or_else(|| epoch.into(), |t| t.format("%Y%m%dT%H%M%SZ").to_string())
}
