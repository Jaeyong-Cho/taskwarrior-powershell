"""Checks that task selects with a filter the Tasks that the official task selects.

    python3 tests/filters.py <task built for this computer> [--seed N] [--count N]

The official `task` must be installed, and writes one varied database. Both programs then export it
with the same filters: a fixed list, and random ones from the supported grammar, split into
arguments in random ways. A filter that task refuses must be in the list of refused ones.
"""

import argparse
import collections
import json
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile
import time
import uuid

# Filters as the arguments before `export`. `rc.` arguments may be among them.
FIXED = [
    # Precedence: and binds tighter than or, and or than xor.
    "+errand or +next project:home", "project:home +errand or +next", "+next or +errand and project:homework",
    "+errand xor +next or +w", "+errand or +next xor +errand", "! (+errand or +w) +next", "+errand and ! (+w)",
    "!(! (+errand))", "( project:home or +errand ) +TAGGED", "(+errand)or(+next)", "(+errand) (+next)",
    # Projects are matched by the start of their name.
    "project:home", "project:home.", "project.is:home", "project:Home", "project:ho", "project:", "project.not:home",
    "project.not:", "project.any:", "project.none:", "project.has:ome", "project.hasnt:ome", "project.startswith:home",
    "project.endswith:garden", "project.before:home", "project.after:home", "project.by:home", "project:홈",
    "project:'my project'", "project:\"home.garden\"", "project.has:o.e", "rc.regex=0 project.has:o.e",
    "rc.search.case.sensitive=0 project.is:HOME", "rc.search.case.sensitive=0 project.has:HOME",
    # Tags that look like virtual ones, and the virtual ones.
    "+pending", "+Pending", "-pending", "+PENDING", "+WAITING", "+COMPLETED", "+DELETED", "+ACTIVE", "+BLOCKED",
    "+BLOCKING", "+UNBLOCKED", "+TAGGED", "+ANNOTATED", "+OVERDUE", "+READY", "+SCHEDULED", "+PROJECT", "+PRIORITY",
    "-PENDING", "-BLOCKED", "+a.b", "+a-b", "+집", "tags:errand", "tags.has:err", "tags:", "tags.any:",
    "tags.hasnt:errand", "tags.is:errand", "tags.not:errand", "tags.startswith:a", "tags.endswith:t",
    # Status: a waiting Task whose wait has passed is pending.
    "status:pending", "status:Pending", "status:waiting", "status:completed", "status:deleted", "status:recurring",
    "status:p", "status.not:completed", "status.has:'end'", "status.startswith:p", "wait.any:", "wait.before:now",
    # Priority.
    "priority:H", "priority:", "priority.not:H", "priority:h", "priority.before:H", "priority.after:L",
    "priority.by:M", "priority.before:L", "priority.has:H", "priority.any:", "priority.none:",
    # Text, with rc.regex on and off.
    "foo", "Foo", "rc.search.case.sensitive=0 foo", "한글", "한", "note", "ALPHA", "rc.search.case.sensitive=no alpha",
    "/a.c/", "rc.regex=0 /a.c/", "a.c", "rc.regex=0 a.c", "/foo bar/", "foo baz", "/(paren)/", "a|b", "/[a]/", "foo?",
    "//", "description:foo", "description.is:foo", "description.not:foo", "description:", "description.any:",
    "description.startswith:foo", "description.endswith:baz", "description.hasnt:ALPHA", "description.after:b",
    "description.contains:^.....$", "description.contains:한.", "description.contains:\\bbar\\b",
    "description.contains:^.{10}$", "description.contains:[^a-z]{4}", "description.contains:(?:fo)+o",
    "rc.search.case.sensitive=0 description.contains:FOO\\s", "description.contains:'status'",
    "description.contains:\"foo bar\"", "description.contains:'q' \"dq\"",
    "rc.regex=0 description.contains:^foo", "rc.regex=0 description.startswith:foo",
    # Dates.
    "due:today", "due:tomorrow", "due:", "due.any:", "due.none:", "due.not:today", "due.before:today",
    "due.after:today", "due.by:today", "due.before:now", "due:3d", "due.before:3d", "due.after:3d", "due.before:eom",
    "due.by:eoy", "due:mon", "due:'today'", "due.not:", "scheduled.before:now", "until.any:", "end.any:", "end:today",
    "start.any:", "entry:today", "entry.before:tomorrow", "modified.after:today",
    # IDs and UUIDs, alone and mixed.
    "1", "1-3", "3,1", "4-2", "1 3", "99", "1-99999", "1,3-5 9", "1 +errand", "+errand 1 2", "1 or +next",
    "(1 or +next)", "1,3 or +w", "+w or 1,3", "!(1)", "{u1}", "{U1}", "{u1} {U2}", "1 {u2}", "{u1} +errand",
    "+errand or {U1}", "{CAPITAL}", "00000000",
    # Short names of attributes.
    "pro:home", "proj.is:home", "des.has:foo", "stat:completed", "pri:H", "du.any:", "project=home",
    "project::home", "project:=home",
]

# One argument each, so that spaces, parentheses and quotes stay in it. taskfactory passes these.
ONE_ARGUMENT = [
    ["(project:home or +errand)"],
    ["(description.contains:'foo bar' or +w)"],
    ["(/foo/ or +w)"],
    ["+BLOCKING"],
    ["status:completed"],
] + [
    ["rc.regex=0", "rc.search.case.sensitive=0", "description.contains:" + text]
    for text in ["foo bar", "bar foo", "(paren) 'q'", "(PAREN) 'Q' \"DQ\"", "x (", "a )", "a or b", "+x y",
                 "한글 작업", "say \"dq\"", "it's", "a\\b c", "c++ & <x>", "'q' \"dq\"", "   foo   "]
]

# What task must refuse.
REFUSED = [
    "urgency > 5", "urgency.above:1", "foo:bar", "id:1", "depends:1", "depends.any:", "uuid:x", "limit:0",
    "+DUE", "+TODAY", "+CHILD", "-WEEK", "not +errand", "! +errand", "+errand ! (+w)", "+errand && +next",
    "+errand || +next", "+next or 1", "+w or 2 3", "1 or +next or 3", "(1) or 2", "today", "monday +errand",
    "project", "status", "due", "note.x:1", "e-mail", "c++", "a/b", "50%", "x=1", "done", "ann x", "lis", "mon",
    "may", "true", "5d", "1st", "2024-01-01", "01", "1,", "1e3", "{u1},{u2}", "'foo bar'", "\"foo\"",
    "/foo/i", "/a\\.c/", "star*", "( )", "()", "(+errand", "+errand)", "and", "or +errand", "+errand or", "-- +errand",
    "(project:)", "or2", ["project:home or +errand"], ["project.not:home +errand"], ["status:pending or +errand"],
    "0", "0-1", "due:yesterday", "status.has:end", "project:project", "rc.regex=0 description.endswith:baz",
    "rc.regex=0 description.contains:", "!= 1", "!foo", "! project:home",
    "priority.before:X", "due.has:2020", "due:soon", "due:Tomorrow", "due:now+1d", "due.before:", "due.any:x",
    "status.before:pending", "tags.after:a", "project.under:home", "project.startswith:", "project.startswith:'x'",
    "description.word:foo", "description.contains:(?=x)", "description.contains:\\d\\1", "description.contains:[한]",
    "description.contains:한+", "description.contains:a**", "description.contains:'", "+1", "-", "@ !", "1-",
]

WORDS = ["foo", "bar", "baz", "Foo", "ALPHA", "alpha", "a.c", "abc", "한글", "작업", "(paren)", "'q'", "\"dq\"",
         "star*", "c++", "[x]", "a|b", "^start", "end$", "status", "it's", "x  y"]
PROJECTS = [None, None, "home", "home.garden", "homework", "Home", "홈", "홈.일", "work", "my project"]
TAGS = ["errand", "next", "w", "집", "a.b", "pending", "Errand"]


def stamp(seconds):
    return time.strftime("%Y%m%dT%H%M%SZ", time.gmtime(seconds))


def database(rng, directory):
    now = time.time()
    midnight = time.mktime(time.localtime(now)[:3] + (0, 0, 0, 0, 0, -1))
    days = [-2000, -30, -1, 0, 1, 3, 9, 40, 2000]

    def date():
        return stamp(midnight + rng.choice(days) * 86400 + rng.choice([0, 0, 3600, 43200]))

    tasks = []
    for number in range(80):
        task = {"uuid": str(uuid.UUID(int=rng.getrandbits(128), version=4)), "entry": stamp(now - 100 * number - 60)}
        task["description"] = " ".join(rng.sample(WORDS, rng.randint(1, 4)))
        task["status"] = rng.choice(["pending"] * 6 + ["completed", "completed", "deleted"])
        if task["status"] != "pending":
            task["end"] = date()
        project = rng.choice(PROJECTS)
        if project:
            task["project"] = project
        if rng.random() < 0.5:
            task["tags"] = rng.sample(TAGS, rng.randint(1, 3))
        if rng.random() < 0.35:
            task["priority"] = rng.choice("HML")
        for name, chance in [("due", 0.35), ("scheduled", 0.2), ("wait", 0.2), ("until", 0.1), ("start", 0.1)]:
            if rng.random() < chance:
                task[name] = date()
        if "until" in task:
            task["until"] = stamp(now + rng.randint(30, 900) * 86400)
        if rng.random() < 0.3:
            task["annotations"] = [{"entry": stamp(now - 50), "description": "note " + rng.choice(WORDS)}]
        if tasks and rng.random() < 0.3:
            task["depends"] = sorted({rng.choice(tasks)["uuid"] for _ in range(rng.randint(1, 2))})
        tasks.append(task)
    # Fixed ones, which some of the filters above are about.
    for description, more in [
        ("foo bar baz", {"project": "home", "tags": ["errand"]}),
        ("Foo (paren) 'q' \"dq\"", {"project": "home.garden"}),
        ("한글 작업", {"project": "homework", "tags": ["next"], "priority": "H"}),
        ("waited", {"wait": stamp(now - 86400)}),
        ("waits", {"wait": stamp(now + 400 * 86400), "tags": ["w"]}),
        ("on a finished one", {"depends": [next(t["uuid"] for t in tasks if t["status"] == "completed")]}),
        ("c++ & <x>", {}),
        ("say \"dq\" a\\b c", {}),
    ]:
        tasks.append(dict(description=description, uuid=str(uuid.uuid4()), entry=stamp(now), status="pending", **more))
    path = os.path.join(directory, "import.json")
    with open(path, "w", encoding="utf-8") as file:
        json.dump(tasks, file)
    done = run("task", directory, "rc.confirmation=off", "import", path)
    assert done.returncode == 0, done.stderr


def run(program, data, *args):
    env = dict(os.environ, TASKDATA=data, TASKRC=os.devnull)
    return subprocess.run([program, *args], env=env, capture_output=True, encoding="utf-8",
                          stdin=subprocess.DEVNULL, timeout=60)


def select(program, data, arguments, gc):
    """The uuids that `export` selects, or None and what the program said."""
    if gc:
        data = shutil.copytree(data, tempfile.mkdtemp(), dirs_exist_ok=True)
    rc = [a for a in arguments if a.startswith("rc.")]
    rest = [a for a in arguments if not a.startswith("rc.")]
    done = run(program, data, f"rc.gc={int(gc)}", "rc.recurrence=0", "rc.hooks=0", "rc.confirmation=off", *rc,
               *rest, "export")
    if done.returncode:
        return None, f"exit {done.returncode}: {done.stderr.strip().splitlines()[-1:]}"
    return frozenset(task["uuid"] for task in json.loads(done.stdout)), ""


def generate(rng, uuids):
    """A random expression of the supported grammar, as a list of words."""

    def term():
        kind = rng.choice(["tag", "virtual", "text", "date", "word", "tag", "text"])
        if kind == "tag":
            return rng.choice("+-") + rng.choice(TAGS + ["nosuch"])
        if kind == "virtual":
            return rng.choice("+-") + rng.choice(
                "PENDING WAITING COMPLETED DELETED ACTIVE BLOCKED BLOCKING UNBLOCKED TAGGED ANNOTATED OVERDUE "
                "READY SCHEDULED PROJECT PRIORITY".split())
        if kind == "word":
            word = rng.choice(["foo", "Foo", "ALPHA", "abc", "a.c", "한글", "작업", "note", "a|b", "ba", "o"])
            return rng.choice([word, f"/{word}/"])
        if kind == "date":
            name = rng.choice(["due", "scheduled", "wait", "until", "entry", "modified", "end", "start"])
            modifier = rng.choice(["", ".not", ".is", ".before", ".after", ".by", ".any", ".none"])
            if modifier in [".any", ".none"]:
                return f"{name}{modifier}:"
            values = ["today", "tomorrow", "now", "eom", "eoy", "3d", "2w", "mon", "fri",
                      "2030-01-01", "2020-06-15T12:00"]
            if modifier in ["", ".not", ".is"]:
                values.append("")
            return f"{name}{modifier}:{rng.choice(values)}"
        name = rng.choice(["project", "status", "priority", "description", "tags"])
        modifiers = ["", "", ".not", ".is", ".has", ".contains", ".hasnt", ".any", ".none", ".startswith", ".endswith"]
        if name in ["project", "description", "priority"]:
            modifiers += [".before", ".after", ".by"]
        modifier = rng.choice(modifiers)
        ordered = modifier in [".before", ".after", ".by"]
        values = {
            "project": ["home", "home.garden", "ho", "Home", "HOME", "홈", "work", "ome", "o.e", "garden"],
            "status": ["pending", "waiting", "completed", "deleted", "Pending", "ing"],
            "priority": ["H", "M", "L"] if ordered else ["H", "M", "L", "h"],
            "description": ["foo", "Foo", "bar", "baz", "ALPHA", "a.c", "한글", "o", "note", "^Foo"],
            "tags": ["errand", "next", "err", "w", "집", "Errand", "a.b"],
        }[name]
        if modifier in [".any", ".none"]:
            value = ""
        elif modifier in ["", ".not", ".is", ".has", ".contains", ".hasnt"]:
            value = rng.choice(values + [""])
        else:
            value = rng.choice(values)
        return f"{name}{modifier}:{value}"

    def expression(depth):
        if depth > 2 or rng.random() < 0.4:
            return [term()]
        kind = rng.choice(["and", "implicit", "or", "xor", "group", "not"])
        if kind == "group":
            return ["(", *expression(depth + 1), ")"]
        if kind == "not":
            return ["!", "(", *expression(depth + 1), ")"]
        left, right = expression(depth + 1), expression(depth + 1)
        if kind == "implicit":
            # "and" is needed before "!".
            return left + (["and"] if right[0] == "!" else []) + right
        return left + [kind] + right

    words = expression(0)
    if rng.random() < 0.15:
        targets = [rng.choice([str(rng.randint(1, 40)), f"{rng.randint(1, 9)}-{rng.randint(5, 30)}",
                               rng.choice(uuids), rng.choice(uuids)[:8]]) for _ in range(rng.randint(1, 3))]
        words = targets + (["and"] if words[0] == "!" else rng.choice([[], ["or"]])) + words
    return words


def split(rng, words):
    """The words as one argument, as several, or as groups of them."""
    # The official program narrows its search for +PENDING and +ACTIVE only as arguments of their own.
    how = "apart" if {"+PENDING", "+ACTIVE"} & set(words) else rng.choice(["apart", "one", "groups"])
    if how == "apart":
        return words
    if how == "one":
        return ["( " + " ".join(words) + " )"]
    arguments, position = [], 0
    while position < len(words):
        length = rng.randint(1, 4)
        group = " ".join(words[position:position + length])
        position += length
        # An argument that starts as an attribute would be that attribute and nothing more.
        if " " in group and ":" in group.split()[0]:
            arguments += group.split()
        else:
            arguments.append(group)
    return arguments


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("exe")
    parser.add_argument("--seed", type=int, default=20261227)
    parser.add_argument("--count", type=int, default=800)
    options = parser.parse_args()
    exe = os.path.abspath(options.exe)
    rng = random.Random(options.seed)
    data = tempfile.mkdtemp()
    database(rng, data)
    exported = json.loads(run("task", data, "rc.gc=0", "export").stdout)
    by_id = {task["id"]: task["uuid"] for task in exported}
    uuids = sorted(task["uuid"] for task in exported)

    def fill(word):
        return (word.replace("{u1}", by_id[1][:8]).replace("{U1}", by_id[1]).replace("{u2}", by_id[2][:8])
                .replace("{U2}", by_id[2]).replace("{CAPITAL}", by_id[1][:8].upper()))

    def arguments_of(text):
        rc = []
        while text.startswith("rc."):
            first, _, text = text.partition(" ")
            rc.append(first)
        # One argument where the shell must keep something together.
        if text.startswith(("description.", "/", "'", '"')) or "'" in text or '"' in text:
            return rc + [text]
        return rc + [fill(word) for word in text.split()]

    mismatches = collections.defaultdict(list)
    counts = collections.Counter()

    def compare(kind, arguments, gc):
        ours, our_error = select(exe, data, arguments, gc)
        theirs, their_error = select("task", data, arguments, gc)
        counts[kind] += 1
        if ours is None:
            mismatches[f"{kind}: only task refuses"].append((arguments, our_error))
        elif theirs is None:
            mismatches[f"{kind}: only the official task fails"].append((arguments, their_error))
        elif ours != theirs:
            word = "more" if ours > theirs else "fewer" if ours < theirs else "other"
            shown = [t["description"] for t in exported if t["uuid"] in ours ^ theirs]
            mismatches[f"{kind}: task selects {word}"].append((arguments, f"gc={int(gc)} differ on {shown[:4]}"))
        else:
            counts["selected nothing" if not ours else "selected some"] += 1

    version = run("task", data, "--version").stdout.strip()
    # 3.4 reads it as arithmetic. task reads it as 3.6 does.
    for text in [t for t in FIXED if not (version.startswith("3.4.") and t == "+a-b")]:
        for gc in (False, True):
            compare("fixed", arguments_of(text), gc)
    for arguments in ONE_ARGUMENT:
        compare("one argument", arguments, False)
    for number in range(options.count):
        words = generate(rng, uuids)
        rc = []
        refused_without_regex = re.compile(r"\.endswith:|\.(has|contains|hasnt):$")
        if rng.random() < 0.2 and not any(map(refused_without_regex.search, words)):
            rc.append("rc.regex=0")
        if rng.random() < 0.2:
            rc.append("rc.search.case.sensitive=0")
        compare("random", rc + split(rng, words), number % 8 == 0)
    for text in REFUSED:
        arguments = text if isinstance(text, list) else arguments_of(text)
        done = run(exe, data, "rc.gc=0", *arguments, "export")
        counts["refused"] += 1
        if done.returncode != 2 or done.stdout or not done.stderr:
            mismatches["not refused"].append((arguments, f"exit {done.returncode}"))

    print(f"official task {version}, seed {options.seed}: {dict(counts)}")
    for kind, found in sorted(mismatches.items()):
        print(f"FAIL: {kind}: {len(found)}")
        for arguments, what in found[:12]:
            print(f"  {json.dumps(arguments, ensure_ascii=False)} {what}")
    if mismatches:
        sys.exit(f"{sum(map(len, mismatches.values()))} failures")
    print("passed")


main()
