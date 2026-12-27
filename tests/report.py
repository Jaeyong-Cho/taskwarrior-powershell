"""Compares urgency, the next report and contexts with the official task, which must be installed.

    python3 tests/report.py <task built for this computer> [seed]

The official task imports a database of random Tasks. Then both programs read it, with several
taskrc files, and must print the same. The times in it are counted from now.
"""

import json
import os
import random
import subprocess
import sys
import tempfile
import time
import uuid
from pathlib import Path

EXE = os.path.abspath(sys.argv[1])
SEED = int(sys.argv[2]) if len(sys.argv) > 2 else 20270106
TASKS = 400
random.seed(SEED)
NOW = int(time.time())
DAY = 86400

WORDS = ["write", "report", "fix", "보고서", "작성", "회의", "준비", "garden", "water", "아주긴단어" * 4, "x" * 40]
PROJECTS = [None, None, "work", "work.report", "workshop", "home", "home.garden", "집 안  일", "긴 프로젝트 " + "이름" * 30]
TAGS = ["next", "urgent", "later", "집", "하나", "very_long_tag_name_00", "errand"]

UDAS = """uda.estimate.type=numeric
uda.estimate.label=Estimate
uda.ticket.type=string
uda.reviewed.type=date
"""

# What each taskrc adds. The first leaves every default.
SETTINGS = {
    "defaults": "",
    "coefficients": """urgency.user.project.work.coefficient=3.7
urgency.user.project.home.garden.coefficient=-1.25
urgency.user.tag.urgent.coefficient=4.4
urgency.user.tag.OVERDUE.coefficient=2.1
urgency.user.tag.ACTIVE.coefficient=0.33
urgency.user.keyword.보고서.coefficient=5.5
urgency.user.keyword.water.coefficient=-2.5
urgency.uda.estimate.coefficient=1.5
urgency.uda.ticket.A-1.coefficient=3.3
urgency.uda.priority.coefficient=0.7
urgency.uda.priority.L.coefficient=-1.8
urgency.age.max=20
urgency.due.coefficient=9.5
urgency.blocked.coefficient=-2
urgency.tags.coefficient=0
""",
    "inherit": "urgency.inherit=1\nurgency.blocking.coefficient=1.1\nurgency.age.coefficient=0\n",
}


def at(days):
    return time.strftime("%Y%m%dT%H%M%SZ", time.gmtime(NOW + int(days * DAY)))


def words(most):
    return " ".join(random.choice(WORDS) for _ in range(random.randint(1, most)))


def chance(of):
    return random.random() < of


def generate():
    tasks = []
    for i in range(TASKS):
        status = random.choices(["pending", "completed", "deleted"], [8, 2, 1])[0]
        task = {
            "uuid": str(uuid.UUID(int=random.getrandbits(128), version=4)),
            "description": words(12),
            "status": status,
            # A few ages only, so that many Tasks tie.
            "entry": at(-random.choice([0.5, 1.5, 3.5, 10.5, 40.5, 500.5])),
        }
        if status != "pending":
            task["end"] = at(-random.random())
        if project := random.choice(PROJECTS):
            task["project"] = project
        if priority := random.choice([None, None, "H", "M", "L"]):
            task["priority"] = priority
        if chance(0.4):
            task["tags"] = random.sample(TAGS, random.randint(1, 4))
        if chance(0.35):
            task["due"] = at(random.choice([-30.5, -8.5, -3.25, 0.25, 4.5, 13.25, 30.5]))
        if chance(0.15):
            task["scheduled"] = at(random.choice([-2.5, 2.5]))
        if chance(0.1):
            task["wait"] = at(random.choice([-2.5, 20.5]))
        if chance(0.05):
            task["until"] = at(90.5)
        if status == "pending" and chance(0.1):
            task["start"] = at(-random.choice([0.01, 2.5]))
        if chance(0.2):
            task["annotations"] = [
                {"entry": at(-n - 1.5), "description": words(8) + ("\n\n둘째 줄" if chance(0.2) else "")}
                for n in range(random.randint(1, 4))
            ]
        if i and chance(0.2):
            task["depends"] = [t["uuid"] for t in random.sample(tasks, min(i, random.randint(1, 3)))]
        if chance(0.1):
            task["estimate"] = random.choice([1, 2.5, 100])
        if chance(0.1):
            task["ticket"] = random.choice(["A-1", "B-22", "긴 값 " * 5])
        if chance(0.05):
            task["reviewed"] = at(-5.5)
        tasks.append(task)
    return tasks


failures = []


def check(what, rust, official):
    if rust != official:
        failures.append(what)
        a, b = str(rust).splitlines(), str(official).splitlines()
        line = next((n for n, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
        print(f"FAIL: {what}: line {line + 1} of {len(a)} and {len(b)}")
        print(f"  task.exe: {a[line:line + 3]}\n  official: {b[line:line + 3]}")


def run(program, data, taskrc, *args):
    env = dict(os.environ, TASKDATA=str(data), TASKRC=str(taskrc))
    done = subprocess.run([program, *args], env=env, capture_output=True, stdin=subprocess.DEVNULL)
    return done.returncode, done.stdout.decode(), done.stderr.decode()


def main():
    version = subprocess.run(["task", "--version"], capture_output=True, text=True).stdout.strip()
    print(f"official task {version}, seed {SEED}")
    home = Path(tempfile.mkdtemp())
    data = home / "data"
    data.mkdir()
    source = home / "import.json"
    source.write_text(json.dumps(generate(), ensure_ascii=False), encoding="utf-8")
    taskrcs = {}
    for name, settings in SETTINGS.items():
        taskrcs[name] = home / name
        taskrcs[name].write_text(UDAS + settings, encoding="utf-8")
    code, _, error = run("task", data, taskrcs["defaults"], "rc.confirmation=off", "import", str(source))
    assert code == 0, error

    def both(what, taskrc, *args, normal=lambda x: x):
        """The exit code and standard output of the two, which must agree."""
        results = [run(program, data, taskrc, "rc.gc=0", "rc.hooks=0", *args)[:2] for program in (EXE, "task")]
        rust, official = [(code, normal(out)) for code, out in results]
        check(f"{what}: exit code", rust[0], official[0])
        check(what, rust[1], official[1])
        return official[1]

    for name, taskrc in taskrcs.items():
        compare_urgency(name, data, taskrc)

        def next_report(*args, what=None):
            return both(f"{name}: {what or ' '.join(args)}", taskrc, *args)

        only = ["rc.verbose=nothing", "rc.report.next.columns=uuid", "rc.report.next.labels=UUID"]
        listed = next_report(*only, "limit:0", "next")
        assert len(listed.split()) > 100, f"{name}: next lists {len(listed.split())}"
        for filter_ in (["+next"], ["project:work"], ["+BLOCKING"], ["+BLOCKED", "or", "+ACTIVE"], ["1-9"]):
            next_report(*only, "limit:0", *filter_, "next")
        for sort in ("priority-,due+,description+", "project+/,entry-,urgency-", "due-,uuid+",
                     "estimate-,ticket+,id+", "depends+,start-,urgency+", "status+,tags-,scheduled+,wait-,end+"):
            next_report(*only, f"rc.report.next.sort={sort}", "limit:0", "next")
        # Which of two completed Tasks that tie comes first is chance in the official program.
        both(f"{name}: completed", taskrc, *only, "rc.report.next.filter=status:completed", "limit:0", "next",
             normal=lambda out: sorted(out.splitlines()))

    taskrc = taskrcs["coefficients"]
    # 3.4 lays a table out in other widths than 3.6, which task.exe follows.
    tables = version.startswith("3.6.")
    if tables:
        compare_tables(taskrc, both)

    compare_calls(taskrc, both)
    compare_contexts(home, data, both, tables)

    if failures:
        sys.exit(f"{len(failures)} failures")
    print("passed")


def compare_tables(taskrc, both):
    # The whole report, at widths that do and do not wrap, in pages and in rows.
    for width in ("0", "80", "120", "250"):
        both(f"table at {width}", taskrc, f"rc.defaultwidth={width}", "limit:0", "next")
        both(f"page at {width}", taskrc, f"rc.defaultwidth={width}", "next")
    both("five rows", taskrc, "rc.defaultwidth=100", "limit:5", "next")
    both("default command", taskrc, "rc.defaultwidth=100", "limit:5")
    columns = ("id,uuid.short,status.short,project.parent,tags.count,depends.count,description.count,"
               "urgency.integer,entry,due.formatted,scheduled.iso,wait.remaining,until.relative,"
               "start.active,priority,estimate,ticket,reviewed,tags.indicator,depends.indicator")
    labels = ",".join("c" + str(n) for n in range(len(columns.split(","))))
    both("other columns", taskrc, f"rc.report.next.columns={columns}", f"rc.report.next.labels={labels}",
         "rc.defaultwidth=0", "limit:0", "next")
    for dates in ("m/d/y H:N", "a D b Y V", "j J w"):
        both(f"dateformat {dates}", taskrc, f"rc.dateformat={dates}", "rc.defaultwidth=0", "limit:30", "next")
    both("padded", taskrc, "rc.row.padding=2", "rc.indent.report=3", "rc.column.padding=3",
         "rc.print.empty.columns=1", "rc.defaultwidth=200", "limit:20", "next")
    both("nothing to list", taskrc, "project:none", "next")


# How taskfactory asks for its rows, which it cuts apart at byte offsets: src/refresh.rs there.
SUMMARY = [
    "rc.verbose=nothing", "rc.context=", "rc.color=off", "rc.detection=off", "rc.defaultwidth=0",
    "rc.print.empty.columns=1", "rc.column.padding=1", "rc.row.padding=0", "rc.indent.report=0",
    "rc.report.next.columns=uuid,status,entry.epoch,start.epoch,end.epoch,tags.count,tags,project",
    "rc.report.next.labels=UUID                                ,STATUS   ,ENTRY     ,"
    "START     ,END       ,COUNT,TAGS,PROJECT",
]


def compare_calls(taskrc, both):
    """The other calls of taskfactory, each with what keeps it from writing."""
    read = ["rc.recurrence=0"]
    for filter_ in ([], ["(project:work or +errand)"]):
        listed = both(f"summaries {filter_}", taskrc, *read, *SUMMARY, *filter_, "limit:0", "next")
        assert len(listed.splitlines()) > 30, listed
        both(f"completed summaries {filter_}", taskrc, *read, *SUMMARY, "rc.report.next.filter=status:completed",
             *filter_, "limit:0", "next", normal=lambda out: sorted(out.splitlines()))
    both("nothing to summarize", taskrc, *read, *SUMMARY, "project:none", "limit:0", "next")
    uuids = both("+BLOCKING _uuids", taskrc, *read, "+BLOCKING", "_uuids").split()
    both("_uuids of all", taskrc, *read, "_uuids")
    both("_uuids of none", taskrc, *read, "project:none", "_uuids")
    for text in ("REPORT", "보고서", "report 작성", "둘째 줄", " or ", "say \"hi", "(urg", "k\\s", "no such text"):
        both(f"search {text!r}", taskrc, *read, "rc.regex=0", "rc.search.case.sensitive=0",
             f"description.contains:{text}", "_uuids")

    def exported(out):
        tasks = json.loads(out)
        # task.exe exports user defined attributes as strings.
        for task in tasks:
            for key in ("urgency", "estimate", "ticket", "reviewed"):
                task.pop(key, None)
        return tasks

    both("export of a page", taskrc, *read, *uuids[:50], "export", normal=exported)


def compare_urgency(name, data, taskrc):
    def urgency(program):
        code, out, error = run(program, data, taskrc, "rc.gc=0", "export")
        assert code == 0, error
        return {task["uuid"]: task for task in json.loads(out)}

    mine, theirs = urgency(EXE), urgency("task")
    check(f"{name}: exported uuids", sorted(mine), sorted(theirs))
    exact = 0
    for key, task in theirs.items():
        a, b = mine.get(key, {}).get("urgency"), task["urgency"]
        exact += a == b
        # Between two runs, only a due date that is near moves it, by millionths.
        if a != b and (a is None or "due" not in task or abs(a - b) > 0.0002):
            check(f"{name}: urgency of {json.dumps(task, ensure_ascii=False)}", a, b)
    print(f"{name}: urgency of {len(theirs)} tasks, {exact} of them to the last digit")


def compare_contexts(home, data, both, tables):
    """Both write a taskrc of their own with the same commands. The files must stay the same."""
    start = "# kept\n" + UDAS + "report.next.sort=urgency-\n# context=commented\n"
    mine, theirs = home / "rust.rc", home / "official.rc"
    for path in (mine, theirs):
        path.write_text(start, encoding="utf-8")

    def command(*args):
        results = [run(program, data, rc, "rc.confirmation=off", *args)
                   for program, rc in ((EXE, mine), ("task", theirs))]
        check(f"{' '.join(args)}: exit code", results[0][0], results[1][0])
        check(f"{' '.join(args)}: taskrc", mine.read_text(), theirs.read_text())

    command("context", "define", "work", "project:work")
    command("context", "define", "either", "+urgent", "or", "project:home")
    command("context", "define", "tagged", "+errand", "project:home")
    command("context", "work")
    command("context", "define", "work", "project:work", "+next")
    command("context", "tagged")
    command("context", "none")
    command("context", "none")
    command("context", "absent")
    command("context", "delete", "absent")
    for name in ("work", "either", "tagged"):
        command("context", name)

        def read(*args):
            mine.write_text(theirs.read_text())
            results = [run(program, data, rc, "rc.gc=0", *args)[:2]
                       for program, rc in ((EXE, mine), ("task", theirs))]
            check(f"context {name}: {' '.join(args)}", results[0], results[1])

        only = ["rc.verbose=nothing", "rc.report.next.columns=uuid", "rc.report.next.labels=UUID"]
        read(*only, "limit:0", "next")
        # What taskfactory takes of `_show`.
        shown = [run(program, data, rc, "rc.gc=0", "_show")[1].splitlines() for program, rc in ((EXE, mine), ("task", theirs))]
        relevant = [[s for s in out if s.startswith(("context", "report.next.context="))] for out in shown]
        check(f"context {name}: _show", relevant[0], relevant[1])
        read(*only, "limit:0", "+later", "next")
        read(*only, "limit:0", "1-30", "next")
        read(*only, "rc.report.next.context=0", "limit:0", "next")
        if tables:
            read("rc.defaultwidth=100", "limit:5", "next")
    command("context", "delete", "tagged")
    command("context", "delete", "either")

    # What add takes from the Context, and what done is narrowed by, on a database each.
    def written(program, rc, steps):
        own = Path(tempfile.mkdtemp())
        codes = [run(program, own, rc, "rc.confirmation=off", "rc.bulk=0", *step)[0] for step in steps]
        tasks = json.loads(run(program, own, rc, "export")[1])
        return codes, sorted(
            (t["description"], t["status"], t.get("project"), t.get("tags"), "start" in t) for t in tasks
        )

    steps = [
        ["context", "define", "home", "project:home", "+errand"],
        ["context", "home"],
        ["add", "inside"],
        ["add", "project:other", "+own", "moved"],
        ["rc.context=", "add", "outside"],
        ["rc.context=", "add", "also", "outside"],
        ["+own", "start"],
        ["project.any:", "done"],
        ["3", "start"],
    ]
    rcs = [home / "write-rust.rc", home / "write-official.rc"]
    for rc in rcs:
        rc.write_text("", encoding="utf-8")
    check("add and done with a context", written(EXE, rcs[0], steps), written("task", rcs[1], steps))


main()
