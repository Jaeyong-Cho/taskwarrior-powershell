//! `export`: the Tasks as a JSON array, one Task per line.

use std::io::Write;

use chrono::{DateTime, Utc};
use taskchampion::Uuid;
use taskchampion::storage::AccessMode;

use crate::Outcome;
use crate::config::Config;
use crate::error::Result;
use crate::filter::Filter;
use crate::modification::DATE_ATTRIBUTES;
use crate::store::{self, Database, Map, Tasks};

pub async fn export(
    config: &Config,
    filter: Option<&Filter>,
    out: &mut dyn Write,
) -> Result<Outcome> {
    let tasks = if config.gc() {
        collect(&mut store::open(config, AccessMode::ReadWrite).await?).await?
    } else {
        // With rc.gc=0 nothing is written: the database is opened for reading, and one that is
        // not there is not created.
        let directory = config.data_location();
        if directory.join("taskchampion.sqlite3").exists() {
            Tasks::read(&mut store::open_at(&directory, AccessMode::ReadOnly).await?).await?
        } else {
            Tasks::default()
        }
    };
    let mut uuids = match filter {
        Some(filter) => filter.select(&tasks),
        None => tasks.all.keys().copied().collect(),
    };
    uuids.sort_by_key(|&uuid| (tasks.id(uuid).unwrap_or(0), uuid));

    let lines: Vec<String> = uuids
        .iter()
        .map(|&uuid| line(uuid, &tasks.all[&uuid], tasks.id(uuid).unwrap_or(0)))
        .collect();
    let separator = if lines.is_empty() { "" } else { "\n" };
    write!(out, "[\n{}{separator}]\n", lines.join(",\n"))?;
    Ok(Outcome::Done)
}

/// As the official program does before it shows Tasks: close the gaps in the IDs, then delete the
/// Tasks whose `until` has passed.
async fn collect(database: &mut Database) -> Result<Tasks> {
    database.rebuild_working_set(true).await?;
    let mut tasks = Tasks::read(database).await?;
    let now = Utc::now().timestamp();
    let expired: Vec<Uuid> = tasks
        .by_id
        .values()
        .copied()
        .filter(|uuid| {
            tasks.all.get(uuid).is_some_and(|task| {
                task.get("status").is_some_and(|status| status == "pending")
                    && task
                        .get("until")
                        .and_then(|until| until.parse::<i64>().ok())
                        .is_some_and(|until| (1..now).contains(&until))
            })
        })
        .collect();
    for uuid in expired {
        let mut task = tasks.all[&uuid].clone();
        task.insert("status".into(), "deleted".into());
        tasks.save(uuid, task, now);
    }
    tasks.commit(database).await?;
    Ok(tasks)
}

fn line(uuid: Uuid, task: &Map, id: usize) -> String {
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
            let date = DATE_ATTRIBUTES
                .into_iter()
                .chain(["end", "entry", "modified", "start"])
                .any(|name| name == key);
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
