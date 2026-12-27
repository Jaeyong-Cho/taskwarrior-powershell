#!/bin/bash
# Enforces the ticket lifecycle in docs/agents/issue-tracker.md.
# Called by .claude/settings.json, .githooks/commit-msg, .githooks/post-merge and CI.
set -euo pipefail

# Commits up to this one predate the `Ticket:` trailer.
BASELINE=0b549fd

tickets() { # tickets <filter>...: open tickets of this repo as JSON
  task rc.verbose=nothing rc.context= \
    '(project.is:taskwarrior-powershell or project:taskwarrior-powershell.)' status:pending "$@" export
}

primary() { # primary [<dir>]: whether the dir is in the main checkout, not a linked worktree
  local dir=${1:-.}
  while [[ ! -d $dir ]]; do dir=$(dirname "$dir"); done
  [[ $(git -C "$dir" rev-parse --absolute-git-dir) == "$(git -C "$dir" rev-parse --path-format=absolute --git-common-dir)" ]]
}

WORKTREE='Work in a worktree of its own, so that tasks run in parallel without touching each other:
git worktree add .claude/worktrees/<name> -b feat/<name> develop
(or fix/, refactor/, perf/, test/, docs/, chore/, ci/). Merging into develop removes it.'

START='Look for a matching open ticket: scripts/ticket-gate.sh list
Start it: task rc.confirmation=off <uuid> start
If there is none, create one first (see Create in docs/agents/issue-tracker.md).'

unlinked() { # unlinked: open specs, each with the tickets of its subproject that it does not depend on
  task rc.verbose=nothing rc.context= '(project.is:taskwarrior-powershell or project:taskwarrior-powershell.)' export |
    jq -r '. as $all | $all[] | select(.status == "pending" and (.tags // [] | index("spec")))
      | . as $spec | [$all[] | select(.project == $spec.project and (.tags // [] | index("ticket"))
          and ([.uuid] | inside($spec.depends // []) | not)) | .uuid[0:8]]
      | select(length > 0) | "\($spec.uuid[0:8])  \($spec.description)  misses: \(join(" "))"'
}

RESULT='Attach files that show the result, such as a screenshot of the running app or the test output:
scripts/ticket-gate.sh finish <uuid> "<outcome>" <file>...'

ticket() { # ticket <uuid>: the full uuid of an open ticket of this repo
  local id=''
  [[ ! $1 =~ ^[0-9a-f]{8}(-[0-9a-f-]{27})?$ ]] || id=$(tickets "uuid:$1" | jq -r '.[].uuid')
  [[ -n $id ]] || { printf '%s is not the uuid of an open taskwarrior-powershell ticket.\n' "$1" >&2; return 1; }
  echo "$id"
}

attachments() { # attachments <uuid>: where its files are kept. Worktrees and scratch directories get removed.
  local data
  data=$(task _get rc.data.location)
  echo "${data/#\~/$HOME}/attachments/$1"
}

attach() { # attach <full uuid> <note> [<file>...]: copy the files and annotate the ticket with them
  local id=$1 text=$2 dir file copy
  shift 2
  [[ $text == *[![:space:]]* ]] || { echo 'Say what the result is.' >&2; return 1; }
  for file; do
    [[ -f $file && -s $file ]] || { printf '%s is not a file with content.\n' "$file" >&2; return 1; }
  done
  if (($#)); then
    dir=$(attachments "$id")
    mkdir -p "$dir"
    dir=$(mktemp -d "$dir/$(date +%Y%m%d-%H%M%S)-XXXX") # a later file of the same name keeps the earlier one
  fi
  for file; do
    copy=$dir/$(basename "$file")
    [[ ! -e $copy ]] || { printf 'Two files are named %s. Rename one.\n' "$(basename "$file")" >&2; return 1; }
    cp "$file" "$copy"
    # The app shows a line that is only an image's path as the image, and opens a link to a file.
    case $(tr '[:upper:]' '[:lower:]' <<<"${copy##*.}") in
    png | jpg | jpeg | gif | webp | bmp | tif | tiff | svg) text+=$'\n'$copy ;;
    *) text+=$'\n'"[$(basename "$file")](<$copy>)" ;;
    esac
  done
  task rc.confirmation=off "$id" annotate -- "$text"
}

case "${1:-}" in
list) # SessionStart hook
  git config core.hooksPath .githooks
  echo 'Open tickets (uuid, state, tags, project, title). Check these before starting any work:'
  tickets | jq -r 'sort_by(.start == null)[]
    | [.uuid[0:8], (if .start then "STARTED" else "-" end), (.tags // [] | join(",")), .project, .description]
    | join("  ")'
  missing=$(unlinked)
  [[ -z $missing ]] || printf 'A spec must depend on all its tickets: task rc.confirmation=off <spec> modify depends:<ticket>,...\n%s\n' "$missing"
  ;;

edit) # PreToolUse hook: exit 2 refuses the edit
  file=$(jq -r '.tool_input.file_path // .tool_input.notebook_path')
  [[ $file == "$CLAUDE_PROJECT_DIR"/* ]] || exit 0
  if primary "$(dirname "$file")"; then
    printf '%s is in the main checkout, which stays on develop and only merges.\n%s\n' "$file" "$WORKTREE" >&2
    exit 2
  fi
  active=$(tickets +ACTIVE | jq length) || active=0
  if [[ $active == 0 ]]; then
    printf 'No taskwarrior-powershell ticket is started, so %s cannot be edited.\n%s\n' "$file" "$START" >&2
    exit 2
  fi
  ;;

bash) # PreToolUse hook: exit 2 refuses `task ... done` on a ticket of this repo
  command=$(jq -r .tool_input.command)
  jq -en --arg c "$command" '$c | test("(^|[\n;&|(]|\\b(do|then|else)\\b)[ \t]*(\\w+=\\S*[ \t]+)*task([ \t]+(?!(--|annotate|add|log)[ \t])[^\\s;&|]+)+[ \t]+done($|[\\s;&|)])")' >/dev/null || exit 0
  # Only uuids of other projects: not this repo's concern. A numeric id or a variable may be.
  ids=$(grep -oE '\b[0-9a-f]{8}\b' <<<"$command" || true)
  if [[ -n $ids ]] && ! tickets | jq -r '.[].uuid[0:8]' | grep -xF "$ids" >/dev/null; then exit 0; fi
  printf 'A ticket closes with its result attached, not with `task done`.\n%s\n' "$RESULT" >&2
  exit 2
  ;;

attach) # attach <uuid> <note> [<file>...]
  id=$(ticket "${2:-}")
  attach "$id" "${3:-}" "${@:4}"
  ;;

finish) # finish <uuid> <outcome> [<file>...]: attach the result and complete the ticket
  id=$(ticket "${2:-}")
  if (($# < 4)) && [[ $(tickets "uuid:$id" | jq -r '.[].annotations[]?.description') != *"/attachments/$id/"* ]] &&
    [[ -n $(git log --all --grep="^Ticket: *${id:0:8}" --format=%h -- :/src) ]]; then
    printf 'Ticket %s changes src/ but has no file attached.\n%s\n' "${id:0:8}" "$RESULT" >&2
    exit 1
  fi
  attach "$id" "${3:-}" "${@:4}"
  task rc.confirmation=off "$id" done
  ;;

stop) # Stop hook: ask once to close a ticket whose work is committed
  [[ $(jq -r .stop_hook_active) == true ]] && exit 0
  [[ -z $(git status --porcelain) ]] || exit 0
  committed=$(git log -20 --format='%(trailers:key=Ticket,valueonly)')
  open=$(tickets +ACTIVE | jq -r '.[] | .uuid[0:8] + "  " + .description' |
    while read -r id title; do
      if grep -q "^$id" <<<"$committed"; then echo "$id  $title"; fi
    done)
  [[ -n $open ]] || exit 0
  jq -n --arg open "$open" '{decision: "block", reason:
    ("These tickets are committed but still started:\n" + $open +
     "\nIf this session finished one, attach its result (screenshot, test output) and close it: scripts/ticket-gate.sh finish <uuid> \"<outcome>\" <file>..." +
     "\nIf only a human check is left: scripts/ticket-gate.sh attach <uuid> \"<what is left>\" <file>..., then task rc.confirmation=off <uuid> stop, then modify +ready-for-human -ready-for-agent" +
     "\nIf work remains, or another session owns it, leave it started and say so.")}'
  ;;

commit-msg) # git hook: a work branch, and a commit naming a started ticket
  git rev-parse -q --verify MERGE_HEAD >/dev/null && exit 0
  branch=$(git rev-parse --abbrev-ref HEAD) # HEAD while rebasing
  if [[ ! $branch =~ ^(HEAD$|(feat|fix|refactor|perf|test|docs|chore|ci)/) ]]; then
    printf 'Commit on a work branch, not %s: git switch -c feat/<name> develop\n(or fix/, refactor/, perf/, test/, docs/, chore/, ci/), then merge it into develop.\n' "$branch" >&2
    exit 1
  fi
  if primary; then
    printf 'Commit in a worktree, not the main checkout.\n%s\n' "$WORKTREE" >&2
    exit 1
  fi
  id=$(git interpret-trailers --parse "$2" | sed -n 's/^Ticket: *//p' | head -1)
  if [[ ! $id =~ ^[0-9a-f]{8}(-[0-9a-f-]{27})?$ ]]; then
    printf 'The commit message needs a trailer naming its ticket, such as "Ticket: 1d02b8e3".\n%s\n' "$START" >&2
    exit 1
  fi
  if [[ $(tickets +ACTIVE "uuid:$id" | jq length) != 1 ]]; then
    printf 'Ticket %s is not a started taskwarrior-powershell ticket.\n%s\n' "$id" "$START" >&2
    exit 1
  fi
  ;;

post-merge) # git hook: remove the worktree and branch of work that is now in develop
  primary || exit 0
  [[ $(git rev-parse --abbrev-ref HEAD) == develop ]] || exit 0
  git worktree list --porcelain | awk '/^worktree /{dir=substr($0,10)} /^branch /{print dir "\t" substr($0,19)}' |
    while IFS=$'\t' read -r dir branch; do
      [[ $dir == "$PWD"/.claude/worktrees/* ]] || continue
      git merge-base --is-ancestor "$branch" develop || continue
      [[ -z $(git -C "$dir" status --porcelain) ]] || continue
      git worktree remove "$dir" && git branch -d "$branch"
    done
  ;;

history) # CI: every commit since the baseline names a ticket
  missing=$(git log --no-merges --format='%h %s%x09%(trailers:key=Ticket,valueonly,separator=%x2C)' \
    "${2:-$BASELINE..HEAD}" | awk -F'\t' '$2 == "" { print $1 }')
  if [[ -n $missing ]]; then
    printf 'These commits have no "Ticket: <uuid>" trailer. Reword them to name their ticket:\n%s\n' "$missing" >&2
    exit 1
  fi
  ;;

*)
  echo 'usage: ticket-gate.sh list | edit | bash | attach <uuid> <note> [<file>...] | finish <uuid> <outcome> [<file>...] | stop | commit-msg <file> | post-merge | history [<range>]' >&2
  exit 64
  ;;
esac
