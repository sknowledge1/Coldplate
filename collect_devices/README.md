# Coldplate Device Collector

One report covers your connected Aqua Computer devices. Choose one download.
You can run it without installing Coldplate.

| System | Download | How to start |
|---|---|---|
| Windows x64 | [coldplate-collect.exe](https://raw.githubusercontent.com/sknowledge1/Coldplate/main/collect_devices/coldplate-collect.exe) | Double-click the file. |
| Linux x86-64 | [Coldplate-Collect.AppImage](https://raw.githubusercontent.com/sknowledge1/Coldplate/main/collect_devices/Coldplate-Collect.AppImage) | Allow the file to run in its properties, then open it outside Flatpak. |

1. Choose **Create Report**. The read-only check takes about ten seconds.
2. Untick any devices you want to leave out. The questions are optional.
   Choose **Continue**, then **View Full Report**.
3. Choose **Save As…** to keep a local copy. To share it, choose
   **Copy Report and Open GitHub**. Paste the text into
   [one public comment on #68](https://github.com/sknowledge1/Coldplate/issues/68).
   Check it before choosing **Comment**.

The collector uploads nothing. It includes models, firmware, readings
and selected settings where available. It omits serial numbers, custom
names, paths and raw USB reports. Leave your settings, wiring and
running software alone. Never trigger an alarm for a report.

## If a device is missing

A partial report helps too. Try **Retry** or check
[Linux USB access](../README.md#install). You can also
[describe your device on #68](https://github.com/sknowledge1/Coldplate/issues/68).
Name the model, what it connects to and what you want to do.
Keep diagnostic output, screenshots, recordings and backups private.
Even if Coldplate suggests sharing `coldplatectl probe` output, use the collector instead.

## Optional details

Before **Create Report**, open **Add More Details**. You can use either option.

- Tick **Listen for two minutes** to observe normal use.
  Choose **Mark an Event Now** when something happens on its own.
- **Choose Backup…** reads an existing backup from the Windows software
  on your computer. Only the model, versions, item types, counts and sizes
  go into the report. **Remove Backup** leaves the outline out.
  See [which backup formats need checking](https://github.com/sknowledge1/Coldplate/issues/66).

## Terminal

Run one command in the download folder. Review the text before sharing.

| System | Command |
|---|---|
| Linux | `./Coldplate-Collect.AppImage --cli` |
| Windows PowerShell | `.\coldplate-collect.exe --cli` |

Add `--demo` to try either command with made-up devices.
Keep reports marked **EXAMPLE ONLY** for practice.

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
  `collect_devices/source/Windows/build.sh`.

See the [licence](../LICENSE), [font licence](../crates/coldplate-ui/ui/fonts/LICENSE-NotoSans.txt)
and [third-party notices](source/THIRD-PARTY-NOTICES.txt).
