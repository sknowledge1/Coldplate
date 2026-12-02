<div align="center">

<img src="assets/icons/flow-window/copper/hicolor/128x128/apps/io.github.sknowledge1.Coldplate.png" alt="Coldplate icon: a copper water block with coolant flowing behind a window" width="128" height="128">

# Coldplate

**Independent Linux fan and pump control for compatible Aqua Computer hardware.**

[![Licence: GPL-3.0-or-later](https://img.shields.io/badge/licence-GPL--3.0--or--later-blue)](LICENSE)
![Platform: Linux](https://img.shields.io/badge/platform-Linux-informational)
![Status: beta](https://img.shields.io/badge/status-beta-orange)
![Tested on: OCTO](https://img.shields.io/badge/tested%20on-OCTO-success)

[![Download the AppImage](https://img.shields.io/badge/Download-AppImage-2ea44f?style=for-the-badge&logo=linux&logoColor=white)](https://github.com/sknowledge1/Coldplate/releases/download/v0.2.0/Coldplate-x86_64.AppImage)
[![Download the Flatpak](https://img.shields.io/badge/Download-Flatpak-4a90d9?style=for-the-badge&logo=flatpak&logoColor=white)](https://github.com/sknowledge1/Coldplate/releases/download/v0.2.0/Coldplate.flatpak)

[Install](#install) ·
[Devices](#supported-devices) ·
[How it works](#how-it-works) ·
[Help out](#help-out) ·
[Independent](#independent)

<img src="docs/screenshots/main-window.png" alt="Coldplate's main window with an overview page" width="800">

</div>

> [!IMPORTANT]
> **Coldplate is an independent, community-made project.** It isn't made,
> endorsed or supported by Aqua Computer GmbH & Co. KG. See
> [Independent](#independent).

## What it does

- 🌀 **Fans and pumps:** power presets, target temperatures, or curves you
  drag into shape.
- 🌡️ **Your loop at a glance:** temperatures, flow, fan speeds and alarms,
  live and as history.
- 🖥️ **Fans that follow your PC:** processor and graphics card temperatures
  feed the device's curves (tested with AMD and NVIDIA; Intel should work the
  same way).
- 📊 **Overview pages** with gauges, charts and bars, also on your desktop.
- 🧩 **Automation:** virtual sensors, alerts by notification, e-mail or MQTT,
  and profiles that switch by rule or hotkey.
- 💡 **RGBpx lighting**, data logs, a tray icon, light and dark designs,
  English or German.

No telemetry, no account, no cloud. The only thing Coldplate asks the
internet is whether GitHub has a new version, and you can switch that off.
The [user guide](docs/user-guide.md) lists everything.

> [!WARNING]
> **Coldplate controls cooling hardware.** A wrong setting can stop a fan or
> a pump; use it at your own risk, without any warranty. Give your pump a
> safe minimum power *and* a safe fallback power, and switch on *Never go
> below the minimum* (it does not cover the fallback power). After a power
> cut the OCTO has been seen to start with older settings: let Coldplate's
> service start at login, and it puts your profile back.

## Supported devices

| Device | Status |
|---|---|
| **OCTO** | ✅ Fan and pump control, tested on firmware 1021 |
| QUADRO, high flow NEXT, farbwerk 360 | 🧪 Settings from the command line, built from [other projects' work](CREDITS.md) and not yet tested on real hardware. Sensors the Linux kernel reads can be shown and logged. |
| D5 NEXT | 🧪 Readings and settings from the command line, only read. Sensors the kernel reads can be shown and logged. |
| aquaero | 🧪 PWM or DC per output from the command line. Sensors the kernel reads can be shown and logged. |
| LEAKSHIELD and others | 🟡 Recognised. Sensors the Linux kernel reads can be shown and logged. |

What has been tested on real hardware, and what hasn't yet:
[TESTED.md](TESTED.md).

**Not there yet:** settings pages for devices other than the OCTO, RGBpx
effects that follow sound or the screen, firmware updates and factory reset,
writing device backup files (reading them works), languages beyond English
and German, and keeping desktop-mode pages behind other windows on desktops
other than KDE Plasma.

## Screenshots

Taken in demo mode (`coldplate --demo`), with a made-up OCTO.

| | |
|:---:|:---:|
| <img src="docs/screenshots/fans.png" alt="A fan and its curve" width="400"><br>Fans and curves | <img src="docs/screenshots/overview-page.png" alt="An overview page" width="400"><br>Overview pages |
| <img src="docs/screenshots/automation.png" alt="The automation block editor" width="400"><br>Automation | <img src="docs/screenshots/data-log.png" alt="The data log chart" width="400"><br>Data log |

## Install

0.2.0 is a beta. Download it above or from the
[Releases page](https://github.com/sknowledge1/Coldplate/releases).

```sh
chmod +x Coldplate-x86_64.AppImage && ./Coldplate-x86_64.AppImage
# or
flatpak install --user Coldplate.flatpak
```

Allow access to the device once (asks for your password):

```sh
./Coldplate-x86_64.AppImage --install-udev-rule
```

<details>
<summary>Using the Flatpak instead?</summary>

Open Coldplate and press **Allow Access** on the device's page (a Flatpak
not allowed to run programs outside its sandbox shows the commands
instead), or run:

```sh
sudo tee /etc/udev/rules.d/70-coldplate.rules >/dev/null <<'EOF'
KERNEL=="hidraw*", SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0c70", TAG+="uaccess"
SUBSYSTEM=="usb", ENV{DEVTYPE}=="usb_device", ATTR{idVendor}=="0c70", TAG+="uaccess"
EOF
sudo udevadm control --reload-rules && sudo udevadm trigger
```
</details>

Then open Coldplate from your application menu. Your device appears on the
left, with a starter page of your loop's readings.

**Updates:** the AppImage updates itself. When a new version is out, a button
shows up in the navigation (and under Settings → Updates). Click it to
download the new version; Coldplate checks it against the release's
checksums, then asks before it restarts into it. AppImageUpdate works too.
The Flatpak only tells you a new version is out; install the new
`Coldplate.flatpak` the same way as the first one.

## How it works

```mermaid
flowchart LR
    cli["⌨️ coldplatectl<br/>command line"]
    device["🔧 Your device<br/>runs the fan curves"]
    service["⚙️ coldplated<br/>background service"]
    window["🖥️ coldplate<br/>the window"]
    pc["💻 Your PC's sensors"]

    cli <-- USB --> device
    device <-- USB --> service
    pc --> service
    service <-- "local socket" --> window
```

The **device** runs the fan curves itself, so they keep working when
Coldplate is closed. The **background service** is the only program that
talks to it: once a second it reads the device and your PC's sensors, feeds
temperatures to the device, runs your automations and writes the logs. The
**window** shows it all and never touches USB.

Coldplate is native Rust, drawn on the GPU with [Slint](https://slint.dev).
In its built-in benchmark on a 240 Hz 4K display it drew a frame for every
refresh; when nothing changes, nothing is drawn. More in
[docs/architecture.md](docs/architecture.md).

## Help out

Coldplate has been tested on one OCTO and one desktop, so testing and help of
any kind are very welcome.

- 🧪 **Try it** and tell us what works and what doesn't. No device? Start it
  with `--demo`.
- 🔌 **Own another Aqua Computer device?** Run `coldplatectl probe` (it only
  reads) and paste the output into a
  [device support issue](https://github.com/sknowledge1/Coldplate/issues/new?template=device-support.yml).
- 🐛 **Report a bug** in the
  [issues](https://github.com/sknowledge1/Coldplate/issues).
- 🛠️ **Send a pull request.** See [CONTRIBUTING.md](CONTRIBUTING.md).

## Build from source

You need [distrobox](https://distrobox.it); everything else is built in a
container.

```sh
git clone https://github.com/sknowledge1/Coldplate.git && cd Coldplate
tools/setup-dev-container.sh       # once
tools/dev cargo build --release
target/release/coldplate --demo    # try it with a simulated device
tools/build-appimage.sh            # or tools/build-flatpak.sh
```

## Independent

Coldplate is not made, endorsed, sponsored or supported by Aqua Computer GmbH
& Co. KG. Please don't contact their support about it;
[open an issue here](https://github.com/sknowledge1/Coldplate/issues)
instead.

- **Its own code and look.** Coldplate ships no code, files, artwork or
  sounds from Aqua Computer's software, and needs none of it to run. Code
  it takes from other open-source projects is listed in
  [CREDITS.md](CREDITS.md).
- **Made for interoperability,** so that owners can use hardware they bought
  on the operating system they choose. The protocol notes in
  [docs/devices/octo-protocol.md](docs/devices/octo-protocol.md) distinguish what was
  observed on supported hardware from what is inferred or still open.
- **Trademarks only name things.** Aqua Computer, OCTO and the other product
  names are trademarks of Aqua Computer GmbH & Co. KG, used here only to say
  which hardware Coldplate works with.

If you hold rights in something you believe shouldn't be here, please
[open an issue](https://github.com/sknowledge1/Coldplate/issues) and it will
be dealt with promptly.

## How it was made

Coldplate was built with [T3 Code](https://github.com/pingdotgg/t3code): its
code was written using a variety of AI coding agents, directed by the
maintainer and reviewed by real people, and checked against a real device.
Thank you to T3 Code's maintainers and contributors.

## Licence

Copyright © 2026 sknowledge1. Coldplate is free software under the GNU
General Public License, version 3 or later, and comes without any warranty.
See [LICENSE](LICENSE).

- The window is built with [Slint](https://slint.dev), used under the GPL
  version 3 only, so the packages are distributed under version 3.
- The typeface is Noto Sans, KDE Plasma's own, under the SIL Open Font
  License 1.1 (`crates/coldplate-ui/ui/fonts/LICENSE-NotoSans.txt`).
- The icons and sounds were made for this project and are under the same
  licence as the code.
- [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) lists every crate the
  packages are built from, with its licence.
