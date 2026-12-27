# taskwarrior-powershell

A `task.exe` for Windows PowerShell users, written in Rust. It is a rewrite of a part of [Taskwarrior](https://taskwarrior.org), and not an official Taskwarrior project. Tasks can be filtered, changed, exported and listed in the `next` report, under a Context or not.

## Goals

- `task` works in Windows PowerShell 5.1 and PowerShell 7 without administrator rights, WSL or MSYS2.
- It reads and writes the same `taskchampion.sqlite3` as Taskwarrior 3, through the same [TaskChampion](https://github.com/GothenburgBitFactory/taskchampion) library, so that Tasks can move to and from the official program.
- [taskfactory](https://github.com/Jaeyong-Cho/taskfactory) can use it as the `task` of a Windows computer.

## Install

You need Windows on x64. Run this command in PowerShell, not as administrator:

```powershell
irm https://raw.githubusercontent.com/Jaeyong-Cho/taskwarrior-powershell/release/install.ps1 | iex
```

[`install.ps1`](install.ps1) puts the latest release in `%LOCALAPPDATA%\Programs\taskwarrior-powershell\task.exe`, checks it against its checksum, and adds that directory to your `PATH`. To update `task`, run the command again. To remove it, delete the directory and its entry in `PATH`. Your Tasks are in `%USERPROFILE%\.task` and stay.

Or put `task-windows-x64.exe` from the [latest release](https://github.com/Jaeyong-Cho/taskwarrior-powershell/releases/latest) in a directory of `PATH` as `task.exe`. It needs nothing else. It is not signed, so Windows may warn about a copy that a browser downloaded.

## Use

```powershell
task add 'Write the report' project:work +draft due:friday
task 1 start
task 1 annotate 'Sent to Kim'
task 1 done
task '(project:work or +draft)' -WAITING export
task +draft modify priority:H
task
task +draft next limit:10
task context define work project:work
task context work
task export
task undo
```

It exits 0, or 1 when a Task was left as it was, or 2 on an error.

The commands are `add`, `modify`, `start`, `stop`, `done`, `delete`, `annotate`, `denotate`, `undo`, `export`, `next`, `context`, `_show` and `_uuids`. Before the command comes a filter. `modify`, `start`, `stop`, `done`, `delete`, `annotate` and `denotate` need one. Without a command, `next` runs, or what `default.command` says. After a command that changes Tasks come words, `+tag`, `-tag`, and `project:`, `priority:`, `due:`, `scheduled:`, `wait:`, `until:`, `entry:`, `start:`, `end:` and `depends:`. After `--` everything is text.

A date is an ISO date or time, `now`, `today`, `tomorrow`, a weekday, `eom`, `eoy`, or an offset such as `3d` or `2w`. Other forms, and attributes that are not supported, are refused before anything is written.

A command that changes 3 Tasks or more asks about each, even with `rc.confirmation=off`, as the official program does. `rc.bulk=0` turns that off, and `rc.bulk` sets another number. `delete` asks about any number unless `rc.confirmation=off`. When input is redirected, nothing is changed where a question is due.

## The next report

`task next` lists the Tasks that `report.next.filter` selects, in the order of `report.next.sort`, which by default is by urgency. Urgency is computed as Taskwarrior 3.6.0 computes it, with the `urgency.*` coefficients of the settings, and `export` has it too. `limit:10` shows that many, `limit:page` as many as the window holds, and `limit:0` all. With nothing to list, nothing is printed on the output and the exit code is 1.

A report is set up with `report.next.columns`, `labels`, `sort`, `filter`, `context` and `dateformat`. The columns are `id`, `uuid`, `status`, `project`, `tags`, `depends`, `description`, `urgency`, `recur`, `start.active`, the dates, and user defined attributes of the types `string`, `numeric`, `date` and `duration`, with most of the styles of the official program. A column, style, sort key or `report.next.` setting that is not supported is refused. Of the custom reports, only `next` can be run.

The table is laid out as the official program lays it out, with Korean characters two cells wide. Differences:

- There are no colours, and the labels are underlined with a line of dashes also on a terminal.
- `rc.` arguments are not repeated below the report. They still shorten a page as they do there.
- `julian`, `indented` and `truncated` styles are refused.

## Contexts

`context define <name> <filter>`, `context <name>`, `context none`, `context show`, `context list` and `context delete <name>` work as in the official program, and ask the same questions. They change only their own lines of the taskrc: every other byte stays, including a BOM, line endings and comments. A definition with `#` is refused, since the rest of the line would be lost.

While a Context is active, `next`, `done`, `delete`, `start`, `stop` and `denotate` select only what its filter selects too, unless an ID or a UUID is among the arguments, and `add` applies its write filter. `export`, `modify` and `annotate` do not look at it. `rc.context=` leaves it out.

## Settings

The settings are the defaults of 3.6.0, then the taskrc, then `TASKDATA`, then the `rc.` arguments. The taskrc is `TASKRC`, else `~/.taskrc`, else `~/.config/task/taskrc`. Its `include` lines are read, from the current directory or beside the file; a missing theme is passed over, since there are no colours. `context.<name>.rc.<setting>` holds while that Context is active. A value is read with the escapes that the official program writes, such as `\/`, except `data.location`, where a backslash stays, so that a Windows path can be written as it is.

Without a `~/.taskrc` of one's own, the defaults hold and nothing has to be set up. A taskrc that is named by `TASKRC` or `rc:` and is not there stops every command with `Cannot proceed without rc file.`, as the official program does when no one can answer.

## For other programs

`task export` prints the Tasks as JSON. `task _show` prints every setting that has a value as `name=value`, and `task <filter> _uuids` the UUIDs in order, one on a line. `_show` lists the settings that are used here and those of the taskrc, not the other defaults of the official program.

[taskfactory](https://github.com/Jaeyong-Cho/taskfactory) runs `_show`, `next` with `rc.` arguments that give it rows of fixed width, `+BLOCKING _uuids`, `export` of the UUIDs on a page, and a search by `_uuids`. Each gets `rc.gc=0 rc.recurrence=0 rc.hooks=0`. These calls print what 3.6.0 prints, and change neither the database nor the taskrc; reading the database may leave its `-shm` file and an empty `-wal` file beside it, as the official program does. On a computer that has no taskrc and no database yet, they list nothing and make neither.

Its tests of `src/refresh.rs` run with `task.exe` as `task` by `tests/taskfactory.sh`, on Linux in CI. One is left out, whose fixture imports a Task.

## Filters

A filter means what it means to Taskwarrior 3.6.0.

| Term | Selects |
| --- | --- |
| `3`, `1,3-5`, a UUID or its first 8 characters | Those Tasks. Several side by side select any of them. |
| `+tag`, `-tag` | With or without the tag. |
| `+PENDING`, `WAITING`, `COMPLETED`, `DELETED`, `ACTIVE`, `BLOCKED`, `BLOCKING`, `UNBLOCKED`, `TAGGED`, `ANNOTATED`, `OVERDUE`, `READY`, `SCHEDULED`, `PROJECT`, `PRIORITY` | The virtual tags, also with `-`. |
| `project:home` | Every project whose name starts with `home`, so `homework` too. `project.is:home` is that project only. |
| `status:`, `priority:`, `description:`, `tags:` | Those that start with the value. `status:` takes the whole word. |
| `limit:`, for `next` | As many Tasks. |
| `due:`, `scheduled:`, `wait:`, `until:`, `entry:`, `modified:`, `end:`, `start:` | The same day. |
| `name:` | Tasks without it. |
| `.is`, `.not`, `.has` or `.contains`, `.hasnt`, `.startswith`, `.endswith`, `.before`, `.after`, `.by`, `.any`, `.none` | As in Taskwarrior. |
| `word`, `/text/` | A description or annotation that holds it. |

Terms next to each other must all hold, as with `and`. `or` binds looser than `and`, and `xor` looser than `or`. Parentheses group, and `!` negates what is in the parentheses after it.

`has`, words and `/text/` read the text as a regular expression, unless `rc.regex=0`. `rc.search.case.sensitive=0` makes them ignore case, for ASCII letters.

A filter may be one argument or several. One argument that starts as an attribute, such as `'description.contains:a or (b)'`, is that attribute with all the rest as its value. For another attribute than `description`, such an argument is refused when it reads as a filter: put parentheses around all of it, or pass the terms apart.

Everything else is refused before the database is opened, among them:

- arithmetic such as `urgency > 5`, other attributes, and other virtual tags;
- `not`, which the official program searches for as a word, and `!` without parentheses;
- words that the official program reads as something else: a number, a date such as `today` or `mon`, an attribute, a command or the start of one, and words with `-`, `+`, `/`, `*` or `:`. Write `/e-mail/`;
- ID 0, a single ID after `and`, `or` or `xor`, and IDs apart from each other beside `or` or parentheses;
- regular expressions that C++ and Rust may read differently, such as back references, look-ahead, or a repeated or bracketed character outside ASCII;
- `endswith` with `rc.regex=0`, for which the official program also selects other Tasks;
- an unquoted value such as `due` in `description.contains:due`, which the official program takes for the attribute. `export` searches for the word. Other commands refuse it: write `description.contains:'due'`, with the quotes inside the argument.

The database is in `TASKDATA`, else `data.location` of the taskrc, else `~/.task`, where `~` is `USERPROFILE`. It uses a write-ahead log, so copy its `-wal` file too, or close the database first.

`task rc.gc=0 export` writes nothing: it does not renumber the IDs, delete the Tasks whose `until` has passed, create a database, or bring an older schema up to date.

## With the official program

The tests compare `task.exe` with Taskwarrior 3.4.2 and 3.6.0: both change and undo one database in turn, and select from one database with the same filters, hundreds of them made at random. Over 400 random Tasks both compute the same urgency, print the same `next` report byte for byte at several widths, and write the same taskrc for Contexts. 3.4.2 lays the table out in other widths, and `task.exe` follows 3.6.0. Which of two completed Tasks of equal urgency comes first is chance in the official program, and follows the ID and UUID here.

A command that writes brings the schema of a database from 3.4.2 up to 0.2, which is what TaskChampion 3.2.0 writes. 3.4.2 goes on reading and writing it.

## What PowerShell changes

PowerShell reads a command line before any program does. `tests/quoting.ps1` shows what reaches `task.exe`, and CI runs it in Windows PowerShell 5.1 and PowerShell 7.6.

| Typed | What happens | Type instead |
| --- | --- | --- |
| `-x:y` | Both split it into `-x:` and `y`. | `'-x:y'` |
| `@home` | Both take it for the variable `$home`. | `'@home'` |
| `;`, `\|`, `&`, `(`, `$`, a backtick | They are PowerShell syntax. | Quote the word. |
| `'say "hi"'` | 5.1 drops the double quotes. 7 keeps them. | In 5.1: `'say \"hi\"'`. In 7 the backslashes would stay. |
| `""` | 5.1 drops the empty argument. | |
| `'a b\'` | 5.1 turns the last backslash into a quote. | In 5.1: `'a b\\'` |

Quote a filter that has parentheses or `!`, or each word that has one:

```powershell
task '(project:home or +errand)' export
task '!(+errand)' export
task 'description.contains:say \"hi\"' export   # Windows PowerShell 5.1
task 'description.contains:say "hi"' export     # PowerShell 7
```

`--`, `+tag`, `-tag`, `1,2`, `depends:-1,2` and numbers such as `007` arrive as typed. Korean arguments arrive right in any code page, and a console shows Korean output.

When PowerShell captures or pipes output, such as `task export | ConvertFrom-Json`, it reads it in `[Console]::OutputEncoding`. `task.exe` writes UTF-8, so on a Windows whose code page is another, set this first:

```powershell
[Console]::OutputEncoding = [Text.Encoding]::UTF8
```

## Differences from the official program

- `export`, `modify`, `done` and the other commands that change Tasks need a filter, also while a Context is active.
- `add` does not apply `default.project`, `default.due`, `default.scheduled` or `uda.*.default`, and new recurring instances are not listed by `next`, since none are made.
- Commands cannot be abbreviated, and aliases are not applied.
- A dependency chain is not repaired when a Task in its middle is done or deleted.
- A backslash in text is kept. The official program reads some as escapes.
- A change to a recurring Task does not update its other instances, and no new instances are made.
- `done` leaves an iterative Task of 3.6.0 as it is.
- After a command, 3.6.0 reads `+a-b` and `+a:b` as tags. Here they are text, as in 3.4.2. In `modify`, a word such as `-a-b`, which the two versions read differently, is refused. In a filter they are tags, as in 3.6.0.
- A filter that the official program reads differently in one argument and in several, such as `!(+PENDING)`, selects what it selects in several.
- With `rc.regex=0`, a search that ends in `$` does not also match a text that is two bytes shorter than the search, as the official program does.
- A user defined attribute is exported as a string, whatever its type.
- Project summaries, "Unblocked" notices and warnings about the order of dates are not printed.
- A command reads the database and writes its changes in two steps. Of two programs that change one property of one Task at once, the last one wins.

## Development

`cargo test --locked` runs the tests, on Windows, Linux or macOS. CI runs them on Windows and Linux. `rust-toolchain.toml` names the version.

`python3 tests/report.py <task built for this computer>` compares urgency, the `next` report, what taskfactory calls and Contexts with the official `task`. `tests/taskfactory.sh <taskfactory checkout> <task> <empty directory>` runs the tests of taskfactory. `tests/run.ps1 -Exe <task.exe> -Out <empty directory>` runs `tests/cases.json` on Windows. Then `python3 tests/official.py <directory> --exe <task built for this computer>`, where the official `task` is installed, runs the same cases through it and compares exports, database rows, IDs, operations and every step of undo. CI does the first from both PowerShells and the second on Linux. `tests/make-fixture.sh` remakes the database that the official program wrote.

Median time of ten new processes on a CI runner, from a running shell, by `tests/startup.ps1`, as the lowest and highest of three runs:

| | Windows PowerShell 5.1 | PowerShell 7.6 |
| --- | --- | --- |
| Start only (a refused command) | 4 to 6 ms | 7 to 9 ms |
| `export` of one Task | 6 to 9 ms | 10 to 14 ms |
| `export` of one Task with `rc.gc=0` | 5 to 8 ms | 9 to 10 ms |
| `export` of 2,000 Tasks | 40 to 122 ms | 123 to 125 ms |
| `export` of 2,000 Tasks with `rc.gc=0` | 24 to 37 ms | 37 to 39 ms |
| `add` to 2,000 Tasks | 16 to 24 ms | 25 to 28 ms |

For one Task, starting the process is most of the time. For many, a plain `export` also renumbers the IDs, for which the library reads each Task with an ID on its own and then all Tasks, so a program that only reads should pass `rc.gc=0`. Why renumbering cost so much less in one run is not known. The PowerShell version took 517 ms for one Task.

## First version

1. `add`, `modify`, `start`, `stop`, `done`, `delete`, `annotate`, `denotate`, `undo`, `export` and the `next` list.
2. Filters by ID, UUID, tag, attribute and text, joined with `and`, `or`, `xor`, `!` and parentheses.
3. Urgency, dependencies, Contexts and `.taskrc`.
4. What taskfactory calls: `_show`, `_uuids`, `export` and the `next` report with `rc.` overrides.

Left out: sync, recurrence, hooks, custom reports other than `next`, themes and the calendar.

## Licences

`task.exe` contains TaskChampion, which is under the MIT licence, SQLite, which is in the public domain, and the libraries they use. Parts of it follow the source of Taskwarrior, which is under the MIT licence. A release carries their licence texts in `THIRD-PARTY-NOTICES.txt`, which `scripts/notices.py` writes. The crate `rrule` 0.14.0 carries no licence file, so it is named there with its licence, MIT or Apache 2.0, and its source.
