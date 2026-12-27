# taskwarrior-powershell

A `task.exe` for Windows PowerShell users, written in Rust. It is a rewrite of a part of [Taskwarrior](https://taskwarrior.org), and not an official Taskwarrior project. Tasks can be changed and exported. There is no report or filter yet, and no installer.

## Goals

- `task` works in Windows PowerShell 5.1 and PowerShell 7 without administrator rights, WSL or MSYS2.
- It reads and writes the same `taskchampion.sqlite3` as Taskwarrior 3, through the same [TaskChampion](https://github.com/GothenburgBitFactory/taskchampion) library, so that Tasks can move to and from the official program.
- [taskfactory](https://github.com/Jaeyong-Cho/taskfactory) can use it as the `task` of a Windows computer.

## Use

Put `task-windows-x64.exe` from a release in a directory of `PATH` as `task.exe`. It needs nothing else.

```powershell
task add 'Write the report' project:work +draft due:friday
task 1 start
task 1 annotate 'Sent to Kim'
task 1 done
task export
task undo
```

It exits 0, or 1 when a Task was left as it was, or 2 on an error.

The commands are `add`, `modify`, `start`, `stop`, `done`, `delete`, `annotate`, `denotate`, `undo` and `export`. Before the command come IDs, ID ranges, UUIDs or their first 8 characters. After it come words, `+tag`, `-tag`, and `project:`, `priority:`, `due:`, `scheduled:`, `wait:`, `until:` and `depends:`. After `--` everything is text.

A date is an ISO date or time, `now`, `today`, `tomorrow`, a weekday, `eom`, `eoy`, or an offset such as `3d` or `2w`. Other forms, and attributes that are not supported, are refused before anything is written.

The database is in `TASKDATA`, else `data.location` of the taskrc, else `~/.task`, where `~` is `USERPROFILE`. It uses a write-ahead log, so copy its `-wal` file too, or close the database first.

`task rc.gc=0 export` writes nothing: it does not renumber the IDs, delete the Tasks whose `until` has passed, create a database, or bring an older schema up to date.

## With the official program

The tests compare `task.exe` with Taskwarrior 3.4.2 and 3.6.0, and have both change and undo one database in turn.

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

`--`, `+tag`, `-tag`, `1,2`, `depends:-1,2` and numbers such as `007` arrive as typed. Korean arguments arrive right in any code page, and a console shows Korean output.

When PowerShell captures or pipes output, such as `task export | ConvertFrom-Json`, it reads it in `[Console]::OutputEncoding`. `task.exe` writes UTF-8, so on a Windows whose code page is another, set this first:

```powershell
[Console]::OutputEncoding = [Text.Encoding]::UTF8
```

## Differences from the official program

- `export` has no `urgency`.
- A change of three or more Tasks is not asked about. A dependency chain is not repaired when a Task in its middle is done or deleted.
- A backslash in text is kept. The official program reads some as escapes.
- A change to a recurring Task does not update its other instances, and no new instances are made.
- `done` leaves an iterative Task of 3.6.0 as it is.
- 3.6.0 reads `+a-b` and `+a:b` as tags. Here they are text, as in 3.4.2.
- The `include` lines of a taskrc are not read.
- A user defined attribute is exported as a string, whatever its type.
- Project summaries, "Unblocked" notices and warnings about the order of dates are not printed.
- A command reads the database and writes its changes in two steps. Of two programs that change one property of one Task at once, the last one wins.

## Development

`cargo test --locked` runs the tests on Windows, Linux and macOS. `rust-toolchain.toml` names the version.

`tests/run.ps1 -Exe <task.exe> -Out <empty directory>` runs `tests/cases.json` on Windows. Then `python3 tests/official.py <directory> --exe <task built for this computer>`, where the official `task` is installed, runs the same cases through it and compares exports, database rows, IDs, operations and every step of undo. CI does the first from both PowerShells and the second on Linux. `tests/make-fixture.sh` remakes the database that the official program wrote.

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
2. Filters by ID, UUID, project, tag, status and text, joined with `and` and `or`.
3. Urgency, dependencies, Contexts and `.taskrc`.
4. What taskfactory calls: `_show`, `_uuids`, `export` and the `next` report with `rc.` overrides.

Left out: sync, recurrence, hooks, custom reports, themes and the calendar.

## Licences

`task.exe` contains TaskChampion, which is under the MIT licence, SQLite, which is in the public domain, and the libraries they use. A release carries their licence texts in `THIRD-PARTY-NOTICES.txt`, which `scripts/notices.py` writes. The crate `rrule` 0.14.0 carries no licence file, so it is named there with its licence, MIT or Apache 2.0, and its source.
