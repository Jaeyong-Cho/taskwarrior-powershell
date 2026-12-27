//! The database, through taskchampion's `Replica`. A Task is a map of strings, as it is stored.
//! A command reads them all, changes them here, and commits its operations at once.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use taskchampion::chrono::Utc;
use taskchampion::storage::AccessMode;
use taskchampion::{Operation, Operations, Replica, SqliteStorage, Uuid};

use crate::config::Config;
use crate::error::Result;
use crate::modification::Target;

pub type Map = BTreeMap<String, String>;

pub type Database = Replica<SqliteStorage>;

pub async fn open(config: &Config, access: AccessMode) -> Result<Database> {
    open_at(&config.data_location(), access).await
}

pub async fn open_at(directory: &Path, access: AccessMode) -> Result<Database> {
    let create = access == AccessMode::ReadWrite;
    let storage = SqliteStorage::new(directory, access, create).await?;
    Ok(Replica::new(storage))
}

/// The Tasks, for a command that shows them. With `rc.gc` on, the IDs are first renumbered and the
/// Tasks whose `until` has passed are deleted, as the official program does.
pub async fn read(config: &Config) -> Result<Tasks> {
    if config.gc() {
        return collect(&mut open(config, AccessMode::ReadWrite).await?).await;
    }
    // With rc.gc=0 nothing is written: the database is opened for reading, and one that is not
    // there is not created.
    unchanged(config).await
}

/// The Tasks as they are stored.
pub async fn unchanged(config: &Config) -> Result<Tasks> {
    let directory = config.data_location();
    if !directory.join("taskchampion.sqlite3").exists() {
        return Ok(Tasks::default());
    }
    Tasks::read(&mut open_at(&directory, AccessMode::ReadOnly).await?).await
}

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

/// Whether the status is one that is not finished with.
pub fn is_open(task: &Map) -> bool {
    !matches!(
        task.get("status").map(String::as_str),
        Some("completed" | "deleted")
    )
}

/// The Tasks that a Task depends on.
pub fn dependencies(task: &Map) -> impl Iterator<Item = Uuid> {
    task.keys()
        .filter_map(|key| Uuid::parse_str(key.strip_prefix("dep_")?).ok())
}

/// How the open Tasks depend on each other.
pub struct Graph {
    /// Those that depend on an open Task.
    pub blocked: HashSet<Uuid>,
    /// An open Task, and the open Tasks that depend on it.
    pub dependents: HashMap<Uuid, Vec<Uuid>>,
}

/// The Tasks as they were read, with the changes made since.
#[derive(Default)]
pub struct Tasks {
    pub all: HashMap<Uuid, Map>,
    /// The working set: ID to Task.
    pub by_id: BTreeMap<usize, Uuid>,
    ids: HashMap<Uuid, usize>,
    operations: Operations,
}

impl Tasks {
    pub async fn read(database: &mut Database) -> Result<Tasks> {
        let all = database
            .all_task_data()
            .await?
            .into_iter()
            .map(|(uuid, data)| {
                let map = data.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                (uuid, map)
            })
            .collect();
        let by_id: BTreeMap<usize, Uuid> = database.working_set().await?.iter().collect();
        let ids = by_id.iter().map(|(&id, &uuid)| (uuid, id)).collect();
        Ok(Tasks {
            all,
            by_id,
            ids,
            operations: Operations::new(),
        })
    }

    pub fn graph(&self) -> Graph {
        let mut graph = Graph {
            blocked: HashSet::new(),
            dependents: HashMap::new(),
        };
        for (&uuid, task) in self.all.iter().filter(|(_, task)| is_open(task)) {
            for other in dependencies(task) {
                if self.all.get(&other).is_some_and(is_open) {
                    graph.blocked.insert(uuid);
                    graph.dependents.entry(other).or_default().push(uuid);
                }
            }
        }
        graph
    }

    pub fn id(&self, uuid: Uuid) -> Option<usize> {
        self.ids.get(&uuid).copied()
    }

    /// How messages name a Task: by its ID, else by the start of its UUID.
    pub fn label(&self, uuid: Uuid) -> String {
        match self.id(uuid) {
            Some(id) => id.to_string(),
            None => uuid.to_string()[..8].into(),
        }
    }

    /// The Tasks that the targets name: those with an ID first, in its order.
    pub fn resolve<'a>(&self, targets: impl IntoIterator<Item = &'a Target>) -> Vec<Uuid> {
        let mut found = Vec::new();
        for target in targets {
            match target {
                Target::Ids(from, to) => {
                    let range = *from as usize..=*to as usize;
                    found.extend(self.by_id.range(range).map(|(_, &uuid)| uuid));
                }
                Target::Uuid(prefix) => match Uuid::parse_str(prefix) {
                    Ok(uuid) => found.extend(self.all.contains_key(&uuid).then_some(uuid)),
                    Err(_) => found.extend(
                        self.all
                            .keys()
                            .filter(|uuid| uuid.to_string().starts_with(prefix.as_str())),
                    ),
                },
            }
        }
        found.sort_by_key(|uuid| (self.id(*uuid).unwrap_or(usize::MAX), *uuid));
        found.dedup();
        found
    }

    /// The only way a command changes a Task. It fills in what follows from the status, and
    /// records an operation for each property that differs. Returns whether any did.
    pub fn save(&mut self, uuid: Uuid, mut new: Map, time: i64) -> bool {
        let old = self.all.get(&uuid);
        if new.get("status").is_some_and(|status| status == "pending") {
            new.remove("end");
        } else if !is_open(&new) {
            new.entry("end".into()).or_insert_with(|| time.to_string());
        }
        if old == Some(&new) {
            return false;
        }
        new.insert("modified".into(), time.to_string());

        let mut operations = Vec::new();
        if old.is_none() {
            operations.push(Operation::Create { uuid });
        }
        let empty = Map::new();
        let old = old.unwrap_or(&empty);
        let timestamp = Utc::now();
        let mut keys: Vec<&String> = old.keys().chain(new.keys()).collect();
        keys.sort();
        keys.dedup();
        for key in keys {
            let (old_value, value) = (old.get(key), new.get(key));
            if old_value != value {
                operations.push(Operation::Update {
                    uuid,
                    property: key.clone(),
                    old_value: old_value.cloned(),
                    value: value.cloned(),
                    timestamp,
                });
            }
        }
        // One per command, so that one `undo` takes back the whole command.
        if self.operations.is_empty() && !operations.is_empty() {
            self.operations.push(Operation::UndoPoint);
        }
        self.operations.append(&mut operations);
        self.all.insert(uuid, new);
        true
    }

    /// Writes the operations. The library adds the Tasks that became pending to the working set.
    pub async fn commit(&mut self, database: &mut Database) -> Result<()> {
        let operations = std::mem::take(&mut self.operations);
        database.commit_operations(operations).await?;
        Ok(())
    }
}
