# Local verification

Run these tools from a linked checkout with Python 3.11 or later.
Keep reports, inputs and screenshots private.

`visual.py --capture`, `demo.py` and `lab.py run` need the maintainer's
private test harness. Everyone else can use `coldplate --demo --snapshot FILE`.

## Reuse a result

[Changed checks](../check-changed.py) can reuse passing local tests and
Clippy runs. They compare source and dependency hashes, manifests, build
flags, command, toolchain, packages and environment settings.
The main checkout needs an `internal_use` directory for shared results.
The database and locks live in `internal_use/tests/verification`.
Failed or interrupted attempts invalidate a pass for those inputs.
Use `--fresh` after changes outside the recorded inputs.
Use `--full` to run fresh checks.

## Fuzz parsers

Install nightly Rust and cargo-fuzz in the development container.
Preview the selection with `python3 -B tools/verify/fuzz.py pr --list`.
Each target gets its own budget.

| Tier | Time | Selection |
|---|---|---|
| edit | 15 seconds | Affected targets |
| pr | 60 seconds | Affected targets, with 240 seconds for changed parsers |
| parser | 240 seconds | Affected targets |
| manual | 30 minutes, or `--seconds` | All |

Start a manual run only when the maintainer asks for one. Pull requests,
nightly checks and releases never need it. For an hour on one target:

```sh
python3 -B tools/verify/fuzz.py manual --target request --seconds 3600
```

Use `--target request` to select one target. Repeat the option for more.
Use `--jobs 2` to bound concurrency. Cargo slots still apply.
Use `--storage` with a private directory outside the checkout for a standalone clone.
Each run replays saved failures first. Corpora persist across branches.
Short tiers keep 32 MB of freed memory under watch to save RAM. Manual runs
keep the sanitizer's default and always run fresh. Use `--fresh` for the others.

## Review the window

For a single demo picture, `--demo --snapshot FILE` waits up to 15 seconds
for the simulated service and device list. A timeout fails the command.

Captures with the comparison tool need Pillow, the local desktop harness, Xvfb, xdotool, AT-SPI
and a fresh directory.

```sh
python3 -B tools/verify/visual.py "$candidate" --capture target/debug/coldplate --jobs 2
python3 -B tools/verify/visual.py "$candidate" --base "$approved" --output "$review"
```

Use `--page 3-fans` for QUADRO fans in both themes, including `3-fans-dark.png`.
Add `--with-german` for German views under `de/`. Inspect those alongside
English comparisons. Scroll to check controls below the first view.
The tool takes the picture and the matching list of controls after three
reads agree on roles, rectangles and control names within 60 seconds.
The controls must match across themes. Investigate added and missing controls
even when the picture is unchanged. An older list may be incomplete.

Only the capture sets `COLDPLATE_STATIC_DEMO=1`. This keeps the demo's
initial readings in place. Run `--demo` separately to check live changes.
If installed, libfaketime fixes profile dates, aquaero and aquastream XT
read times and QUADRO's time-dependent readings. Without it, check these
by hand. Set `COLDPLATE_FAKETIME_LIB` to its shared library if needed.
The tool marks changed regions and writes `review.json`.
A nonzero exit needs investigation. Compare equivalent displays and renderers.
Review new pages and every release manually. Use `--release` for the full set.

An approved `.expect.json` beside a picture can name `scroll_to` targets
for a capture after scrolling. Each target must fit in the frame.
For a planned text change, supply a `labels` entry with `text`, `box`,
`measured_width` and `measured_height` in pixels.
Only matching accessible text inside a large enough rectangle gets an exemption.

Reviews try the GPU. Large reviews start on the CPU during GPU setup.
Keep the executable name `coldplate` for AT-SPI.

## Restore a build artifact from VRAM

Snapshot one trusted regular file up to 2 GiB.
Use new paths on a filesystem with hard links.

```sh
python3 -B tools/verify/vram.py target/debug/coldplate --to "$first/coldplate" --to "$second/coldplate"
```

Each copy preserves permissions and modification time after SHA-256 verification.
`--stdin` accepts paths until EOF or 60 idle seconds.

## Choose a processor

Both tools take `--backend auto`, `gpu` or `cpu`.
GPU mode requires OpenCL, `nvidia-smi` and one NVIDIA GPU below 95 °C with 4 GiB free.
Several checks can share it.
Auto falls back to Pillow or the unchanged source.
Set `COLDPLATE_GPU=0` to disable acceleration.

```sh
COLDPLATE_TEST_GPU=1 python3 -B tools/verify/test_verify.py
```

## Inspect simulated devices

```sh
python3 -B tools/verify/lab.py catalogue
python3 -B tools/verify/lab.py diff "$before" "$after"
python3 -B tools/verify/lab.py run quadro "$steps"
```

The catalogue reads request and event definitions from the IPC crate.
The diff shows byte offsets in two binary reports.
Service runs need the local paired simulator, Bubblewrap and debug service and CLI binaries.
Choose `quadro`, `aquaero`, `d5next` or `highflow`.
A steps file contains a JSON array.

```json
[
  {"send":{"type":"read-quadro-settings","query":1},"device":"target","until":"quadro-settings"},
  "restore"
]
```

Use `peer` for the second simulated device.
QUADRO also supports separate `["faults"]` and `["patterns"]` runs.
The runner checks both original reports and prints the result path.
Use `--fresh` to repeat a matching scenario.

## Drive one window

Run from a linked checkout with the local isolated desktop harness.
The driver uses a private display, home and bus. It has no access to USB.
It prints a fresh private results folder. Keep the pictures and logs there.

```sh
COLDPLATE_CARGO_LIVE=0 tools/dev cargo build --locked --offline -p coldplate-ui -p coldplate-engine
python3 -B tools/verify/demo.py --curve --theme dark --language de
python3 -B tools/verify/demo.py --round-trip
```

The curve walk selects Sensor 2 on OCTO fan 8, cancels the picker, checks
the selection, chooses Water Temperature and reopens it. Each decision
has a picture and a list of controls under `window/`. Try both themes and
both languages. A demo run cannot approve a picture or prove a device write.

The round trip opens the real service on two simulated farbwerk 360s.
It changes the second controller's brightness, restarts, restores the
previous value and restarts again. Read the three sets of pictures under
`save/`, `undo/` and `verify/`. The service trace in `sim/timeline.jsonl`
shows which controller received each write. Both reports must match the
original bytes at the end. This tests service recovery in simulation.
Actual LED output and persistence across power loss need hardware.

For interactive use, run `python3 -B tools/verify/demo.py --page fans --fan 8`
and enter one line at a time. `--size 1600x2200` shows a long page whole.
Use `--service` alone to explore the simulated lighting controllers. Input
ends on `quit`, end of file or a ten-minute timeout.

```text
list Curve
click radio button|Curve controller
wait combo box|Controller source
click combo box|Controller source
shot choices
key Escape
quit
```

Labels must match exactly. Add the role before `|` to disambiguate.
A failed lookup leaves the last controls and a recording in the run folder.
For live edits, build with `tools/dev cargo build -p coldplate-ui`
and add `--live` to the interactive demo. Live sessions produce no completion
record. Use the normal build for verification: `COLDPLATE_CARGO_LIVE=0`.

## How checks reach GitHub

Verification runs locally. A maintainer checks the proposed merge
against the current base and records an independent review. The local
publisher sends the **Check** result to GitHub for that revision.
A missing result holds the merge. A first review of the source comes
before the checks. The reviewer approves only after reading their
results. The review and the checks cover the same revision. A change to
the base or head requires a fresh comparison.

One exception saves rounds when several changes are ready together. A
change may be verified and reviewed on top of the one ahead of it before
that one merges. Up to three such changes can follow one that was verified
normally. Each keeps both results if:

- It merges without a conflict, and the real merge has the same files and
  diff as the tested one.
- Only the squashes of the changes ahead reached `main`, each exactly as
  reviewed.
- The checking tools, build environment, tested binaries, title and
  description are unchanged.
- The evidence is less than 24 hours old.
- The changes ahead that merged since then leave `rust-toolchain.toml`,
  `tools/dev`, `.cargo/` and the AppImage container file alone. A new
  `Cargo.lock` is part of the files and binaries compared above.

Otherwise verify and review it again.

Rust changes also need a workspace build with the minimum version in
`Cargo.toml` and the dependency policy check. Test the bench commands
separately. Check package metadata and shell scripts when their inputs
change. Review dependencies weekly. Dependabot opens one pull request
for the crates and one for the GitHub actions each month.

GitHub Actions runs three workflows in the background. No merge waits
for them. Each can also be started by hand from the Actions tab.

| Workflow | What it does |
|---|---|
| CodeQL | Looks for security problems once a day, in the workflows, Python and Rust. GitHub's default setup must stay off in the settings. |
| Clean build | Runs Clippy and the tests on `main` once a week, on a fresh machine without a cache. |
| Reproduce | [Builds a release's AppImage again](../../docs/08_releasing.md#how-the-packages-are-built) when the release is published. |
