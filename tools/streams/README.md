# Working in parallel

[The twelve streams](areas.json) divide responsibility. Each active
assignment reserves its paths. A stream can have several contributors. Keep plans, measurements,
names and test results private. Run from a linked checkout.

## Build the queue

Use a private directory in the main checkout.

```sh
main=$(git worktree list --porcelain | sed -n '1s/^worktree //p')
dir="$main/internal_use/tools/streams"
tools=tools/streams
python3 -B "$tools/import_plan.py" "$dir/matrix.json" \
  "$main/internal_use/plans/gui-parity/plan.md" "$main/internal_use/plans/parity/matrix" \
  "$dir/review.json" "$dir/backlog.json"
python3 -B "$tools/work.py" "$dir/backlog.json"
```

The matrix export needs row-major JSON `values`, including both product
tables and their headings. Keep empty cells in place. The tracker links
sheet rows to family tables. The importer joins their evidence and
numbered phase checklists. It never edits the sources. Before rewording a
checklist item, end its line with its current ID as `{#phase-1-…}`.

Start reviews with `{}`. Key each review by task ID. Give a `reason`
and the fields to replace. For example,

```json
{
  "sample.detected": {
    "reason": "Compare USB labels with recorded reports.",
    "paths": ["crates/coldplate-proto/definitions/sample.json"],
    "stream": "definitions",
    "value": 80,
    "requires": [],
    "blockers": []
  }
}
```

Use repository paths or private paths relative to `internal_use`.
Give each plan item paths before clearing its `scope` blocker.
A feature starts with evidence review. Set its actual paths before coding.
Sheet cells own feature status. N/A, firmware updates and factory resets
stay out of the queue.

The scheduler ranks open tasks by value from 100 down to 1, then by
how many tasks they unblock. It checks dependencies, paths, idle CPUs
and available memory. A whole path reserves its descendants. Append
`#field-name` to reserve a distinct function or setting in separate
worktrees. Agree on names first. One contributor edits the shared files,
and the integrator reviews them. Use `--slots` to cap all assignments.
Research and docs use
`"resource": "desk"` and `--desk` slots, two by default. They can
proceed while builds wait. Use `"resource": "build"` for implementation.
The next run reports newly unblocked tasks.

Reserve approved work for named owners. Repeat a stream for more workers.

```sh
python3 -B "$tools/work.py" "$dir/backlog.json" --assign window=first window=second service=third
python3 -B "$tools/work.py" "$dir/backlog.json" --release "$task"
```

Reservations persist in `backlog.queue.json`. Release stale ones before
reassigning. This starts no agents and grants no device access.

Each reviewer writes a separate observation while holding the claim.
The second command rebuilds a combined file grouped by family.
Review the combined evidence before updating the matrix or support files.

```sh
python3 -B "$tools/evidence.py" "$dir/backlog.json" --submit "$task" "$owner" "$observation" "$source"
python3 -B "$tools/evidence.py" "$dir/backlog.json"
```

For routine device issues, `issue.py` prepares report and screenshot
requests, progress updates, confirmations and closures. Review current
issue scope and evidence before sending. Supply a merged revision for
updates. Confirmations and closure also require `--verified`. The script
prints a proposal and contacts no service.

## Check a batch

Only build trusted branches. Their scripts run with your permissions.
Fetch the base first. Omit `--build` to preview the selection.

```sh
python3 -B "$tools/combine.py" "$first" "$second" --build "$main/internal_use/tests/combined"
```

Earlier branches win overlaps. A temporary clone applies committed
sources, regenerates shared files, checks changes and builds the workspace.
It leaves a JSON receipt. Deferred branches cause a nonzero exit even
when the selected group passes. Verify each PR separately.

## Measure outcomes

```sh
python3 -B "$tools/progress.py" "$dir/backlog.json" "$dir/evidence.json" \
  --journeys "$results" --cargo-log "$log" --combined "$receipt" --output "$dir/progress.json"
```

Each optional log or receipt can be supplied separately. Set
`COLDPLATE_CARGO_TIMING=1` when collecting logs. Passing workflows count
once across themes and revisions. Only Implemented cells count as
physically verified. Use the sole blocker `hardware` when nothing else
remains.

Evidence has three arrays. Each entry needs a stable `id` and an
`evidence` reference.

| Array | Other fields |
|---|---|
| devices | `start` and `end` with UTC offsets for consistent milestones |
| settings | `family`, `feature` and matching reviewed `protocol` beginning with seen, measured or verified |
| loss | `category` of build, integration or duplication and `seconds` actually lost |

Claims and releases record timestamps in `events/`. Record exceptions
and milestones with `python3 -B "$tools/ledger.py" "$dir/events" "$task" "$event"`.
Pair approval with authorised, conflict with resolved, and implemented
with merged. Record a failed attempt with failed. The report lists
reassignments as leads to investigate. Elapsed times and recorded losses
stay separate. Missing timings remain
unknown.
