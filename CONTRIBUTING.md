# Contributing to Coldplate

Issues and pull requests are welcome, for devices and everything else.

## Help with a device

Choose **one** way to make a virtual copy of your devices for our tests.

- [Without a Windows VM](#without-a-windows-vm) — use the collector on Linux or Windows. Reading takes two minutes.
- [With a Windows VM](#with-a-windows-vm) — let the Linux recorder set up a Windows virtual machine and try the controls on a copy. Allow one to three hours.

### Without a Windows VM

1. **Open the collector.** In Coldplate 0.8.0 or newer, choose **Help → Create Device Report**.
   You can also download it directly. No installation needed.

   | Download | How to open it |
   |---|---|
   | [Linux AppImage](https://raw.githubusercontent.com/sknowledge1/Coldplate/main/collect_devices/Coldplate-Collect.AppImage) | In the file’s properties, allow it to run as a program. Open it outside Flatpak. |
   | [Windows EXE](https://raw.githubusercontent.com/sknowledge1/Coldplate/main/collect_devices/coldplate-collect.exe) | Double-click the file. |

2. **Choose Create Copy** and answer the questions about your setup.
   On Linux, [optional tests](collect_devices/README.md#tests) change settings
   and put them back. Each device needs your permission.
   Choose **Continue Without Tests** to skip them. Flatpak users can
   run the tests with the standalone AppImage above.
3. **Check your devices.** Untick any you want to leave out. On Windows,
   you can also [read the pages](collect_devices/README.md#pages-of-the-windows-software).
   Review [what becomes public](collect_devices/README.md#what-becomes-public), including your answers.
4. **Share or save.** Choose **Sign In with GitHub**, check the files and
   choose **Send Now** to open a [public pull request](collect_devices/README.md#sending)
   in [virtual_devices](https://github.com/sknowledge1/virtual_devices).
   Choose **Save Only…** to keep the copy on your computer.

<p>
<a href="docs/screenshots/collector/start-light.png"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/collector/start-dark.png"><img src="docs/screenshots/collector/start-light.png" alt="Step 2: the collector's first page" width="260"></picture></a>
<a href="docs/screenshots/collector/check-light.png"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/collector/check-dark.png"><img src="docs/screenshots/collector/check-light.png" alt="Step 3: the page where you check your devices" width="260"></picture></a>
<a href="docs/screenshots/collector/report-light.png"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/collector/report-dark.png"><img src="docs/screenshots/collector/report-light.png" alt="Step 4: the page where you send the copy" width="260"></picture></a>
</p>

<sub>Pictures from <code>--demo</code> with made-up devices, where nothing is sent.
Device missing? See the <a href="collect_devices/README.md#if-a-device-is-missing">collector's page</a>.</sub>

### With a Windows VM

The recorder sets up a Windows virtual machine (VM) on your Linux PC.
It opens the pages of the Windows software and tries each control.
Changes stay in the virtual copy.

1. [Check the requirements](https://github.com/sknowledge1/virtual_devices/blob/main/docs/recording.md#what-it-needs).
   The Windows software registers your device online with the manufacturer.
2. [Check your cooling](https://github.com/sknowledge1/virtual_devices/blob/main/docs/recording.md#your-device-is-only-read).
   Linux temporarily loses access to the device. Fans and pumps using
   software sensors may switch to fallback power.
3. [Follow the recorder guide](https://github.com/sknowledge1/virtual_devices/blob/main/docs/recording.md#what-it-does)
   on Linux. Use `python3 -m recorder` for the Windows VM.
   Let the recorder handle USB. Never attach the real device to Windows yourself.
4. [Review the files](https://github.com/sknowledge1/virtual_devices/blob/main/docs/recording.md#what-becomes-public)
   and [choose what to send](https://github.com/sknowledge1/virtual_devices/blob/main/docs/recording.md#choose-what-to-send)
   in a public pull request to [virtual_devices](https://github.com/sknowledge1/virtual_devices).
   Keep the raw recording in `local/` private.

### Request a feature or report a problem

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
from Aqua Computer's software or website. Use any lawful method to
study behaviour. Record the source, keep private material private and
implement the behaviour independently.

## Never in the repository

- Recordings, dumps or screenshots of your device. Describe what you
  measured, and keep the raw files yourself. A copy made by the collector or
  the recorder belongs in virtual_devices.
- Real serial numbers or personal details. Tests use made-up ones.

## Testing on a real device

Coldplate controls cooling hardware, and a wrong setting can stop a pump.

- With the device owner's consent, test readings and writes, including
  on active outputs. Agree on the device, test and intended final state.
  Follow the [firmware and reset rules](AGENTS.md#devices).
- Save a private baseline first (`coldplatectl dump <folder>` for OCTO).
  Read back changes. After temporary tests, restore and compare the
  original bytes. Report any settings you could not verify.
- For pump changes, check for one clear confirmation per reviewed change.
  Name outputs that could slow down, including followers. Check fallback,
  import, profile switches, restore and restart. Keep alarm consent separate.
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
- **Breaking changes** are allowed within the agreed scope, including
  automated roadmap work. Describe the break, migration and recovery
  in the pull request.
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
- **Keep screenshots private** during review. Leave them out of pull
  request descriptions and comments. Only reviewed demo pictures for
  documentation belong in commits.
- **Docs** need short sentences, accurate facts and working local links.
  State each thing once. When something changes, rewrite its text.
  Sentence length and word budgets are advisory. Check facts against the implementation.
- **Leave `CHANGELOG.md` alone.** It is written at
  [release time](docs/08_releasing.md).

## What blocks a merge

Ship working features. What a person would not do is not taken care of.

- **Test what people do:** ordinary tasks, in an order someone would
  use. A restart, sleep or an unplugged cable counts. Leave out
  split-second timing, several rare faults together and anything only a
  script could cause. Fuzz targets may also check that parsers never panic.
- **Compare with main.** Repeat the same steps. Block unintended
  regressions in ordinary use. Report existing faults separately.
- **Cooling and settings take priority.** Keep credible risks of lost
  cooling or settings in the affected workflow open until checked.
  Block a confirmed risk in ordinary use even if main has it too.
- **Drop what a person would not meet.** Add no test, fix or issue for it.
- **One review** lists every blocker. One recheck covers those fixes.
  Of any new findings, fix only what a user is
  [likely to encounter](AGENTS.md#code).
- **Security** reports follow [SECURITY.md](SECURITY.md).

## How checks reach GitHub

A contributor may push an assigned branch for review. Maintainers who
prepare changes locally obtain independent approval before opening a PR.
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
