# What has been tested

Each badge covers only the checks listed beside it. See the
[full test notes](#test-notes) for limits, failures and checks still needed.

## Tested on real hardware

| Device and firmware | Evidence | What we checked |
|---|---|---|
| **OCTO**<br>1021 | ![Hardware tested][hardware] | A spare fan on output 8 ran on presets and a curve. We checked start boost, speed, current and the no-speed flag. |
| **QUADRO**<br>1034 | ![Readings verified][readings] | All four presets matched the reported settings on one unit. Coldplate has never written to a real QUADRO. |
| **aquaero 6 PRO**<br>2009, 2104 | ![Readings verified][readings] | Coldplate read both units. Only the unit on firmware 2104 showed the two temperature differences. On it Coldplate also sent software sensor values and changed their timeout and fallback. No fan setting was written. |

The aquaero 5 and 6 family includes LT, XT and PRO models. Both units
tested were 6 PROs. The other models still need hardware tests.

## Tested in simulation

We tried these features with simulated devices or recorded data.
We haven't tested them on real hardware. A simulation cannot confirm how
a fan or pump will respond.

| Device | Evidence | What we checked |
|---|---|---|
| **D5 NEXT**<br>Also in the ULTITUBE D5 PRO | ![Simulation tested][simulation] | Pump and fan presets, alarms, display and names. |
| **high flow NEXT** | ![Simulation tested][simulation] | USB readings, including flow corrections. |
| **farbwerk 360** | ![Simulation tested][simulation] | Four temperatures, 16 software sensors and firmware. |
| **LEAKSHIELD** | ![Simulation tested][simulation] | Pressure readings and sending pump speed and flow. |

<details>
<summary>Show 7 more simulated device groups</summary>

| Device | Evidence | What we checked |
|---|---|---|
| **aquaero 4.00** | ![Simulation tested][simulation] | Fan settings and sensor names. |
| **aquastream XT** | ![Simulation tested][simulation] | Manual fan power and undo. |
| **aquastream ULTIMATE** | ![Simulation tested][simulation] | 15 fields, missing values and Linux fallback. |
| **high flow USB and mps flow** | ![Simulation tested][simulation] | Flow readings from sample USB reports. |
| **poweradjust 3** | ![Simulation tested][simulation] | Readings from a firmware 1010 sample. |
| **farbwerk USB** | ![Simulation tested][simulation] | Readings from a firmware 1009 sample. |
| **AMPINEL** | ![Simulation tested][simulation] | Ten readings from two simulated monitors. |

</details>

[![Testers wanted][testers]](docs/13_share-a-device.md#without-a-windows-vm)
Own one of these devices? [Share a device report](docs/13_share-a-device.md#without-a-windows-vm)
to help us test it.

## Detection only

| Device | Support | What Coldplate shows |
|---|---|---|
| **VISION** | ![Detection only][detection] | Coldplate recognises the device. |
| **aquaduct mark II, III, IV and V**, **tubemeter**, **multiswitch** | ![Detection only][detection] | USB details. |

We haven't confirmed detection on real hardware.

<details>
<summary>Devices with no dedicated support</summary>

Coldplate shows at most what Linux reads for poweradjust 2, farbwerk nano,
VISION RGBpx, D5 pump with USB and aquabus, aqualis fill level sensor
and aquaduct eco. None has a recorded hardware test.

</details>

[hardware]: https://img.shields.io/badge/hardware-tested-328500
[readings]: https://img.shields.io/badge/readings-verified-0075bd
[simulation]: https://img.shields.io/badge/simulation-tested-7952bb
[testers]: https://img.shields.io/badge/testers-wanted-ce5b12
[detection]: https://img.shields.io/badge/detection-only-6d7580

## Feature parity

Matching the Windows software is **in progress** for the devices in the
hardware and simulation tables, including the aquaero 5 and 6 family.
Some functions are missing or their pages still differ. Devices with
detection only or no dedicated support have no feature parity.

We leave out features Coldplate skips on purpose. See
[what's missing](docs/01_user-guide.md#not-there-yet).

## Test notes

The aquaero 4.00, aquaduct mark III and multiswitch work only with
an older version of the Windows software.
Parts without USB, such as the Calitemp, high flow 2 and RGBpx strips,
count as part of their device.

A part not listed here has no recorded hardware test, except what the
OCTO page lists under [Measured behaviour](docs/devices/octo-protocol.md#measured-behaviour).

| Look under | For |
|---|---|
| [OCTO](#octo), [QUADRO](#quadro), [aquaero 5 and 6](#aquaero-5-and-6), [aquaero 4](#aquaero-4), [D5 NEXT](#d5-next) | One part of that device |
| [Other devices](#other-devices) | Pumps, flow meters, LEAKSHIELD, farbwerk, poweradjust and AMPINEL |
| [The service, collector and connections](#the-service-collector-and-connections) | Updates, restarts, login, saves, Home Assistant and the web page |

### OCTO

What it does with each setting is under [Measured behaviour](docs/devices/octo-protocol.md#measured-behaviour).

| Part | Tested |
|---|---|
| Output 8 | On a real OCTO a spare fan ran at several presets and on a curve fed by software sensor 16. Start boost, speed, current and the no-speed flag were checked. Settings and names were restored byte for byte. |
| Flow | No flow meter was connected to a real OCTO. On 1019 and 1021 the scale agrees with the Windows software. On 1020 it follows another project's recording and disagrees with that software. The scales and the unit of the alarm limit on 1020 need a hardware check. |
| Window | On a real OCTO 1021 the service changed the name of the empty output 8 and put it back. Both names were read back. In the window, simulated only: typing names, fan power, offsets, flow correction, profiles, LED colours and refused writes. Physical LEDs were not compared with the preview. |
| Choosing a unit | Simulated only: two units, a swapped USB path, unclear identities and a switch with an OCTO open. Whether the USB and status serials agree, and that switch, need a hardware check. |
| Screen lighting | 18 greys matched a Windows recording on a virtual OCTO. X11 and a mock portal were tried. Real portals, Flatpak capture and physical LEDs are untested. |
| Sound effects | Packets match what the Windows software sent to a simulated OCTO. Gain and filter triggers are approximate. No physical LEDs yet. |
| Controller override | On output 8 of a real OCTO 1021, with no fan connected, offsets and scales gave the expected power, set directly or from input values. The power is what the OCTO reported. Coldplate refused values out of range. A normal stop released linked parts. The baseline was restored. Profile changes, holding temperatures and Home Assistant wakes were simulated only. |
| Copies and saves by the service | On a real OCTO 1021 the service kept a copy before each of four writes. Settings and names matched the baseline afterwards. Failures and lost devices were simulated only. Still open: does restarting a real OCTO keep its device file open, as the stand-ins assume? Do the reads before a save fit the 5 s the service may delay sleep? |

### QUADRO

Coldplate has never written to a real QUADRO.

| Part | Tested |
|---|---|
| Readings | Coldplate read firmware 1034 in [#142](https://github.com/sknowledge1/Coldplate/issues/142) and [#144](https://github.com/sknowledge1/Coldplate/issues/144). In #142 the four presets matched the status. |
| Fan settings | Simulated only: presets, two units, stale settings, a lost connection and undo after a restart. The window's reads and writes need hardware checks. |
| Automatic Setup | Simulated only: preview, refusal of low power and an exact restore. Hardware behaviour and the comparison with the Windows software remain open. |
| Fan readings | Simulated only: fallback after an expired reading, missing and zero output, both report lengths and silence. This view needs a hardware test. |
| Lighting | Simulated only: moving, copying, adding, changing and removing effects, with exact undo. The animation records come from firmware 1028 only. No hardware write yet. |
| XML comparison | Tried with made-up XML only. No owner's backup or hardware test yet. |
| Aquabus | Recorded readings from #68 and #144 linked QUADRO fans 1–4 to aquaero fans 5–8. Address changes were simulated only. No hardware write or live check of a connected aquaero yet. |
| Calibration and backups | Simulated only: a restore on the right unit and a refusal on the other. All 16 flow rates come from the OCTO and are unverified here. No hardware test yet. |

### aquaero 5 and 6

Two 6 PRO units were read, on firmware 2009 and 2104. On the 2104 unit Coldplate
wrote software sensors, their timeout and their fallback. An early build also
sent a speed command, without effect. Nothing else reached a real aquaero.
[What is confirmed](docs/devices/aquaero-protocol.md#writing-and-saving).

| Part | Tested |
|---|---|
| Software sensors | In [#192](https://github.com/sknowledge1/Coldplate/issues/192) an owner fed [sensors 1, 2, 6 and 8](docs/devices/aquaero-protocol.md#tried-on-a-real-aquaero) with 0.8.0 (Flatpak) and 0.10.0. Three QUADRO fans followed curve 2 at idle and under CPU load. At idle, sensors 1 and 2 also fed the PID controllers of two radiator fans. Unsent sensors held their value until the timeout, then read the fallback. The radiator fans' move to the fallback and other firmware still need tests. |
| Timeout and fallback | On the same unit both changed on sensor 8, which nothing read, and survived a system restart. The timeouts of sensors 1 and 2, which two radiator fans follow, changed too. [**Restore Previous**](https://github.com/sknowledge1/Coldplate/issues/192#issuecomment-8158656891) worked. Simulated only: the fallback changed alone, an aquaero 5, exact undo after a restart and a write blocked by a changed report. |
| Virtual sensors | In [#144](docs/devices/aquaero-protocol.md#virtual-sensors-as-pid-sources) an owner changed PID sources on the front panel of a 6 PRO (2104). Coldplate 0.7.0 showed both temperature differences, and two fans responded. Tried at idle and light use only. No Coldplate writes or check after power removal. |
| Controllers | Three [settings reports](docs/devices/aquaero-protocol.md#controllers-and-presets) supplied curves, PID controllers and their fans. The curve display and the tracing of software sensors need live checks. |
| Curve points | Simulated only: single and shared curves, aquabus slots, limits, spacing and exact undo. Firmware limits, fan response and persistence need hardware tests. |
| Curve start temperature | Simulated only: single and shared curves, aquabus slots, limits, lost inputs and exact undo after a restart. Firmware limits, fan response, the wait after a restart and persistence need hardware tests. |
| PID targets | Simulated only: all eight targets, shared groups, aquabus slot 8 and undo after a restart. Firmware limits, fan response and persistence need hardware tests. |
| Fan assignments | Simulated only: moves between presets, curves and PID controllers, refusals and exact undo. Firmware acceptance, fan response and persistence need hardware tests. |
| Raw outputs | Recorded reports supplied LED, relay and power output values. Channel order, units and relay state need a live test. |
| Aquabus pumps | Simulated only. No captured report had an aquabus pump, so a live pump test is missing. |

### aquaero 4

No real aquaero 4 was tested. All of this ran on simulated devices only, with
other projects’ [report layout](docs/devices/aquaero4-protocol.md).

| Part | Tested |
|---|---|
| Readings and settings | Readings, flow unit, stored set power, fan modes, sensor assignments, control temperatures, alarm switches, limits, flags, shutdown times, stored alarms, [clock, relay state, switching times and key lock](docs/devices/guide/aquaero.md#aquaero-4-timer) and report intervals remain unverified. |
| Sensor names | Rename, save, a power cut, a dropped and an unconfirmed save, undo after a restart, a profile switch, the wait after a start, and refusals before the change and before the save. Whether it takes a change or a save, keeps a name without power, ends a short name with zeros and reports its save memory as busy remains unverified. |
| Flow settings | The [pulse counts, display unit and use of fan output 4](docs/devices/aquaero4-protocol.md#flow-settings) need comparison with the device. The second reading’s scale is unknown. |
| Heat measurements | Both watt readings, their [sensor assignments](docs/devices/aquaero4-protocol.md#heat-measurements) and missing readings need comparison with the display. Watts cannot confirm flow. |
| Aquabus | The connected devices, transmission error, pump current, voltage, power and tubemeter level need comparison with the device. These readings cannot confirm that a pump is running. |
| Profiles | The active profile and changes made on the device need comparison with its display. Coldplate cannot load or copy a profile on this model. |

### D5 NEXT

No real pump was tested.

| Part | Tested |
|---|---|
| Controller speed | Simulated only. The pump's presets and typed fields match a recording of the Windows software. For the fan only the two fastest were recorded. |
| Alarms and display | Simulated only. The coolant alarm limit goes up to 100 °C, as recorded, while the pump is rated for 50 °C. The places match a recording of the Windows software, except the inverted display, which is assumed from the high flow NEXT. |
| Names | Simulated only: all 14 names, refused characters, undo after a restart, a lost reply, a failed save, a backup, a profile switch and an older service. The places match a recording of the Windows software. |

### Other devices

| Part | Tested |
|---|---|
| aquastream XT | Simulated only, with the [firmware 1017 layout](docs/devices/aquastream-xt-protocol.md) from another project. USB serial formats and the three editions need hardware tests. |
| aquastream XT settings | Simulated only: replies of 51, 52 and 66 bytes and refusal of other lengths. The [layout](docs/devices/aquastream-xt-protocol.md#settings-feature-report-0x06), the real reply length and the pump mode bits need a hardware check. |
| aquastream XT fan power | Simulated only: power changes, undo after a restart, **Restore Original** and refusals. Only byte `0x1B` changed. No write has reached a real pump. |
| aquastream ULTIMATE | Simulated only: 15 fields, missing values and Linux fallback. The [firmware 1011 sample](docs/devices/aquastream-protocol.md) came from another project. Serial numbers, timing, pressure, flow and the units of fan torque and output need a hardware check. |
| LEAKSHIELD | Simulated only: readings, pressure comparisons, a serial mismatch and sending. The meaning of the four pressure diagnostics needs a hardware check. |
| LEAKSHIELD sources | Simulated only: speed from both aquastream models and flow from the ULTIMATE, high flow USB and mps flow, over USB and Linux. The pump speed unit and pressure response need hardware checks. |
| high flow NEXT USB readings | Simulated only. Another project's recording shows which flow includes corrections. This has not been checked on a meter. |
| high flow USB and mps flow | Simulated only, from [other projects' samples](docs/devices/highflow-usb-protocol.md) on firmware 1012. Our simulated mps flow also reported 1014. Explicit USB names, serial formats and reply lengths need physical checks. |
| farbwerk 360 USB readings | Simulated only: four temperatures, 16 software sensors and firmware. The slot layout needs a hardware check. |
| farbwerk USB | Simulated only, with a [firmware 1009 sample](docs/devices/farbwerk-usb-protocol.md) from another project. Input modes and colours need physical checks. |
| poweradjust 3 | Simulated only, with the [firmware 1010 layout](docs/devices/poweradjust3-protocol.md) from another project. Physical reply lengths, serial numbers, the output byte and edition differences remain unverified. |
| AMPINEL | Two simulated monitors sent [544-byte USB reports](docs/devices/ampinel-protocol.md) with all ten readings. Both types need a hardware check. |

### The service, collector and connections

| Part | Tested |
|---|---|
| [Device collector](https://github.com/sknowledge1/Coldplate_collector) | The AppImage read a real aquaero and QUADRO and copied a real OCTO 1021 on Linux. On Windows it copied only simulated devices. The Flatpak's sharing button was tried with made-up devices on X11 and Plasma Wayland. In a Fedora 45 Plasma virtual machine, a Flatpak without the host permission downloaded it from a stand-in for GitHub and read a simulated OCTO. With no device in reach, `coldplate --collect` downloaded 0.8.0 from GitHub on Linux, also in place of 0.7.0. No store's own build was tried. GNOME and a real browser are untested. |
| [Collector tests](https://github.com/sknowledge1/Coldplate_collector#tests) | On a real OCTO 1021 with six fans and a D5 pump, all tests ran beside the service. In the pump test, the pump had no signal for ten seconds and kept running at full speed, so a pump that stops was only simulated. Otherwise it stayed at 20 % or more. Settings and names were equal afterwards. An owner ran tests on a real OCTO 1020 and high flow NEXT 1017. The OCTO's ended early at 45 % pump power, for a reason not confirmed. Other models, power loss and killed runs were simulated only. On the D5 NEXT and QUADRO nothing went below 60 %. |
| [Collector sending](https://github.com/sknowledge1/Coldplate_collector#sending) | A stand-in for GitHub checked every step. Two owners sent four pull requests from the collector with their own GitHub login. The upload in the browser was not tried on GitHub. |
| Direct writes beside the service | Tried with stand-ins. That `override` and `restore` use the shared check was only read in the code. On a real device file only the locks were checked, and no request was sent. |
| Spacing between programs | Tried with stand-ins, including stuck, killed and refused programs. On the OCTO's device file only locks and time stamps were checked, and no request was sent. |
| Delayed CLI saves | Stand-ins checked that a changed or unread report is not saved. Each device's own check has no stand-in. After its save the OCTO's settings are not read: no hardware has shown that read to be safe. No hardware test. |
| Service restart | In containers and a Fedora 45 Plasma virtual machine, native, AppImage and Flatpak services came back after a crash or hang. Five crashes in a row left them off. After a quick login, **Quit Coldplate** within 25 s brought the Flatpak's service back once. No other desktop and no real OCTO were tried. |
| Updates by the service | A test build updated an AppImage stand-in and a disposable Flatpak without a device, and refused a bad signature. Waits for a LEAKSHIELD feed, screen sharing and separate OCTO services were not tried in a running service. Neither was a published release or a restart of the computer. |
| Start before login | Simulated OCTO in Fedora 45 Plasma virtual machines only: the switch on **Service** worked for all three packages, also at the login screen. Hotkeys failed, as did **Open Coldplate** in the Flatpak's tray. Not tried: real hardware, the guide's current undo commands, Gaming Mode, other desktops, an encrypted home folder, a second account, sleep, and updating or moving Coldplate. |
| Home Assistant | Home Assistant 2026.12.2 paired with `coldplate --demo`, read values, chose a profile, set an input and sent room temperature. |
| Web page | Chrome at phone and laptop sizes changed six simulated devices by touch, mouse and keyboard, with **Undo**. No hardware test. |

## Updating this file

Give each part at most 60 words: what ran on real hardware and its
firmware, what failed and what is still untested.
Steps tried on simulated devices belong in the pull request.
A report or simulation cannot verify hardware writes.
Keep incomplete work in progress. Limit each badge to the checks beside it.
