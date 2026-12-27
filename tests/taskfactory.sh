#!/bin/sh
# Runs taskfactory's tests of src/refresh.rs with a task.exe built for this computer as `task`.
# Only the library is built, so that GPUI is not.
#   tests/taskfactory.sh <taskfactory checkout> <task> <empty directory>
set -eu
source=$1
task=$(realpath "$2")
work=$3

mkdir -p "$work/bin" "$work/src" "$work/tests" "$work/assets"
ln -s "$task" "$work/bin/task"
cp "$source/src/refresh.rs" "$source/src/setup.rs" "$source/src/ssh_config.rs" "$work/src/"
printf 'pub mod refresh;\npub mod setup;\nmod ssh_config;\n' >"$work/src/lib.rs"
cp "$source/assets/install-task.sh" "$work/assets/"
cp "$source/tests/refresh.rs" "$work/tests/"
cp "$source/README.md" "$source/Cargo.lock" "$work/"
{
    printf '[package]\nname = "taskfactory"\nversion = "0.0.0"\nedition = "2024"\n[dependencies]\n'
    sed -n '/^\[dependencies\]/,/^\[/p' "$source/Cargo.toml" |
        grep -E '^(chrono|glob|percent-encoding|serde|serde_json|toml) *='
    printf '[dev-dependencies]\ntempfile = "3"\n'
} >"$work/Cargo.toml"

# Its fixture imports a Task, and there is no `import` here.
cd "$work"
PATH="$work/bin:$PATH" cargo test --test refresh -- \
    --skip finds_a_title_or_an_annotation_literally_ignoring_case
