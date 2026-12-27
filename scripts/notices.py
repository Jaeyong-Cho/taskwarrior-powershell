"""Prints the licence texts of what is linked into task.exe.

    python3 scripts/notices.py > THIRD-PARTY-NOTICES.txt

They are the files that each crate carries. A crate that carries none is listed with its licence
name and source, and reported on standard error.
"""

import json
import subprocess
import sys
from pathlib import Path

TARGET = "x86_64-pc-windows-msvc"


def linked():
    command = ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", TARGET]
    metadata = json.loads(subprocess.run(command, check=True, capture_output=True, text=True).stdout)
    packages = {package["id"]: package for package in metadata["packages"]}
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    found, next_ids = set(), [metadata["resolve"]["root"]]
    while next_ids:
        for dependency in nodes[next_ids.pop()]["deps"]:
            package = packages[dependency["pkg"]]
            # Build and development dependencies, and macros, leave no code of their own in the program.
            normal = any(kind["kind"] is None for kind in dependency["dep_kinds"])
            macro = any("proc-macro" in target["kind"] for target in package["targets"])
            if normal and not macro and dependency["pkg"] not in found:
                found.add(dependency["pkg"])
                next_ids.append(dependency["pkg"])
    return sorted((packages[i] for i in found), key=lambda p: (p["name"], p["version"]))


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    print("task.exe contains the following software.\n")
    print("Parts of it follow the source of Taskwarrior, https://github.com/GothenburgBitFactory/taskwarrior:\n")
    print((Path(__file__).parent / "taskwarrior-license.txt").read_text(encoding="utf-8"))
    print("SQLite, compiled from the source that libsqlite3-sys carries, is in the public domain:")
    print("https://sqlite.org/copyright.html\n")
    print("The Rust standard library is under the MIT or the Apache 2.0 licence:")
    print("https://github.com/rust-lang/rust/blob/main/COPYRIGHT")
    without = []
    for package in linked():
        directory = Path(package["manifest_path"]).parent
        texts = sorted(p for p in directory.iterdir()
                       if p.is_file() and p.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE")))
        print(f"\n{'=' * 78}\n{package['name']} {package['version']}, {package['license']}")
        print(package["repository"] or f"https://crates.io/crates/{package['name']}")
        for text in texts:
            print(f"\n--- {text.name} ---\n")
            print(text.read_text(encoding="utf-8", errors="replace").rstrip())
        if not texts:
            without.append(f"{package['name']} {package['version']} ({package['license']})")
    if without:
        print("No licence file in the crate: " + ", ".join(without), file=sys.stderr)


main()
