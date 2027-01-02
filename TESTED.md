# What has been tested

A simulation cannot confirm how a fan or pump responds. A part not listed has no recorded
hardware test, except what the OCTO page lists under
[Measured behaviour](docs/devices/octo-protocol.md#measured-behaviour). What the
[device pages](docs/devices) mark as unknown or assumed is untested too.

| Device | Evidence | On real hardware |
|---|---|---|
| **OCTO** | ![Hardware tested][hardware] | [Fan control and names](#octo) on 1021 |
| **QUADRO** | ![Readings verified][readings] | [Readings](#quadro) on 1034. Coldplate has never written to one. |
| **aquaero 5 and 6** | ![Readings verified][readings] | [Readings](#aquaero-5-and-6) on two 6 PROs (2009, 2104), software sensors on the 2104, curve points by its owner's report. LT and XT untested. |
| **D5 NEXT** (also in the ULTITUBE D5 PRO), **high flow NEXT**, **farbwerk 360**, **LEAKSHIELD**, **aquaero 4.00**, **aquastream XT** and **ULTIMATE**, **high flow USB**, **mps flow**, **poweradjust 3**, **farbwerk USB**, **AMPINEL** | ![Simulation tested][simulation] | Nothing |
| **VISION**, **aquaduct mark II, III, IV and V**, **tubemeter**, **multiswitch** | ![Detection only][detection] | Nothing, not even detection |
| poweradjust 2, farbwerk nano, VISION RGBpx, D5 pump with USB and aquabus, aqualis fill level sensor, aquaduct eco | none | Nothing. Coldplate shows at most what Linux reads. |

Own one? [Share a copy](CONTRIBUTING.md#without-a-windows-vm) to help test it.
The aquaero 4.00, aquaduct mark III and multiswitch work only with an older version of the
Windows software. Matching it is in progress for every device beyond detection:
[what's missing](docs/01_user-guide.md#not-there-yet).

[hardware]: https://img.shields.io/badge/hardware-tested-328500
[readings]: https://img.shields.io/badge/readings-verified-0075bd
[simulation]: https://img.shields.io/badge/simulation-tested-7952bb
[detection]: https://img.shields.io/badge/detection-only-6d7580

## OCTO

| Part | On a real OCTO 1021 unless stated |
|---|---|
| Output 8 | A spare fan ran at several presets and on a curve fed by software sensor 16. Start boost, speed, current and the no-speed flag were checked. Main at #883, no fan: reported power followed a water curve, limits and fallback, and two device profiles were saved and loaded. Settings and names were restored byte for byte. |
| Software sensors | Main at #883 sent sensors 1 and 9 every [unit](docs/devices/octo-protocol.md#software-sensors-selector-0x04) it uses. All read back correctly. |
| Controller override | On output 8 without a fan, offsets and scales gave the expected reported power. Out-of-range values were refused. A normal stop released linked output parts. Simulated only: releasing input offsets, profile changes, holding temperatures, Home Assistant wakes. |
| Names, copies and saves | The service renamed output 8 and put it back, with a copy before each of four writes. Failures and lost devices: simulated only. Open: whether a restart keeps the device file open and reads before a save fit the 5 s sleep delay. |
| Flow | No meter connected. The scale agrees with the Windows software on 1019 and 1021, not on 1020, where it follows another project's recording. Scales and 1020's alarm limit unit need a check. |
| The window | Simulated only: fan power, offsets, flow correction, profiles, LED colours and refused writes. |
| Choosing a unit | Simulated only. Matching USB and status serials and switching with an OCTO open need checks. |
| Lighting | Simulated only. 18 greys matched a Windows recording on a virtual OCTO. Sound packets match the Windows software, gain and filter triggers approximately. Untested: physical LEDs, real portals, Flatpak capture. |

## QUADRO

| Part | Tested |
|---|---|
| Readings | Firmware 1034 in [#142](https://github.com/sknowledge1/Coldplate/issues/142) and [#144](https://github.com/sknowledge1/Coldplate/issues/144). In #142 the four presets matched the status. |
| Settings, names, setup, calibration, backups | Simulated only. All 16 flow rates come from the OCTO and are unverified here. |
| Lighting | Simulated only. The animation records come from firmware 1028. |
| XML comparison | Made-up XML only |
| Aquabus | Recorded readings from #68 and #144 linked fans 1–4 to aquaero fans 5–8. Address changes were simulated only. |

## aquaero 5 and 6

Coldplate wrote only to the 2104 unit: software sensors, their timeout and fallback, curve points by
the owner's report, and in an early build a speed command, without effect.
[What is confirmed](docs/devices/aquaero-protocol.md#writing-and-saving).

| Part | Tested |
|---|---|
| Software sensors | In [#192](https://github.com/sknowledge1/Coldplate/issues/192) an owner fed [sensors 1, 2, 6 and 8](docs/devices/aquaero-protocol.md#tried-on-a-real-aquaero) with 0.8.0 (Flatpak) and 0.10.0. Three QUADRO fans followed curve 2 at idle and under CPU load. At idle, sensors 1 and 2 also fed the PID controllers of two radiator fans. Unsent sensors held their value until the timeout, then read the fallback. Untested: the radiator fans' move to the fallback, other firmware. |
| Timeout and fallback | Both changed on sensor 8, which nothing read, and survived a system restart. The timeouts of sensors 1 and 2, which two radiator fans follow, changed too. [**Restore Previous**](https://github.com/sknowledge1/Coldplate/issues/192#issuecomment-8158656891) worked. Simulated only: the fallback alone, an aquaero 5, undo after a restart. |
| Virtual sensors | In [#144](docs/devices/aquaero-protocol.md#virtual-sensors-as-pid-sources) an owner changed PID sources on the front panel. Coldplate 0.7.0 showed both temperature differences and two fans responded, at idle and light use. No check after power removal. |
| Controllers | Three [settings reports](docs/devices/aquaero-protocol.md#controllers-and-presets) supplied curves, PID controllers and their fans. The display needs a live check. |
| Curve points | An owner [reports](https://github.com/sknowledge1/Coldplate/issues/807#issuecomment-8185673551): after a curve point went from 20 to 5 % in 0.10.0 (Flatpak), fan 5 (QUADRO 1034, aquabus) went from 36 to 24 % and 1279 to 881 rpm. Fan and source were assigned on the front panel. The curve's sensor was not logged: a temperature change then is not ruled out. Untested: restart, other firmware. |
| Curve start and sources, PID targets, fan assignments, points on the aquaero's virtual sensors | Simulated only. Losing a sensor, firmware limits, fan response, the wait after a restart and persistence need tests. |
| Raw outputs, aquabus pumps | Channel order, units and relay state need a live test. No report had an aquabus pump. |

## Other devices

Simulated only. These need a check on hardware:

| Device | Open |
|---|---|
| aquaero 4 | Everything. Its layout comes from [other projects](docs/devices/aquaero4-protocol.md). First: whether it takes a rename and a save, keeps a name without power, ends a short name with zeros and reports its save memory as busy, and what [pulse counts, unit and fan output 4](docs/devices/aquaero4-protocol.md#flow-settings) mean. Aquabus readings cannot confirm that a pump is running, nor [watts](docs/devices/aquaero4-protocol.md#heat-measurements) the flow. |
| D5 NEXT | Everything. Pump presets, typed fields, alarm places and names match a recording of the Windows software. For the fan only the two fastest speeds were recorded. |
| aquastream XT | USB serials, the three editions, the [settings](docs/devices/aquastream-xt-protocol.md#settings-feature-report-0x06) layout, the real reply length (51, 52 and 66 bytes tried) and the pump mode bits. No write has reached a pump. |
| aquastream ULTIMATE | Serials, timing, pressure, flow, units of fan torque and output. |
| LEAKSHIELD | The pressure diagnostics, fill level, daily pump time, the pump speed unit and the pressure response to sent values |
| high flow NEXT | Which flow includes corrections (another project's recording) |
| high flow USB, mps flow | USB names, serials, reply lengths. |
| farbwerk 360 | The slot layout |
| farbwerk USB | Input modes and colours. |
| poweradjust 3 | Reply lengths, serials, the output byte, editions. |
| AMPINEL | Both types |

## The service, collector and connections

| Part | Tested |
|---|---|
| [Device collector](https://github.com/sknowledge1/Coldplate_collector) | On Linux the AppImage read a real aquaero and QUADRO and copied a real OCTO 1021. On Windows: simulated devices. A Flatpak without the host permission downloaded it from a stand-in in a Fedora 45 Plasma virtual machine. Untested: a store's own build, GNOME, a real browser. |
| [Collector tests](https://github.com/sknowledge1/Coldplate_collector#tests) | On a real OCTO 1021 with six fans and a D5 pump all tests ran beside the service. Without a signal for ten seconds the pump kept full speed (4749–4765 rpm), so a stopping pump was only simulated. Otherwise it stayed at 20 % or more. Settings and names were equal afterwards. An owner tested an OCTO 1020 and high flow NEXT 1017. The OCTO's tests ended early at 45 % pump power, where [the pump still turned](https://github.com/sknowledge1/virtual_devices/tree/main/fixtures/octo-1020): 4818 rpm at 100 %, 1504 at 50 %, 1320 at 45 %. They later read [20 l/h at 45 % and none at 44 %](https://github.com/sknowledge1/Coldplate/issues/619#issuecomment-8095918535), so low flow probably ended it. **A turning pump does not prove flow.** Simulated only: other models, power loss, killed runs. On the D5 NEXT and QUADRO nothing went below 60 %. |
| [Collector sending](https://github.com/sknowledge1/Coldplate_collector#sending) | Two owners sent four pull requests with their own GitHub login. The browser upload was not tried on GitHub. |
| Locks and spacing between programs | Stand-ins. On a real OCTO's device file only locks and time stamps were checked, no request was sent. |
| Delayed CLI saves | Stand-ins. The OCTO's settings are not read after the save: no hardware has shown that to be safe. |
| Service restart | In containers and a Fedora 45 Plasma virtual machine native, AppImage and Flatpak services came back after a crash or hang. Five crashes left them off. Once **Quit Coldplate** within 25 s of a quick login brought the Flatpak's service back. No other desktop, no real OCTO. |
| Updates by the service | An AppImage stand-in and a disposable Flatpak, no device. A bad signature was refused. Untested: waits for LEAKSHIELD feeds, screen sharing and separate OCTOs, a published release, a restart of the computer. |
| Start before login | Simulated OCTO in Fedora 45 Plasma virtual machines, all three packages. Hotkeys failed, as did **Open Coldplate** in the Flatpak's tray. Untested: real hardware, the guide's undo commands, Gaming Mode, other desktops, an encrypted home folder, a second account, sleep, updating or moving Coldplate. |
| Home Assistant | 2026.12.2 paired with `coldplate --demo`, read values, chose a profile, set an input and sent room temperature. |
| Web page | Chrome at phone and laptop sizes changed six simulated devices, with **Undo**. |

## Updating this file

Give each part at most 60 words: what ran on real hardware and its firmware, what failed and what is
open. Simulated steps belong in the pull request. A report or simulation cannot verify hardware
writes.
