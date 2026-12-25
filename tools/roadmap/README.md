# Running a roadmap batch

The [mandate](mandate.json) defines priorities, authority and resource
ceilings. A private coordinator reads the [stream
queue](../streams/README.md). A scheduled agent carries out the work.
The scripts never start an agent or give permission to publish. Only
`handoff` calls GitHub. It reads how far a head is behind main. When the
PR JSON lists no checks yet, it also reads the checks of that head.

## Controls

Run the merged tools. All records stay under the main checkout's
`internal_use/tools/streams/campaign` directory.

```sh
main=$(git worktree list --porcelain | sed -n '1s/^worktree //p')
control="$main/tools/roadmap/campaign.py"
python3 -B "$control" status
python3 -B "$control" pause
python3 -B "$control" redirect stabilisation
python3 -B "$control" resume
python3 -B "$control" stop
```

Pause, redirect and stop invalidate every token. Pause keeps
reservations. Redirect suspends incompatible work. Stop also creates
`STOP`. Touch that file for an immediate stop signal. Only an explicit
`start` clears it. Workers check before each action and checkpoint
between steps. An operation already sent can finish. The nightly runner
terminates its own process group. Keep unrelated processes running.
Disable the schedules too when retiring the campaign.

Start paused. Review the JSON printed by `propose` against the approved
plan before saving it as `scope.json`. An entry approves a task ID and its
priority. Rewording a task keeps the approval. Ask the owner before
widening what an approved task does. Saved work resumes only for the
task it was made for.
Record full merged hashes under `coordinator`, `scheduler` and
`verification` in `activation.json`. Start only after verifying all three.

## Work

```sh
python3 -B "$control" begin
python3 -B "$control" dispatch "$token"
python3 -B "$control" lend "$token" "$task"
python3 -B "$control" check "$token"
python3 -B "$control" checkpoint "$token" "$task" "$next"
python3 -B "$control" end "$token"
```

A checkpoint holds up to 4,000 characters and other notes 1,500. A longer
one is refused and nothing is saved, so run `end` only after `checkpoint`
succeeded.

`begin` returns the coordinator's token. One cycle runs at a time. Recover
pending work before dispatch and keep filling available slots as work
finishes. There is no daily quota or time limit on active work. Keep the
returned branch and worker ID. Use a clean linked checkout.

`lend` returns a token for one worker or reviewer of that task. It allows
`check`, `focus`, `checkpoint` and `end`, always with the task named. It
outlives the cycle, so work goes on after the coordinator's `end` and
through later cycles. It stops at pause, redirect or stop, and when the
task is blocked or merged. A worker's checkpoint is saved as `report`
beside the coordinator's `note`. `end "$token" "$task"` gives the task
back. The coordinator can do that for a lost worker.

Every use renews a token. It expires after 30 unused minutes. Check it
during long jobs. Also check before edits, device access and publication.
`begin` and `status` show `live` on a task whose worker still has a valid
token. Leave that task and its checkout to them. `lend` refuses a second
one. A first review beside the checks reads the commit, not the checkout,
and needs no token. That reviewer stops when `status` is not `running`,
`nightly` is true or the `epoch` has changed. They also stop when the
task's `checkout.head` differs from the commit under review.

Dispatch bundles build tasks. An approved build task joins a selected one
of the same stream, product and area when their paths overlap. A member
may wait on prerequisites inside the bundle. All others must be done.
The mandate's `limits.bundle` caps a bundle at 4 tasks. A bundle takes one
worker seat and one build slot. Members share the owner, branch, checkout
and pull request. Each keeps its own job, attempts and scope check. When a
member leaves, members that need it are suspended too. Take its edits off
the shared branch, then publish and review the rest again. A bundle
suspended as a whole comes back as a whole. A member that cannot come back
with it has left, and dispatch logs it. A member that left never resumes
its old job.

Mark an approved scope entry `"first": true` for an owner priority.
Its dependencies, scope, mode, path and capacity checks still apply.
For an expected handoff, a private `handoff.json` with `status` set to
`waiting`, `after`, `title` and `benefit` describes the trigger on the
dashboard. Clear the notice when the approved tasks take over.

When the same task needs another file, the coordinator can add it before
publication. Check the task and owner against `status` first. Use this
only for the approved work. A wider task still needs the owner's decision.

```sh
python3 -B "$control" amend "$token" "$task" "$owner" path/file.rs "The same control reads this file"
```

The file must be free outside the bundle. The change and its reason go
in the campaign log. Check the new paths with the worker and repeat
preflight for the bundle. The amended reservation belongs to this
assignment. The backlog and approval stay the same.

Each command below takes the token and task first. Name any member of a
bundle. Commands except `block`, `reopen` and `amend` act on every member, and `preflight`
checks all their reserved paths.

| Command | Remaining arguments and result |
|---|---|
| focus | Short description of the step in progress. Update as the work changes |
| bind | Absolute path to the build checkout |
| amend | Worker ID, one relative file path and a reason. Reserve the file for this member |
| lend | Return the token for one worker or reviewer. Refused while one is live or a night is queued |
| preflight | Verify and record the base, clean branch and reserved paths before pushing |
| publish | Record the PR number and current commit after publication |
| review | Independent reviewer ID and evidence after local verification |
| handoff | Read fresh PR JSON including checks and threads on stdin. Use the returned merge arguments immediately |
| merged | Verify the full squash hash on fetched main |
| observe | Independent reviewer ID and evidence after a private submission. Closes work without a PR once its checkout has nothing left to publish |
| fail | Record a reason. Two failures block the task |
| block | Record a dependency or scope problem and release this task's reservation |
| join | A member of an unpublished build assignment. Adds the task as a member |
| reopen | Explain why. Failed attempts still count. After two, add `--likely` with the reason from the [recheck](../../AGENTS.md#code) that a user would see it. That allows one more attempt. Dispatch must admit the work again |

Never infer a hardware result from a passing simulation.
Review evidence independently. The coordinator compares identities and
revisions. The operator must establish the reviewer's identity and
the freshness of host data.

## Build output

A closed assignment keeps its checkout, branch and records. Its Cargo
output goes: `target/` and `fuzz/target/` in the bound checkout under
`internal_use/worktrees`. Open and suspended work is never touched.

`begin`, `merged`, `fail` and `block` remove it. A merged checkout waits
an hour, so `tools/dev --save-deps` can still read it. A blocked or
replaced one waits a day, because `reopen` resumes there.

```sh
python3 -B "$control" prune
python3 -B "$control" prune --apply
```

`prune` lists what would go and its size on disk, and changes nothing.
Reflinked files count in full. `--apply` removes it.

A checkout in doubt keeps its output: another branch, a link, tracked
files, a held build lock or a process inside. The reason is printed and
appended to `builds.log` beside `state.json`. Create `NO_CLEANUP` beside
`STOP` to keep all build output. Delete it to resume.

On a `roadmap/` branch, `tools/dev` builds without incremental
compilation and keeps line tables as the only debug information. The
overnight runner builds without either. Saved dependencies are kept per
debug setting. A new checkout takes only those of its own setting. It
compiles them when none are saved. `tools/dev --save-deps` refuses a
checkout built with more than one setting.

## Reporting and overnight checks

Work updates refresh the offline dashboard and daily Markdown summary.
Use `report` to rebuild them. Open `index.html` in a browser. It reloads
every 30 seconds unless you are reading the details or selecting text.
It shows the latest step, five recent completions and the likely next
assignments. A bundle appears once with its member titles. Research and
merges are separate outcomes. Completed tracker rows with old blocked
jobs appear separately. The coordinator mode says what work is allowed.
Check the scheduler for enabled tasks and next runs.

The queue separates raw graph rows, eligible tasks and those that fit
recorded capacity and file reservations. Dispatch rechecks live limits.

Preview the overnight plan with `python3 -B "$main/tools/roadmap/nightly.py"`.
Use `--run` once per UTC day. A live cycle or worker queues the run, and
nothing new starts. When `check` or `status` reports `nightly`, everyone
checkpoints and ends. Use `--run` again once nobody is live, then resume
development. The suite runs until it
finishes or stops on a resource constraint or operator request. A failed
step does not end it. After failed workflows the pictures need proof of
this run's build, or the receipt says why they were skipped.
Use a dedicated clean detached checkout
at `internal_use/worktrees/roadmap-nightly` matching fetched main. The
night keeps the revision it starts on, also when main moves meanwhile.
Inspect [demo captures](../verify/README.md#review-the-window) in both
languages and themes. The dated folder holds the revision in `result.json`
and the review inputs under `visual/`. Only pixel differences qualify for
a recorded acceptance. Investigate all other failures separately.
Never replace approved frames automatically. Retain failing inputs for replay.
