# taskwarrior-powershell

A rewrite of [Taskwarrior](https://taskwarrior.org) in PowerShell, for Windows users who have no native `task`. It is not an official Taskwarrior project. Nothing is usable yet.

## Goals

- `task` works in Windows PowerShell 5.1 and PowerShell 7 without administrator rights, WSL or MSYS2.
- It reads and writes the same `taskchampion.sqlite3` as Taskwarrior 3, so that Tasks can move to and from the official program.
- [taskfactory](https://github.com/Jaeyong-Cho/taskfactory) can use it as the `task` of a Windows computer.

## Storage prototype

`prototype/storage.ps1` adds a Task to a database that the official `task` made, through the SQLite library that is part of Windows (`winsqlite3.dll`). CI runs it on Windows in both PowerShells. Then the official `task` 3.4.2 on Linux reads, modifies and undoes what it wrote.

Median time of ten new processes on a CI runner, by `prototype/startup.ps1`:

| | Windows PowerShell 5.1 | PowerShell 7.6 |
| --- | --- | --- |
| Start only | 110 ms | 256 ms |
| Start and compile the SQLite calls | 256 ms | 718 ms |
| Start, load them compiled and read three Tasks | 123 ms | 307 ms |

So the SQLite calls are to ship compiled, and a program that starts `task` often should use Windows PowerShell 5.1. The time for a large database is not measured.

The database uses a write-ahead log. Copy its `-wal` file too, or close the database first.

## First version

1. `add`, `modify`, `start`, `stop`, `done`, `delete`, `annotate`, `denotate`, `undo`, `export` and the `next` list.
2. Filters by ID, UUID, project, tag, status and text, joined with `and` and `or`.
3. Urgency, dependencies, Contexts and `.taskrc`.
4. What taskfactory calls: `_show`, `_uuids`, `export` and the `next` report with `rc.` overrides.

Left out: sync, recurrence, hooks, custom reports, themes and the calendar.

Each command is tested by running the same input through the official `task` and comparing the exports.
