# What has been tested

Every device the Windows software supports, how much of that Coldplate
does, and whether it was tried on real hardware.

| Answer | Feature parity | Tested on real hardware |
|---|---|---|
| **Yes** | Coldplate does with the device what the Windows software does, on pages that look and work the same. | Everything Coldplate does with it worked on a real device. |
| **In progress** | Coldplate reads or sets part of it, or its pages still differ. | Part of it was tried on a real device. |
| **No** | Coldplate shows at most what the Linux kernel reads. | Nothing was tried on a real device yet. |

Parity leaves out what Coldplate skips on purpose. What it skips, and
what is not built yet: [the user guide](docs/01_user-guide.md#not-there-yet).

| Device | Feature parity | Tested on real hardware |
|---|---|---|
| OCTO | In progress | In progress (1021) |
| QUADRO | In progress | In progress (1034) |
| aquaero 5 and 6 (LT, XT, PRO) | In progress | In progress (2009, 2104) |
| D5 NEXT, also in the ULTITUBE D5 PRO | In progress | No |
| high flow NEXT | In progress | No |
| farbwerk 360 | In progress | No |
| LEAKSHIELD | In progress | No |
| aquaero 4.00 | In progress | No |
| aquastream ULTIMATE | In progress | No |
| aquastream XT | In progress | No |
| high flow USB and mps flow | In progress | No |
| poweradjust 3 | In progress | No |
| poweradjust 2 | No | No |
| farbwerk | In progress | No |
| farbwerk nano | No | No |
| VISION | No | No |
| VISION RGBpx | No | No |
| AMPINEL | In progress | No |
| D5 pump with USB and aquabus | No | No |
| aqualis fill level sensor | No | No |
| tubemeter | No | No |
| aquaduct mark II, III, IV, V and eco | No | No |
| multiswitch | No | No |

The firmware numbers above identify the tested hardware.
Both aquaero units were 6 PRO models.
The aquaero 4.00, aquaduct mark III and multiswitch work only with
an older version of the Windows software.
Parts without USB, such as the Calitemp, high flow 2 and RGBpx strips,
count as part of their device.

| Part | Tested |
|---|---|
| AMPINEL | Two simulated monitors sent [544-byte USB reports](docs/devices/ampinel-protocol.md) with all ten readings. Both types need a hardware check. |
| aquaero selection | Simulated only: two units in both USB orders, unclear choices and serial masking. No hardware test. |
| aquaero followed unit | Simulated only: the first choice, a change of unit, an older window and refused choices. No hardware test. |
| aquaero overview | Simulated only: two units with 130 readings each, a stopped stream and an unplug. No hardware test. |
| aquaero raw outputs | Recorded reports supplied LED, relay and power output values. Channel order, units and relay state need a live test. |
| aquaero aquabus pumps | Simulated only. No captured report had an aquabus pump, so a live pump test is missing. |
| aquaero settings by serial | Simulated only: two units with different settings, and refused edits on the read-only one. No hardware test. |
| aquaero outputs | Simulated only: both generations, damaged reports, duplicate serials and a disconnect. No device writes. |
| aquaero fan mode | Simulated only: one changed byte, read-back, undo after a restart and blocked writes. No hardware test. |
| aquaero curve points | Simulated only: single and shared curves, aquabus slots, limits, spacing and exact undo. Firmware limits, fan response and persistence need hardware tests. |
| aquaero PID targets | Simulated only: all eight targets, shared groups, aquabus slot 8 and undo after a restart. Firmware limits, fan response and persistence need hardware tests. |
| aquaero fan assignments | Simulated only: moves between presets, curves and PID controllers, refusals and exact undo. Firmware acceptance, fan response and persistence need hardware tests. |
| aquaero fan presets | Simulated only: all 32 presets, shared groups, aquabus slot 9 and undo after a restart. No hardware test. |
| aquaero software sensors | In [#192](https://github.com/sknowledge1/Coldplate/issues/192) an owner fed software sensor 8 of a 6 PRO (2104) from a processor temperature with Coldplate 0.8.0. The sensor followed, the other seven stayed at their fallback and every output kept its percentage in the readings taken. After sending stopped it still showed the last value at 135 s and its 50 °C fallback at 302 s, with a 300 s timeout. The exact moment was not measured. No controller read the sensor. A sensor that drives fans, missing values and other firmware need a hardware test. |
| aquaero timeout and fallback | Simulated only: timeout and fallback changed alone and together on an aquaero 5 and 6, with exact undo after a restart. A changed report blocked the write. The limits of 30 to 3600 s and 0 to 100 °C are Coldplate's own. No hardware test. |
| aquaero controllers | Three [settings reports](docs/devices/aquaero-protocol.md#controllers-and-presets) supplied curves, PID controllers and their fans. The curve display and the tracing of software sensors need live checks. |
| aquaero virtual sensors | In [#144](docs/devices/aquaero-protocol.md#virtual-sensors-as-pid-sources) an owner changed PID sources on the front panel of a 6 PRO (2104). Coldplate 0.7.0 showed both temperature differences, and two fans responded. Tried at idle and light use only. No Coldplate writes or check after power removal. |
| aquaero 4.00 | Simulated only, with the [report layout](docs/devices/aquaero-protocol.md#aquaero-4) from other projects. No real aquaero 4 was tested. Its readings, flow unit, stored set power and the time between reports remain unverified. Set power is for display, logs and notices. Coldplate lets it control no fan output and no LED strip. |
| aquastream XT | Simulated only, with the [firmware 1017 layout](docs/devices/aquastream-xt-protocol.md) from another project. USB serial formats and the three editions need hardware tests. |
| aquastream XT settings | Simulated only: replies of 51, 52 and 66 bytes and refusal of other lengths. The [layout](docs/devices/aquastream-xt-protocol.md#settings-feature-report-0x06), the real reply length and the pump mode bits need a hardware check. |
| aquastream XT fan power | Simulated only: power changes, undo after a restart, **Restore Original** and refusals. Only byte `0x1B` changed. No write has reached a real pump. |
| aquastream ULTIMATE | Simulated only: 15 fields, missing values and Linux fallback. The [firmware 1011 sample](docs/devices/aquastream-protocol.md) came from another project. Serial numbers, timing, pressure, flow and the units of fan torque and output need a hardware check. |
| D5 NEXT | Simulated only: 25 readings from reports of 118 and 158 bytes, missing values, alarm bits and a serial mismatch. No real pump tested. |
| D5 NEXT backups | Simulated only: separate restores for Sensors, Pump, Fan and RGBpx, wrong files, alarms and stale reviews. No real pump tested. |
| D5 NEXT RGBpx | Simulated only: all 14 effects, colour, brightness and exact undo. No hardware test. |
| D5 NEXT pump | Simulated only: every pump field, three modes, the lowest output, refusals and undo after a restart. No real pump tested. |
| D5 NEXT fan | Simulated only: three modes, curve points, limits, refusals and undo. No real pump tested. |
| D5 NEXT controller speed | Simulated only. The pump's presets and typed fields match a recording of the Windows software. For the fan only the two fastest were recorded. No real pump tested. |
| D5 NEXT switches, speed scale and limits | Simulated only: start boost, hold minimum, the top of the speed scale and undo. The ranges match a recording of the Windows software. No real pump tested. |
| D5 NEXT coolant alarm limit | Simulated only: the 2 °C margin, a rise during the save delay and undo after a lost reply. No real pump tested. |
| D5 NEXT alarms and display | Simulated only. The places match a recording of the Windows software, except the inverted display, which is assumed from the high flow NEXT. No real pump tested. |
| D5 NEXT flow mode | Simulated only. The bytes match the same recording. A target above what the loop allows is not reached. No real pump tested. |
| D5 NEXT profiles | Simulated only: switching, renaming, saving and refusals near an alarm. The number's place matches the same recording. No real pump tested. |
| D5 NEXT calibration | Simulated only: one offset, previous and original values, alarm limits and failed saves. No real pump tested. |
| D5 NEXT flow sensor and correction | Simulated only: every sensor type, the correction, undo of an unknown pulse rate after a restart, a backup, a profile switch, an older service and the confirmation while the pump follows the flow. The pulse rates match a recording of the Windows software. No real pump or flow sensor tested. |
| D5 NEXT names | Simulated only: all 14 names, refused characters, undo after a restart, a lost reply, a failed save, a backup, a profile switch and an older service. The places match a recording of the Windows software. No real pump tested. |
| D5 NEXT settings | Simulated only: two pumps with different settings, a bad checksum and a disconnect. No real pump tested. |
| farbwerk | Simulated only, with a [firmware 1009 sample](docs/devices/farbwerk-usb-protocol.md) from another project. Input modes and colours need physical checks. |
| farbwerk 360 USB readings | Simulated only: four temperatures, 16 software sensors and firmware. The slot layout needs a hardware check. |
| farbwerk 360 backups | Simulated only: JSON backups between window and command line, and an exact raw restore. No hardware test. |
| farbwerk 360 offsets | Simulated only: both limits, a failed read-back and undo after a restart. No hardware test. |
| farbwerk 360 CLI undo | Simulated only: every CLI change was undone in the window after a restart. The current CLI requests ran only against a stand-in service. No hardware test. |
| farbwerk 360 controller copies | Simulated only: copying, removing and restoring a controller, also after a restart. No hardware test. |
| farbwerk 360 removal without a copy | Simulated only: removal, putting back from a backup and refusals. No hardware test. |
| farbwerk 360 effect copies | Simulated only: all 16 supported effects, with exact undo. The CLI's request ran only against a stand-in service. No hardware test. |
| farbwerk 360 lighting | Simulated only: ranges, effects, colours, shared LEDs and undo after a restart. No hardware test. |
| high flow USB and mps flow | Simulated only, from [other projects' samples](docs/devices/highflow-usb-protocol.md) on firmware 1012 and 1014. Explicit USB names, serial formats and reply lengths need physical checks. |
| high flow NEXT and farbwerk 360 overviews | Simulated only: separate pages for two of each, missing probes, and export and import. No hardware test. |
| high flow NEXT USB readings | Simulated only. Another project's recording shows which flow includes corrections. This has not been checked on a meter. |
| high flow NEXT calibration | Simulated only: offset, coolant type, flow table, refusals with the flow alarm on and exact undo. No hardware test. |
| high flow NEXT display | Simulated only: units, page timing, keys, menu lock, charts and undo. No hardware test. |
| high flow NEXT alarms | Simulated only: limits, actions, startup delay, signal output, a lost reading and undo. No hardware test. |
| high flow NEXT lighting | Simulated only: colours, sources, ranges, copies of 19 effects and undo. No hardware test. |
| high flow NEXT CLI settings | Simulated only: `set` changes undone in the window after a restart, a stale review and a lost reply. The current CLI requests ran only against a stand-in service. No hardware test. |
| high flow NEXT names | Simulated only: all 23 names, a failed read-back and undo after a restart. No hardware test. |
| high flow NEXT backups | Simulated only: six pages restored separately, wrong files refused and exact undo. No hardware test. |
| high flow NEXT standby | Simulated only: alarm review, missing readings, conflicting flows and undo. No hardware test. |
| high flow NEXT aquabus | Simulated only: addresses 58 to 61, a stale review and undo. No hardware test. |
| high flow NEXT USB current | Simulated only: all 16 limits, refusals and undo. No hardware test. |
| high flow NEXT volume | Simulated only: one reset per confirmation, no save, and a lost reply without a retry. No hardware test. |
| LEAKSHIELD sources | Simulated only: speed from both aquastream models and flow from the ULTIMATE, high flow USB and mps flow, over USB and Linux. The pump speed unit and pressure response need hardware checks. |
| LEAKSHIELD | Simulated only: readings, pressure comparisons, a serial mismatch and sending. The meaning of the four pressure diagnostics needs a hardware check. |
| OCTO output 8 | On a real OCTO a spare fan ran at several presets and on a curve fed by software sensor 16. Start boost, speed, current and the no-speed flag were checked. Settings and names were restored byte for byte. |
| OCTO flow | No flow meter was connected to a real OCTO. On 1019 and 1021 the scale agrees with the Windows software. On 1020 it follows another project's recording and disagrees with that software. The scales and the unit of the alarm limit on 1020 need a hardware check. |
| OCTO window | Simulated only: names, fan power, offsets, flow correction, profiles, LED colours and refused writes. Physical LEDs were not compared with the preview. |
| OCTO selection | Simulated only: two units, a swapped USB path, unclear identities and a switch with an OCTO open. Whether the USB and status serials agree, and that switch, need a hardware check. |
| OCTO reconnects | Simulated only: a replacement, a restart and an unplug. The service refused queued changes and edits based on an outdated reading. No hardware test. |
| OCTO screen lighting | 18 greys matched a Windows recording on a virtual OCTO. X11 and a mock portal were tried. Real portals, Flatpak capture and physical LEDs are untested. |
| OCTO sound effects | Packets match what the Windows software sent to a simulated OCTO. Gain and filter triggers are approximate. No physical LEDs yet. |
| Controller override | On an unused output of a real OCTO, offsets and scales gave the expected power, and a normal stop released linked parts. The baseline was restored. Profile changes, holding temperatures and Home Assistant wakes were simulated only. |
| poweradjust 3 | Simulated only, with the [firmware 1010 layout](docs/devices/poweradjust3-protocol.md) from another project. Physical reply lengths, serial numbers, the output byte and edition differences remain unverified. |
| QUADRO readings | Coldplate read firmware 1034 in [#142](https://github.com/sknowledge1/Coldplate/issues/142) and [#144](https://github.com/sknowledge1/Coldplate/issues/144). In #142 the four presets matched the status. Coldplate has never written to a real QUADRO. |
| QUADRO fan settings | Simulated only: presets, two units, stale settings, a lost connection and undo after a restart. The window's reads and writes need hardware checks. |
| QUADRO Automatic Setup | Simulated only: preview, refusal of low power and an exact restore. Hardware behaviour and the comparison with the Windows software remain open. |
| QUADRO fan readings | Simulated only: fallback after an expired reading, missing and zero output, both report lengths and silence. This view needs a hardware test. |
| QUADRO overview pages | Simulated only: two units kept separate readings and sources after a restart. No hardware test yet. |
| QUADRO software sensors | Simulated only: packets, a busy interface, missing inputs, a profile change and a restart without an OCTO. No hardware write yet. |
| QUADRO lighting | Simulated only: moving, copying, adding, changing and removing effects, with exact undo. The animation records come from firmware 1028 only. No hardware write yet. |
| QUADRO XML comparison | Tried with made-up XML only. No owner's backup or hardware test yet. |
| QUADRO channel names | Simulated only: renames, a failed read-back and undo after a restart. No hardware write yet. |
| QUADRO aquabus | Recorded readings from #68 and #144 linked QUADRO fans 1–4 to aquaero fans 5–8. Address changes were simulated only. No hardware write or live check of a connected aquaero yet. |
| QUADRO calibration and backups | Simulated only: a restore on the right unit and a refusal on the other. All 16 flow rates come from the OCTO and are unverified here. No hardware test yet. |
| [Device collector](https://github.com/sknowledge1/Coldplate_collector) | The AppImage read a real aquaero and QUADRO and copied a real OCTO 1021 on Linux. On Windows it copied only simulated devices. The Flatpak's sharing button was tried with made-up devices on X11 and Plasma Wayland. GNOME and a real browser are untested. |
| [Collector tests](https://github.com/sknowledge1/Coldplate_collector#tests) | On a real OCTO 1021 with six fans and a D5 pump, all tests ran beside the service. In the pump test, the pump had no signal for ten seconds and kept running at full speed, so a pump that stops was only simulated. Otherwise it stayed at 20 % or more. Settings and names were equal afterwards. An owner ran tests on a real OCTO 1020 and high flow NEXT 1017. The OCTO's ended early at 45 % pump power, for a reason not confirmed. Other models, power loss and killed runs were simulated only. On the D5 NEXT and QUADRO nothing went below 60 %. |
| [Collector sending](https://github.com/sknowledge1/Coldplate_collector#sending) | A stand-in for GitHub checked every step. Two owners sent four pull requests from the collector with their own GitHub login. The upload in the browser was not tried on GitHub. |
| Crash message | Tried in a container without a device. **Report a Bug** passed the filled-in address to the browser. The form itself was not opened on GitHub. |
| Direct writes beside the service | Tried with stand-ins. That `override`, `feed` and `restore` use the shared check was only read in the code. On a real device file only the locks were checked, and no request was sent. |
| Spacing between programs | Tried with stand-ins, including stuck, killed and refused programs. On the OCTO's device file only locks and time stamps were checked, and no request was sent. |
| USB identification | Simulated only: aquaero 4, aquaduct, tubemeter and multiswitch, also two with one serial. No hardware test. |
| Linux sensor pages | Simulated only: nine USB product IDs, missing values and four identical pumps. No hardware test. |
| Delayed CLI saves | Stand-ins checked that a changed or unread report is not saved. Each device's own check has no stand-in. After its save the OCTO's settings are not read: no hardware has shown that read to be safe. No hardware test. |
| OCTO service copies and saves | Simulated only. Two points need hardware. Does a real OCTO restart keep its device file open, as the stand-ins assume? How long do the reads before a save take against the 5 s the service may delay sleep? |
| Missing sources | Simulated only: a missing rule value at startup, held readings and an input that returned. |
| Service restart | In containers and a Fedora 45 Plasma virtual machine, native, AppImage and Flatpak services came back after a crash or hang. Five crashes in a row left them off. After a quick login, **Quit Coldplate** within 25 s brought the Flatpak's service back once. No other desktop and no real OCTO were tried. |
| Updates by the service | A test build updated an AppImage stand-in and a disposable Flatpak without a device, and refused a bad signature. Waits for a LEAKSHIELD feed, screen sharing and separate OCTO services were not tried in a running service. Neither was a published release or a restart of the computer. |
| Global profiles | Simulated only: a first choice, a removal and a profile waiting for its OCTO. |
| Run It Now | Simulated only: refused actions and their reasons. No shutdown was requested with a damaged state file. |
| Start before login | In a Fedora 45 Plasma virtual machine with a simulated OCTO, the guide's steps and their undo worked for all three packages. The desktop accepted no hotkeys from this service. For the Flatpak, **Open Coldplate** in the tray did nothing. Not tried: a real OCTO and Gaming Mode. |
| Hotkeys | Tried with a simulated desktop: removed and changed keys, desktop remaps and a refused profile change. |
| Hotkeys from older settings | Simulated only: an old device profile action ran once, could be removed and could not be redirected. |
| Home Assistant | Home Assistant 2026.12.2 paired with `coldplate --demo`, read values, chose a profile, set an input and sent room temperature. |
| Web page | Chrome at phone and laptop sizes changed six simulated devices by touch, mouse and keyboard, with **Undo**. No hardware test. |
| Local discovery | In an isolated network the demo answered beside a second listener and stopped when a public address appeared. |

## Updating this file

Change the [device evidence](docs/devices/support) and run
`python3 tools/regenerate.py`. Give each part at most 60 words: what ran on
real hardware and its firmware, what failed and what is still untested.
Steps tried on simulated devices belong in the pull request.
A report or simulation cannot verify hardware writes.
Keep incomplete work In progress.
