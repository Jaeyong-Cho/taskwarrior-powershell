# taskwarrior-powershell

A rewrite of [Taskwarrior](https://taskwarrior.org) in PowerShell, for Windows users who have no native `task`. It is not an official Taskwarrior project. Tasks can be changed and exported. There is no report or filter yet, and no installer.

## Goals

- `task` works in Windows PowerShell 5.1 and PowerShell 7 without administrator rights, WSL or MSYS2.
- It reads and writes the same `taskchampion.sqlite3` as Taskwarrior 3, so that Tasks can move to and from the official program.
- [taskfactory](https://github.com/Jaeyong-Cho/taskfactory) can use it as the `task` of a Windows computer.

## Use

```powershell
Import-Module .\src\TaskwarriorPowerShell.psd1
task add 'Write the report' project:work +draft due:friday
task 1 start
task 1 annotate 'Sent to Kim'
task 1 done
task export
task undo
```

Another program runs `powershell -NoProfile -File src\task.ps1 <arguments>`. It exits 0, or 1 when a Task was left as it was, or 2 on an error, and writes UTF-8 when redirected.

The commands are `add`, `modify`, `start`, `stop`, `done`, `delete`, `annotate`, `denotate`, `undo` and `export`. Before the command come IDs, ID ranges, UUIDs or their first 8 characters. After it come words, `+tag`, `-tag`, and `project:`, `priority:`, `due:`, `scheduled:`, `wait:`, `until:` and `depends:`. After `--` everything is text.

A date is an ISO date or time, `now`, `today`, `tomorrow`, a weekday, `eom`, `eoy`, or an offset such as `3d` or `2w`. Other forms, and attributes that are not supported, are refused.

The database is in `TASKDATA`, else `data.location` of the taskrc, else `~/.task`. It uses a write-ahead log, so copy its `-wal` file too, or close the database first.

## Differences from the official program

- `export` has no `urgency`.
- A change of three or more Tasks is not asked about. A dependency chain is not repaired when a Task in its middle is done or deleted.
- A backslash in text is kept. The official program reads some as escapes.
- A change to a recurring Task does not update its other instances.
- Project summaries, "Unblocked" notices and warnings about the order of dates are not printed.
- A `--` on a later line of a command that continues with a backtick is not seen, since PowerShell removes it. Quote it: `'--'`.
- PowerShell splits an unquoted word such as `-x:y` in two before `task` sees it. Quote it: `'-x:y'`.

## Development

In a checkout, the module compiles `src/Sqlite.cs` when it is imported. `scripts/build.ps1`, run by Windows PowerShell 5.1, builds the library that a release carries.

Median time of ten new processes on a CI runner, by `tests/startup.ps1`:

| | Windows PowerShell 5.1 | PowerShell 7.6 |
| --- | --- | --- |
| Start only | 133 ms | 285 ms |
| `export` of one Task through `src/task.ps1` | 517 ms | 683 ms |

So a program that starts `task` often should use Windows PowerShell 5.1. The time for a large database is not measured.

`tests/run.ps1 -Out <empty directory>` runs `tests/cases.json` and more. Then `python3 tests/official.py <directory>`, where the official `task` is installed, runs the same cases through it and compares exports, database rows, IDs, operations and every step of undo. CI runs the first on Windows in both PowerShells and the second on Linux. `tests/make-fixture.sh` remakes the database that the official program wrote.

## First version

1. `add`, `modify`, `start`, `stop`, `done`, `delete`, `annotate`, `denotate`, `undo`, `export` and the `next` list.
2. Filters by ID, UUID, project, tag, status and text, joined with `and` and `or`.
3. Urgency, dependencies, Contexts and `.taskrc`.
4. What taskfactory calls: `_show`, `_uuids`, `export` and the `next` report with `rc.` overrides.

Left out: sync, recurrence, hooks, custom reports, themes and the calendar.
