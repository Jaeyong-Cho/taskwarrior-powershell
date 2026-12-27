//! `undo`: takes back the operations of the last command.

use std::io::Write;

use taskchampion::Operation;
use taskchampion::storage::AccessMode;

use crate::Outcome;
use crate::config::Config;
use crate::edit::ask;
use crate::error::{Result, fail};
use crate::store;

pub async fn undo(config: &Config, out: &mut dyn Write) -> Result<Outcome> {
    let mut database = store::open(config, AccessMode::ReadWrite).await?;
    let operations = database.get_undo_operations().await?;
    let changes: Vec<String> = operations.iter().filter_map(describe).collect();
    if changes.is_empty() {
        writeln!(out, "No operations to undo.")?;
    } else {
        writeln!(
            out,
            "The following {} operations would be reverted:",
            changes.len()
        )?;
        for change in &changes {
            writeln!(out, "{change}")?;
        }
        let question = "The undo command is not reversible.  Are you sure you want to revert to the previous state?";
        if config.confirmation() && ask(question, &["yes", "no"], out)? != "yes" {
            return Ok(Outcome::Left);
        }
        if !database.commit_reversed_operations(operations).await? {
            return fail("Could not undo: other operations have occurred.");
        }
    }
    Ok(Outcome::Done)
}

fn describe(operation: &Operation) -> Option<String> {
    Some(match operation {
        Operation::UndoPoint => return None,
        Operation::Create { uuid } => format!("{uuid} Create task"),
        Operation::Delete { uuid, .. } => format!("{uuid} Delete (purge) task"),
        Operation::Update {
            uuid,
            property,
            old_value,
            value,
            ..
        } => {
            let what = match (old_value, value) {
                (None, value) => format!(
                    "Add property '{property}' with value '{}'",
                    value.as_deref().unwrap_or_default()
                ),
                (Some(old), None) => format!("Delete property '{property}' (was '{old}')"),
                (Some(old), Some(new)) => {
                    format!("Update property '{property}' from '{old}' to '{new}'")
                }
            };
            format!("{uuid} {what}")
        }
    })
}
