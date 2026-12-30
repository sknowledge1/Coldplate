# Credits

Borrowed work keeps its licence and copyright notice. See [allowed licences](CONTRIBUTING.md#licences)
and [Coldplate's crate notices](THIRD-PARTY-NOTICES.md). The
[device collector](https://github.com/sknowledge1/Coldplate_collector) keeps its own.

## Thank you

Much of the support for devices other than the OCTO, and some OCTO details, come from
[aqdctl](https://github.com/detrophy/aqdctl) by detrophy,
[open-aqua](https://github.com/lamba92/open-aqua) by Lamberto Basti and its testers, and
[aquacontrol](https://github.com/raffaele-90/aquacontrol) by Raffaele Schiavone. Thank you for sharing
your work under free licences.

Ideas taken without their code:

| Idea | From |
|---|---|
| Protected channels: `coldplatectl` asks for `--force` before changing a pump | aqdctl |
| SMART units and wear | [smartmontools](https://github.com/smartmontools/smartmontools/blob/main/drivedb/drivedb.h), [CrystalDiskInfo](https://github.com/hiyohiyo/CrystalDiskInfo/blob/master/AtaSmart.cpp), [UDisks](https://storaged.org/udisks/2026/01/30/ATA-SMART-in-libblockdev-and-UDisks.html) and [libatasmart](https://0pointer.de/public/libatasmart-0.19.tar.xz) |
| Sleep handling, and the alarm delay after waking | aquacontrol (raffaele-90) |
| One-click udev rule install | open-aqua |
| Group access in the udev rule for computers without a local seat | [liquidctl](https://github.com/liquidctl/liquidctl) |
| Stable IDs for USB sensor chips from the HID serial; a read deadline that sets a stuck chip aside | [CoolerControl](https://gitlab.com/coolercontrol/coolercontrol) |
| A pause after any refused control report | [acm-quadro](https://github.com/roadhero/acm-quadro) |

What came from these projects counts as untested until [tried](TESTED.md) on real hardware.

## Facts taken without code

| Project | Licence | Facts |
|---|---|---|
| [aqdctl](https://github.com/detrophy/aqdctl) | GPL-3.0-or-later | Notes and recordings of the OCTO and high flow NEXT, OCTO flow scale on firmware 1020 |
| Linux kernel driver `aquacomputer_d5next` | GPL-2.0-or-later | [AMPINEL input layout and units](docs/devices/ampinel-protocol.md) and what the other [device pages](docs/devices) name; least status lengths; older devices' feature reports; limits for flow pulses and sensor offsets; 200 ms between control reports; the [aquaero sensor interface](docs/devices/aquaero-protocol.md#interfaces) turned down and taken back |
| [aquacomputer_d5next-hwmon](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon), the kernel driver's own repository | GPL-2.0-or-later | What the [device pages](docs/devices) name, with their issues, pull requests and example reports; device keys and serial number display of the aquastream XT and poweradjust 3; flow labels of the D5 NEXT and high flow USB; the [aquaero not found and Secure Boot](docs/devices/aquaero-protocol.md#interfaces) (issues 111, 114, 115); [which files fetch the settings report, what the `pwmN`, `pwmN_enable` and `pwmN_mode` files set and a device refusing every control report (issue 82)](docs/devices/octo-protocol.md#beside-the-linux-driver); [mainline temperatures read unsigned](docs/06_architecture.md#what-the-computer-measures) (issue 116), the chips read the legacy way, and where `0x7FFF` goes unchecked |
| [aquacontrol](https://github.com/stefanriegel/aquacontrol) by stefanriegel | MIT | QUADRO 220-byte status, 12 V supply, profile, names layout, RGBpx strip and controller fields, colour switch captures, saving through a power cut |
| [acm-quadro](https://github.com/roadhero/acm-quadro) | MIT | QUADRO structure version, controller blocks, names, [Windows XML backup layout](https://github.com/roadhero/acm-quadro/blob/ffa946fe8f62a37fbb24977c728dbb78687136b0/Sources/QuadroKit/Backups.swift#L347-L395), saving by output report and refusals after a write |
| [quadroctl](https://github.com/TimSC/quadroctl) | BSD-3-Clause | QUADRO 12 V and profile places; start boost holds a fan without a speed signal at 100 % |
| [quadro-ctl](https://github.com/DanielRamosAcosta/quadro-ctl) | none given | QUADRO software sensor path, expiry and the sources that reach a curve |
| [aquacomputer-quadro-control](https://github.com/leoratte/aquacomputer-quadro-control) by leoratte | GPL-3.0 | QUADRO controller order, modes 3–6, factory values, [RGBpx settings](https://github.com/leoratte/aquacomputer-quadro-control/tree/1bfbe3d4400b329264bd6e1b6ca4ce6ddef4f41f/data), saving by output report |
| [liquidctl](https://github.com/liquidctl/liquidctl) | GPL-3.0-or-later | Report lengths; read errors when control reports come too fast; direct access writes without saving |
| [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) | MPL-2.0 | [aquastream XT](docs/devices/aquastream-xt-protocol.md) maximum pump frequency and fan output scale, D5 NEXT voltages and flow; high flow NEXT alarms; high flow USB report; [farbwerk USB](docs/devices/farbwerk-usb-protocol.md) report size, firmware, temperatures, RGB order and scale |
| [AIDA64 forum](https://forums.aida64.com/topic/7294-fixed-aquacomputer-farbwerk-360/#comment-31372) | none given | farbwerk USB report sizes, structure 4, firmware 1009 and sample readings |
| Public information | none given | [USB IDs and product names](docs/devices/adding-a-device.md) for aquaduct, tubemeter and multiswitch |
| [HighFlowNext](https://github.com/Bergmann89/HighFlowNext) | MIT | high flow NEXT LED data sources, brightness rule, record start, damping and conductivity places |
| [aquapx](https://github.com/hirparak/aquapx) | GPL-3.0 | D5 NEXT lighting fields and 14 effect codes, from [commit 5810f1e](https://github.com/hirparak/aquapx/blob/5810f1e/internal/aqua/d5next.go). Overlapping reads on one handle stall a device |
| [pyquaero](https://codeberg.org/shred/pyquaero) | LGPL-3.0 | aquaero structure version, status lengths, interface 2, regulation bit; bootloader version, torque and aquabus pump records |
| [aerotools](https://github.com/lynix/aerotools) and aerotools-ng | GPL-3.0 | aquaero flags and an older descriptor; aquaero 4 USB ID, [report layout](docs/devices/aquaero4-protocol.md) and missing codes |
| [Aquaero-Commandline-Tool](https://github.com/arne-fuchs/Aquaero-Commandline-Tool) by arne-fuchs | LGPL-2.1, facts only | aquaero 4 name characters, fan modes, sensor assignments, flow mode bits, set power and version scale |
| [pyaquaero](https://github.com/skeggse/pyaquaero) by Eli Skeggs | MIT | aquaero interface 2 and the direct speed report |
| [lnleakshield](https://github.com/looncraz/lnleakshield) | none given | LEAKSHIELD report length, raw pressures and correction, pressure and volume change |
| [aquacomputer_leakshield-update](https://github.com/alexth4ef9/aquacomputer_leakshield-update) | MIT | LEAKSHIELD pump and flow sent every 10 s |
| [visioncli](https://github.com/doctorbigtime/visioncli) | none given | VISION USB ID |
| [openstreamcontrol](https://github.com/catpawsniffer/openstreamcontrol) | GPL-3.0 | aquastream XT settings report, its 51-byte length and pump limits |
| [open-aqua PR 28](https://github.com/lamba92/open-aqua/pull/28) | Apache-2.0 | aquaero preset and assignment writes seen on hardware |
| [daisyloop](https://github.com/AAPPHH/daisyloop) | AGPL-3.0 | D5 NEXT target places confirmed by writes |
| [FanControl.AquacomputerDevices issue 9](https://github.com/medevil84/FanControl.AquacomputerDevices/issues/9) | LGPL-2.1, facts only | An owner's recording of poweradjust 3 output writes |
| [streamdeck-aquacomputer](https://github.com/Avarios/streamdeck-aquacomputer) | Apache-2.0 | An unconnected QUADRO output shows about 148 rpm |
| [rgb-studio](https://github.com/xdzleo/rgb-studio) | MIT | high flow NEXT busy about 300 ms after a write |
| [fan2go](https://github.com/markusressel/fan2go) | AGPL-3.0 | The HID number in hwmon names changes across reboot and replug (issue 273) |

## What was taken

| What | Where in Coldplate | Taken from | Copyright | Licence |
|---|---|---|---|---|
| high flow NEXT report layouts, limits and command frames | `crates/coldplate-proto/src/highflow/` | [aqdctl](https://github.com/detrophy/aqdctl), `7283d18` | Copyright (C) 2026 detrophy | GPL-3.0-or-later |
| high flow NEXT safety checks: signal output, USB current, alarms that would be raised at once | `crates/coldplatectl/src/highflow.rs` | [aqdctl](https://github.com/detrophy/aqdctl), `7283d18` | Copyright (C) 2026 detrophy | GPL-3.0-or-later |
| QUADRO report layouts: status, settings, fan setup and controller places, follow modes, limits | `crates/coldplate-proto/src/quadro/` | [open-aqua](https://github.com/lamba92/open-aqua), `ac7ca99` | Copyright Lamberto Basti | Apache-2.0 |
| D5 NEXT report layouts | `crates/coldplate-proto/src/d5next.rs` | [open-aqua](https://github.com/lamba92/open-aqua), `ac7ca99` | Copyright Lamberto Basti | Apache-2.0 |
| farbwerk 360 status report layout | `crates/coldplate-proto/src/farbwerk360/status.rs` | [open-aqua](https://github.com/lamba92/open-aqua), `ac7ca99` | Copyright Lamberto Basti | Apache-2.0 |
| QUADRO effect templates: six recorded LED records | `crates/coldplate-proto/src/quadro/templates.rs` | [aquacontrol](https://github.com/stefanriegel/aquacontrol), `428bcd7`, and [aquacomputer-quadro-control](https://github.com/leoratte/aquacomputer-quadro-control), `1bfbe3d` | Copyright (c) 2026 Stefan Riegel; leoratte | MIT; GPL-3.0 |
| farbwerk 360 settings layout, effect list, LED placement table, a recorded LED record | `crates/coldplate-proto/src/farbwerk360/settings.rs` | [aquacontrol](https://github.com/raffaele-90/aquacontrol), `2299824` | Copyright Raffaele Schiavone | GPL-3.0 |
| aquaero PWM and DC places and values | `crates/coldplate-proto/src/aquaero.rs` | [aquacontrol](https://github.com/raffaele-90/aquacontrol), `2299824` | Copyright Raffaele Schiavone | GPL-3.0 |
| 61 icons to choose for input values, controls and profiles, as outlines | `crates/coldplate-engine/src/icons/more.rs` (without the letter and the numbers in a circle) | [Material Icons](https://github.com/google/material-design-icons), `10ecc14`, rounded | Copyright Google LLC | Apache-2.0 |
