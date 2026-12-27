//! `add`, and the commands that change the Tasks that their filter selects.

use std::collections::HashSet;
use std::io::{self, BufRead, IsTerminal, Write};

use chrono::Utc;
use taskchampion::Uuid;
use taskchampion::storage::AccessMode;

use crate::Outcome;
use crate::cli::Action;
use crate::config::Config;
use crate::context;
use crate::error::{Result, fail};
use crate::filter::Filter;
use crate::modification::{Change, Dependency, Modification, Target};
use crate::store::{self, Map, Tasks, dependencies, is_open};

pub async fn add(
    config: &Config,
    modification: Modification,
    by_context: bool,
    out: &mut dyn Write,
) -> Result<Outcome> {
    let mut database = store::open(config, AccessMode::ReadWrite).await?;
    let mut tasks = Tasks::read(&mut database).await?;
    let time = Utc::now().timestamp();
    let uuid = Uuid::new_v4();
    let mut task = Map::from([
        ("description".into(), modification.text.clone()),
        ("entry".into(), time.to_string()),
        ("status".into(), "pending".into()),
    ]);
    apply(&tasks, uuid, &mut task, &modification.changes)?;
    tasks.save(uuid, task, time);
    tasks.commit(&mut database).await?;
    if config.verbose("new-uuid") {
        writeln!(out, "Created task {uuid}.")?;
    } else if config.verbose("new-id") {
        let id = database.working_set().await?.by_uuid(uuid);
        let label = id.map_or_else(|| uuid.to_string()[..8].into(), |id| id.to_string());
        writeln!(out, "Created task {label}.")?;
    }
    if by_context {
        context::announce(config);
    }
    Ok(Outcome::Done)
}

pub async fn edit(
    config: &Config,
    filter: &Filter,
    action: &Action,
    modification: &Modification,
    out: &mut dyn Write,
) -> Result<Outcome> {
    let mut database = store::open(config, AccessMode::ReadWrite).await?;
    let mut tasks = Tasks::read(&mut database).await?;
    let mut uuids = filter.select(&tasks);
    if uuids.is_empty() {
        eprintln!("No tasks specified.");
        return Ok(Outcome::Left);
    }
    uuids.sort_by_key(|&uuid| (tasks.id(uuid).unwrap_or(usize::MAX), uuid));
    let affected = config.verbose("affected");
    if uuids.len() > 1 && affected {
        writeln!(out, "This command will alter {} tasks.", uuids.len())?;
    }

    let mut outcome = Outcome::Done;
    // As the official program: `delete` asks unless `rc.confirmation` is off, and every command
    // asks about `rc.bulk` Tasks or more.
    let many = config.bulk() != 0 && uuids.len() > 1 && uuids.len() >= config.bulk();
    if many || matches!(action, Action::Delete) && config.confirmation() {
        let asked = uuids.len();
        uuids = confirm_each(&tasks, uuids, action, modification, affected, out)?;
        if uuids.len() < asked {
            outcome = Outcome::Left;
        }
        // Another program may have written while the questions waited for their answers.
        tasks = Tasks::read(&mut database).await?;
    }

    let time = Utc::now().timestamp();
    let (before, after) = verbs(action);
    let mut messages = Vec::new();
    let mut changed = 0;
    for uuid in uuids {
        let Some(old) = tasks.all.get(&uuid) else {
            continue;
        };
        let mut task = old.clone();
        let label = tasks.label(uuid);
        let removed = match act(action, &label, &mut task, modification, time)? {
            Ok(removed) => removed,
            Err(problem) => {
                messages.push(problem);
                outcome = Outcome::Left;
                continue;
            }
        };
        apply(&tasks, uuid, &mut task, &modification.changes)?;
        let pending = |task: &Map| task.get("status").is_some_and(|status| status == "pending");
        let ended = |task: &Map| task.contains_key("end");
        if matches!(action, Action::Modify)
            && pending(old)
            && pending(&task)
            && !ended(old)
            && ended(&task)
        {
            return fail(format!(
                "Could not modify task {label}. You cannot set an end date on a pending task."
            ));
        }
        if !modification.text.is_empty() && !matches!(action, Action::Modify) {
            annotate(&mut task, &modification.text, time);
        }
        let description = task.get("description").cloned().unwrap_or_default();
        if !tasks.save(uuid, task, time) {
            continue;
        }
        changed += 1;
        match removed {
            Some(note) => messages.push(format!("Found annotation '{note}' and deleted it.")),
            None if affected => messages.push(format!("{before} task {label} '{description}'.")),
            None => {}
        }
    }
    tasks.commit(&mut database).await?;

    for message in messages {
        writeln!(out, "{message}")?;
    }
    if affected {
        let plural = if changed == 1 { "task" } else { "tasks" };
        writeln!(out, "{after} {changed} {plural}.")?;
    }
    Ok(outcome)
}

/// The words of the official program: before each Task, and in the total.
fn verbs(action: &Action) -> (&'static str, &'static str) {
    match action {
        Action::Modify => ("Modifying", "Modified"),
        Action::Start => ("Starting", "Started"),
        Action::Stop => ("Stopping", "Stopped"),
        Action::Done => ("Completed", "Completed"),
        Action::Delete => ("Deleting", "Deleted"),
        Action::Annotate => ("Annotating", "Annotated"),
        Action::Denotate(_) => ("", "Denotated"),
    }
}

/// What the command does to one Task, before the words after it are applied. The inner `Err` says
/// why this Task is left as it is, and the inner `Ok` carries the annotation that was removed.
fn act(
    action: &Action,
    label: &str,
    task: &mut Map,
    modification: &Modification,
    time: i64,
) -> Result<std::result::Result<Option<String>, String>> {
    let description = task.get("description").cloned().unwrap_or_default();
    let problem = |what: &str| Ok(Err(format!("Task {label} '{description}' {what}.")));
    let status = task.get("status").cloned().unwrap_or_default();
    match action {
        Action::Modify => {
            if !modification.text.is_empty() {
                task.insert("description".into(), modification.text.clone());
            }
        }
        Action::Start => {
            if task.contains_key("start") {
                return problem("already started");
            }
            task.insert("start".into(), time.to_string());
            if !is_open(task) {
                task.insert("status".into(), "pending".into());
            }
        }
        Action::Stop => {
            if task.remove("start").is_none() {
                return problem("not started");
            }
        }
        Action::Done => {
            if !is_open(task) {
                return problem("is neither pending nor waiting");
            }
            // Completing one without creating the next would end its series.
            if status == "iterative" {
                return problem("is iterative, which done does not support yet");
            }
            task.insert("status".into(), "completed".into());
            task.remove("start");
        }
        Action::Delete => {
            if status == "deleted" {
                return problem("is not deletable");
            }
            task.insert("status".into(), "deleted".into());
        }
        Action::Annotate => {}
        Action::Denotate(pattern) => {
            let notes = || {
                task.iter()
                    .filter(|(key, _)| key.starts_with("annotation_"))
            };
            if notes().next().is_none() {
                return fail("The specified task has no annotations that can be deleted.");
            }
            let found = notes()
                .find(|(_, note)| *note == pattern)
                .or_else(|| notes().find(|(_, note)| note.contains(pattern.as_str())))
                .map(|(key, _)| key.clone());
            let Some(key) = found else {
                return Ok(Err(format!(
                    "Did not find any matching annotation to be deleted for '{pattern}'."
                )));
            };
            return Ok(Ok(task.remove(&key)));
        }
    }
    Ok(Ok(None))
}

/// Applies the tags and attributes to the Task.
fn apply(tasks: &Tasks, uuid: Uuid, task: &mut Map, changes: &[Change]) -> Result<()> {
    for change in changes {
        match change {
            Change::Tag { name, add } => {
                let key = format!("tag_{name}");
                if *add == task.contains_key(&key) {
                    continue;
                }
                if *add {
                    task.insert(key, "x".into());
                } else {
                    task.remove(&key);
                }
                join(task, "tags", "tag_");
            }
            Change::Set {
                name,
                value: Some(value),
            } => {
                task.insert((*name).into(), value.clone());
            }
            Change::Set { name, value: None } => {
                task.remove(*name);
            }
            Change::ClearDepends => {
                task.retain(|key, _| !key.starts_with("dep_"));
                join(task, "depends", "dep_");
            }
            Change::Depends(items) => {
                for item in items {
                    depend(tasks, uuid, task, item)?;
                }
                join(task, "depends", "dep_");
            }
        }
    }
    Ok(())
}

/// `tags` and `depends` repeat the `tag_` and `dep_` properties, for older readers of the database.
fn join(task: &mut Map, name: &str, prefix: &str) {
    let values: Vec<&str> = task.keys().filter_map(|k| k.strip_prefix(prefix)).collect();
    if values.is_empty() {
        task.remove(name);
    } else {
        let joined = values.join(",");
        task.insert(name.into(), joined);
    }
}

fn depend(tasks: &Tasks, uuid: Uuid, task: &mut Map, item: &Dependency) -> Result<()> {
    let written = &item.written;
    let other = match &item.target {
        // A whole UUID is taken as it is, whether there is such a Task or not.
        Some(Target::Uuid(text)) if text.len() == 36 => Uuid::parse_str(text).ok(),
        Some(target) => tasks.resolve([target]).first().copied(),
        None => None,
    };
    if item.remove {
        if other.is_none_or(|other| task.remove(&format!("dep_{other}")).is_none()) {
            return fail(format!(
                "Could not delete a dependency on task {written} - not found."
            ));
        }
        return Ok(());
    }
    let Some(other) = other else {
        return fail(format!(
            "Could not create a dependency on task {written} - not found."
        ));
    };
    if other == uuid {
        return fail("A task cannot be dependent on itself.");
    }
    let key = format!("dep_{other}");
    if task.contains_key(&key) {
        eprintln!(
            "Task {} already depends on task {written}.",
            tasks.label(uuid)
        );
        return Ok(());
    }
    task.insert(key, "x".into());
    if is_circular(tasks, uuid, task) {
        return fail("Circular dependency detected and disallowed.");
    }
    Ok(())
}

/// Whether the dependencies of `task` lead back to `uuid`.
fn is_circular(tasks: &Tasks, uuid: Uuid, task: &Map) -> bool {
    let mut seen = HashSet::new();
    let mut next: Vec<Uuid> = dependencies(task).collect();
    while let Some(current) = next.pop() {
        if current == uuid {
            return true;
        }
        if seen.insert(current)
            && let Some(other) = tasks.all.get(&current).filter(|other| is_open(other))
        {
            next.extend(dependencies(other));
        }
    }
    false
}

/// Annotations are keyed by their time, so each takes a second of its own.
fn annotate(task: &mut Map, text: &str, mut time: i64) {
    while task.contains_key(&format!("annotation_{time}")) {
        time += 1;
    }
    task.insert(format!("annotation_{time}"), text.into());
}

/// The Tasks to go on with: those whose change is confirmed, and those that will not change.
fn confirm_each(
    tasks: &Tasks,
    uuids: Vec<Uuid>,
    action: &Action,
    modification: &Modification,
    affected: bool,
    out: &mut dyn Write,
) -> Result<Vec<Uuid>> {
    let (ask_as, refused) = match action {
        Action::Modify => ("Modify", "modified"),
        Action::Start => ("Start", "started"),
        Action::Stop => ("Stop", "stopped"),
        Action::Done => ("Complete", "completed"),
        Action::Delete => ("Delete", "deleted"),
        Action::Annotate => ("Annotate", "annotated"),
        Action::Denotate(_) => ("Denotate", "denotated"),
    };
    let answers: &[&str] = if uuids.len() > 1 {
        &["yes", "no", "all", "quit"]
    } else {
        &["yes", "no"]
    };
    let time = Utc::now().timestamp();
    let mut all = false;
    let mut confirmed = Vec::new();
    for uuid in uuids {
        let Some(old) = tasks.all.get(&uuid) else {
            continue;
        };
        let label = tasks.label(uuid);
        let mut task = old.clone();
        let changes = act(action, &label, &mut task, modification, time)?.is_ok() && {
            apply(tasks, uuid, &mut task, &modification.changes)?;
            !modification.text.is_empty() && !matches!(action, Action::Modify) || task != *old
        };
        if changes && !all {
            let question = format!(
                "{ask_as} task {label} '{}'?",
                old.get("description").map_or("", String::as_str)
            );
            let answer = ask(&question, answers, out)?;
            all = answer == "all";
            if answer != "yes" && !all {
                if affected {
                    writeln!(out, "Task not {refused}.")?;
                }
                if answer == "quit" {
                    break;
                }
                continue;
            }
        }
        confirmed.push(uuid);
    }
    Ok(confirmed)
}

/// Returns one of `answers`. Nobody can answer when input is redirected, so that is `quit`.
pub fn ask(question: &str, answers: &[&'static str], out: &mut dyn Write) -> Result<&'static str> {
    let input = io::stdin();
    if !input.is_terminal() {
        eprintln!(
            "{question} Input is redirected, so nothing was changed. Pass rc.confirmation=off, and rc.bulk=0 for several Tasks, to go ahead."
        );
        return Ok("quit");
    }
    loop {
        write!(out, "{question} ({}) ", answers.join("/"))?;
        out.flush()?;
        let mut typed = String::new();
        if input.lock().read_line(&mut typed)? == 0 {
            return Ok("no");
        }
        let typed = typed.trim().to_ascii_lowercase();
        if let Some(answer) = answers
            .iter()
            .find(|answer| !typed.is_empty() && answer.starts_with(&typed))
        {
            return Ok(answer);
        }
    }
}
