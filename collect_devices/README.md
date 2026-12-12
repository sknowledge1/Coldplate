# Coldplate Device Collector

One report covers your connected Aqua Computer devices. Choose the download for your computer.

| System | Download | How to start |
|---|---|---|
| Windows x64 | [coldplate-collect.exe](./coldplate-collect.exe?raw=true) | Double-click the file. |
| Linux x86-64 | [Coldplate-Collect.AppImage](./Coldplate-Collect.AppImage?raw=true) | Allow the file to run in its properties, then open it. |

1. Choose **Create Report**. The check usually takes ten seconds.
2. Untick any devices you want to leave out. You can skip every question.
3. Choose **Continue** and **View Full Report**. Use **Save As…** to keep a local copy.

The collector reads devices without changing settings. It leaves out serial numbers
and custom names. Nothing is uploaded automatically.

To share the report, choose **Copy Report and Open GitHub**. Paste the text into
[one public comment on #68](https://github.com/sknowledge1/Coldplate/issues/68).
Review it before choosing **Comment**.

## Terminal

On Linux, run `./Coldplate-Collect.AppImage --cli`. In PowerShell, run
`.\coldplate-collect.exe --cli`. Add `--demo` to try either command with made-up devices.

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
