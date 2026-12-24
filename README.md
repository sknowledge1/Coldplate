<div align="center">

<img src="assets/icons/flow-window/copper/hicolor/128x128/apps/io.github.sknowledge1.Coldplate.png" alt="Coldplate icon: a copper water block with coolant flowing behind a window" width="128" height="128">

# Coldplate

**Independent Linux fan and pump control for compatible Aqua Computer hardware.**

[![Licence: GPL-3.0-or-later](https://img.shields.io/badge/licence-GPL--3.0--or--later-blue)](LICENSE)
![Platform: Linux](https://img.shields.io/badge/platform-Linux-informational)
![Status: beta](https://img.shields.io/badge/status-beta-orange)
![Tested on: OCTO](https://img.shields.io/badge/tested%20on-OCTO-success)

[![Download the AppImage](https://img.shields.io/badge/Download-AppImage-2ea44f?style=for-the-badge&logo=linux&logoColor=white)](https://github.com/sknowledge1/Coldplate/releases/download/v0.8.0/Coldplate-0.8.0-x86_64.AppImage)
[![Download the Flatpak](https://img.shields.io/badge/Download-Flatpak-4a90d9?style=for-the-badge&logo=flatpak&logoColor=white)](https://github.com/sknowledge1/Coldplate/releases/download/v0.8.0/Coldplate-0.8.0.flatpak)

[Install](#install) ·
[User guide](docs/01_user-guide.md) ·
[Privacy](docs/05_telemetry.md#how-to-turn-it-off) ·
[Devices](#supported-devices) ·
[How it works](#how-it-works) ·
[Device collector](collect_devices/README.md) ·
[Help out](#help-out) ·
[Independent](#independent)

<a href="docs/screenshots/main-window.png"><img src="docs/screenshots/main-window.png" alt="Coldplate's main window with an overview page" width="800"></a>

<a href="docs/screenshots/fans.png"><img src="docs/screenshots/fans.png" alt="A fan and its curve" title="Fans and curves" width="160"></a>
<a href="docs/screenshots/overview-page.png"><img src="docs/screenshots/overview-page.png" alt="An overview page" title="Overview pages" width="160"></a>
<a href="docs/screenshots/automation.png"><img src="docs/screenshots/automation.png" alt="The automation block editor" title="Automation" width="160"></a>
<a href="docs/screenshots/data-log.png"><img src="docs/screenshots/data-log.png" alt="The data log chart" title="Data log" width="160"></a>

<sub>Demo mode (<code>coldplate --demo</code>), with a made-up OCTO. Click a picture to see it full size.</sub>

</div>

> [!IMPORTANT]
> **[Independent](#independent) and community-made:** not made or
> supported by Aqua Computer GmbH & Co. KG.

## What it does

- 🌀 **Fans and pumps:** power presets, target temperatures or dragged
  curves.
- 🌡️ **Your loop:** temperatures, flow, fan speeds and alarms, live and as
  history.
- 🖥️ **Fans that follow your PC:** processor and graphics card temperatures
  feed the curves. Tested with AMD and NVIDIA; Intel should work.
- 📊 **Overview pages** with gauges, charts and bars, also on the desktop.
- 🧩 **Automation:** virtual sensors, alerts by notification, e-mail or MQTT,
  profiles switched by rule or hotkey.
- 🏠 **[Home Assistant](https://github.com/sknowledge1/Coldplate_HA)**
  reads values and alarms in your network. You can let it choose profiles,
  set inputs and send readings such as room temperature.
- 🌐 **[Web page](docs/01_user-guide.md#web-page)** for a phone or another
  computer in your network. It shows readings and changes fans. Off by
  default.
- 💡 **RGBpx lighting**, data logs, tray icon, light and dark designs,
  English, German ([corrections welcome](docs/07_translating.md#correcting-a-translation)).

By default, Coldplate sends [anonymous telemetry](docs/05_telemetry.md)
on first start and weekly. [Opt out before launch](docs/05_telemetry.md#how-to-turn-it-off)
or in **Settings → Privacy**.

> [!WARNING]
> **Coldplate controls cooling hardware.** A wrong setting can stop a fan or
> pump; use it at your own risk, without any warranty. Give your pump a
> safe minimum *and* fallback power, and switch on *Never go below the
> minimum* (it does not cover the fallback power). After a power cut the
> OCTO has started with older settings: let the service start at login to
> put your profile back.

## Supported devices

| Device | What Coldplate does |
|---|---|
| **OCTO** | Fan and pump control, in the window and from the command line |
| QUADRO | An overview page, live readings, fan control, software sensors, calibration, six RGBpx effects, channel names and settings backups for each QUADRO in the window. Writes still need a hardware test. |
| high flow NEXT | Live USB readings, overview pages, volume counter, sensor calibration, alarms, signal output, display, RGBpx, channel names and backups in the window. Change standby, the LED current limit and the aquabus address too. Writes still need a hardware test. |
| AMPINEL | Compare six channel currents. Read total power, total current, voltage and hotspot temperature over USB. No alarms or settings. |
| farbwerk USB | Compare four temperature inputs and see red, green and blue levels on four outputs. Includes an overview for each controller. No lighting changes yet. |
| farbwerk 360 | Read four temperatures, 16 software sensors and firmware over USB. Chart temperatures, adjust offsets, edit existing RGBpx controllers and back up settings. Based on [other projects’ work](CREDITS.md) |
| D5 NEXT | An overview page for each pump. Set the pump and fan controllers, flow mode, power limits, alarms, display and RGBpx lighting. Switch between four profiles. Calibrate the coolant sensor. Back up and restore these settings. Read USB values. Writes still need a hardware test. |
| aquaero 5 and 6 | Monitor several controllers at once. Each has its own overview and settings. See aquabus pump readings by slot. The window can edit one controller. The others are read-only. Check the four local outputs and their limits, modes and shared controllers. View curves, PID targets, two-point sources, presets and software sensor fallbacks. Send computer readings to its eight software sensors. See which controllers drive local fans and aquabus slots 5 to 12, and which software sensors they read. Review and undo a DC or PWM change. Adjust a preset, PID target or curve point for one to four local fans. Review the affected fans before changing power or temperature. These changes still need hardware tests. The direct speed command changed no output on firmware 2104. |
| LEAKSHIELD | An overview page for each device. Corrected pressure, raw readings, limits, reservoir fill and rates of change over USB. Send live pump speed and flow |
| aquastream ULTIMATE | A page for each pump. Read temperatures, flow, pressure, speeds, electrical readings and raw fan torque and output over USB. No settings yet. |
| aquastream XT | A page for each pump. Check current and maximum pump speed, fan speed and output, voltages, estimated pump current and three temperatures over USB. Some readings depend on the edition. Change manual fan power in the window. Other settings are read-only. |
| poweradjust 3 | A page for each controller. Read fan speed, voltage, current, flow and both temperatures over USB. No settings yet. |
| high flow USB and mps flow | Flow, two temperatures and an overview. Direct USB needs an explicit meter name and serial number. For devices named only MPS, use the Linux readings. No calibration yet. |
| farbwerk | Live sensors in the window when the Linux driver supplies them |
| VISION | Recognised |
| aquaero 4, aquaduct mark II to V, tubemeter and multiswitch | USB details only. Each pair of aquaduct generations shares an ID. A multiswitch needs an explicit product name. |

Choose **Sensors** to see available readings from USB or the Linux driver.
Add readings to pages or logs.
The goal is what the Windows software does, in a window that looks and
works the same. How far each device is, and what was tested on real
hardware: [TESTED.md](TESTED.md). Not built yet:
[the user guide](docs/01_user-guide.md#not-there-yet).

## Install

Download the 0.8.0 beta above or from the
[Releases page](https://github.com/sknowledge1/Coldplate/releases).

```sh
chmod +x Coldplate-0.8.0-x86_64.AppImage && ./Coldplate-0.8.0-x86_64.AppImage
# or
flatpak install --user Coldplate-0.8.0.flatpak
```

Allow access to the device once (asks for your password):

```sh
./Coldplate-0.8.0-x86_64.AppImage --install-udev-rule
```

<details>
<summary>Using the Flatpak instead?</summary>

Press **Allow Access** on the device's page, or run:

```sh
sudo tee /etc/udev/rules.d/70-coldplate.rules >/dev/null <<'EOF'
KERNEL=="hidraw*", SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0c70", TAG+="uaccess"
SUBSYSTEM=="usb", ENV{DEVTYPE}=="usb_device", ATTR{idVendor}=="0c70", TAG+="uaccess"
EOF
sudo udevadm control --reload-rules && sudo udevadm trigger
```
</details>

Then open Coldplate from the application menu. Select your device on the
left. OCTO and QUADRO have [starting pages](docs/03_page-editing.md#the-devices-starting-page).

From 0.8.0 on, the AppImage and per-user GitHub Flatpak
[update automatically](docs/01_user-guide.md#updates).
The next launch uses the new version.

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

The **device** runs the fan curves, even with Coldplate closed. Each
second the **service** samples the device and PC sensors. It feeds in
temperatures, runs automations and writes logs. The **window** uses the
service. The collector reads USB directly.

Native Rust, drawn on the GPU with [Slint](https://slint.dev). Nothing is
drawn while nothing changes (frame times:
[architecture](docs/06_architecture.md#the-window-shows-changes-before-they-are-confirmed)).

## Help out

- 🧪 **Try it** and tell us what works. Use `--demo --demo-quadros 2` for an OCTO and two QUADROs.
- 🔌 **Share one device report** on [#68](https://github.com/sknowledge1/Coldplate/issues/68)
  via **Help → Create Device Report** or the [standalone collector](CONTRIBUTING.md#help-with-a-device).
  [Request a missing control](https://github.com/sknowledge1/Coldplate/issues/new?template=device-support.yml).
  Follow work on [several devices](https://github.com/sknowledge1/Coldplate/issues/224)
  and the [QUADRO](https://github.com/sknowledge1/Coldplate/issues/225).
- 🐛 **Report a bug** in the
  [issues](https://github.com/sknowledge1/Coldplate/issues).
- ⭐ **Like it?**
  [Star the repository](https://github.com/sknowledge1/Coldplate);
  it helps others find Coldplate.
- 🛠️ **Send a pull request:** [CONTRIBUTING.md](CONTRIBUTING.md).
- 🔒 **Security problem?** Report it privately: [SECURITY.md](SECURITY.md).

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

[Build the standalone collector](collect_devices/README.md#build-from-source).

Test one or more devices with [virtual_devices](https://github.com/sknowledge1/virtual_devices).
Serve them to a VM only.

## Independent

Coldplate is not made, endorsed, sponsored or supported by Aqua Computer
GmbH & Co. KG. Ask [here](https://github.com/sknowledge1/Coldplate/issues),
not their support. If you hold rights in something that shouldn't be here,
open an issue too; it will be dealt with promptly.

- **Its own code and look:** it ships and needs no code, files, artwork or
  sounds from Aqua Computer's software. Code from other projects:
  [CREDITS.md](CREDITS.md).
- **Made for interoperability:** owners use their hardware on the system
  they choose. The [protocol notes](docs/devices/octo-protocol.md) separate
  the observed from the inferred or open.
- **Trademarks only name things.** Aqua Computer, OCTO and the other
  product names are trademarks of Aqua Computer GmbH & Co. KG, used only
  to name the hardware.

## Licence

Copyright © 2026 sknowledge1. Free software under the GNU General Public
License, version 3 or later, without any warranty. See [LICENSE](LICENSE).

- [Slint](https://slint.dev) is under the GPL version 3 only, so the
  packages are too.
- Noto Sans: SIL Open Font License 1.1
  (`crates/coldplate-ui/ui/fonts/LICENSE-NotoSans.txt`).
- Icons and sounds: made for this project, under the code's licence.
- Third-party notices for [Coldplate](THIRD-PARTY-NOTICES.md) and the
  [collector](collect_devices/source/THIRD-PARTY-NOTICES.txt).
