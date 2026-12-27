"""Checks what tests/run.ps1 wrote against the official task, which must be installed.

    python3 tests/official.py <directory that run.ps1 wrote>

Each case of cases.json is also run through the official task on a database of its own. Exit codes,
exports, rows, IDs and operations must agree. Then the official task changes the PowerShell database,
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
FIXTURE = TESTS / "fixtures" / "taskchampion.sqlite3"
UUID = re.compile(r"[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}")


def task(data, *args):
    env = dict(os.environ, TASKDATA=str(data), TASKRC=os.devnull)
    # The official task asks about three or more changes even without confirmation.
    command = ["task", "rc.confirmation=off", "rc.bulk=0", "rc.dependency.confirmation=0", *args]
    return subprocess.run(command, env=env, capture_output=True, text=True, stdin=subprocess.DEVNULL)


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


def check(what, powershell, official):
    if powershell != official:
        dump = lambda x: json.dumps(x, ensure_ascii=False, sort_keys=True)
        failures.append(what)
        print(f"FAIL: {what}\n  PowerShell: {dump(powershell)}\n  official:   {dump(official)}")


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

    exported = task(theirs, "export")
    ps, official = Normal(mine, result["start"]), Normal(theirs, start)
    ps_export = ps.export((mine / "export.json").read_text(encoding="utf-8"))
    check(f"{name}: export", ps_export, official.export(exported.stdout))
    check(f"{name}: the official task reads the database alike", ps.export(task(mine, "export").stdout), ps_export)
    ps_state, official_state = ps.state(mine), official.state(theirs)
    for part in ps_state:
        check(f"{name}: {part}", ps_state[part], official_state[part])
    if not case.get("fixture"):
        check(f"{name}: schema", schema(mine), schema(theirs))

    # A Task that PowerShell wrote, changed by the official task.
    for data in (mine, theirs):
        for row in query(data, "select id from working_set order by id limit 1"):
            task(data, str(row[0]), "modify", "+official", "project:from.official")
            task(data, str(row[0]), "annotate", "official note")
    check(f"{name}: after the official task changed it", ps.state(mine)["rows"], official.state(theirs)["rows"])

    for step in range(100):
        if not query(mine, "select 1 from operations") and not query(theirs, "select 1 from operations"):
            break
        for data in (mine, theirs):
            undone = task(data, "undo")
            if undone.returncode:
                failures.append(f"{name}: undo")
                print(f"FAIL: {name}: undo {step}: {undone.stderr}")
        check(f"{name}: after undo {step + 1}", ps.state(mine), official.state(theirs))
    print(f"{name}: {len(case['steps'])} commands, {step} undos")


def main():
    out = Path(sys.argv[1])
    for case in json.loads((TESTS / "cases.json").read_text(encoding="utf-8")):
        run_case(case, out)
    if failures:
        sys.exit(f"{len(failures)} failures")
    print("passed")


main()
