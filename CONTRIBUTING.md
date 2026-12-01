# Contributing to Coldplate

Issues and pull requests are welcome, for devices and for everything else.

**In short:**

- Code from other open-source projects is welcome if its licence allows it.
  If that project says a feature works, you can build it here too.
- Mark anything not yet tested on real hardware as 🧪 in
  [`TESTED.md`](TESTED.md).
- Nothing from Aqua Computer's own software.
- No recordings, dumps or screenshots of your device in the repository.

## Help with a device

Coldplate fully supports the OCTO and recognises the other Aqua Computer
devices. If you own one of the others, you can help in three ways. The
first takes the least effort.

1. **Send a report.** Run this. It only reads, and leaves out your serial
   number:

   ```sh
   coldplatectl probe
   # from the Flatpak:
   flatpak run --command=coldplatectl io.github.sknowledge1.Coldplate probe
   ```

   Open an issue with the "Device support" form and attach the output.

2. **Say what the numbers mean.** If you know some of the readings (water
   at 31.4 °C, fan 2 at 900 rpm), write them in the issue. A few known
   values are often enough to find where they sit.

3. **Write the code.** [`docs/adding-a-device.md`](docs/adding-a-device.md)
   shows where everything goes. You don't need to own the device if
   another project's working code shows how it works; it stays 🧪 until an
   owner tests it.

## Using other projects' work

If another project says a feature works, you can build it in Coldplate
without testing it first. Then:

1. Add it to [`TESTED.md`](TESTED.md), marked 🧪, with the project's name.
2. Once someone has tried it on real hardware, change the mark to ✅.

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

Facts about the USB protocol aren't code: you can use them however you
learnt them, from your own device or another project's notes. Write them
in your own words and say where they came from.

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
tools/dev cargo fmt --all
tools/dev cargo clippy --workspace --all-targets -- -D warnings
tools/dev cargo test --workspace
python3 tools/extract-texts.py --check
```

- **Tests** only for what is written to the device, the recorded protocol
  bytes, and the pump and restart safety rules. Changing one of those
  needs a test; other changes don't. Tests run against a stand-in for
  the device, without hardware.
- **Comments** only for translators (`// i18n:`), `// SAFETY:` notes, the
  notices of code taken from elsewhere, and a one-line note where the code
  would mislead without it.
- **Trying the window:** run `target/release/coldplate --demo` (a made-up
  device). `--snapshot file.png --page fans --zoom 150 --design light`
  saves a picture of a page and exits. Run the real window only from an
  installed package. Started from the source tree, it would start a second
  service.
- **In the pull request**, say what you tested on real hardware and what
  you couldn't, and whether a tool such as an AI model wrote part of it.

## Looks, words and keys

Coldplate follows the [KDE Human Interface
Guidelines](https://develop.kde.org/hig/), and where KDE and GNOME
disagree, KDE wins. In short:

- **Capitalisation:** title case for buttons, headings, navigation, page
  titles and menu items; sentence case for sentences, notes, tooltips,
  check boxes and switches, radio buttons, choices in a list, and labels
  in front of a field.
- **Typeface:** Noto Sans only, Plasma's own, at the size the desktop's
  font has. Sizes in the `.slint` files are for 12 px text; the window is
  scaled to the desktop's text size and the zoom.
- **Colours:** the theme's tokens in `ui/theme.slint`, never a colour of
  your own. In Automatic, they come from the Plasma colour scheme.
- **Keys:** KDE's standard shortcuts; new ones go into
  `src/shortcuts.rs`, where they can be changed in Settings.
- **Every control** can be reached with Tab, used with the keyboard and
  read by a screen reader.

Chosen on purpose against KDE's guidelines: the service's tray icon is
always shown and stays when the window is closed, the window has its own
Light and Dark choice besides Automatic, and the typeface stays Noto Sans
whatever font the desktop uses.

## Licence

Coldplate is under the GNU General Public License, version 3 or later. Your
own work in a contribution is under the same licence. Material from
elsewhere keeps its own licence, which must be one of those in the table
above.
