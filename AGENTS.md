## Agent skills

### Issue tracker

Specs and tickets live in Taskwarrior under the project `taskwarrior-powershell`. Triage labels are tags. See `docs/agents/issue-tracker.md`.

## Rules

Every task has a ticket, including small fixes and CI changes. The checks are in `scripts/ticket-gate.sh`.

| Rule | Enforced by |
| --- | --- |
| Check the open tickets before starting a task | `SessionStart` hook prints them. Matching the task to an existing ticket is your judgment. |
| Start the matching ticket, or create one and start it, before working | `PreToolUse` hook refuses edits while no ticket is started. `.githooks/commit-msg` and the CI job `tickets` require a `Ticket: <uuid>` trailer. |
| Close the ticket when its work is finished | `Stop` hook asks when a committed ticket is still started. |
| Close it with its result attached: `scripts/ticket-gate.sh finish <uuid> "<outcome>" <file>...` | `PreToolUse` hook refuses `task <uuid> done`. `finish` refuses a ticket whose commits change `src/` when no file is attached. Whether the file shows the result is your judgment. |
| A spec depends on every ticket of its feature: `modify depends:<ticket>` on the spec | `scripts/ticket-gate.sh list` (SessionStart) warns about an open spec that misses one. |
| Work in a worktree of your own: `git worktree add .claude/worktrees/<name> -b feat/<name> develop` (or `fix/`, `refactor/`, `perf/`, `test/`, `docs/`, `chore/`, `ci/`). The main checkout stays on `develop` and only merges. | `PreToolUse` hook refuses edits in the main checkout. `.githooks/commit-msg` refuses commits there and on other branches. |
| Merge the work branch into `develop` from the main checkout, after `cargo test --locked` passes and the CI run passes, which tests on Windows and compares with the official task: `gh workflow run ci.yml --ref <branch>`. | Your judgment. |
| Its worktree and branch go once merged. | `.githooks/post-merge` removes a clean, merged one. |
| Release with `git push origin develop:release`, after raising the version in `Cargo.toml`. | CI `scripts/release-check.sh` refuses commits outside `develop` and versions already released. |
