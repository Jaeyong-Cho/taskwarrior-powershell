#!/bin/sh
# Writes tests/fixtures/taskchampion.sqlite3 with the official task, which must be installed:
# tests/make-fixture.sh
set -eu
data=$(mktemp -d)
: >"$data/taskrc"
export TASKRC="$data/taskrc" TASKDATA="$data"
t() { task rc.confirmation=off rc.verbose=nothing "$@"; }
t add '한글 작업' project:홈 priority:H +집
t add second depends:1
t add third wait:2030-01-01 due:2027-01-05
t add fourth
t add finished
t 1 annotate 'by the official task'
t 1 annotate 'a second note'
t 4 start
t 5 done
purged=$(task rc.confirmation=off rc.verbose=new-uuid add purged | grep -oE '[0-9a-f-]{36}')
t "$purged" delete
# The newest operation removes a row, for undo to bring back.
t "$purged" purge
sqlite3 "$data/taskchampion.sqlite3" 'pragma wal_checkpoint(truncate)' >/dev/null
cp "$data/taskchampion.sqlite3" "$(dirname "$0")/fixtures/taskchampion.sqlite3"
