# taskwarrior-powershell

A rewrite of [Taskwarrior](https://taskwarrior.org) in PowerShell, for Windows users who have no native `task`. It is not an official Taskwarrior project. Nothing is usable yet.

## Goals

- `task` works in Windows PowerShell 5.1 and PowerShell 7 without administrator rights, WSL or MSYS2.
- It reads and writes the same `taskchampion.sqlite3` as Taskwarrior 3, so that Tasks can move to and from the official program.
- [taskfactory](https://github.com/Jaeyong-Cho/taskfactory) can use it as the `task` of a Windows computer.

## Storage prototype

`prototype/storage.ps1` adds a Task to an existing database by calling the SQLite library directly. On Linux with PowerShell 7.4.2, Taskwarrior 3.4.2 then listed, modified and undid that Task. It has not run on Windows, where the library would be the system's `winsqlite3.dll`.

The database uses a write-ahead log. Copy its `-wal` file too, or close the database first.

## First version, proposed

1. `add`, `modify`, `start`, `stop`, `done`, `delete`, `annotate`, `denotate`, `undo`, `export` and the `next` list.
2. Filters by ID, UUID, project, tag, status and text, joined with `and` and `or`.
3. Urgency, dependencies, Contexts and `.taskrc`.
4. What taskfactory calls: `_show`, `_uuids`, `export` and the `next` report with `rc.` overrides.

Left out: sync, recurrence, hooks, custom reports, themes and the calendar.

Each command is tested by running the same input through the official `task` and comparing the exports.
