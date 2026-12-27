"""Checks task.exe against the official task, which must be installed.

    python3 tests/official.py <directory that run.ps1 wrote> [--exe <task built here>]
    python3 tests/official.py <empty directory> --exe <task built here>

With an empty directory, the cases run here first. With --exe, the two programs also take turns
on one database. Each case of cases.json is also run through the official task on a database of its own. Exit codes,
exports, rows, IDs and operations must agree. Then the official task changes the database of task.exe,
and undoes both databases step by step until nothing is left, which must agree at every step.
"""

import json
import os
import re
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import time
from pathlib import Path

TESTS = Path(__file__).parent
# As in run.ps1: only columns that do not count from now.
REPORT = ("rc.gc=0", "rc.defaultwidth=100", "rc.detection=off", "rc.report.next.labels=ID,UUID,Project,Tags,Description,U",
          "rc.report.next.columns=id,uuid.short,project,tags,description,urgency.integer", "limit:0", "next")
FIXTURE = TESTS / "fixtures" / "taskchampion.sqlite3"
UUID = re.compile(r"[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}")


def run(program, data, *args):
    env = dict(os.environ, TASKDATA=str(data), TASKRC=os.devnull)
    return subprocess.run([program, *args], env=env, capture_output=True, encoding="utf-8", stdin=subprocess.DEVNULL)


def task(data, *args):
    # The official task asks about three or more changes even without confirmation.
    return run("task", data, "rc.confirmation=off", "rc.bulk=0", "rc.dependency.confirmation=0", *args)


def query(data, sql):
    with sqlite3.connect(Path(data) / "taskchampion.sqlite3") as db:
        return db.execute(sql).fetchall()


def fixture_copy(directory):
    shutil.copy(FIXTURE, directory)
    return directory


def expand(data, argument):
    def uuid(match):
        full = query(data, f"select uuid from working_set where id = {int(match[2])}")[0][0]
        return full[:8] if match[1] == "u" else full

    return re.sub(r"\{([uU]):(\d+)\}", uuid, argument)


class Normal:
    """Replaces what differs between two runs: new uuids and times of the clock."""

    def __init__(self, data, start):
        self.start = start
        created = query(data, """select json_extract(data, '$.Create.uuid') from operations
            where json_extract(data, '$.Create.uuid') is not null order by id""")
        fixed = {row[0] for row in query(fixture_copy(tempfile.mkdtemp()), "select uuid from tasks")}
        self.names = {uuid: f"task{i}" for i, (uuid,) in enumerate(c for c in created if c[0] not in fixed)}

    def text(self, value):
        return UUID.sub(lambda m: self.names.get(m[0], m[0]), value)

    def time(self, key, epoch):
        if key in ("entry", "modified", "start", "end", "annotation"):
            return "now" if abs(epoch - self.start) < 3600 else epoch
        days = round((epoch - self.start) / 86400)
        # An offset from now, such as 3d. A date is further from a whole number of days.
        return f"now+{days}d" if abs(epoch - self.start - days * 86400) < 300 else epoch

    def value(self, key, value):
        if value is None:
            return None
        key = "annotation" if key.startswith("annotation_") else key
        if key in ("entry", "modified", "start", "end", "due", "scheduled", "wait", "until"):
            return self.time(key, int(value))
        if key == "depends":
            return ",".join(sorted(self.text(value).split(",")))
        return self.text(value)

    def map(self, data):
        notes = sorted(value for key, value in data.items() if key.startswith("annotation_"))
        rest = {self.text(k): self.value(k, v) for k, v in data.items() if not k.startswith("annotation_")}
        return dict(rest, **({"annotations": notes} if notes else {}))

    def state(self, data):
        rows = {self.text(u): self.map(json.loads(d)) for u, d in query(data, "select uuid, data from tasks")}
        ids = {i: self.text(u) for i, u in query(data, "select id, uuid from working_set")}
        groups = []
        for (operation,) in query(data, "select data from operations order by id"):
            operation = json.loads(operation)
            if operation == "UndoPoint":
                groups.append([])
                continue
            (kind, fields), = operation.items()
            key = fields.get("property", "")
            values = [self.value(key, fields.get(side)) if key else None for side in ("old_value", "value")]
            # Written only when the second changed since the last write, so it depends on the speed.
            if key == "modified" and values == ["now", "now"]:
                continue
            key = "annotation" if key.startswith("annotation_") else self.text(key)
            groups[-1].append(json.dumps([kind, self.text(fields["uuid"]), key, *values], ensure_ascii=False))
        return {"rows": rows, "ids": ids, "operations": [sorted(group) for group in groups]}

    def export(self, text):
        def epoch(iso):
            return int(time.mktime(time.strptime(iso, "%Y%m%dT%H%M%SZ")) - time.timezone)

        tasks = json.loads(text)
        for one in tasks:
            one.pop("urgency", None)
            for key in ("entry", "modified", "start", "end", "due", "scheduled", "wait", "until"):
                if key in one:
                    one[key] = self.time(key, epoch(one[key]))
            one["uuid"] = self.text(one["uuid"])
            if "depends" in one:
                one["depends"] = sorted(self.text(u) for u in one["depends"])
            for note in one.get("annotations", []):
                note["entry"] = self.time("annotation", epoch(note["entry"]))
        return sorted(tasks, key=lambda t: (t["id"], json.dumps(t, sort_keys=True)))


failures = []


def check(what, rust, official):
    if rust != official:
        dump = lambda x: json.dumps(x, ensure_ascii=False, sort_keys=True)
        failures.append(what)
        print(f"FAIL: {what}\n  task.exe: {dump(rust)}\n  official: {dump(official)}")


def schema(data):
    version = query(data, "select * from version")
    return sorted(query(data, "select type, name, sql from sqlite_master where sql is not null")), version


def run_case(case, out):
    name = case["name"]
    result = json.loads((out / name / "result.json").read_text(encoding="utf-8"))
    mine, theirs = Path(tempfile.mkdtemp()), Path(tempfile.mkdtemp())
    shutil.copytree(out / name, mine, dirs_exist_ok=True)
    if case.get("fixture"):
        fixture_copy(theirs)
    start = int(time.time())
    codes = [task(theirs, *[expand(theirs, a) for a in step]).returncode for step in case["steps"]]
    check(f"{name}: exit codes", result["codes"], codes)

    listed = (out / name / "next.txt").read_text(encoding="utf-8")
    check(f"{name}: next", listed, task(mine, *REPORT).stdout)
    exported = task(theirs, "export")
    ours, official = Normal(mine, result["start"]), Normal(theirs, start)
    our_export = ours.export((mine / "export.json").read_text(encoding="utf-8"))
    check(f"{name}: export", our_export, official.export(exported.stdout))
    check(f"{name}: the official task reads the database alike", ours.export(task(mine, "export").stdout), our_export)
    our_state, official_state = ours.state(mine), official.state(theirs)
    for part in our_state:
        check(f"{name}: {part}", our_state[part], official_state[part])
    # An older official task writes an older schema, which task.exe brings up to date.
    if not case.get("fixture") and schema(mine)[1] == schema(theirs)[1]:
        check(f"{name}: schema", schema(mine), schema(theirs))

    # A Task that task.exe wrote, changed by the official task.
    for data in (mine, theirs):
        for row in query(data, "select id from working_set order by id limit 1"):
            task(data, str(row[0]), "modify", "+official", "project:from.official")
            task(data, str(row[0]), "annotate", "official note")
    check(f"{name}: after the official task changed it", ours.state(mine)["rows"], official.state(theirs)["rows"])

    for step in range(100):
        if not query(mine, "select 1 from operations") and not query(theirs, "select 1 from operations"):
            break
        for data in (mine, theirs):
            undone = task(data, "undo")
            if undone.returncode:
                failures.append(f"{name}: undo")
                print(f"FAIL: {name}: undo {step}: {undone.stderr}")
        check(f"{name}: after undo {step + 1}", ours.state(mine), official.state(theirs))
    print(f"{name}: {len(case['steps'])} commands, {step} undos")


def write_results(exe, cases, out):
    """What tests/run.ps1 does on Windows."""
    for case in cases:
        data = out / case["name"]
        data.mkdir(parents=True)
        if case.get("fixture"):
            fixture_copy(data)
        start = int(time.time())
        codes = [run(exe, data, "rc.confirmation=off", "rc.bulk=0", *[expand(data, a) for a in step]).returncode
                 for step in case["steps"]]
        export = run(exe, data, "export")
        (data / "export.json").write_text(export.stdout, encoding="utf-8")
        (data / "next.txt").write_text(run(exe, data, *REPORT).stdout, encoding="utf-8")
        (data / "result.json").write_text(json.dumps({"start": start, "codes": codes}), encoding="utf-8")


def take_turns(exe):
    """One database, changed by one program and then the other, and undone by both in turn."""
    for first in ("official", "task.exe"):
        data = Path(tempfile.mkdtemp())

        def official(*args):
            done = task(data, *args)
            assert done.returncode == 0, f"{first} first: official {args}: {done.stderr}"
            return done.stdout

        def ours(*args):
            done = run(exe, data, "rc.confirmation=off", "rc.bulk=0", *args)
            assert done.returncode == 0, f"{first} first: task.exe {args}: {done.stderr}"
            return done.stdout

        def agree(what):
            def read(text):
                tasks = json.loads(text)
                for one in tasks:
                    one.pop("urgency", None)
                    one.get("depends", []).sort()
                    one.get("tags", []).sort()
                return sorted(tasks, key=lambda t: t["uuid"])

            check(f"turns, {first} first: {what}", read(ours("rc.gc=0", "export")), read(official("rc.gc=0", "export")))

        a, b = (official, ours) if first == "official" else (ours, official)
        a("add", "한글", "project:홈", "+집", "due:2027-01-05")
        b("add", "second", "depends:1")
        a("add", "third")
        agree("added")
        b("1", "start")
        a("1", "annotate", "note", "of", "one")
        b("2", "modify", "depends:-1", "priority:H")
        a("3", "done")
        b("1", "modify", "changed", "-집", "+새")
        a("2", "delete")
        b("add", "fourth", "depends:1")
        agree("changed")
        a("export")
        b("export")
        agree("renumbered")
        undos = 0
        while query(data, "select 1 from operations"):
            (a if undos % 2 else b)("undo")
            undos += 1
            agree(f"undo {undos}")
            assert undos < 50
        check(f"turns, {first} first: rows left", query(data, "select uuid from tasks"), [])
        print(f"turns, {first} first: {undos} undos, schema {query(data, 'select major, minor from version')}")


def iterative(exe):
    """A Task that only 3.6 writes keeps its ID and its values, and `done` leaves it alone."""
    data = Path(tempfile.mkdtemp())
    task(data, "add", "water", "due:tomorrow", "iter:weekly", "iter_type:fixed")

    def exported(export):
        tasks = json.loads(export.stdout)
        for one in tasks:
            one.pop("urgency", None)
        return tasks

    theirs = exported(task(data, "rc.gc=0", "export"))
    check("iterative: status", [one["status"] for one in theirs], ["iterative"])
    check("iterative: export", exported(run(exe, data, "export")), theirs)
    check("iterative: done is refused", run(exe, data, "1", "done").returncode, 1)
    check("iterative: left alone", exported(task(data, "rc.gc=0", "export")), theirs)


def main():
    out = Path(sys.argv[1])
    exe = os.path.abspath(sys.argv[sys.argv.index("--exe") + 1]) if "--exe" in sys.argv else None
    cases = json.loads((TESTS / "cases.json").read_text(encoding="utf-8"))
    version = subprocess.run(["task", "--version"], capture_output=True, text=True).stdout.strip()
    print(f"official task {version}")
    if exe and not (out / cases[0]["name"]).exists():
        write_results(exe, cases, out)
    for case in cases:
        # Where the versions of the official task differ, task.exe does as one of them.
        if version.startswith(case.get("official", "")):
            run_case(case, out)
    if exe:
        take_turns(exe)
        if version.startswith("3.6."):
            iterative(exe)
    if failures:
        sys.exit(f"{len(failures)} failures")
    print("passed")


main()
