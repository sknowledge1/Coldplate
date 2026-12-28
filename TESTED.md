# What has been tested

Each badge covers only the checks listed beside it. See the
[full test notes](#test-notes) for limits, failures and checks still needed.

## Tested on real hardware

| Device and firmware | Evidence | What we checked |
|---|---|---|
| **OCTO**<br>1021 | ![Hardware tested][hardware] | A spare fan on output 8 ran on presets and a curve. We checked start boost, speed, current and the no-speed flag. |
| **QUADRO**<br>1034 | ![Readings verified][readings] | All four presets matched the reported settings on one unit. Coldplate has never written to a real QUADRO. |
| **aquaero 6 PRO**<br>2009, 2104 | ![Readings verified][readings] | Coldplate read both units. Only the unit on firmware 2104 showed the two temperature differences. Its owner also tried software sensors with the Flatpak. |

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

| Part | Tested |
|---|---|
| AMPINEL | Two simulated monitors sent [544-byte USB reports](docs/devices/ampinel-protocol.md) with all ten readings. Both types need a hardware check. |
| aquaero raw outputs | Recorded reports supplied LED, relay and power output values. Channel order, units and relay state need a live test. |
| aquaero aquabus pumps | Simulated only. No captured report had an aquabus pump, so a live pump test is missing. |
| aquaero curve points | Simulated only: single and shared curves, aquabus slots, limits, spacing and exact undo. Firmware limits, fan response and persistence need hardware tests. |
| aquaero PID targets | Simulated only: all eight targets, shared groups, aquabus slot 8 and undo after a restart. Firmware limits, fan response and persistence need hardware tests. |
| aquaero fan assignments | Simulated only: moves between presets, curves and PID controllers, refusals and exact undo. Firmware acceptance, fan response and persistence need hardware tests. |
| aquaero software sensors | In [#192](https://github.com/sknowledge1/Coldplate/issues/192) an owner tested Coldplate 0.8.0 (Flatpak) on a 6 PRO (2104). Sensor 8 followed a processor temperature. No controller read it. Sensor 6 took a value calculated from two fan speeds. Three QUADRO fans followed curve 2 at idle and under CPU load. Both sensors returned to 50 °C after sending stopped in [separate tests](docs/devices/aquaero-protocol.md#report-0x07-software-sensors). With 0.10.0 three sensors fed two PID controllers and curve 2 at idle, and curve 2 followed sensor 6 again after a system restart. In [#144](docs/devices/aquaero-protocol.md#virtual-sensors-as-pid-sources) both fans on PID controllers ran at 100% while nothing was sent and their sensors read the 50 °C fallback. In [a later test](https://github.com/sknowledge1/Coldplate/issues/192#issuecomment-8158656891) sensor 8 alone stopped being sent. It held its value for its 60 s timeout, then read its fallback, and sensors 1, 2 and 6 went on. The radiator fans' move to the fallback and other firmware still need tests. |
| aquaero curve start temperature | Simulated only: single and shared curves, aquabus slots, limits, lost inputs and exact undo after a restart. Firmware limits, fan response, the wait after a restart and persistence need hardware tests. |
| aquaero 4.00 aquabus | Simulated only. No real aquaero 4 was tested. The connected devices, transmission error, pump current, voltage, power and tubemeter level need comparison with the device. These readings cannot confirm that a pump is running. |
| aquaero 4.00 flow settings | Simulation only. No real aquaero 4 was tested. The [pulse counts, display unit and use of fan output 4](docs/devices/aquaero-protocol.md#aquaero-4-flow-settings) need comparison with the device. The second reading’s scale is unknown. |
| aquaero 4.00 profiles | Simulation only. No real aquaero 4 was tested. The active profile and changes made on the device need comparison with its display. Coldplate cannot load or copy a profile on this model. |
| aquaero 4.00 sensor names | Simulated only: rename, save, a power cut, a dropped and an unconfirmed save, undo after a restart, a profile switch, the wait after a start, and refusals before the change and before the save. No real aquaero 4 was tested. Whether it takes a change or a save, keeps a name without power, ends a short name with zeros and reports its save memory as busy remains unverified. |
| aquaero 4.00 [heat measurements](docs/devices/aquaero-protocol.md#aquaero-4-heat-measurements) | No real aquaero 4 was tested. Both watt readings, their sensor assignments and missing readings need comparison with the display. Watts cannot confirm flow. |
| aquaero timeout and fallback | An owner changed both on sensor 8 of a 6 PRO (2104) with [Coldplate 0.10.0](docs/devices/aquaero-protocol.md#report-0x07-software-sensors). They read back and were still there after a system restart. Nothing read the sensor. Later the timeouts of sensors 1 and 2, which two radiator fans follow, went from 300 to 60 s, and **Restore Previous** [switched sensor 8 between 60 and 90 s](https://github.com/sknowledge1/Coldplate/issues/192#issuecomment-8158656891). Simulated only: the fallback changed alone, an aquaero 5, exact undo after a restart and a write blocked by a changed report. The limits of 30 to 3600 s and 0 to 100 °C are Coldplate's own. |
| aquaero controllers | Three [settings reports](docs/devices/aquaero-protocol.md#controllers-and-presets) supplied curves, PID controllers and their fans. The curve display and the tracing of software sensors need live checks. |
| aquaero virtual sensors | In [#144](docs/devices/aquaero-protocol.md#virtual-sensors-as-pid-sources) an owner changed PID sources on the front panel of a 6 PRO (2104). Coldplate 0.7.0 showed both temperature differences, and two fans responded. Tried at idle and light use only. No Coldplate writes or check after power removal. |
| aquaero 4.00 | Simulation used other projects’ [report layout](docs/devices/aquaero-protocol.md#aquaero-4). No hardware test. Readings, flow unit, stored set power, fan modes, sensor assignments, control temperatures, alarm switches, limits, flags, shutdown times, stored alarms, [clock, relay state, switching times and key lock](docs/devices/guide/aquaero.md#aquaero-4-timer) and report intervals remain unverified. Coldplate uses set power for display, logs and notices, never to control fans or LED strips. |
| aquastream XT | Simulated only, with the [firmware 1017 layout](docs/devices/aquastream-xt-protocol.md) from another project. USB serial formats and the three editions need hardware tests. |
| aquastream XT settings | Simulated only: replies of 51, 52 and 66 bytes and refusal of other lengths. The [layout](docs/devices/aquastream-xt-protocol.md#settings-feature-report-0x06), the real reply length and the pump mode bits need a hardware check. |
| aquastream XT fan power | Simulated only: power changes, undo after a restart, **Restore Original** and refusals. Only byte `0x1B` changed. No write has reached a real pump. |
| aquastream ULTIMATE | Simulated only: 15 fields, missing values and Linux fallback. The [firmware 1011 sample](docs/devices/aquastream-protocol.md) came from another project. Serial numbers, timing, pressure, flow and the units of fan torque and output need a hardware check. |
| D5 NEXT controller speed | Simulated only. The pump's presets and typed fields match a recording of the Windows software. For the fan only the two fastest were recorded. No real pump tested. |
| D5 NEXT alarms and display | Simulated only. The coolant alarm limit goes up to 100 °C, as recorded, while the pump is rated for 50 °C. The places match a recording of the Windows software, except the inverted display, which is assumed from the high flow NEXT. No real pump tested. |
| D5 NEXT names | Simulated only: all 14 names, refused characters, undo after a restart, a lost reply, a failed save, a backup, a profile switch and an older service. The places match a recording of the Windows software. No real pump tested. |
| farbwerk | Simulated only, with a [firmware 1009 sample](docs/devices/farbwerk-usb-protocol.md) from another project. Input modes and colours need physical checks. |
| farbwerk 360 USB readings | Simulated only: four temperatures, 16 software sensors and firmware. The slot layout needs a hardware check. |
| high flow USB and mps flow | Simulated only, from [other projects' samples](docs/devices/highflow-usb-protocol.md) on firmware 1012 and 1014. Explicit USB names, serial formats and reply lengths need physical checks. |
| high flow NEXT USB readings | Simulated only. Another project's recording shows which flow includes corrections. This has not been checked on a meter. |
| LEAKSHIELD sources | Simulated only: speed from both aquastream models and flow from the ULTIMATE, high flow USB and mps flow, over USB and Linux. The pump speed unit and pressure response need hardware checks. |
| LEAKSHIELD | Simulated only: readings, pressure comparisons, a serial mismatch and sending. The meaning of the four pressure diagnostics needs a hardware check. |
| OCTO output 8 | On a real OCTO a spare fan ran at several presets and on a curve fed by software sensor 16. Start boost, speed, current and the no-speed flag were checked. Settings and names were restored byte for byte. |
| OCTO flow | No flow meter was connected to a real OCTO. On 1019 and 1021 the scale agrees with the Windows software. On 1020 it follows another project's recording and disagrees with that software. The scales and the unit of the alarm limit on 1020 need a hardware check. |
| OCTO window | On a real OCTO 1021 the service changed the name of the empty output 8 and put it back. Both names were read back. In the window, simulated only: typing names, fan power, offsets, flow correction, profiles, LED colours and refused writes. Physical LEDs were not compared with the preview. |
| OCTO selection | Simulated only: two units, a swapped USB path, unclear identities and a switch with an OCTO open. Whether the USB and status serials agree, and that switch, need a hardware check. |
| OCTO screen lighting | 18 greys matched a Windows recording on a virtual OCTO. X11 and a mock portal were tried. Real portals, Flatpak capture and physical LEDs are untested. |
| OCTO sound effects | Packets match what the Windows software sent to a simulated OCTO. Gain and filter triggers are approximate. No physical LEDs yet. |
| Controller override | On output 8 of a real OCTO 1021, with no fan connected, offsets and scales gave the expected power, set directly or from input values. The power is what the OCTO reported. Coldplate refused values out of range. A normal stop released linked parts. The baseline was restored. Profile changes, holding temperatures and Home Assistant wakes were simulated only. |
| poweradjust 3 | Simulated only, with the [firmware 1010 layout](docs/devices/poweradjust3-protocol.md) from another project. Physical reply lengths, serial numbers, the output byte and edition differences remain unverified. |
| QUADRO readings | Coldplate read firmware 1034 in [#142](https://github.com/sknowledge1/Coldplate/issues/142) and [#144](https://github.com/sknowledge1/Coldplate/issues/144). In #142 the four presets matched the status. Coldplate has never written to a real QUADRO. |
| QUADRO fan settings | Simulated only: presets, two units, stale settings, a lost connection and undo after a restart. The window's reads and writes need hardware checks. |
| QUADRO Automatic Setup | Simulated only: preview, refusal of low power and an exact restore. Hardware behaviour and the comparison with the Windows software remain open. |
| QUADRO fan readings | Simulated only: fallback after an expired reading, missing and zero output, both report lengths and silence. This view needs a hardware test. |
| QUADRO lighting | Simulated only: moving, copying, adding, changing and removing effects, with exact undo. The animation records come from firmware 1028 only. No hardware write yet. |
| QUADRO XML comparison | Tried with made-up XML only. No owner's backup or hardware test yet. |
| QUADRO aquabus | Recorded readings from #68 and #144 linked QUADRO fans 1–4 to aquaero fans 5–8. Address changes were simulated only. No hardware write or live check of a connected aquaero yet. |
| QUADRO calibration and backups | Simulated only: a restore on the right unit and a refusal on the other. All 16 flow rates come from the OCTO and are unverified here. No hardware test yet. |
| [Device collector](https://github.com/sknowledge1/Coldplate_collector) | The AppImage read a real aquaero and QUADRO and copied a real OCTO 1021 on Linux. On Windows it copied only simulated devices. The Flatpak's sharing button was tried with made-up devices on X11 and Plasma Wayland. In a Fedora 45 Plasma virtual machine, a Flatpak without the host permission downloaded it from a stand-in for GitHub and read a simulated OCTO. With no device in reach, `coldplate --collect` downloaded 0.8.0 from GitHub on Linux, also in place of 0.7.0. No store's own build was tried. GNOME and a real browser are untested. |
| [Collector tests](https://github.com/sknowledge1/Coldplate_collector#tests) | On a real OCTO 1021 with six fans and a D5 pump, all tests ran beside the service. In the pump test, the pump had no signal for ten seconds and kept running at full speed, so a pump that stops was only simulated. Otherwise it stayed at 20 % or more. Settings and names were equal afterwards. An owner ran tests on a real OCTO 1020 and high flow NEXT 1017. The OCTO's ended early at 45 % pump power, for a reason not confirmed. Other models, power loss and killed runs were simulated only. On the D5 NEXT and QUADRO nothing went below 60 %. |
| [Collector sending](https://github.com/sknowledge1/Coldplate_collector#sending) | A stand-in for GitHub checked every step. Two owners sent four pull requests from the collector with their own GitHub login. The upload in the browser was not tried on GitHub. |
| Direct writes beside the service | Tried with stand-ins. That `override` and `restore` use the shared check was only read in the code. On a real device file only the locks were checked, and no request was sent. |
| Spacing between programs | Tried with stand-ins, including stuck, killed and refused programs. On the OCTO's device file only locks and time stamps were checked, and no request was sent. |
| Delayed CLI saves | Stand-ins checked that a changed or unread report is not saved. Each device's own check has no stand-in. After its save the OCTO's settings are not read: no hardware has shown that read to be safe. No hardware test. |
| OCTO service copies and saves | On a real OCTO 1021 the service kept a copy before each of four writes. Settings and names matched the baseline afterwards. Failures and lost devices were simulated only. Still open: does restarting a real OCTO keep its device file open, as the stand-ins assume? Do the reads before a save fit the 5 s the service may delay sleep? |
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
