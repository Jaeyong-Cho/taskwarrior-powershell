# Issue tracker: Taskwarrior

Issues and specs for this repo live as Taskwarrior tasks. Use the `task` CLI for all operations.

**Project:** `taskwarrior-powershell`

## Conventions

- **Feature**: every feature is a subproject, `taskwarrior-powershell.<feature-slug>`. The slug contains no dots. The shared subproject links a spec to its tickets.
- **Spec and tickets**: tag the spec `+spec` and each ticket `+ticket`. The title is the task description. The body is an annotation that starts with a `##` heading. Other annotations are comments.
- **Reference**: always use the UUID, or its first 8 characters. Numeric IDs change when tasks are completed.
- **Non-interactive use**: pass `rc.confirmation=off` to every command that writes.

## Operations

- **Create**: `task rc.confirmation=off rc.verbose=new-uuid add project:taskwarrior-powershell.<slug> +ticket +ready-for-agent -- "<title>"`. It prints the new UUID. Then add the body from a file: `task rc.confirmation=off <uuid> annotate -- "$(cat <body-file>)"`.
- **Read**: `task <uuid> export`. It returns JSON with the description, annotations, tags, status, and `depends`.
- **List open work in the repo**: `scripts/ticket-gate.sh list`, or `task '(project.is:taskwarrior-powershell or project:taskwarrior-powershell.)' status:pending export` for JSON. A bare `project:taskwarrior-powershell` also matches other projects that start with the same name.
- **List one feature**: `task project.is:taskwarrior-powershell.<slug> export`. Add `+spec` or `+ticket` to narrow it.
- **Parent**: the `+spec` task in the same subproject. Also name its title and UUID in the ticket's `## Parent` section.
- **Blocking**: use native dependencies. Add `depends:<uuid>,<uuid>` when creating, or `task rc.confirmation=off <uuid> modify depends:<blocker-uuid>`. Remove one with `depends:-<blocker-uuid>`. A ticket is unblocked when every blocker is completed.
- **Spec**: the `+spec` depends on every `+ticket` of its subproject, so it unblocks once they are all completed. Add each new ticket: `task rc.confirmation=off <spec-uuid> modify depends:<ticket-uuid>`. `scripts/ticket-gate.sh list` warns about an open spec that misses one.
- **Frontier**: `task project.is:taskwarrior-powershell.<slug> +ticket +PENDING +UNBLOCKED -ACTIVE export`.
- **Claim**: `task rc.confirmation=off <uuid> start`, before any work.
- **Commit**: add the trailer `Ticket: <uuid>`, naming the started ticket, beside any `Co-Authored-By` line.
- **Comment**: `task rc.confirmation=off <uuid> annotate -- "<text>"`.
- **Attach a result**: `scripts/ticket-gate.sh attach <uuid> "<note>" <file>...`. It copies the files to `attachments/<uuid>/` in Taskwarrior's data directory, so they outlive the worktree, and links them in a comment. Attach what shows the result: a screenshot of the terminal for a visible change, otherwise the test or command output.
- **Replace the body**: `task rc.confirmation=off <uuid> denotate "<first line of the body>"`, then annotate with the new body.
- **Labels**: labels are tags. `task rc.confirmation=off <uuid> modify +<label> -<label>`.
- **Close**: as soon as the work is committed, `scripts/ticket-gate.sh finish <uuid> "<outcome>" <file>...`. It attaches the result and completes the ticket. The files are required when the ticket's commits change `src/`. If only a human check is left, **attach** the result, `stop` the ticket and swap `+ready-for-human -ready-for-agent` instead. Close the spec the same way, once all its tickets are completed.

## Triage labels

Tags use the canonical role names: `needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`. For `wontfix`, add the tag, then close the task with the reason as its outcome.

## When a skill says "publish to the issue tracker"

Create a task with its body, as in **Create**. Publish blockers first so that `depends:` can use their UUIDs.

## When a skill says "fetch the relevant ticket"

Read the task by its UUID, as in **Read**.

## Wayfinding operations

Used by `/wayfinder`.

- **Map**: a task tagged `+wayfinder:map` in the subproject `taskwarrior-powershell.<effort-slug>`, with the map as its body.
- **Child ticket**: a task in the same subproject, tagged `+ticket` and `+wayfinder:<type>`.
- **Blocking, frontier, claim**: as in **Operations**.
- **Resolve**: **close** the ticket with the answer as its outcome, then replace the map's body with one that adds the pointer to Decisions so far.
