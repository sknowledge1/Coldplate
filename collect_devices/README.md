# Coldplate Device Collector

The collector makes one report for all connected Aqua Computer devices.
In Coldplate, choose **Help → Create Device Report** or use the button
under **System**. You can also open the window with `coldplate --collect`.
If the button is missing, use the standalone download.
**Ask for This Page** on a dimmed page opens the same report with that
page's name in it.
See [four steps with pictures](../CONTRIBUTING.md#help-with-a-device).

**View Full Report** shows the exact text. **Save As…** keeps a local copy.
The sharing button copies the text and opens [issue #68](https://github.com/sknowledge1/Coldplate/issues/68).
You decide whether to paste it and post a public comment.

The collector uploads nothing. The report includes models, firmware,
readings and selected settings where available. It omits serial numbers,
custom names, paths and raw USB reports. Leave your settings, wiring and
running software alone. Never trigger an alarm for a report.

## A copy of your devices

On Linux, the same run can also make a copy of your devices. With a copy,
we can test Coldplate on your devices without having them. The run takes
two minutes and only reads. Untick **Also make a copy of my devices** to
make the report alone.

- **Questions.** Say what hangs on each output and whether aquabus cables
  connect your devices. An output left at **Not sure** counts as a pump.
  Questions about displays, lights, sensors and cables are optional.
  **Back** on **Check Your Devices** opens them again.
- **Check.** The last page lists what the copy holds, what was replaced and
  what was left out. Neutral values stand in for serial numbers and names.
  Bytes nobody can explain yet are zero unless you include them.
- **Save.** **Save Copy…** creates a new `coldplate-copy-…` folder. It never
  changes a folder you already have. Nothing is sent.

The full recording holds your serial numbers and names. It stays in
`~/.local/state/coldplate-collect/`. Do not share it. Delete it whenever
you like.

If Linux does not let the program read your devices, it can install
[Coldplate’s USB rule](../README.md#install). Your system asks for the
administrator password once. A Flatpak cannot install the rule. Use the
standalone download there.

## If a device is missing

A partial report helps too. Try **Retry** or check
[Linux USB access](../README.md#install). You can also
[describe your device on #68](https://github.com/sknowledge1/Coldplate/issues/68).
Name the model, what it connects to and what you want to do.
Keep diagnostic output, screenshots, recordings and backups private.
Older versions may suggest sharing `coldplatectl probe` output. Keep it private.

## Optional details

Before **Create Report**, open **Add More Details**. You can use either option.

- Tick **Listen for two minutes** to observe normal use.
  Choose **Mark an Event Now** when something happens on its own.
- **Choose Backup…** reads an existing backup from the Windows software
  on your computer. Only the model, versions, item types, counts and sizes
  go into the report. **Remove Backup** leaves the outline out.
  See [which backup formats need checking](https://github.com/sknowledge1/Coldplate/issues/66).

## Terminal

Run one command. For downloads, use the folder containing the file.
Review the text before sharing.

| System | Command |
|---|---|
| Installed Coldplate | `coldplatectl collect` |
| Coldplate AppImage | `./Coldplate-x86_64.AppImage coldplatectl collect` (use your filename) |
| Coldplate Flatpak | `flatpak run --command=coldplatectl io.github.sknowledge1.Coldplate collect` |
| Standalone Linux | `./Coldplate-Collect.AppImage --cli` |
| Windows PowerShell | `.\coldplate-collect.exe --cli` |

On Linux, a run in a terminal first asks whether to make a copy too.
With its input or output in a file or pipe, it only prints the report.

Add `--demo` to try any command with made-up devices.
Keep reports marked **EXAMPLE ONLY** and copies of made-up devices for practice.

## Build from source

Use the complete Coldplate checkout. The [Windows](source/Windows) and
[Linux](source/Linux) folders contain their device readers and build scripts.
They share the [window and report code](source), Coldplate’s protocol libraries,
fonts and translations.

From the repository root on Linux, use [the development container](../README.md#build-from-source).
Both builds write to `dist/`.

- Linux needs Podman. Run `collect_devices/source/Linux/build.sh`.
- Windows needs `mingw64-gcc` and `mingw64-binutils` in the development container.
  Run `tools/dev rustup target add x86_64-pc-windows-gnu`, then
  `collect_devices/source/Windows/build.sh`. Keep `dist/coldplate-collect-licenses/`
  with the executable.

See the [licence](../LICENSE), [font licence](../crates/coldplate-ui/ui/fonts/LICENSE-NotoSans.txt)
and [third-party notices](source/THIRD-PARTY-NOTICES.txt).
