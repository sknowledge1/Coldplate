# Contributing to Coldplate

Issues and pull requests are welcome, for devices and everything else.

## Help with a device

One read-only report covers your connected devices. Use the standalone
[Windows EXE](https://raw.githubusercontent.com/sknowledge1/Coldplate/main/collect_devices/coldplate-collect.exe)
or [Linux AppImage](https://raw.githubusercontent.com/sknowledge1/Coldplate/main/collect_devices/Coldplate-Collect.AppImage).
Follow the [three steps](collect_devices/README.md) and paste the reviewed
text into [one public comment on #68](https://github.com/sknowledge1/Coldplate/issues/68).

A description alone helps. Name your device, what it connects to and
what you want to do. Leave your cooling and settings as they are.
Keep serial numbers, personal details, diagnostic output, backups,
recordings and screenshots private.

- [Request a missing reading or control](https://github.com/sknowledge1/Coldplate/issues/new?template=device-support.yml).
  If you shared a report, link your comment.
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
| The check | `tools/dev cargo deny check advisories bans licenses sources` reads `deny.toml`. CI's Dependencies job runs the same. |
| Its licence | Every licence `deny.toml` allows can be combined with [Coldplate's own](#licence). |
| `about.toml` | The licences cargo-about may pick, for `tools/third-party-notices.sh`, where a crate offers a choice. Keep the list in step with `deny.toml`. |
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
  measured, and keep the raw files yourself.
- Real serial numbers. Tests use made-up ones.

## Testing on a real device

Coldplate controls cooling hardware, and a wrong setting can stop a pump.

- Save the device's settings first (`coldplatectl dump <folder>` for the
  OCTO), and restore them when you are done.
- Try things on an output nothing depends on. **Never on the pump's
  output.**
- Read back what you wrote and compare.
- Afterwards, update [`TESTED.md`](TESTED.md).

## Before you open a pull request

```sh
tools/setup-dev-container.sh        # once
tools/check-changed.py              # while working: only what changed
tools/dev cargo fmt --all
tools/dev cargo clippy --workspace --all-targets -- -D warnings
tools/dev cargo test --workspace
python3 tools/extract-texts.py --check --lint
python3 tools/lint-comments.py
python3 tools/lint-docs.py          # if you changed a .md file
tools/dev cargo +nightly fuzz run <target> -- -max_total_time=240  # if you changed code a fuzz target runs
```

- **One problem** per pull request, with every change it needs: code,
  tests, texts and docs. Cleanup goes in its own.
- **Ask first,** in an issue, before a large change.
- **Left out on purpose:** firmware updates and factory reset. A pull
  request that adds either will not be merged.
- **Tests** only for what is written to the device, recorded protocol
  bytes, and the pump and restart safety rules; changing those needs one.
  Tests use a stand-in device, not hardware.
- **No comments,** except `// i18n:` notes for translators and
  `// SAFETY:` notes. Command help is written as clap attributes.
  `tools/lint-comments.py` refuses the rest.
- **Trying the window:** `target/release/coldplate --demo` uses a made-up
  device; `--snapshot file.png --page fans --zoom 150 --design light`
  saves a page as a picture and exits. Without `--demo` the window uses
  the real device. Stop a Flatpak service first, or a second one starts.
- **Titles** name the area and what holds now in at most 72 characters.
  Split a list into separate pull requests.
- **Follow the [template](.github/pull_request_template.md).** Explain
  why and what holds after merging. Cover risks, recovery and changed
  writes. Give repeatable steps, hardware results and gaps. Credit each
  contributing AI model or tool once. Skip routine CI output.
- **Screenshots are optional.** Use `--demo` and keep them out of commits.
- **Update the description** during review and check it against the
  final diff before merging. [CI warns](tools/lint-pr.py) about missing
  answers.
- **Flathub:** a person writes its manifest, its pull request and the
  replies there. Flathub accepts no AI help with them.
- **Docs:** short sentences; each thing once.
- **The changelog:** leave `CHANGELOG.md` alone. It is written at release
  time ([docs/releasing.md](docs/releasing.md)). Its form is
  [Common Changelog](https://common-changelog.org): one short imperative
  line per change, with its pull request or commit.
  `python3 tools/lint-changelog.py` checks it.

## What runs on GitHub

| Workflow or job | What it does |
|---|---|
| CI | Checks pushes to `main` and pull requests. Its Changes job asks `tools/check-changed.py --jobs` which jobs the change can affect. The others are skipped. |
| What Changes compares | A pull request with its base. A push to `main` with the commit of the last run on `main` that passed. So nothing a failed or cancelled run left unchecked is skipped. |
| When every job runs | A job runs unless Changes says "false". So a run on `main` started again, or a Changes without an answer, runs them all. |
| Workflows | Runs `tools/zizmor.sh`. On a push to `main` it runs even when no workflow changed: zizmor also asks GitHub about the pinned actions. |
| Check | Passes when every other job passed or was skipped. It is the one check the ruleset for `main` requires. |
| Minimum Rust | Runs `cargo check` with the `rust-version` in `Cargo.toml`. The other jobs use `rust-toolchain.toml`. |
| The build cache | Only pushes to `main` save it. Pull requests restore main's and never evict it. |
| Pictures | Draws every page of the window with the demo device, before and after (`tools/page-pictures.sh`). It runs when a pull request changes the window, the locked crates or the Rust version. The pictures are kept as an artifact. |
| Pictures on `main` | A push that changes one of these draws the pages once and saves them in the cache. Their name is made from the files the build reads and the installed packages. A pull request whose base has that name takes them as its "before". It builds the base itself when it changes this workflow or the script, or when none are kept. |
| Advisories | Looks for new advisories against the locked crates every week, also when nothing was pushed. It can be run by hand from the Actions tab. |
| CodeQL | Looks for security problems once a day, in the workflows, Python and Rust. Pull requests and pushes do not wait for it. It can also be started by hand. It stands in for GitHub's default setup, which must stay off in the settings. |
| Reproduce | [Builds a release's AppImage again](docs/releasing.md#how-the-packages-are-built). |
| Dependabot | One pull request a week per ecosystem, with all its updates together. The workflows pin each action by commit. `git ls-remote --tags https://github.com/<owner>/<repository>` lists each version beside its commit. |

## Looks, words and keys

Coldplate follows the [KDE Human Interface
Guidelines](https://develop.kde.org/hig/); where KDE and GNOME disagree,
KDE wins.

| Topic | Rule |
|---|---|
| Capitalisation | Title case for buttons, headings, navigation, page titles and menu items. Sentence case for sentences, notes, tooltips, check boxes and switches, radio buttons, choices in a list, and labels in front of a field. |
| Typeface | Noto Sans only, Plasma's own, at the desktop's font size. Sizes in the `.slint` files are for 12 px text; the window is scaled to the desktop's text size and the zoom. |
| Colours | The theme's tokens in `ui/theme.slint`, never a colour of your own. With "Follow the system", they come from the Plasma colour scheme. |
| Keys | KDE's standard shortcuts. New ones go into `src/shortcuts.rs`, where Settings can change them. |
| Every control | Reached with Tab, used with the keyboard. Screen readers are not supported ([docs/screen-readers.md](docs/screen-readers.md)). |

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
