# Contributing to Coldplate

Issues and pull requests are welcome, for devices and everything else.

| You want to | Go to |
|---|---|
| Send a copy of your device, ask for a feature or report a bug | [Help with a device](#help-with-a-device) |
| Prepare a change | [Before you open a pull request](#before-you-open-a-pull-request) and [the whole change](#the-whole-change) |
| Know whether a fault should be fixed | [What gets fixed](#what-gets-fixed) |
| Know what holds a change up | [What blocks a merge](#what-blocks-a-merge) and [how checks reach GitHub](#how-checks-reach-github) |
| Try something on real hardware | [Testing on a real device](#testing-on-a-real-device) |
| Change the window | [Looks, words and keys](#looks-words-and-keys) |
| Use code, pictures or facts from elsewhere | [Using other projects' work](#using-other-projects-work) and [nothing from Aqua Computer](#nothing-from-aqua-computer) |
| Post a recording, dump or screenshot | [Never in the repository](#never-in-the-repository) |

## Help with a device

A copy of your devices helps us most. Reading takes two minutes and
changes nothing. [Every step, with pictures](docs/13_share-a-device.md).

### Without a Windows VM

In Coldplate, choose **Help → Create Device Report**, or open the
[collector](https://github.com/sknowledge1/Coldplate_collector/releases/latest)
on Linux or Windows.
Follow [the steps](docs/13_share-a-device.md#without-a-windows-vm).

### With a Windows VM

The recorder opens the pages of the Windows software in a virtual machine
and tries the controls on a copy. Allow one to three hours.
[Check your cooling first](docs/13_share-a-device.md#with-a-windows-vm).

### Request a feature or report a problem

[Choose a form](docs/13_share-a-device.md#request-a-feature-or-report-a-problem).
Never change your cooling or settings by hand for us, and keep serial
numbers, backups and screenshots private.

## Using other projects' work

If another project says a feature works, you can build it untested. Name
the project in [`CREDITS.md`](CREDITS.md), and update its
[device evidence](TESTED.md) once it is tried on real hardware.

### Licences

| | Licences |
|---|---|
| ✅ **Fine** | MIT, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Apache-2.0, MPL-2.0, LGPL-2.1, LGPL-3.0, GPL-2.0-or-later, GPL-3.0, Unlicense, CC0-1.0, public domain. For pictures and texts also CC-BY-4.0 and CC-BY-SA-4.0. For fonts also OFL-1.1. For crates, whatever `deny.toml` allows. |
| ❌ **Not allowed** | No licence at all (that means all rights reserved, even on GitHub), GPL-2.0-only, non-commercial or no-derivatives (CC-BY-NC, CC-BY-ND), source-available (BUSL, SSPL), proprietary. |
| ❓ **Not sure?** | Ask in the issue or pull request before you build on it. |

| A crate Coldplate builds on | What holds |
|---|---|
| The check | `tools/dev cargo deny check advisories bans licenses sources` reads `deny.toml`. |
| Its licence | Every licence `deny.toml` allows can be combined with [Coldplate's own](#licence). |
| `about.toml` | The licences cargo-about may pick for `tools/third-party-notices.sh`. Keep the list in step with `deny.toml`. It takes the first one listed that a crate offers, so MPL-2.0, the LGPL versions and GPL-2.0-or-later stay last. |
| After dependencies change | Run `tools/third-party-notices.sh`. It writes `THIRD-PARTY-NOTICES.md`: every crate the packages are built from, with the text of its licence. |
| The advisories `deny.toml` ignores | It gives the reason beside `RUSTSEC-2026-0724`. `RUSTSEC-2026-0543` has none there: chrono is flagged as unmaintained, with no fixed version, and Slint depends on it as well. |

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
- An OCTO edit in the window and any edit on the web page reach a pump
  without a question, as in the Windows software. Where Coldplate asks, check for one clear confirmation
  per reviewed change. Name outputs that could slow down, including
  followers. Check fallback, import, profile switches, restore and restart.
  Keep alarm consent separate.
- Update the [device evidence](TESTED.md).

## Before you open a pull request

1. Once: `tools/setup-dev-container.sh`.
2. Try the change as a user would: `tools/dev cargo run -p coldplate-ui -- --demo`.
3. Run the affected checks during development and before pushing. Merge the
   current `main` before the final ones. Reuse passes for unchanged inputs,
   features, flags and toolchains.

   ```sh
   tools/check-changed.py              # --list shows what it would run
   python3 -B tools/verify/fuzz.py pr --storage ~/.cache/coldplate-fuzz
   ```

4. Fill in the [template](.github/pull_request_template.md) and check it:
   `python3 tools/lint-pr.py < description.md`.
5. Push your branch and open the pull request. A maintainer [does the rest](#how-checks-reach-github).

`--storage` names a private folder outside the checkout for the fuzzer's
inputs. Leave it out if the main checkout has an `internal_use` folder, also
in its worktrees: that folder keeps shared results. Maintainers whose local
procedure runs these checks need no run by hand before it.
For packages, releases or uncertain coverage, run `tools/check-changed.py --full`.
See [local verification](tools/verify/README.md) for fresh checks, fuzz
budgets and demo snapshots. `tools/dev --help` explains shared build slots
and saved dependencies. Use no lock of your own around them.

While working on the window, name it: `tools/dev cargo … -p coldplate-ui`
checks, lints or runs it in seconds with little RAM. The program in
`target/live/debug` shows saved `.slint` files at once. The checks before a
pull request use the normal build. `COLDPLATE_CARGO_LIVE=0` makes one too.

- **One problem** per pull request. Related features or a few small related
  changes in one area can share a pull request. Keep unrelated cleanup
  separate.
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
- **Trying the window:** `target/release/coldplate --demo` uses a made-up
  device. Without `--demo` the window uses the real one, and an active
  Flatpak service can leave two services running. Add
  `--page fans --fan 3 --demo-water ramp` for a repeated rise and fall,
  or replace `ramp` with `spike`, `missing` or `constant`.
- **Titles** of commits and pull requests name the area, then what holds
  now: `Service: waits at a start`. Use at most 72 characters.
- **Keep the description true** to the final diff during review. Credit
  each contributing AI model or tool once. A small change needs only
  three sections. The template says when.
- **[Review the interface](docs/12_interface-review.md)** when the window
  changes. A maintainer can check a reference you cannot access.
- **Keep screenshots private** during review. Leave them out of pull
  request descriptions and comments. Only reviewed demo pictures for
  documentation belong in commits.
- **Docs** need short sentences, accurate facts and working local links.
  State each thing once. When something changes, rewrite its text.
  Sentence length is advisory. Check facts against the implementation.
- **Leave `CHANGELOG.md` alone.** It is written at
  [release time](docs/08_releasing.md).

### The whole change

Check the affected paths and report what changed. For writes, recovery,
permissions or shared state, check the whole table. Explain any gap once.

| Where | Ask |
|---|---|
| Each device | Does it hold there, or is it refused? |
| The same page in the Windows software | Does Coldplate's look and work the same? What still differs? |
| The window, tray and keyboard shortcuts | Does the same action give the same result wherever it appears? |
| The web interface and Home Assistant | Do they show the latest readings and respect the controls the user enabled? |
| `coldplatectl` | Does what it has still hold? Add none. |
| A restore, an import and a profile switch | Do they follow it too? |
| The demo device | Does `--demo` answer it as the device would? |
| The way back | Can what is switched on be seen and switched off? |
| The Flatpak | Does it work in the sandbox, or say what to do instead? |
| Texts | Are they marked? |
| `TESTED.md` and the docs | Are they still true? |

## What gets fixed

Fix what people meet. Reading code always turns up something that could
go wrong.

- **Proof first.** A fix starts from a user's report, or from ordinary
  steps in the window that you carried out and saw fail. Put in no fault
  by hand. A review finding needs the same proof.
- **Would people meet it?** For a fault nobody reported, and for anything
  new on a recheck, ask an independent reviewer how many of ten users would
  meet it in a month. Fix it from one up, if it also
  [blocks a merge](#what-blocks-a-merge). Park it at zero.
- **A second fault.** A risk to cooling that needs a second fault is
  parked, not fixed.
- **Parked** means one line for the maintainers: what could happen and
  what it would take. Add no fix, test or issue. The project owner may
  revive it.
- **Keep a fix small.** A fault a user reported has no limit. Any other
  fix stops at about 150 changed lines, or when it needs a new lock or
  recovery file. Cut it to the smallest fix for the case you saw. If it
  is still larger, two independent reviewers decide. Park it unless both
  say it should go on.
- **Hardware someone has.** Two devices of one model get no new work
  until [an owner reports them](https://github.com/sknowledge1/Coldplate/issues/224).
  What works today stays.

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
- **[Park](#what-gets-fixed) what a person would not meet.**
- **One review** lists every blocker. One recheck covers those fixes.
  Of any new findings, fix only what
  [the reviewer's count](#what-gets-fixed) keeps.
- **Security** reports follow [SECURITY.md](SECURITY.md).

## How checks reach GitHub

A contributor may push an assigned branch for review.
A maintainer checks the proposed merge locally, gets an independent review
and publishes the **Check** result. A missing result holds the merge.
Changes prepared by a maintainer are approved before the pull request opens.
See [the procedure](tools/verify/README.md#how-checks-reach-github).

## Looks, words and keys

A user should consider Coldplate's window and the Windows software
identical. They need not match pixel for pixel.

| What | Follow |
|---|---|
| Pages and their layout, sections and their order, kinds of control, the steps of a task, when a change applies and what shows meanwhile | The Windows software |
| Typeface, colours, capitalisation, keys and whatever the Windows software has no counterpart for | The [KDE Human Interface Guidelines](https://develop.kde.org/hig/). Where KDE and GNOME disagree, KDE wins. GNOME's 1024×600 minimum binds no page. The normal window can be made that small today. |
| Pictures, icons and texts | Your own or [licensed ones](#when-you-take-code-pictures-or-texts), but [nothing from Aqua Computer](#nothing-from-aqua-computer) |

Differ from the Windows software only to protect a pump or an alarm, to
work on Linux or to add what it lacks. Some features are
[left out on purpose](#before-you-open-a-pull-request).
[Compare each page](docs/12_interface-review.md) and name every difference
in the pull request. The [design rules](docs/11_interface-design.md) cover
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
