//! What the program does, run as another program runs it: arguments in, output and exit code out,
//! and the database left behind.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use rusqlite::Connection;
use serde_json::Value;
use tempfile::TempDir;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/taskchampion.sqlite3"
);

/// A directory of its own with an empty taskrc, and `data` as the database directory.
struct Home(TempDir);

impl Home {
    fn new() -> Home {
        let home = Home(TempDir::new().unwrap());
        fs::write(home.path("taskrc"), "").unwrap();
        home
    }

    fn with_fixture() -> Home {
        let home = Home::new();
        fs::create_dir(home.path("data")).unwrap();
        fs::copy(FIXTURE, home.database()).unwrap();
        home
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn database(&self) -> PathBuf {
        self.path("data").join("taskchampion.sqlite3")
    }

    /// `task` that sees no settings but the ones of this directory.
    fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_task"));
        command
            .args(arguments)
            .env("TASKDATA", self.path("data"))
            .env("TASKRC", self.path("taskrc"))
            .env("HOME", self.0.path())
            .env("USERPROFILE", self.0.path())
            .stdin(Stdio::null());
        command
    }

    fn run(&self, arguments: &[&str]) -> Said {
        Said::from(self.command(arguments).output().unwrap())
    }

    /// Runs a command that must succeed.
    fn ok(&self, arguments: &[&str]) -> String {
        let said = self.run(arguments);
        assert_eq!(said.code, 0, "{arguments:?}: {}", said.error);
        said.out
    }

    fn export(&self, arguments: &[&str]) -> Vec<Value> {
        serde_json::from_str(&self.ok(&[arguments, &["export"]].concat())).unwrap()
    }

    /// The Tasks of `export`, by description.
    fn tasks(&self) -> BTreeMap<String, Value> {
        self.export(&[])
            .into_iter()
            .map(|task| (task["description"].as_str().unwrap().into(), task))
            .collect()
    }

    fn rows(&self, sql: &str) -> Vec<String> {
        let database = Connection::open(self.database()).unwrap();
        let mut statement = database.prepare(sql).unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    /// Everything that is stored, and the version of the schema.
    fn contents(&self) -> Vec<String> {
        [
            "select uuid || data from tasks order by uuid",
            "select id || ' ' || uuid from working_set order by id",
            "select data from operations order by id",
            "select major || '.' || minor from version",
            "select coalesce(sql, name) from sqlite_master order by name",
        ]
        .into_iter()
        .flat_map(|sql| self.rows(sql))
        .collect()
    }
}

struct Said {
    code: i32,
    out: String,
    error: String,
}

impl From<Output> for Said {
    fn from(output: Output) -> Said {
        Said {
            code: output.status.code().unwrap(),
            out: String::from_utf8(output.stdout).unwrap(),
            error: String::from_utf8(output.stderr).unwrap(),
        }
    }
}

#[test]
fn adds_and_exports_utf8_one_task_per_line() {
    let home = Home::new();
    let long = "긴 말 ".repeat(100);
    assert_eq!(
        home.ok(&["add", &long, "project:홈", "+집"]),
        "Created task 1.\n"
    );
    let out = home.ok(&["export"]);
    assert_eq!(out.lines().count(), 3, "{out}");
    assert!(out.contains("\"project\":\"홈\""), "{out}");
    let task = &home.export(&[])[0];
    assert_eq!(task["description"], long.trim());
    assert_eq!(task["tags"][0], "집");
    assert_eq!(task["status"], "pending");
}

#[test]
fn an_unsupported_form_is_refused_before_anything_is_written() {
    let home = Home::new();
    let refused: &[&[&str]] = &[
        &["add", "x", "due:later"],
        &["add", "x", "due:2027-1-5"],
        &["add", "x", "due:3D"],
        &["add", "x", "due:now+3d"],
        &["add", "x", "due:1799074800"],
        &["add", "x", "recur:daily"],
        &["add", "x", "status:completed"],
        &["add", "x", "entry:"],
        &["add", "x", "description:y"],
        &["add", "x", "limit:1"],
        &["add", "x", "due.before:today"],
        &["add", "x", "/a/b/"],
        &["1", "modify", "/a/b/"],
        &["done"],
        &["urgency > 5", "done"],
        &["not +x", "delete"],
        &["0", "delete"],
        &["description.contains:due", "done"],
        &["", "delete"],
        &["+DUE", "export"],
        &["1", "modify", "-a-b"],
        &["1", "modify", "-a:b"],
        &["+x", "modify", "deadbeef"],
        &["1"],
        &["undo", "now"],
        &["1", "modify", "uuid:x"],
    ];
    for arguments in refused {
        let said = home.run(arguments);
        assert_eq!(said.code, 2, "{arguments:?}: {}", said.out);
        assert!(
            said.out.is_empty() && !said.error.is_empty(),
            "{arguments:?}"
        );
    }
    assert!(
        !home.path("data").exists(),
        "a refused command made a database"
    );

    home.ok(&["add", "kept"]);
    let before = home.contents();
    for arguments in refused
        .iter()
        .chain([&["1", "modify", "depends:9"][..]].iter())
    {
        assert_eq!(home.run(arguments).code, 2, "{arguments:?}");
    }
    assert_eq!(home.contents(), before);
}

#[test]
fn one_undo_takes_back_one_command() {
    let home = Home::new();
    home.ok(&["add", "a"]);
    home.ok(&["add", "b"]);
    // Not by `export`, which would take the IDs from completed Tasks.
    let stored = || home.rows("select uuid || data from tasks order by uuid");
    let added = stored();
    home.ok(&["1,2", "done"]);
    assert_eq!(home.tasks()["a"]["status"], "completed");
    home.ok(&["rc.confirmation=off", "undo"]);
    assert_eq!(home.tasks()["a"]["status"], "pending");
    assert_eq!(stored().len(), added.len());
    home.ok(&["rc.confirmation=off", "undo"]);
    assert_eq!(home.tasks().keys().collect::<Vec<_>>(), ["a"]);
}

#[test]
fn a_task_left_as_it_was_exits_with_1() {
    let home = Home::new();
    home.ok(&["add", "a"]);
    let said = home.run(&["1", "stop"]);
    assert_eq!(said.code, 1);
    assert_eq!(said.out, "Task 1 'a' not started.\nStopped 0 tasks.\n");
    let said = home.run(&["9", "done"]);
    assert_eq!(
        (said.code, said.error.as_str()),
        (1, "No tasks specified.\n")
    );
}

#[test]
fn redirected_input_answers_no() {
    let home = Home::new();
    home.ok(&["add", "a"]);
    for arguments in [&["1", "delete"][..], &["undo"]] {
        let said = home.run(arguments);
        assert_eq!(said.code, 1, "{arguments:?}");
        assert!(said.error.contains("Input is redirected"), "{}", said.error);
        assert_eq!(home.tasks()["a"]["status"], "pending");
    }
    home.ok(&["rc.confirmation=0", "1", "delete"]);
    assert_eq!(home.tasks()["a"]["status"], "deleted");
}

/// The descriptions of the Tasks that the arguments select.
fn selected(home: &Home, filter: &[&str]) -> Vec<String> {
    let mut found: Vec<String> = home
        .export(filter)
        .iter()
        .map(|task| task["description"].as_str().unwrap().into())
        .collect();
    found.sort();
    found
}

#[test]
fn a_filter_means_the_same_in_one_argument_or_several() {
    let home = Home::new();
    home.ok(&["add", "a", "project:home", "+errand"]);
    home.ok(&["add", "b", "project:homework"]);
    home.ok(&["add", "c", "project:work", "+errand"]);
    for filter in [
        &["(project:home or +errand)"][..],
        &["(project:home", "or", "+errand)"],
        &["(", "project:home", "or", "+errand", ")"],
    ] {
        assert_eq!(selected(&home, filter), ["a", "b", "c"], "{filter:?}");
    }
    assert_eq!(selected(&home, &["project:home", "+errand"]), ["a"]);
    assert_eq!(selected(&home, &["1", "or", "project.is:work"]), ["a", "c"]);
    assert_eq!(selected(&home, &["!(+errand)"]), ["b"]);
}

#[test]
fn one_argument_that_starts_as_the_description_is_all_text() {
    let home = Home::new();
    let text = "say \"hi\" (or) +not 한글 a.c";
    home.ok(&["add", "--", text]);
    home.ok(&["add", "say hi, abc"]);
    let term = format!("description.contains:{}", "SAY \"HI\" (OR) +NOT 한글 a.c");
    let found = selected(&home, &["rc.regex=0", "rc.search.case.sensitive=0", &term]);
    assert_eq!(found, [text]);
    assert_eq!(selected(&home, &["description.contains:a.c"]).len(), 2);
}

#[test]
fn blocking_and_blocked_count_open_tasks_only() {
    let home = Home::new();
    home.ok(&["add", "blocker"]);
    home.ok(&["add", "blocked", "depends:1"]);
    assert_eq!(selected(&home, &["+BLOCKING"]), ["blocker"]);
    assert_eq!(selected(&home, &["+BLOCKED"]), ["blocked"]);
    home.ok(&["+BLOCKING", "done"]);
    assert!(selected(&home, &["+BLOCKING"]).is_empty());
    assert_eq!(selected(&home, &["status:completed"]), ["blocker"]);
}

#[test]
fn several_tasks_are_asked_about_as_the_official_program_asks() {
    let home = Home::new();
    for name in ["a", "b", "c"] {
        home.ok(&["add", name, "+x"]);
    }
    // Three or more are asked about, whatever rc.confirmation says.
    let before = home.contents();
    let said = home.run(&["rc.confirmation=off", "+x", "modify", "+y"]);
    assert_eq!(said.code, 1);
    assert!(said.error.contains("rc.bulk=0"), "{}", said.error);
    assert_eq!(home.contents(), before);
    home.ok(&["rc.bulk=0", "+x", "modify", "+y"]);
    // Two are not, and a delete of them is, unless confirmation is off.
    home.ok(&["1,2", "modify", "+z"]);
    assert_eq!(home.run(&["1,2", "delete"]).code, 1);
    home.ok(&["rc.confirmation=off", "1,2", "delete"]);
}

/// The descriptions that `next` lists, in its order.
fn next(home: &Home, arguments: &[&str]) -> Vec<String> {
    let only = [
        "rc.verbose=nothing",
        "rc.report.next.columns=description",
        "rc.report.next.labels=D",
        "limit:0",
        "next",
    ];
    let said = home.run(&[arguments, &only[..]].concat());
    assert!(said.code < 2, "{arguments:?}: {}", said.error);
    said.out.lines().map(|line| line.trim().into()).collect()
}

#[test]
fn next_lists_the_most_urgent_first_with_the_coefficients_of_the_settings() {
    let home = Home::new();
    home.ok(&["add", "plain"]);
    home.ok(&["add", "high", "priority:H"]);
    home.ok(&["add", "blocked", "priority:H", "depends:1"]);
    home.ok(&["add", "한글", "+next"]);
    assert_eq!(next(&home, &[]), ["한글", "plain", "high", "blocked"]);
    assert_eq!(home.tasks()["plain"]["urgency"], 8);
    assert_eq!(home.tasks()["high"]["urgency"], 6);

    let liked = "rc.urgency.user.keyword.pla.coefficient=20";
    assert_eq!(next(&home, &[liked])[0], "plain");
    assert_eq!(
        next(&home, &["rc.report.next.sort=description+"]),
        ["blocked", "high", "plain", "한글"]
    );
}

#[test]
fn next_is_the_default_command_and_lists_nothing_with_exit_1() {
    let home = Home::new();
    let said = home.run(&[]);
    assert_eq!((said.code, said.out.as_str()), (1, ""));
    assert_eq!(said.error, "No matches.\n");

    home.ok(&["add", "한글 작업", "project:홈"]);
    let out = home.ok(&[
        "rc.report.next.columns=id,project,description",
        "rc.report.next.labels=ID,P,D",
    ]);
    assert_eq!(
        out,
        "\nID P  D\n-- -- ---------\n 1 홈 한글 작업\n\n1 task\n"
    );
}

#[test]
fn an_unsupported_report_is_refused() {
    let home = Home::new();
    home.ok(&["add", "a"]);
    for setting in [
        "rc.report.next.columns=imask",
        "rc.report.next.columns=description.truncated",
        "rc.report.next.sort=recur+",
        "rc.report.next.dateformat.x=1",
        "rc.obfuscate=1",
        "rc.urgency.user.tag.DUE.coefficient=1",
    ] {
        let said = home.run(&[setting, "rc.report.next.labels=A", "next"]);
        assert_eq!((said.code, said.out.as_str()), (2, ""), "{setting}");
    }
}

#[test]
fn an_active_context_narrows_next_and_the_commands_and_fills_in_add() {
    let home = Home::new();
    home.ok(&["add", "outside"]);
    home.ok(&["rc.confirmation=off", "context", "define", "w", "project:w"]);
    home.ok(&["context", "w"]);
    home.ok(&["add", "inside"]);
    assert_eq!(home.tasks()["inside"]["project"], "w");
    assert_eq!(next(&home, &[]), ["inside"]);
    assert_eq!(next(&home, &["1"]), ["outside"]);
    assert_eq!(home.export(&[]).len(), 2);

    home.ok(&["project.none:", "modify", "+y"]);
    let said = home.run(&["+y", "done"]);
    assert_eq!(said.code, 1, "{}", said.out);
    home.ok(&["1", "done"]);
    home.ok(&["rc.context=", "description:inside", "done"]);
}

#[test]
fn context_changes_only_its_own_lines_of_the_taskrc() {
    let home = Home::new();
    let kept = "\u{feff}# 설정\r\ninclude more\r\nreport.next.sort=id+ # by hand\r\ncontext=old # mine\r\n";
    fs::write(home.path("taskrc"), kept).unwrap();
    fs::write(home.path("more"), "context.old=+a or +b\n").unwrap();
    let taskrc = || fs::read_to_string(home.path("taskrc")).unwrap();

    let said = home.run(&["context", "define", "new", "+x"]);
    assert_eq!(said.code, 2, "{}", said.out);
    assert_eq!(taskrc(), kept);

    home.ok(&[
        "rc.confirmation=off",
        "context",
        "define",
        "new",
        "+x",
        "project:a/b",
    ]);
    let added = "context.new.read=+x project:a\\/b\r\ncontext.new.write=+x project:a\\/b\r\n";
    assert_eq!(taskrc(), format!("{kept}{added}"));
    home.ok(&["context", "new"]);
    assert_eq!(
        taskrc(),
        format!("{}{added}", kept.replace("old #", "new  #"))
    );
    assert!(
        home.ok(&["context", "show"])
            .contains("read filter: '+x project:a/b'")
    );
    assert!(home.ok(&["context", "list"]).contains("+a or +b"));
    home.ok(&["rc.confirmation=off", "context", "delete", "new"]);
    assert_eq!(taskrc(), kept.replace("context=old # mine\r\n", ""));
}

#[test]
fn a_path_in_the_taskrc_keeps_its_backslashes() {
    let home = Home::new();
    fs::write(home.path("taskrc"), "data.location=C:\\temp\\users\n").unwrap();
    let mut show = home.command(&["_show"]);
    let said = Said::from(show.env_remove("TASKDATA").output().unwrap());
    assert!(
        said.out.contains("data.location=C:\\temp\\users\n"),
        "{}",
        said.out
    );
}

#[test]
fn a_taskrc_that_is_asked_for_must_be_there() {
    let home = Home::new();
    fs::remove_file(home.path("taskrc")).unwrap();
    let said = home.run(&["export"]);
    assert_eq!(said.code, 2);
    assert_eq!(said.error, "Cannot proceed without rc file.\n");

    let mut own = home.command(&["export"]);
    own.env_remove("TASKRC").env_remove("XDG_CONFIG_HOME");
    let said = Said::from(own.output().unwrap());
    assert_eq!(
        (said.code, said.out.as_str()),
        (0, "[\n]\n"),
        "{}",
        said.error
    );
}

#[test]
fn rc_verbose_chooses_the_messages() {
    let home = Home::new();
    assert_eq!(home.ok(&["rc.verbose=nothing", "add", "a"]), "");
    let said = home.ok(&["rc.verbose=new-uuid", "add", "b"]);
    assert_eq!(
        said,
        format!(
            "Created task {}.\n",
            home.tasks()["b"]["uuid"].as_str().unwrap()
        )
    );
}

#[test]
fn the_database_is_where_the_settings_say() {
    let home = Home::new();
    let database = |directory: &str| home.path(directory).join("taskchampion.sqlite3");
    let add = |command: &mut Command| assert!(command.output().unwrap().status.success());

    let location = format!(
        "# comment\ndata.location={}  # another\n",
        home.path("from-taskrc").display()
    );
    fs::write(home.path("other-taskrc"), location).unwrap();
    let other = format!("rc:{}", home.path("other-taskrc").display());
    add(home.command(&[&other, "add", "x"]).env_remove("TASKDATA"));
    assert!(database("from-taskrc").exists());

    let argument = format!("rc.data.location={}", home.path("from-argument").display());
    add(&mut home.command(&[&argument, "add", "x"]));
    assert!(database("from-argument").exists());

    add(home.command(&["add", "x"]).env_remove("TASKDATA"));
    assert!(database(".task").exists(), "~/.task");
    add(&mut home.command(&["rc.data.location=~/tilde", "add", "x"]));
    assert!(database("tilde").exists());
}

#[test]
fn a_user_defined_attribute_is_refused_by_name() {
    let home = Home::new();
    fs::write(home.path("taskrc"), "uda.estimate.type=numeric\n").unwrap();
    let said = home.run(&["add", "x", "est:3"]);
    assert_eq!(said.code, 2);
    assert!(said.error.contains("'estimate'"), "{}", said.error);
}

#[test]
fn a_database_of_a_newer_major_version_is_refused() {
    let home = Home::new();
    home.ok(&["add", "x"]);
    Connection::open(home.database())
        .unwrap()
        .execute("update version set major = 1", [])
        .unwrap();
    let before = home.contents();
    for arguments in [&["export"][..], &["add", "y"]] {
        assert_eq!(home.run(arguments).code, 2, "{arguments:?}");
    }
    assert_eq!(home.contents(), before);
}

#[test]
fn export_renumbers_and_expires() {
    let home = Home::new();
    home.ok(&["add", "expired", "until:2020-01-01"]);
    home.ok(&["add", "first"]);
    home.ok(&["add", "second"]);
    home.ok(&["2", "done"]);
    let tasks = home.tasks();
    assert_eq!(tasks["expired"]["status"], "deleted");
    // The ID of the completed Task is given to the next one.
    assert_eq!(tasks["second"]["id"], 2);
}

#[test]
fn export_with_gc_off_writes_nothing() {
    let home = Home::new();
    home.ok(&["add", "expired", "until:2020-01-01"]);
    home.ok(&["add", "first"]);
    home.ok(&["add", "second"]);
    home.ok(&["2", "done"]);
    let before = (fs::read(home.database()).unwrap(), home.contents());
    let tasks: BTreeMap<_, _> = home
        .export(&["rc.gc=0"])
        .into_iter()
        .map(|task| (task["description"].as_str().unwrap().to_owned(), task))
        .collect();
    assert_eq!(tasks["expired"]["status"], "pending");
    assert_eq!(tasks["second"]["id"], 3);
    assert_eq!(
        (fs::read(home.database()).unwrap(), home.contents()),
        before
    );
    home.export(&["rc.gc=off", "1"]);
    assert_eq!(fs::read(home.database()).unwrap(), before.0);
}

/// The fixture has the schema that the official task 3.4.2 writes.
#[test]
fn export_with_gc_off_keeps_an_older_schema() {
    let home = Home::with_fixture();
    let before = home.contents();
    assert!(before.contains(&"0.1".to_owned()), "{before:?}");
    let bytes = fs::read(home.database()).unwrap();
    assert_eq!(home.export(&["rc.gc=0"]).len(), 5);
    assert_eq!(home.contents(), before);
    assert_eq!(fs::read(home.database()).unwrap(), bytes);

    home.ok(&["export"]);
    assert_eq!(
        home.rows("select major || '.' || minor from version"),
        ["0.2"]
    );
}

#[test]
fn export_with_gc_off_creates_no_database() {
    let home = Home::new();
    assert_eq!(home.ok(&["rc.gc=0", "export"]), "[\n]\n");
    assert!(!home.path("data").exists());
    // With gc on, as the official program.
    assert_eq!(home.ok(&["export"]), "[\n]\n");
    assert!(home.database().exists());
}

#[test]
fn programs_that_add_at_once_all_get_their_task() {
    let home = Home::new();
    home.ok(&["add", "first"]);
    let children: Vec<_> = (0..8)
        .map(|i| {
            home.command(&["add", &format!("task {i}")])
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    for child in children {
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let mut ids: Vec<u64> = home
        .export(&[])
        .iter()
        .map(|task| task["id"].as_u64().unwrap())
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, (1..=9).collect::<Vec<_>>());
}

#[test]
fn a_reader_that_stops_reading_is_not_an_error() {
    let home = Home::new();
    for _ in 0..30 {
        home.ok(&["add", &"x".repeat(4000)]);
    }
    let mut child = home
        .command(&["export"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let said = Said::from(child.wait_with_output().unwrap());
    assert_eq!((said.code, said.error.as_str()), (0, ""));
}

#[cfg(unix)]
#[test]
fn an_argument_that_is_not_unicode_is_refused() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let home = Home::new();
    let output = home
        .command(&["add"])
        .arg(OsStr::from_bytes(b"\xff"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(!home.database().exists());
}

#[test]
fn show_and_uuids_print_what_a_program_reads() {
    let home = Home::new();
    fs::write(home.path("taskrc"), "context=w\ncontext.w.read=+x\n").unwrap();
    assert_eq!(home.ok(&["rc.gc=0", "_uuids"]), "\n");
    home.ok(&["add", "a", "+x"]);
    home.ok(&["add", "b"]);

    let shown = home.ok(&["rc.context=", "_show"]);
    let shown: Vec<&str> = shown.lines().collect();
    for line in ["context=", "context.w.read=+x", "report.next.context=1"] {
        assert!(shown.contains(&line), "{line}: {shown:?}");
    }
    let mut uuids: Vec<String> = home
        .export(&[])
        .iter()
        .map(|task| task["uuid"].as_str().unwrap().into())
        .collect();
    uuids.sort();
    // A Context does not narrow it.
    assert_eq!(home.ok(&["_uuids"]), format!("{}\n", uuids.join("\n")));
    assert_eq!(home.ok(&["+x", "_uuids"]).lines().count(), 1);
}

/// Every file under the directory, and what it holds.
fn files(directory: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(self::files(&path));
        } else {
            files.insert(path.clone(), fs::read(path).unwrap());
        }
    }
    files
}

/// The calls of taskfactory, which passes these so that a read writes nothing.
#[test]
fn the_calls_of_taskfactory_change_no_file() {
    let home = Home::new();
    home.ok(&["add", "expired", "until:2020-01-01"]);
    home.ok(&["add", "finished"]);
    home.ok(&["add", "한글", "project:홈", "+집", "depends:2"]);
    home.ok(&["2", "done"]);
    let calls: [&[&str]; 6] = [
        &["_show"],
        &[
            "rc.report.next.columns=uuid",
            "rc.report.next.labels=U",
            "limit:0",
            "next",
        ],
        &["rc.report.next.filter=status:completed", "limit:0", "next"],
        &["+BLOCKING", "_uuids"],
        &["rc.regex=0", "description.contains:한", "_uuids"],
        &["export"],
    ];
    let before = files(home.0.path());
    for call in calls {
        let read = ["rc.gc=0", "rc.recurrence=0", "rc.hooks=0"];
        home.ok(&[&read[..], call].concat());
        let mut after = files(home.0.path());
        // What SQLite makes to read a write-ahead log, as under the official program. The log
        // holds nothing.
        after.retain(|path, bytes| {
            let name = path.to_string_lossy();
            !(name.ends_with("-shm") || name.ends_with("-wal") && bytes.is_empty())
        });
        assert!(after == before, "{call:?}");
    }
}

/// What a Windows user has who has only installed an app that reads Tasks.
#[test]
fn without_a_taskrc_or_a_database_the_reads_are_empty_and_make_neither() {
    let home = Home::new();
    fs::remove_file(home.path("taskrc")).unwrap();
    let run = |arguments: &[&str]| {
        let mut command = home.command(&[&["rc.gc=0"], arguments].concat());
        command.env_remove("TASKRC").env_remove("XDG_CONFIG_HOME");
        Said::from(command.output().unwrap())
    };
    assert_eq!(run(&["_show"]).code, 0);
    assert_eq!(run(&["_uuids"]).out, "\n");
    let listed = run(&["rc.verbose=nothing", "next"]);
    assert_eq!(
        (listed.code, listed.out.as_str(), listed.error.as_str()),
        (1, "", "")
    );
    assert!(files(home.0.path()).is_empty());
}
