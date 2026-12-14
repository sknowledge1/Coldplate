# Running a roadmap batch

The [mandate](mandate.json) defines priorities, authority and resource
ceilings. A private coordinator reads the [stream queue](../streams/README.md).
A scheduled agent carries out the work. The scripts never start an agent,
call GitHub or give permission to publish.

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

Pause, redirect and stop invalidate the current cycle. Pause keeps
reservations. Redirect suspends incompatible work. Stop also creates
`STOP`. Touch that file for an immediate stop signal. Only an explicit
`start` clears it. Workers check before each action and checkpoint
between steps. An operation already sent can finish. The nightly runner
terminates its own process group. Keep unrelated processes running.
Disable the schedules too when retiring the campaign.

Start paused. Review the JSON printed by `propose` against the approved
plan before saving it as `scope.json`. Each entry binds a priority to
the task, acceptance criteria, next action, paths and dependencies.
Record full merged hashes under `coordinator`, `scheduler` and
`verification` in `activation.json`. Start only after verifying all three.

## Work

```sh
python3 -B "$control" begin
python3 -B "$control" dispatch "$token"
python3 -B "$control" check "$token" "$task"
python3 -B "$control" checkpoint "$token" "$task" "$next"
python3 -B "$control" end "$token"
```

Use the token from `begin`. Recover pending work before dispatch.
A cycle expires after 45 minutes. Keep the returned branch and worker ID.
Use a clean linked checkout. Each command below takes the token and
task first. Check before device access, assignment and publication.

| Command | Remaining arguments and result |
|---|---|
| bind | Absolute path to the build checkout |
| preflight | Verify the base, clean branch and reserved paths before pushing |
| publish | Record the PR number and current commit after publication |
| review | Independent reviewer ID and evidence after local verification |
| handoff | Read fresh PR JSON including checks and threads on stdin. Use the returned merge arguments immediately |
| merged | Verify the full squash hash on fetched main |
| observe | Independent reviewer ID and evidence after a private submission |
| fail | Record a reason. Two failures block the task |
| block | Record a dependency or scope problem and release the reservation |
| reopen | Explain new evidence. Dispatch must admit the work again |

Never infer a hardware result from a passing simulation.
Review evidence independently. The coordinator compares identities and
revisions. The operator must establish the reviewer's identity and
the freshness of host data.

## Reporting and overnight checks

`report` writes an offline dashboard and a dated Markdown summary.
Preview the overnight plan with `python3 -B "$main/tools/roadmap/nightly.py"`.
Use `--run` once per UTC day. Use a dedicated clean detached checkout
at `internal_use/worktrees/roadmap-nightly` matching fetched main.
Review both themes before installing the approved demo frames under
`internal_use/tests/verification/visual/approved`. Never replace them
automatically. Retain failing inputs for replay.
