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
[Remote](#remote) ·
[Help out](#help-out) ·
[Independent](#independent)

**Two ways to share device data**<br>
[Without a Windows VM](CONTRIBUTING.md#without-a-windows-vm) ·
[With a Windows VM](CONTRIBUTING.md#with-a-windows-vm)

<a href="docs/screenshots/main-window.png"><img src="docs/screenshots/main-window.png" alt="Coldplate's main window with an overview page" width="800"></a>

<a href="docs/screenshots/fans.png"><img src="docs/screenshots/fans.png" alt="A fan and its curve" title="Fans and curves" width="160"></a>
<a href="docs/screenshots/overview-page.png"><img src="docs/screenshots/overview-page.png" alt="The overview page of a high flow NEXT" title="Overview pages" width="160"></a>
<a href="docs/screenshots/automation.png"><img src="docs/screenshots/automation.png" alt="The automation block editor" title="Automation" width="160"></a>
<a href="docs/screenshots/data-log.png"><img src="docs/screenshots/data-log.png" alt="The data log chart" title="Data log" width="160"></a>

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

| Device | What you can do | Tested on real hardware? |
|---|---|---|
| **OCTO** | Monitor and control fans and pumps | ![Partly](docs/badges/partly.svg)<br>Fan readings and fan control |
| **QUADRO** | Monitor and control fans | ![Readings only](docs/badges/readings-only.svg) |
| **aquaero 5 and 6** | Monitor and adjust fans | ![Readings only](docs/badges/readings-only.svg)<br>6 PRO only |
| **D5 NEXT** | Control the pump and fan, set alarms, display and lighting | ![Not yet](docs/badges/not-yet.svg) |
| **aquastream XT** | Monitor the pump and set fan power manually | ![Not yet](docs/badges/not-yet.svg) |
| **high flow NEXT** | Monitor flow, set alarms, display and lighting | ![Not yet](docs/badges/not-yet.svg) |
| **farbwerk 360** | Monitor temperatures and adjust lighting | ![Not yet](docs/badges/not-yet.svg) |
| **LEAKSHIELD** | Monitor pressure and send pump speed and flow | ![Not yet](docs/badges/not-yet.svg) |
| AMPINEL, aquaero 4, aquastream ULTIMATE, farbwerk USB, high flow USB, mps flow, poweradjust 3 | Readings only | ![Not yet](docs/badges/not-yet.svg) |
| VISION, aquaduct mark II to V, tubemeter, multiswitch | Detection only | ![Not yet](docs/badges/not-yet.svg) |

Choose **Sensors** to see available readings from USB or the Linux driver.
Add readings to pages or logs.
The goal is what the Windows software does, in a window that looks and
works the same. How far each device is, and what was tested on real
hardware: [TESTED.md](TESTED.md). It also names the devices Coldplate
does not recognise yet. Not built yet:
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
left. Most devices get a [starting page](docs/03_page-editing.md#the-devices-starting-page)
at their first readings.

From 0.8.0 on, the AppImage and per-user GitHub Flatpak
[update automatically](docs/01_user-guide.md#updates).

## Remote

On a trusted network, open **Remote** in Coldplate to turn on either option.
Both are off by default.

| [Web interface](docs/01_user-guide.md#web-page) | [Home Assistant integration](https://github.com/sknowledge1/Coldplate_HA) |
|:---:|:---:|
| <a href="docs/screenshots/web-interface.png"><img src="docs/screenshots/web-interface.png" alt="Fan speeds and the top radiator fan curve in a browser" width="420"></a><br>On a laptop | <a href="docs/screenshots/home-assistant-integration.png"><img src="docs/screenshots/home-assistant-integration.png" alt="The Coldplate integration showing the Desk hub, Fan 1 and OCTO" width="420"></a><br>In Home Assistant |
| <a href="docs/screenshots/web-phone.png"><img src="docs/screenshots/web-phone.png" alt="Fan speeds, a fan curve and global profiles in the mobile browser" width="420"></a><br>On a phone | <a href="docs/screenshots/home-assistant.png"><img src="docs/screenshots/home-assistant.png" alt="Home Assistant permissions for the Normal and Quiet profiles" width="420"></a><br>In Coldplate |

## Help out

Choose one way to share a virtual copy of your devices so we can test Coldplate.

| How to contribute | Where to start | Time |
|---|---|---|
| [Without a Windows VM](CONTRIBUTING.md#without-a-windows-vm) | Open **Help → Create Device Report** in Coldplate 0.8.0 or newer, or download the collector for Linux or Windows. | 2 minutes plus optional Linux tests |
| [With a Windows VM](CONTRIBUTING.md#with-a-windows-vm) | Run the recorder on Linux. It sets up Windows and records what each control changes on the copy. | 1–3 hours, mostly automatic |

### Other ways to help

- 🧪 **Try it** and tell us what works. Use `--demo --demo-quadros 2` for an OCTO and two QUADROs.
- 🔌 [Request a missing control](https://github.com/sknowledge1/Coldplate/issues/new?template=device-support.yml).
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
