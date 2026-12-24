# Contributing to Coldplate

Issues and pull requests are welcome, for devices and everything else.

## Help with a device

One run makes a virtual copy of all your devices, and we test Coldplate with
it. No installation needed. If you have Coldplate 0.8.0 or newer, choose
**Help → Create Device Report** and skip to step 2. As a Flatpak, Coldplate
cannot run the tests, so take the download for them.

1. **Download the collector** for [Windows](https://raw.githubusercontent.com/sknowledge1/Coldplate/main/collect_devices/coldplate-collect.exe)
   or [Linux](https://raw.githubusercontent.com/sknowledge1/Coldplate/main/collect_devices/Coldplate-Collect.AppImage).
   On Linux, allow it to run in file properties. Open outside Flatpak.
2. **Start the run** and answer a few questions. It reads your
   devices for two minutes. On Linux it can then
   [test them](collect_devices/README.md#tests). Tests change settings and
   put them back. Each device needs your yes.
3. **Check the files.** Serial numbers and names are
   [replaced](collect_devices/README.md#what-becomes-public). Untick a device
   to leave it out.
4. **Send them.** One yes opens a public pull request in
   [virtual_devices](https://github.com/sknowledge1/virtual_devices) from
   [your GitHub login](collect_devices/README.md#sending). Or only save them.

<p>
<a href="docs/screenshots/collector/start-light.png"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/collector/start-dark.png"><img src="docs/screenshots/collector/start-light.png" alt="Step 2: the collector's first page" width="260"></picture></a>
<a href="docs/screenshots/collector/check-light.png"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/collector/check-dark.png"><img src="docs/screenshots/collector/check-light.png" alt="Step 3: the page where you check your devices" width="260"></picture></a>
<a href="docs/screenshots/collector/report-light.png"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/collector/report-dark.png"><img src="docs/screenshots/collector/report-light.png" alt="Step 4: the page where you send the copy" width="260"></picture></a>
</p>

<sub>Pictures from <code>--demo</code> with made-up devices, where nothing is sent.
Device missing? See the <a href="collect_devices/README.md">collector's page</a>.</sub>

Happy to run Windows in a virtual machine? Take
[the recorder](https://github.com/sknowledge1/virtual_devices/blob/main/docs/recording.md)
first. It also records the pages of the Windows software.

A [description on #68](https://github.com/sknowledge1/Coldplate/issues/68)
also helps. Name the model, connections and missing feature.
Never change your cooling or settings by hand for us.
Keep serial numbers, personal details, diagnostic output, backups
and screenshots private. In public, type the labels and units.
Share a cropped, redacted picture only through an agreed private channel.

- [Request a missing reading or control](https://github.com/sknowledge1/Coldplate/issues/new?template=device-support.yml).
  If you sent a copy, link your pull request.
- [Report a bug](https://github.com/sknowledge1/Coldplate/issues/new?template=bug.yml) or
  [report a security problem privately](SECURITY.md).
- To work on support, see [Adding a device](docs/devices/adding-a-device.md)
  and [Testing on a real device](#testing-on-a-real-device).

## Using other projects' work

If another project says a feature works, you can build it untested. Name
the project in [`CREDITS.md`](CREDITS.md), and update the device's row in
[`TESTED.md`](TESTED.md) once it is tried on real hardware.

### Licences

The [collector’s licence checks](collect_devices/source/about.toml) allow
the Boost Software License 1.0 only for `clipboard-win` and `error-code`
on Windows. Keep their [notices](collect_devices/source/THIRD-PARTY-NOTICES.txt)
with the collector.

| | Licences |
|---|---|
| ✅ **Fine** | MIT, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Apache-2.0, MPL-2.0, LGPL-2.1, LGPL-3.0, GPL-2.0-or-later, GPL-3.0, Unlicense, CC0-1.0, public domain. For pictures and texts also CC-BY-4.0 and CC-BY-SA-4.0. |
| ❌ **Not allowed** | No licence at all (that means all rights reserved, even on GitHub), GPL-2.0-only, non-commercial or no-derivatives (CC-BY-NC, CC-BY-ND), source-available (BUSL, SSPL), proprietary. |
| ❓ **Not sure?** | Ask in the issue or pull request before you build on it. |

| A crate Coldplate builds on | What holds |
|---|---|
| The check | `tools/dev cargo deny check advisories bans licenses sources` reads `deny.toml`. |
| Its licence | Every licence `deny.toml` allows can be combined with [Coldplate's own](#licence). |
| `about.toml` | The licences cargo-about may pick, for `tools/third-party-notices.sh`, where a crate offers a choice. Keep the list in step with `deny.toml`. Its `clarify` blocks name the one `LICENSE` of aws-lc-rs and aws-lc-sys by checksum. The script stops when one is stale. |
| The order in `about.toml` | Of the licences a crate offers, cargo-about takes the first listed. So MPL-2.0, the LGPL versions and GPL-2.0-or-later stay last. |
| After dependencies change | Run `tools/third-party-notices.sh`. It writes `THIRD-PARTY-NOTICES.md`: every crate the packages are built from, with the text of its licence. |
| The advisory `deny.toml` ignores | `RUSTSEC-2026-0543`: chrono is flagged as unmaintained, with no fixed version. Slint depends on it as well. |

### When you take code, pictures or texts

- Add it to [`CREDITS.md`](CREDITS.md) with its project, commit,
  copyright holder and licence. The file you put it in holds no notice.
- In the pull request, link the project and commit, and name the licence.

Facts about the USB protocol aren't code: use them however you learnt
them, from a device or another project's notes. Write them in your own
words and say where from.

## Nothing from Aqua Computer

No code, firmware, pictures, icons, sounds, fonts, texts or translations
from Aqua Computer's software or website. Nothing worked out by
decompiling or disassembling their software.

## Never in the repository

- Recordings, dumps or screenshots of your device. Describe what you
  measured, and keep the raw files yourself. A copy made by the collector or
  the recorder belongs in virtual_devices.
- Real serial numbers or personal details. Tests use made-up ones.

## Testing on a real device

Coldplate controls cooling hardware, and a wrong setting can stop a pump.

- Save the device's settings first (`coldplatectl dump <folder>` for the
  OCTO), and restore them when you are done.
- Try things on an output nothing depends on.
- Read back what you wrote and compare.
- Update the [device evidence](docs/devices/support). Run `python3 tools/regenerate.py` before integration.

## Before you open a pull request

[Test parallel branches together](tools/streams/README.md). Run affected
checks during development and before pushing. Reuse passes for unchanged
inputs, features, flags and toolchains.

```sh
tools/setup-dev-container.sh        # once
tools/check-changed.py
python3 -B tools/verify/fuzz.py pr
```

See [local verification](tools/verify/README.md) for fresh checks,
fuzz budgets, demo snapshots and paired simulations.
Integrate base changes before final checks. For packages, releases or
uncertain coverage, run `tools/check-changed.py --full`.
Use `--list` to preview the selection. `tools/dev --help` explains shared
build slots and saved dependencies. Waiting builds start in order of
arrival. One passes another if that delays nobody. It may also pass if no
build runs and the other lacks memory, or while the other has reached its
own limit of builds. A `cargo build`, `check` or `clippy` with nothing to
compile needs no slot. Use no lock of your own around them.

While working on the window, `COLDPLATE_CARGO_LIVE=1 tools/dev cargo …`
checks, lints or runs it in seconds with little RAM. It shows saved
`.slint` files at once. The checks before a pull request use the normal build.

- **One problem** per pull request. Related features for one device area
  can share a pull request. Keep unrelated cleanup separate.
- **Agree on large changes** in an issue or the approved roadmap.
- **Breaking changes** are allowed during the beta. Say in the pull
  request what breaks and what users must do.
- **Left out on purpose:** firmware updates and factory reset. A pull
  request that adds either will not be merged.
- **The window first:** build every feature in the window.
  `coldplatectl` is frozen. Fix what it has; ask in an issue before adding
  a command or an option. It serves diagnosis, recovery where no window
  runs, and a few actions for scripts.
- **Tests** are required for changes to device writes, recorded protocol
  bytes and pump or restart safety. A focused regression test for any
  reproduced bug is welcome. Use stand-ins for devices.
- **No comments,** except `// i18n:` notes for translators and
  `// SAFETY:` notes. Command help is written as clap attributes.
  `tools/lint-comments.py` refuses the rest.
- **Long files** get module suggestions. Split them or use
  `tools/lint-size.py --write` and explain the exception in the PR.
  Generated device files are exempt.
- **Trying the window:** `target/release/coldplate --demo` uses a made-up
  device. Without `--demo` the window uses the real one, and an active
  Flatpak service can leave two services running. Add
  `--page fans --fan 3 --demo-water ramp` for a repeated rise and fall,
  or replace `ramp` with `spike`, `missing` or `constant`.
- **Titles** of commits and pull requests name the area, then what holds
  now: `Service: waits at a start`. Use at most 72 characters.
- **Follow the [template](.github/pull_request_template.md)** and update
  the description during review. Credit each contributing AI model or
  tool once. Check it against the final diff and with
  `python3 tools/lint-pr.py < description.md`. A small change needs only
  three sections. The template says when.
- **[Review the interface](docs/interface-review.md)** when the window
  changes. A maintainer can check a reference you cannot access.
  Everyone follows the same review process.
- **Screenshots are optional.** Use `--demo` and keep them out of commits.
- **Docs** need short sentences, accurate facts and working local links.
  State each thing once. When something changes, rewrite its text.
  Word budgets are advisory. Check facts against the implementation.
- **Leave `CHANGELOG.md` alone.** It is written at
  [release time](docs/08_releasing.md).

## What blocks a merge

Ship working features. What a person would not do is not taken care of.

- **Test what people do:** ordinary tasks, in an order someone would
  use. A restart, sleep or an unplugged cable counts. Leave out
  split-second timing, several rare faults together and anything only a
  script could cause. Fuzz targets may also check that parsers never panic.
- **A finding blocks** only if a person would meet it in ordinary use.
  It must also be worse than `main`, or able to stop cooling or lose
  settings. Run the same steps on `main` to compare.
- **Drop what a person would not meet.** Add no test, fix or issue for it.
- **A fault people meet** that `main` already has does not block. Report
  it separately.
- **One review** lists every blocker. One recheck covers those fixes.
  Of any new findings, fix only what a user is
  [likely to encounter](AGENTS.md#code).
- **Security** reports follow [SECURITY.md](SECURITY.md).

## How checks reach GitHub

Verification runs locally. A maintainer checks the proposed merge
against the current base and records an independent review. The local
publisher sends the **Check** result to GitHub for that revision.
A missing result holds the merge. Review and verification cover the same
revision. A change to the base or head requires a fresh comparison.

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
- The changes ahead that merged since then leave `Cargo.lock`,
  `rust-toolchain.toml`, `tools/dev`, `.cargo/` and the AppImage container
  file alone.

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
| Reproduce | [Builds a release's AppImage again](docs/08_releasing.md#how-the-packages-are-built) when the release is published. |

## Looks, words and keys

A user should consider Coldplate's window and the Windows software
identical. They need not match pixel for pixel.

| What | Follow |
|---|---|
| Pages and their layout, sections and their order, kinds of control, the steps of a task, when a change applies and what shows meanwhile | The Windows software |
| Typeface, colours, capitalisation, keys and whatever the Windows software has no counterpart for | The [KDE Human Interface Guidelines](https://develop.kde.org/hig/). Where KDE and GNOME disagree, KDE wins. The window need not fit GNOME's 1024×600 minimum. |
| Pictures, icons and texts | Your own or [licensed ones](#when-you-take-code-pictures-or-texts), but [nothing from Aqua Computer](#nothing-from-aqua-computer) |

Differ from the Windows software only to protect a pump or an alarm, to
work on Linux or to add what it lacks. Some features are
[left out on purpose](#before-you-open-a-pull-request).
[Compare each page](docs/interface-review.md) and name every difference
in the pull request. The [design rules](docs/interface-design.md) cover
texts and whatever the Windows software and KDE leave open.

| Topic | Rule |
|---|---|
| Capitalisation | Title case for buttons, headings, navigation, page titles and menu items. Sentence case for sentences, notes, tooltips, check boxes and switches, radio buttons, choices in a list, and labels in front of a field. |
| Typeface | Noto Sans only, Plasma's own, at the desktop's font size. Sizes in the `.slint` files are for 12 px text; the window is scaled to the desktop's text size and the zoom. |
| Colours | The theme's tokens in `ui/theme.slint`, never a colour of your own. With "Follow the system", they come from the Plasma colour scheme. |
| Keys | KDE's standard shortcuts. New ones go into `src/shortcuts.rs`, where Settings can change them. A numpad key is matched by what it types. Its key without modifiers ignores NumLock, so 0 would be Insert. |
| Every control | Reached with Tab, used with the keyboard. See [screen reader limitations](docs/01_user-guide.md#accessibility). Selectable text is no Tab stop: `SelectableText` enables its read-only `TextInput` only under the pointer or while focused. |

Against KDE's guidelines on purpose:

- The service's tray icon is always shown, and stays when the window is
  closed.
- The window has its own Light and Dark choice besides "Follow the system".
- The typeface stays Noto Sans whatever font the desktop uses.
- Hidden title bar: its own buttons ignore Plasma's decoration theme and button
  order.

## Licence

Coldplate is under the GNU General Public License, version 3 or later, and
so is your own work in a contribution. Material from elsewhere keeps its
own licence, which must be one allowed in the table above.
