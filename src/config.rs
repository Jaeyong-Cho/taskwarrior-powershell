//! The settings of the taskrc, of `TASKRC` and `TASKDATA`, and of the `rc.` arguments.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io;
use std::path::PathBuf;

use crate::error::{Result, fail};

pub struct Config(BTreeMap<String, String>);

impl Config {
    /// `overrides` are the `rc.name=value` arguments. `rc` among them names another taskrc.
    pub fn read(overrides: &BTreeMap<String, String>) -> Result<Config> {
        let path = overrides
            .get("rc")
            .cloned()
            .or_else(|| env::var("TASKRC").ok().filter(|path| !path.is_empty()))
            .unwrap_or_else(|| "~/.taskrc".into());
        let mut settings = BTreeMap::new();
        let path = expand_home(&path);
        match fs::read(&path) {
            Ok(bytes) => {
                let text = String::from_utf8_lossy(&bytes);
                for line in text.trim_start_matches('\u{feff}').lines() {
                    let line = line.split('#').next().unwrap_or_default();
                    if let Some((name, value)) = line.split_once('=') {
                        settings.insert(name.trim().into(), value.trim().into());
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return fail(format!("{}: {error}", path.display())),
        }
        if let Ok(data) = env::var("TASKDATA")
            && !data.is_empty()
        {
            settings.insert("data.location".into(), data);
        }
        settings.extend(overrides.clone());
        Ok(Config(settings))
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }

    fn flag(&self, name: &str, default: bool) -> bool {
        self.get(name).map_or(default, is_on)
    }

    /// Whether to ask before a `delete` or an `undo`.
    pub fn confirmation(&self) -> bool {
        self.flag("confirmation", true)
    }

    /// How many Tasks a command changes before it asks about each, whatever `confirmation`
    /// says. 0 is any number.
    pub fn bulk(&self) -> usize {
        self.get("bulk")
            .and_then(|value| value.parse().ok())
            .unwrap_or(3)
    }

    /// Whether a search reads its text as a regular expression.
    pub fn regex(&self) -> bool {
        self.flag("regex", true)
    }

    pub fn case_sensitive(&self) -> bool {
        self.flag("search.case.sensitive", true)
    }

    /// The name of the active Context, when it narrows what a command is given.
    pub fn context(&self) -> Option<&str> {
        let name = self.get("context").filter(|name| !name.is_empty())?;
        let defined = |key: String| self.get(&key).is_some_and(|value| !value.is_empty());
        (defined(format!("context.{name}.read")) || defined(format!("context.{name}")))
            .then_some(name)
    }

    /// The names of the aliases and reports that the settings add.
    pub fn command_names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().filter_map(|key| {
            key.strip_prefix("alias.")
                .or_else(|| key.strip_prefix("report.")?.strip_suffix(".columns"))
        })
    }

    /// Whether `export` may renumber the IDs and delete the Tasks whose `until` has passed.
    pub fn gc(&self) -> bool {
        self.flag("gc", true)
    }

    /// Whether `rc.verbose` asks for this kind of message.
    pub fn verbose(&self, token: &str) -> bool {
        match self.get("verbose") {
            Some(value) if !value.is_empty() && !is_on(value) => {
                value.split(',').any(|one| one == token)
            }
            _ => matches!(token, "affected" | "new-id"),
        }
    }

    pub fn data_location(&self) -> PathBuf {
        expand_home(
            self.get("data.location")
                .filter(|path| !path.is_empty())
                .unwrap_or("~/.task"),
        )
    }

    /// The names of the user defined attributes.
    pub fn udas(&self) -> impl Iterator<Item = &str> {
        self.0.keys().filter_map(|key| {
            let name = key.strip_prefix("uda.")?.strip_suffix(".type")?;
            (!name.is_empty() && !name.contains('.')).then_some(name)
        })
    }
}

fn is_on(value: &str) -> bool {
    ["1", "y", "yes", "on", "true"]
        .iter()
        .any(|on| value.eq_ignore_ascii_case(on))
}

/// `~` at the start is the home directory: `USERPROFILE` on Windows, `HOME` elsewhere.
fn expand_home(path: &str) -> PathBuf {
    let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    if let Some(rest) = path.strip_prefix('~')
        && (rest.is_empty() || rest.starts_with(['/', '\\']))
        && let Some(home) = env::var_os(home)
    {
        let mut expanded = home;
        expanded.push(rest);
        return expanded.into();
    }
    path.into()
}
