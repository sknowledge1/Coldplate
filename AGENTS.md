# Rules for coding agents

Coldplate is independent Linux fan and pump control for compatible Aqua
Computer hardware. Read [CONTRIBUTING.md](CONTRIBUTING.md) first; these
rules add to it.

## Devices

- Write to a real device only when asked. Before any write, save a
  baseline; afterwards restore it byte for byte.
- Never set a minimum pump speed in a test. Never test on the output that
  drives a pump.
- Never run a firmware update or a factory reset.
- Alarms only on an output nothing depends on. Stop if an alarm changes an
  output.
- Try the window with `--demo`. It uses a made-up device.

## Code

- Comments only for translators (`// i18n:`), `// SAFETY:` notes, and one
  line where the code would mislead. No doc comments but a command's help.
  `tools/lint-comments.py` checks them.
- Tests only for what is written to the device, recorded protocol bytes,
  and the pump and restart safety rules. Fuzz targets in `fuzz/` may check
  that a parser never panics; they run by hand with nightly, not in CI.
- Mark every new text the window shows for translation
  ([docs/translating.md](docs/translating.md)). Add no translation with a
  feature: leave `lang/<code>/` alone until the pass before a release.
- Cargo runs in the dev container: `tools/dev cargo …`.
- While working, run `tools/check-changed.py`. Before a push or a package
  build, run the full suite from CONTRIBUTING.md.

## Words

- Never name the manufacturer's Windows software. Say "the Windows
  software" or "the manufacturer's software". Only the XML names needed to
  read page and backup files stay in the code.
- Describe Coldplate as "independent Linux fan and pump control for
  compatible Aqua Computer hardware".
- Where the KDE and GNOME guidelines disagree, follow KDE. The window need
  not fit a 1024×600 screen.
- Docs in short sentences, each thing once; `tools/lint-docs.py` checks
  them. Leave `CHANGELOG.md` alone.

## Git and publishing

- Commit or push only when asked. Push only `main`, never with `--mirror`.
- Tags, releases and making the repository public need the owner's word.
- No real serial numbers or personal details in tracked files.
- Say in a pull request which AI model wrote part of it.
- Open nothing public for a fix that [SECURITY.md](SECURITY.md) keeps
  private. Tell the owner.
- Never write, draft or edit the Flathub manifest, its pull request or
  replies there: Flathub accepts no AI help with them. A person writes
  them.
- Subagents run at high reasoning effort.
