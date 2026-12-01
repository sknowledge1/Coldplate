# Contributing to Coldplate

Coldplate sets up one device fully so far, the OCTO. It recognises the
other Aqua Computer devices by name and waits for people who own them.
Issues and pull requests are welcome, for devices and for everything else.

## Getting a device supported

Nobody can build support for a device they cannot plug in. If you own one
that Coldplate only recognises, this is how you can help, from the least
effort to the most.

1. **Send a report.** Run

   ```sh
   coldplatectl probe
   # from the Flatpak:
   flatpak run --command=coldplatectl io.github.sknowledge1.Coldplate probe
   ```

   It reads what each device says about itself and prints it. It writes
   nothing to any device. Open an issue with the "Device support" form and
   attach the output. It leaves out your device's serial number, so it can
   be posted as it is.

2. **Say what the numbers mean.** A report is a row of bytes. If you can tell
   which reading is which (the water temperature is 31.4 °C, fan 2 turns at
   900 rpm), write that into the issue: one report with a handful of known
   values is often enough to find where they sit.

3. **Write the code.** `docs/adding-a-device.md` describes where a device's
   report layouts, its transport and its pages go, and what the OCTO's look
   like as a model.

## What a contribution must not contain

- No recordings, dumps or screenshots in the repository. Describe what you
  measured; keep the raw material with you. Tests use made-up serial
  numbers.

## Code and other material from elsewhere

Code, pictures and texts from other projects are welcome, as long as their
licence lets Coldplate use them.

- **Fine:** MIT, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Apache-2.0,
  MPL-2.0, LGPL-2.1, LGPL-3.0, GPL-2.0-or-later, GPL-3.0, Unlicense,
  CC0-1.0 and public domain. For pictures and texts, also CC-BY-4.0 and
  CC-BY-SA-4.0.
- **Not allowed:** code with no licence at all (that means all rights
  reserved, even when it is public on GitHub), GPL-2.0-only,
  non-commercial or no-derivatives licences such as CC-BY-NC and CC-BY-ND,
  source-available licences such as BUSL and SSPL, and anything
  proprietary.
- **Not sure?** Ask in the issue or pull request before you build on it.

When you take something:

- Keep its copyright and licence notice, at the top of the file, or next
  to the part you took if you took only a part.
- Say in the pull request where it came from (a link and the commit) and
  under which licence.
- Add it to `CREDITS.md`.
- Only send what you have the right to send: your own work, or work under
  one of the licences above.

Nothing from Aqua Computer:

- No code, firmware, pictures, icons, sounds, fonts, texts or translations
  from Aqua Computer's software or website, and nothing worked out by
  decompiling or disassembling their software.
- What a device sends and accepts over USB is fine to use, however you
  learnt it: recorded on your own hardware or read in another project's
  notes. Write such facts in your own words and say where they came from.

## Changing the device's settings while you work

Coldplate writes to cooling hardware. While trying things out:

- Work on an output nothing depends on. Never experiment on the output that
  drives a pump.
- Save the device's settings first (`coldplatectl dump <folder>` for the
  OCTO) and put them back when you are done.
- Read back what you wrote and compare.

## Before you open a pull request

```sh
tools/setup-dev-container.sh        # once
tools/dev cargo fmt --all
tools/dev cargo clippy --workspace --all-targets -- -D warnings
tools/dev cargo test --workspace
python3 tools/extract-texts.py --check
```

- Tests are kept to a minimum: they guard what is written to the device,
  the recorded protocol bytes and the pump and restart safety rules. A
  change to any of those comes with a test; other changes do not need one.
  The service is tested against a stand-in for the device, without hardware.
- Comments are kept to a minimum too: translator notes (`// i18n:`),
  `// SAFETY:` notes, the copyright and licence notices of code taken from
  elsewhere, and a one-line note only where code would mislead without it.
- `target/release/coldplate --demo` runs the window against a made-up
  device. Run the real window only from an installed package: a window
  started from the source tree would start a second service.
- Say in the pull request what you tested on real hardware and what you
  could not.
- If a tool wrote part of the change, such as an AI model, say so.

## Licence

Coldplate is under the GNU General Public License, version 3 or later. By
contributing you agree that your own work in a contribution is under the
same licence. Material taken from elsewhere keeps its own licence, which
must be one of those listed above.
