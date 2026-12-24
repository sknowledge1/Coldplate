<div align="center">

<img src="assets/icons/flow-window/copper/hicolor/128x128/apps/io.github.sknowledge1.Coldplate.png" alt="Coldplate icon" width="80" height="80">

# Coldplate

**Independent Linux fan and pump control for compatible Aqua Computer hardware.**

See why a fan speeds up and choose how it responds.
Keep your PC quiet at idle and give it more cooling as it warms up.

[Devices](#supported-devices) ·
[Download & demo](#install) ·
[User guide](docs/01_user-guide.md)

<a href="docs/screenshots/main-window.png"><img src="docs/screenshots/main-window.png" alt="Coldplate showing water temperature and fan speeds over time on a simulated OCTO" width="800"></a>

[Fans](docs/screenshots/fans.png) ·
[Overview pages](docs/screenshots/overview-page.png) ·
[Automation](docs/screenshots/automation.png) ·
[Data log](docs/screenshots/data-log.png)

</div>

## Supported devices

Coldplate is in beta. Select a model for setup tips and limits.

| Device | What you can do |
|---|---|
| [OCTO](docs/01_user-guide.md#octo) | Control fans and pumps, switch profiles and set up lighting. |
| [QUADRO](docs/devices/guide/quadro.md) | Set fan curves, use PC temperatures and adjust lighting. |
| [aquaero 5 and 6](docs/devices/guide/aquaero.md) | Monitor several units and edit fan settings on one. |
| [D5 NEXT](docs/devices/guide/d5next.md) | Adjust pump power, fan curves and lighting. |
| [aquastream XT](docs/devices/guide/aquastream-xt.md) | Check pump speed and set fan power manually. |
| [high flow NEXT](docs/devices/guide/highflow.md) | Monitor flow, calibrate sensors and set alarms. |
| [farbwerk 360](docs/devices/guide/farbwerk360.md) | Adjust RGBpx lighting and temperature readings. |
| [LEAKSHIELD](docs/01_user-guide.md#sending-to-leakshield) | Check pressure and fill level. Send pump speed and flow. |

- **Readings only** for AMPINEL, aquastream ULTIMATE, farbwerk USB,
  high flow USB, mps flow and poweradjust 3.
- **Detection only** for aquaero 4, aquaduct mark II to V, multiswitch,
  tubemeter and VISION.

We’ve tested some features on real OCTO, QUADRO and aquaero 6 controllers.
So far, we’ve only tested settings changes on a real OCTO.
See [what we tested](TESTED.md) and [what’s missing](docs/01_user-guide.md#not-there-yet).

## Install

Choose one package for the [0.7.0 beta](https://github.com/sknowledge1/Coldplate/releases/tag/v0.7.0).
To try the demo, run the commands for your package in the download folder.
The demo uses simulated devices and sends no telemetry.

### [Download the AppImage](https://github.com/sknowledge1/Coldplate/releases/download/v0.7.0/Coldplate-0.7.0-x86_64.AppImage)

Run it without installing.

```sh
chmod +x Coldplate-0.7.0-x86_64.AppImage
./Coldplate-0.7.0-x86_64.AppImage --demo
```

### [Download the Flatpak](https://github.com/sknowledge1/Coldplate/releases/download/v0.7.0/Coldplate-0.7.0.flatpak)

Install it for your user account.

```sh
flatpak install --user Coldplate-0.7.0.flatpak
flatpak run io.github.sknowledge1.Coldplate --demo
```

### Try a fan curve

In the demo, open **OCTO → Fans** and select **Fan 3**.
Scroll down to see how fan power rises with water temperature.
Drag a point up to give the fan more power at that temperature.

### Connect your device

Outside the demo, Coldplate sends [anonymous telemetry](docs/05_telemetry.md)
on first start and weekly by default. You can
[opt out before launch](docs/05_telemetry.md#how-to-turn-it-off)
or later in **Settings → Privacy**.

Close the demo. Run the AppImage without `--demo` or open the Flatpak
from your application menu. Select your device on the left.
If prompted, choose **Allow Access** and enter your password.
Open **Sensors** to check the readings.

<details>
<summary>If Coldplate can’t access your device</summary>

For the AppImage, run this once in the download folder.

```sh
./Coldplate-0.7.0-x86_64.AppImage --install-udev-rule
```

For the Flatpak, run these commands on the host.

```sh
sudo tee /etc/udev/rules.d/70-coldplate.rules >/dev/null <<'RULES'
KERNEL=="hidraw*", SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0c70", TAG+="uaccess"
SUBSYSTEM=="usb", ENV{DEVTYPE}=="usb_device", ATTR{idVendor}=="0c70", TAG+="uaccess"
RULES
sudo udevadm control --reload-rules && sudo udevadm trigger
```

See [device access](docs/01_user-guide.md#access-to-the-device) for more help.

</details>

> [!WARNING]
> **A wrong setting can stop a fan or pump.** Before changing an output,
> check what’s connected. Set safe minimum and fallback power separately.
> For OCTO curves and targets, turn on **Never go below the minimum**.
> This does not protect presets or fallback power.
> An OCTO can start with older settings after a power cut.
> Enable [startup at login](docs/01_user-guide.md#the-service) to restore your profile.

## What to try next

- **Watch your cooling.** Put temperatures, flow and fan speeds together
  on an [overview page](docs/03_page-editing.md).
- **Tune a fan.** Use a coolant, CPU or GPU temperature to control an
  [OCTO fan curve](docs/01_user-guide.md#octo).
- **Get alerts** or switch profiles automatically with
  [automation rules](docs/02_automation-behaviour.md).
- **Check your PC from another room.** Connect
  [Home Assistant](https://github.com/sknowledge1/Coldplate_HA)
  to see readings and alarms on your network.

Closing the window leaves the [background service](docs/01_user-guide.md#the-service)
running. To stop both, choose **Quit Coldplate** in the tray.

## Help out

- [Report a bug](https://github.com/sknowledge1/Coldplate/issues) or
  [request a missing control](https://github.com/sknowledge1/Coldplate/issues/new?template=device-support.yml).
- Help us support your device. Choose **Help → Create Device Report** or
  use the [standalone collector](collect_devices/README.md).
  Review the report before [sharing it](https://github.com/sknowledge1/Coldplate/issues/68).
- [Contribute code](CONTRIBUTING.md), [correct a translation](docs/07_translating.md#correcting-a-translation)
  or [report a security problem privately](SECURITY.md).

## Build from source

<details>
<summary>Build and run Coldplate with Distrobox</summary>

Install [Distrobox](https://distrobox.it), then run these commands.

```sh
git clone https://github.com/sknowledge1/Coldplate.git && cd Coldplate
tools/setup-dev-container.sh
tools/dev cargo build --release
target/release/coldplate --demo
```

Build packages with `tools/build-appimage.sh` or `tools/build-flatpak.sh`.
See the [architecture](docs/06_architecture.md) and
[collector build instructions](collect_devices/README.md#build-from-source).

</details>

## Independent

Coldplate is an open source community project. Aqua Computer GmbH & Co. KG
does not make, endorse, sponsor or support it. Please contact
[the Coldplate community](https://github.com/sknowledge1/Coldplate/issues)
for help or rights concerns.

<details>
<summary>Interoperability and trademarks</summary>

Coldplate works independently of the manufacturer’s software and includes
none of its code, files, artwork or sounds. See the
[protocol notes](docs/devices/octo-protocol.md) and [credits](CREDITS.md).
Aqua Computer, OCTO and the other product names are trademarks of
Aqua Computer GmbH & Co. KG and identify the hardware.

</details>

## Licence

Copyright © 2026 sknowledge1. Free software under the GNU General Public
License, version 3 or later, without any warranty. See [LICENSE](LICENSE).

<details>
<summary>Package licences and third-party notices</summary>

- [Slint](https://slint.dev) is under the GPL version 3 only, so the
  packages are too.
- Noto Sans is under the [SIL Open Font License 1.1](crates/coldplate-ui/ui/fonts/LICENSE-NotoSans.txt).
- Icons and sounds were made for this project under the code’s licence.
- Third-party notices for [Coldplate](THIRD-PARTY-NOTICES.md) and the
  [collector](collect_devices/source/THIRD-PARTY-NOTICES.txt).

</details>
