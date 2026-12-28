# Contributing to Coldplate

Issues and pull requests are welcome, for devices and everything else.

## Help with a device

A virtual copy of your devices helps us most. To work on support yourself, see
[adding a device](docs/devices/adding-a-device.md).

### Without a Windows VM

Two minutes. Reading changes nothing.

1. In Coldplate, choose **Help → Create Device Report**, or open the
   [collector](https://github.com/sknowledge1/Coldplate_collector/releases/latest) on
   Linux or Windows. Allow the AppImage to run as a program.
2. Choose **Create Copy**. [Optional tests](https://github.com/sknowledge1/Coldplate_collector#tests)
   on Linux change settings and put them back. Each device needs your permission. They
   need the AppImage, not the Flatpak.
3. Untick devices you want to leave out and check
   [what becomes public](https://github.com/sknowledge1/Coldplate_collector#what-becomes-public),
   including your answers.
4. **Send Now** opens a public pull request in
   [virtual_devices](https://github.com/sknowledge1/virtual_devices). **Save Only…**
   keeps the copy with you.

### With a Windows VM

One to three hours. The recorder sets up a Windows virtual machine on your Linux PC and
tries each control of the Windows software on a copy.

1. [Check the requirements](https://github.com/sknowledge1/virtual_devices/blob/main/docs/recording.md#what-it-needs).
   The Windows software registers your device online with the manufacturer.
2. [Check your cooling](https://github.com/sknowledge1/virtual_devices/blob/main/docs/recording.md#your-device-is-only-read).
   Linux loses the device for a while. Fans and pumps on software sensors may switch to
   fallback power.
3. [Run the recorder](https://github.com/sknowledge1/virtual_devices/blob/main/docs/recording.md#what-it-does)
   and let it handle USB. Never attach the real device to Windows yourself.
4. Review [what becomes public](https://github.com/sknowledge1/virtual_devices/blob/main/docs/recording.md#what-becomes-public)
   before you send it. Keep the raw recording in `local/` private.

### Request a feature or report a problem

[Request a control](https://github.com/sknowledge1/Coldplate/issues/new?template=device-support.yml),
[report a bug](https://github.com/sknowledge1/Coldplate/issues/new?template=bug.yml) or
[report a security problem privately](SECURITY.md). Never change your cooling or settings
by hand for us. Keep serial numbers, personal details, diagnostic output, backups and
screenshots private.

## Using other projects' work

If another project says a feature works, you can build it untested. Name the project in
[`CREDITS.md`](CREDITS.md). Facts about the USB protocol aren't code: use them however you
learnt them, in your own words, and say where from.

### Licences

- ✅ **Fine:** MIT, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Apache-2.0, MPL-2.0, LGPL-2.1,
  LGPL-3.0, GPL-2.0-or-later, GPL-3.0, Unlicense, CC0-1.0, public domain. Pictures and
  texts also CC-BY-4.0 and CC-BY-SA-4.0, fonts also OFL-1.1, crates whatever `deny.toml`
  allows.
- ❌ **Not allowed:** no licence at all (all rights reserved, even on GitHub),
  GPL-2.0-only, CC-BY-NC, CC-BY-ND, BUSL, SSPL, proprietary.
- ❓ **Not sure?** Ask before you build on it.

After dependencies change, run `tools/third-party-notices.sh`, which writes
`THIRD-PARTY-NOTICES.md`. Keep `about.toml` in step with `deny.toml`: it takes the first
licence listed that a crate offers, so MPL-2.0, the LGPL versions and GPL-2.0-or-later stay
last. `deny.toml` ignores `RUSTSEC-2026-0543` because chrono, which Slint needs too, is
unmaintained without a fixed version.

### When you take code, pictures or texts

Add it to [`CREDITS.md`](CREDITS.md) with project, commit, copyright holder and licence. The
file you put it in holds no notice. Link project and commit in the pull request too.

## Nothing from Aqua Computer

No code, firmware, pictures, icons, sounds, fonts, texts or translations from Aqua
Computer's software or website. Study behaviour by any lawful method. Record the source,
keep private material private and implement the behaviour independently.

## Never in the repository

- Recordings, dumps or screenshots of your device. Describe what you measured. A copy made
  by the collector or the recorder belongs in virtual_devices.
- Real serial numbers or personal details. Tests use made-up ones.

## Testing on a real device

Coldplate controls cooling hardware, and a wrong setting can stop a pump.

- With the device owner's consent, test readings and writes, including on active outputs.
  Agree on the device, test and intended final state. Follow the
  [firmware and reset rules](AGENTS.md#devices).
- Save a private baseline first (`coldplatectl dump <folder>` for OCTO). Read back changes.
  After temporary tests, restore and compare the original bytes. Report any settings you
  could not verify.
- An OCTO edit in the window and any edit on the web page reach a pump without a question, as
  in the Windows software. Where Coldplate asks, check for one clear confirmation per
  reviewed change that names outputs that could slow down, including followers. Check
  fallback, import, profile switches, restore and restart. Keep alarm consent separate.
- Update the [device evidence](TESTED.md).

## Before you open a pull request

1. Once: `tools/setup-dev-container.sh`.
2. Try the change as a user would: `tools/dev cargo run -p coldplate-ui -- --demo`. Without
   `--demo` the window uses the real device, and an active Flatpak service can leave two
   services running.
3. Merge the current `main`, then run the checks:

   ```sh
   tools/check-changed.py              # --list shows what it would run
   python3 -B tools/verify/fuzz.py pr --storage ~/.cache/coldplate-fuzz
   ```

4. Fill in the [template](.github/pull_request_template.md) and check it:
   `python3 tools/lint-pr.py < description.md`.
5. Open the pull request. A maintainer checks the proposed merge locally, gets an
   independent review and publishes the **Check** result. A missing result holds the merge.

Leave out `--storage` if the main checkout has an `internal_use` folder. For packages,
releases or uncertain coverage, use `--full`. While working on the window, name it:
`tools/dev cargo … -p coldplate-ui` takes seconds. More under
[local verification](tools/verify/README.md).

- **One problem** per pull request, or a few small related changes in one area.
- **Agree on large changes** in an issue or the approved roadmap. **Breaking changes** are
  allowed within it: describe the break, migration and recovery.
- **Left out on purpose:** firmware updates and factory reset. A pull request that adds
  either will not be merged.
- **The window first:** build every feature in the window. `coldplatectl` is frozen. Ask in an
  issue before adding a command or an option.
- **Tests** are required for changes to device writes, recorded protocol bytes and pump or
  restart safety. Use stand-ins for devices.
- **No comments,** except `// i18n:` and `// SAFETY:`. Command help is written as clap
  attributes.
- **Titles** name the area, then what holds now, in at most 72 characters:
  `Service: waits at a start`.
- **Keep the description true** to the final diff. Credit each contributing AI model or tool
  once.
- **Screenshots stay private.** Only reviewed demo pictures for documentation belong in
  commits.
- **Docs** state each thing once, in short sentences checked against the implementation.
  `tools/lint-docs.py` holds a word limit per page and in total: pay for new text with a cut.
- **Leave `CHANGELOG.md` alone.** It is written at [release time](docs/08_releasing.md).

### The whole change

Check the affected paths and report what changed. For writes, recovery, permissions or shared
state, check every line. Explain any gap once.

- Does it hold on each device, or is it refused?
- Does the page in the Windows software look and work the same?
- Does the same action give the same result in window, tray and shortcuts?
- Do the web page and Home Assistant show it and respect the controls the user enabled?
- Does what `coldplatectl` has still hold?
- Do a restore, an import and a profile switch follow it?
- Does `--demo` answer it as the device would?
- Can what is switched on be seen and switched off?
- Does it work in the Flatpak, or say what to do instead?
- Are the texts marked, and `TESTED.md` and the docs still true?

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

## Looks, words and keys

A user should consider Coldplate's window and the Windows software identical. They need not
match pixel for pixel.

- **The Windows software** decides pages and their layout, sections and their order, kinds of
  control, the steps of a task, when a change applies and what shows meanwhile.
- **The [KDE Human Interface Guidelines](https://develop.kde.org/hig/)** decide typeface,
  colours, capitalisation, keys and whatever it has no counterpart for. KDE wins over GNOME.
- **Pictures, icons and texts** are your own or [licensed](#when-you-take-code-pictures-or-texts).

Differ from the Windows software only to protect a pump or an alarm, to work on Linux or to add
what it lacks. Name every difference in the pull request. The
[design rules](docs/11_interface-design.md) cover the rest and the review.

| Topic | Rule |
|---|---|
| Capitalisation | Title case for buttons, headings, navigation, page titles and menu items. Sentence case for the rest. |
| Typeface | Noto Sans only. Sizes in the `.slint` files are for 12 px text. |
| Colours | The tokens in `ui/theme.slint`, never a colour of your own. |
| Keys | KDE's standard shortcuts, in `src/shortcuts.rs`. A numpad key is matched by what it types: its key without modifiers ignores NumLock, so 0 would be Insert. |
| Every control | Reached with Tab, used with the keyboard. Selectable text is no Tab stop. |

Against KDE on purpose: the tray icon always shows, the window has its own Light and Dark
choice, and a hidden title bar's buttons ignore Plasma's decoration theme and order.

## Licence

Coldplate is under the GNU General Public License, version 3 or later, and so is your own work
in a contribution. Material from elsewhere keeps its own licence.
