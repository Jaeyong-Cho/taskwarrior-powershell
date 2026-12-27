#!/bin/bash
# Prints the version to release, or says why HEAD cannot be released.
set -euo pipefail

git fetch -q origin develop
if ! git merge-base --is-ancestor HEAD FETCH_HEAD; then
  echo '`release` takes only commits from `develop`: merge there first.' >&2
  exit 1
fi
version=$(sed -n "s/^ *ModuleVersion *= *'\(.*\)'/\1/p" src/TaskwarriorPowerShell.psd1)
if gh release view "v$version" >/dev/null 2>&1; then
  echo "v$version is already released. Raise ModuleVersion in src/TaskwarriorPowerShell.psd1 on develop." >&2
  exit 1
fi
echo "$version"
