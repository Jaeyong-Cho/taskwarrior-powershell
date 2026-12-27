//! The settings: the defaults, the taskrc, `TASKRC` and `TASKDATA`, and the `rc.` arguments.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::path::{Path, PathBuf};

use crate::error::{Result, fail};
use crate::taskrc::{self, expand_home};

/// The defaults of Taskwarrior 3.6.0 for the settings that are used here.
const DEFAULTS: &str = "\
data.location=~/.task
gc=1
hooks=1
recurrence=1
detection=1
defaultwidth=80
defaultheight=24
avoidlastcolumn=0
hyphenate=1
reserved.lines=1
verbose=affected,blank,context,edit,header,footnote,label,new-id,news,project,special,sync,override,recur
confirmation=1
indent.annotation=2
indent.report=0
row.padding=0
column.padding=1
bulk=3
search.case.sensitive=1
active.indicator=*
tag.indicator=+
dependency.indicator=D
recurrence.indicator=R
regex=1
json.array=1
dateformat=Y-M-D
dateformat.report=
dateformat.annotation=
weekstart=sunday
color=1
fontunderline=1
obfuscate=0
print.empty.columns=0
default.command=next
urgency.user.tag.next.coefficient=15.0
urgency.due.coefficient=12.0
urgency.blocking.coefficient=8.0
urgency.active.coefficient=4.0
urgency.scheduled.coefficient=5.0
urgency.age.coefficient=2.0
urgency.annotations.coefficient=1.0
urgency.tags.coefficient=1.0
urgency.project.coefficient=1.0
urgency.blocked.coefficient=-5.0
urgency.waiting.coefficient=-3.0
urgency.inherit=0
urgency.age.max=365
urgency.uda.priority.H.coefficient=6.0
urgency.uda.priority.M.coefficient=3.9
urgency.uda.priority.L.coefficient=1.8
uda.priority.type=string
uda.priority.label=Priority
uda.priority.values=H,M,L,
report.next.description=Most urgent tasks
report.next.labels=ID,Active,Age,Deps,P,Project,Tag,Recur,S,Due,Until,Description,Urg
report.next.columns=id,start.age,entry.age,depends,priority,project,tags,recur,scheduled.countdown,due.relative,until.remaining,description,urgency
report.next.filter=+PENDING -WAITING limit:page
report.next.sort=urgency-
report.next.context=1
";

pub struct Config {
    /// What the taskrc, the environment and the arguments set.
    set: BTreeMap<String, String>,
    defaults: BTreeMap<&'static str, &'static str>,
    /// The taskrc that is read, and that `context` writes.
    path: PathBuf,
    /// How many `rc.` arguments there were.
    overridden: usize,
}

impl Config {
    /// `overrides` are the `rc.name=value` arguments. `rc` among them names another taskrc.
    pub fn read(overrides: &BTreeMap<String, String>) -> Result<Config> {
        let named = overrides
            .get("rc")
            .cloned()
            .or_else(|| env::var("TASKRC").ok().filter(|path| !path.is_empty()));
        let mut path = expand_home(named.as_deref().unwrap_or("~/.taskrc"));
        if named.is_none() && !path.exists() {
            let directory = env::var("XDG_CONFIG_HOME").unwrap_or_else(|_| "~/.config".into());
            let other = expand_home(&directory).join("task").join("taskrc");
            if other.exists() {
                path = other;
            }
        }
        let mut set = BTreeMap::new();
        // Without a taskrc of one's own the defaults hold. A file that was asked for must be
        // there.
        if !taskrc::load(&path, &mut set, 1)? && named.is_some() {
            return fail("Cannot proceed without rc file.");
        }
        if let Ok(data) = env::var("TASKDATA")
            && !data.is_empty()
        {
            set.insert("data.location".into(), data);
        }
        set.extend(overrides.clone());
        let defaults = DEFAULTS
            .lines()
            .filter_map(|line| line.split_once('='))
            .collect();
        Ok(Config {
            set,
            defaults,
            path,
            overridden: overrides.len(),
        })
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        // The active Context may set other values.
        let by_context = self
            .set
            .get("context")
            .filter(|context| !context.is_empty() && !name.starts_with("context"))
            .and_then(|context| self.set.get(&format!("context.{context}.rc.{name}")));
        by_context
            .or_else(|| self.set.get(name))
            .map(String::as_str)
            .or_else(|| self.defaults.get(name).copied())
    }

    pub fn text(&self, name: &str) -> &str {
        self.get(name).unwrap_or_default()
    }

    pub fn flag(&self, name: &str) -> bool {
        is_on(self.text(name))
    }

    /// A whole number. What is not one counts as 0.
    pub fn number(&self, name: &str) -> usize {
        self.text(name).parse().unwrap_or(0)
    }

    /// The official program reports each `rc.` argument below a report, which leaves less of a
    /// page for the report itself.
    pub fn overridden(&self) -> usize {
        self.overridden
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Every name that has a value, in order.
    pub fn names(&self) -> BTreeSet<&str> {
        let set = self.set.keys().map(String::as_str);
        set.chain(self.defaults.keys().copied()).collect()
    }

    /// Whether to ask before a `delete`, an `undo` or a change of the taskrc.
    pub fn confirmation(&self) -> bool {
        self.flag("confirmation")
    }

    /// How many Tasks a command changes before it asks about each, whatever `confirmation`
    /// says. 0 is any number.
    pub fn bulk(&self) -> usize {
        self.text("bulk").parse().unwrap_or(3)
    }

    /// Whether a search reads its text as a regular expression.
    pub fn regex(&self) -> bool {
        self.flag("regex")
    }

    pub fn case_sensitive(&self) -> bool {
        self.flag("search.case.sensitive")
    }

    /// What the active Context does to `read`, which filters, or `write`, which `add` applies.
    pub fn context_filter(&self, kind: &str) -> Option<&str> {
        let name = self.get("context").filter(|name| !name.is_empty())?;
        let filter = self
            .get(&format!("context.{name}.{kind}"))
            // A Context of an old taskrc has one definition, which only filters.
            .or_else(|| {
                (kind == "read")
                    .then(|| self.get(&format!("context.{name}")))
                    .flatten()
            });
        filter.filter(|filter| !filter.is_empty())
    }

    /// The names of the aliases and reports that the settings add.
    pub fn command_names(&self) -> impl Iterator<Item = &str> {
        self.set.keys().filter_map(|key| {
            key.strip_prefix("alias.")
                .or_else(|| key.strip_prefix("report.")?.strip_suffix(".columns"))
        })
    }

    /// Whether reading may renumber the IDs and delete the Tasks whose `until` has passed.
    pub fn gc(&self) -> bool {
        self.flag("gc")
    }

    /// Whether `rc.verbose` asks for this kind of message.
    pub fn verbose(&self, token: &str) -> bool {
        let value = self.text("verbose");
        if is_on(value) {
            return true;
        }
        let listed: Vec<&str> = if ["0", "n", "no", "off", "false"].contains(&value) {
            vec!["blank", "label", "new-id", "edit"]
        } else {
            value.split(',').collect()
        };
        // As the official program, which shows footnotes with any of these.
        let footnotes = ["affected", "new-id", "new-uuid", "project", "override"];
        listed.contains(&token)
            || token == "footnote" && listed.iter().any(|one| footnotes.contains(one))
    }

    pub fn data_location(&self) -> PathBuf {
        let path = self.get("data.location").filter(|path| !path.is_empty());
        expand_home(path.unwrap_or("~/.task"))
    }

    /// The names of the user defined attributes, `priority` among them.
    pub fn udas(&self) -> impl Iterator<Item = &str> {
        self.names().into_iter().filter_map(|key| {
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
