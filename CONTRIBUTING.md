# Contributing to Coldplate

Issues and pull requests are welcome, for devices and everything else.

## Help with a device

Own a [listed device](README.md#supported-devices)? Here are three ways to help.

1. **Send a report.** These commands only read.

   ```sh
   coldplatectl probe
   # from the Flatpak:
   flatpak run --command=coldplatectl io.github.sknowledge1.Coldplate probe
   ```

   Check [what to leave out](https://github.com/sknowledge1/Coldplate/issues/68)
   for every device. Omit report bytes if unsure. Use the "Device support"
   form. A description alone also helps.

2. **Say what the numbers mean.** Add readings you know to the issue, such
   as water at 31.4 °C or fan 2 at 900 rpm. A few known values often show
   where they sit.

3. **Write the code.** [`docs/devices/adding-a-device.md`](docs/devices/adding-a-device.md)
   shows where everything goes. Another project's working code can stand
   in for the device until an owner tests it.

Where [`TESTED.md`](TESTED.md) does not say Yes for a device's testing,
you can also try what Coldplate does with it. Read
[Testing on a real device](#testing-on-a-real-device) first. Then say in an
issue what happened, or change the row.

### Let your AI assistant do it

An AI assistant that runs commands can do the first two steps with this
prompt. It only reads from the device, and posts only once you agree.
Without commands it can still guide you, if you paste each output back.

<details><summary>Prompt for your AI assistant</summary>

````text
Help me report my Aqua Computer device to the Coldplate project
(https://github.com/sknowledge1/Coldplate). Work through the steps in
order, show me what you found, and post nothing before I say yes.

Rules for every step:
- Only read. Never run a Coldplate command that changes a device: no
  `set`, `name`, `restore`, `feed`, `speed`, `reset-volume`, `override`,
  `profile`, `input`, `hotkey`, `homeassistant` or `--force`, nothing
  that writes. `probe`, `status`, `get` and `info` only read.
- Never use `--with-serial`. Leave serial numbers, user names, host names
  and home folder paths out of everything you post.
- If a step needs my password (sudo), tell me the command and let me run
  it myself.
- If a command fails, keep its error message for the report; don't guess.

1. Find `coldplatectl`, in this order: on the PATH; as
   `<AppImage> coldplatectl` (look for *oldplate*.AppImage or
   *oldplate*.appimage in ~/Applications, ~/AppImages and ~/Downloads);
   as `flatpak run --command=coldplatectl io.github.sknowledge1.Coldplate`.
   If none is there, tell me to download the AppImage from
   https://github.com/sknowledge1/Coldplate/releases and stop.
   Note `coldplatectl --version`.

2. Run `coldplatectl probe --seconds 10` and keep all it prints. On
   "permission denied" the udev rule is missing: tell me to run
   `<AppImage> --install-udev-rule`, or the commands under "Using the
   Flatpak instead?" in the project's README, then to replug the device.
   Probe again. If it says /dev does not show the node, your command
   environment hides it: ask me to run the probe in a normal terminal and
   paste its output.

3. Right after the probe, collect each of these with its command:
   - `lsusb -d 0c70:` (all Aqua Computer devices);
   - NAME and VERSION from `/etc/os-release`, `uname -r`, and
     `$XDG_CURRENT_DESKTOP`;
   - `lsmod | grep aquacomputer` (kernel driver loaded or not);
   - if lm-sensors is installed, `sensors`, keeping only blocks whose name
     or adapter contains "aquacomputer", "d5next", "octo", "quadro",
     "farbwerk", "highflow" or "aquaero". Read at the same moment, they
     help find each value in the device's reports.

4. Ask me in one message: the device's name as on it or its box, and its
   firmware version if I know it; what I know of the readings at the probe
   (temperatures, fan and pump speeds, flow, what is on which connector,
   such as "fan 1: 3 × 120 mm fans, about 900 rpm"); whether the device is
   connected to an aquaero by aquabus; if the probe lists other programs
   using the device or controlling fans, which of them I use for what; and
   how far I want to help: run more commands, try builds on my device, or
   write code.

5. Search for an existing request:
   `gh issue list --repo sknowledge1/Coldplate --state all --search "<device name>"`.
   If one exists, prepare a comment for it instead of a new issue.

6. Write the report in English with the headings of the project's
   "Device support" issue form:
   - title: `Support for <device name>`
   - `### Device`: name and firmware version
   - `### Output of coldplatectl probe`: check each device first. Omit
     report bytes for unfamiliar devices, if a serial number may remain
     or if unsure. Put the rest in a ```text block
   - `### What the device read at that moment`: my answers from step 4,
     the `sensors` blocks, the lsusb line
   - `### System`: Coldplate version and how it is installed (AppImage,
     Flatpak or source), distribution, kernel, desktop, kernel driver
     loaded or not
   - `### How far I would like to go`: from step 4
   - last line: "Collected with the help of an AI assistant (<its name>)."
   No screenshots, USB recordings or raw report files.

7. Show me the full title and text, and ask whether to post it. Only after
   I agree:
   - if `gh auth status` shows a sign-in: `gh issue create --repo
     sknowledge1/Coldplate --label device --title "<title>" --body-file
     <file with the text>` (or `gh issue comment` for an existing issue),
     then give me the link;
   - otherwise give me the text and this link to paste it into:
     https://github.com/sknowledge1/Coldplate/issues/new?template=device-support.yml

8. If I want to write the code: read CONTRIBUTING.md and
   docs/devices/adding-a-device.md, then help me make a pull request,
   instead of or after the issue. It follows
   .github/pull_request_template.md, names the AI model once, and
   never contains recordings, dumps, screenshots of my device or serial
   numbers.
````

</details>

## Using other projects' work

If another project says a feature works, you can build it untested. Name
the project in [`CREDITS.md`](CREDITS.md), and update the device's row in
[`TESTED.md`](TESTED.md) once it is tried on real hardware.

### Licences

| | Licences |
|---|---|
| ✅ **Fine** | MIT, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Apache-2.0, MPL-2.0, LGPL-2.1, LGPL-3.0, GPL-2.0-or-later, GPL-3.0, Unlicense, CC0-1.0, public domain. For pictures and texts also CC-BY-4.0 and CC-BY-SA-4.0. |
| ❌ **Not allowed** | No licence at all (that means all rights reserved, even on GitHub), GPL-2.0-only, non-commercial or no-derivatives (CC-BY-NC, CC-BY-ND), source-available (BUSL, SSPL), proprietary. |
| ❓ **Not sure?** | Ask in the issue or pull request before you build on it. |

### When you take code, pictures or texts

- Keep its copyright and licence notice at the top of the file, or next to
  the part you took.
- In the pull request, link the project and commit, and name the licence.
- Add it to [`CREDITS.md`](CREDITS.md).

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
- **Comments** only for translators (`// i18n:`), `// SAFETY:` notes,
  notices of code taken from elsewhere, and one line where the code would
  mislead. A script may open with a short header.
  `tools/lint-comments.py` checks this and budgets the one-line comments per
  file.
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
- **Window changes** need labelled before and after `--demo` pictures.
  Upload them to the description. Commit none.
- **Update the description** during review and check it against the
  final diff before merging. [CI warns](tools/lint-pr.py) about missing
  answers and pictures.
- **Flathub:** a person writes its manifest, its pull request and the
  replies there. Flathub accepts no AI help with them.
- **Docs:** short sentences; each thing once.
- **The changelog:** leave `CHANGELOG.md` alone. It is written at release
  time ([docs/releasing.md](docs/releasing.md)). Its form is
  [Common Changelog](https://common-changelog.org): one short imperative
  line per change, with its pull request or commit.
  `python3 tools/lint-changelog.py` checks it.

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
