# What has been tested

Every device the Windows software supports, how much of that Coldplate
does, and whether it was tried on real hardware.

| Answer | Feature parity | Tested on real hardware |
|---|---|---|
| **Yes** | Coldplate does with the device what the Windows software does. | Everything Coldplate does with it worked on a real device. |
| **In progress** | Coldplate reads or sets part of it. | Part of it was tried on a real device. |
| **No** | Coldplate shows at most what the Linux kernel reads. | Nothing was tried on a real device yet. |

Parity leaves out what Coldplate skips on purpose. What it skips, and
what is not built yet: [the user guide](docs/user-guide.md#not-there-yet).

| Device | Feature parity | Tested on real hardware |
|---|---|---|
| OCTO | In progress | In progress |
| QUADRO | In progress | In progress |
| aquaero 5 and 6 (LT, XT, PRO) | In progress | In progress |
| D5 NEXT, also in the ULTITUBE D5 PRO | In progress | No |
| high flow NEXT | In progress | No |
| farbwerk 360 | In progress | No |
| LEAKSHIELD | In progress | No |
| aquaero 4.00 | No | No |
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

Tests ran on an OCTO with firmware 1021, a QUADRO with 1034, and two
aquaero 6 PRO with 2009 and 2104. The aquaero 4.00, aquaduct mark III and
multiswitch work only with an older version of the Windows software.
Parts without USB, such as the Calitemp, high flow 2 and RGBpx strips,
count as part of their device.

| Part | Tested |
|---|---|
| [Device collector](collect_devices/README.md) | Help and Device Details kept demo mode. `coldplatectl collect`, the Linux AppImage and the Windows EXE under Wine gave matching demo readings. The AppImage read an aquaero and a QUADRO. On Windows 11, 0.5.0 listed devices twice and read nothing. The fix needs a native check. |
| OCTO output 8 | A spare fan ran at several presets and on a curve fed by software sensor 16. We checked boost, speed, current and the no-speed flag. The original settings and names were restored byte for byte. |
| OCTO window | On a simulated OCTO the window changed and restored a name, fan power, a temperature offset, flow correction, brightness and a profile. A refused write left the previous value in place. A bad checksum on read-back left the new value unsaved. |
| OCTO selection | After a service restart, a second simulated unit received no sensor values, overrides or profile changes while the chosen one was absent. The chosen unit resumed on another USB path. Ambiguous identities, stale confirmations and failed replacement saves blocked changes. The first automatic save recovered without losing monitoring. We checked the window and CLI. USB and status serial agreement still needs a hardware check. |
| OCTO reconnects | USB stand-ins checked a replacement, a restart and an unplug with identical reports. The service refused queued changes and later edits from stale clients, even after another subscription. A fresh selection wrote and saved the name. The window dropped a pending power change and focused name drafts with simulated services on protocols 47 and 48. A queued software sensor change sent no value. A simulated web edit left fan power unchanged. No hardware test. |
| USB identification | Simulated aquaero 4, aquaduct, tubemeter and multiswitch devices checked the names in the window and probe. Two units with the same serial stayed separate by USB port. No hardware test. |
| aquaero selection | With a simulated 5 and 6, the CLI read each by serial in both discovery orders. It refused ambiguous choices and discarded results when the selected device changed. We checked serial masking in both reports. No hardware test. |
| aquaero overview | A simulated 5 and 6 each reported 130 temperature, flow and fan readings in both discovery orders. Stopping either stream cleared only its values. Unplugging the selected unit cleared shared history. The other unit kept its own history and a QUADRO kept all 48 columns. Fan cards used the selected controller’s readings and kept their titles when offline. No hardware test. |
| aquaero raw outputs | Recorded reports checked LED, relay and power output values. Simulations checked both report lengths, separate controllers and missing readings. No live test of channel order, units or relay state. |
| aquaero aquabus pumps | The demo shows speed and voltage on both models and current on the 6. Simulated USB reports checked missing fields and zero readings. The captured reports had no aquabus pump. No live pump test yet. |
| aquaero settings by serial | A simulated 5 and 6 supplied different settings in both discovery orders. The service returned each unit’s four outputs and controller bank. It refused edits on the read-only unit and discarded late reads when the roles changed. No hardware test. |
| aquaero outputs | USB stand-ins for both generations covered the four local outputs, shared presets, sensor sources and an unknown mode. We checked malformed reports, duplicate serial numbers, a disconnect during a read and a firmware change. No device writes. |
| aquaero fan mode | USB stand-ins for both generations checked one changed byte, no save command, full read-back and undo after restart. A changed report or connection, missing confirmation or failed backup blocked the write. No hardware test. |
| aquaero curve points | USB stand-ins for both generations checked one to four local fans. We changed point 1 output for single and shared curves and restored all 2707 bytes. Start above point 2 blocked the change. We changed output and temperature at points 2 to 15. At point 16 we changed temperature with output fixed at 100 %. We checked duplicate curves, spacing, Start and exact undo after switching between edits. A wrong fan group, an aquabus follower or a missing input blocked the write. Firmware limits, fan response and persistence still need hardware tests. |
| aquaero PID targets | USB stand-ins for both generations covered all eight targets and all 11 groups of two to four local fans. We checked identical controller settings, full read-back and undo after a restart. Losing the input before or after backup blocked the write. Firmware limits, fan response and persistence still need hardware tests. |
| aquaero fan assignments | Simulated aquaero 5 and 6 controllers checked moving one local fan between presets, including joining and leaving groups. Only the assignment word changed. A different group, unknown assignment, aquabus user or stale review blocked the write. We checked undo after restart. Firmware acceptance, fan response and persistence need hardware tests. |
| aquaero fan presets | USB stand-ins for both generations covered all 32 presets and all 11 groups of two to four local fans. We checked full read-back and undo after a restart. The single-fan command refused shared presets. Aquabus users, a changed report and missing confirmation blocked the write. No hardware test. |
| aquaero controllers | Three [settings reports](docs/devices/aquaero-protocol.md#controllers-and-presets) held 12 curves with 16 points each. Only one curve had a source. It drove fans 5 to 7 on aquabus. With a stand-in, the window and CLI read all 16 points, identified those slots and matched fan 8 to PID 2. Settings rebuilt from #144's documented controllers traced software sensor 1 to fan 3, sensor 2 to slot 8 and sensor 6 to slots 5 to 7. Both still need a live hardware check. |
| Linux sensor pages | The demo showed LEAKSHIELD, D5 NEXT and high flow NEXT. Simulated Linux files covered nine USB product IDs, two interfaces on one device, missing values and four identical pumps. Two pumps had no serial number. |
| AMPINEL | Two simulated monitors sent [544-byte USB reports](docs/devices/ampinel-protocol.md). We checked all ten readings, zero current, a missing hotspot, wrong serials, stale readings, sleep and unplugging. No keyboard interface was opened. Both types need a hardware check. |
| farbwerk | A [firmware 1009 sample](docs/devices/farbwerk-usb-protocol.md) supplies recorded fields for the parser tests. Two simulated controllers sent 139 and 140 bytes. We checked four temperatures, twelve RGB levels, firmware and the exclusion from direct software sensor feeds. Input modes and colours need physical checks. |
| high flow USB and mps flow | Two simulated meters returned [firmware 1012 status](docs/devices/highflow-usb-protocol.md) over USB. We checked replies of 50 and 118 bytes, missing readings, zero flow and Linux readings for a device named MPS. Explicit USB names, serial formats and reply lengths need physical checks. |
| poweradjust 3 | Two simulated controllers answered USB status requests. We checked the [firmware 1010 layout](docs/devices/poweradjust3-protocol.md), replies of 49 and 50 bytes, stopped fans, missing readings and Linux flow units. The sample's output byte `0x0D` reads 100 %, labelled unverified. Physical reply lengths, serial numbers, the output byte and edition differences remain unverified. |
| aquastream XT | Two simulated pumps answered status requests. We checked the [firmware 1017 layout](docs/devices/aquastream-xt-protocol.md), current and maximum pump speed, fan output with a stopped fan, missing readings, duplicate identities, reconnects and Linux fallback. A blocked read on one pump left the other running. USB serial formats and the three editions still need hardware tests. |
| aquastream ULTIMATE | Two simulated pumps sent 104-byte reports. We checked all 15 fields, missing values, USB order changes, sleep, stale readings and Linux fallback. The [firmware 1011 sample](docs/devices/aquastream-protocol.md) came from another project. Verify serial numbers, timing, pressure, flow and the units of fan torque and output on hardware. |
| D5 NEXT | Two USB stand-ins sent 118 and 158 bytes. We checked all 25 readings, missing values, a stopped fan, alarm bits, serial selection and both raw files. A serial mismatch cleared the USB readings and stopped a feed to a simulated LEAKSHIELD. Linux readings stayed available. |
| D5 NEXT backups | The demo and two USB stand-ins covered file previews and separate saves for Sensors, Fan and RGBpx. The window and CLI exported the same settings. We checked the full report, a restart, mismatched files, alarms, fan confirmation and stale reviews. |
| D5 NEXT RGBpx | The demo changed effect, colour and brightness. On two simulated pumps we switched off one set of LEDs and restored it. We checked the six bytes, reserved bits, undo after fan and calibration changes, restart, old clients, stale reads, backup failure and failed saves. |
| D5 NEXT fan | On two simulated pumps we changed one fan. We checked all three modes, curve points, limits and undo across a calibration. The pump controller and the second device stayed unchanged. Missing confirmation, a changed report or an alarm blocked a write. |
| D5 NEXT coolant alarm limit | The demo checked the 2 °C margin. We entered a limit in Fahrenheit in the window and restored it on a simulated pump. We checked the bytes and checksum, a rise in temperature during the save delay and undo after a lost reply and a failed second write. |
| D5 NEXT calibration | On two simulated pumps we changed one offset, restarted the service and restored the previous and original values. We checked the bytes and checksum, blocked backups, stale reviews, alarm limits, failed read-back and failed saves. No real pump tested. |
| D5 NEXT settings | Two simulated pumps returned different 809-byte reports. We compared the settings with `coldplatectl d5next get`. A bad checksum, duplicate serial or disconnect during a read prevented a result. |
| LEAKSHIELD sources | Simulated aquastream ULTIMATE and XT pumps supplied speed. The ULTIMATE, high flow USB and mps flow supplied flow. We checked USB and Linux choices, matching serial numbers across models, delayed replies and the packets sent to two simulated receivers. The pump speed unit and pressure response still need hardware checks. |
| LEAKSHIELD | Two USB stand-ins reported different pressures, rates and fill levels. The window and CLI agreed on 28 pressure comparisons, including both limits and cases they skipped. The four pressure diagnostics kept both unsigned readings and the signed average and correction. Their interpretation needs a hardware check. Missing reports or a serial mismatch cleared the USB values. Linux readings stayed available. The window and command line sent live readings to the selected stand-in. Missing input or a wrong reply stopped the feed. It stayed off after restart. |
| high flow NEXT and farbwerk 360 overviews | Two simulated meters and two controllers kept separate pages. We checked missing probes, zero readings, devices without serial numbers, a change of order and adding a copy. Both pages kept their settings through export and import. |
| high flow NEXT USB readings | Two simulated meters reported different flow values. One also had Linux readings. We checked signed temperatures, a missing external sensor, power, both supplies and the separate Linux and USB IDs. Which flow includes corrections still needs a hardware check. |
| high flow NEXT calibration | The demo changed and restored the coolant offset, coolant type and flow table. Two USB stand-ins checked device selection, firmware, alarm limits and failed read-back. The CLI refused all 22 flow calibration changes when the flow alarm was on before or after, including raw restores with `--force`. With it off, each change and its undo matched byte for byte. Undo after a service restart restored every byte. |
| high flow NEXT display | The demo set units, page timing, keys, menu lock and a chart. It refused to turn off all pages. Two USB stand-ins checked the flags and all four charts. Undo after a service restart restored every byte. An older service allowed viewing only. |
| high flow NEXT alarms | The demo changed and restored the flow alarm, buzzer, startup delay and signal output. Two USB stand-ins checked all four limits and actions. A lost reading or a drop in flow after review blocked the write. A failed read-back stopped the save. Undo after a service restart restored every byte. |
| farbwerk 360 USB readings | Two simulated controllers supplied four temperatures, 16 software sensors and firmware each. We checked signed and missing values, serial mismatches, CSV logs and recovery after sleep. Neither controller’s software slots could feed an OCTO or QUADRO directly. The slot layout still needs a hardware check. |
| farbwerk 360 backups | The window and command line exchanged JSON backups on two USB stand-ins. They restored offsets and RGBpx separately. All 1666 bytes matched after restoring the original file. The other device received no writes. |
| farbwerk 360 offsets | The demo changed two readings after confirmation and restored both. Two USB stand-ins checked signed hundredths, both limits, unchanged lighting and a failed read-back. The service restored all 1666 bytes after a restart. |
| farbwerk 360 CLI undo | On two USB stand-ins, the CLI copied an effect, moved and duplicated a controller and removed a duplicate. It also set brightness and offsets and restored each JSON page. After each change we restarted the service. The window restored all 1666 bytes on the chosen unit. We also checked an older service, a USB path swap, a delayed start and lost replies. |
| farbwerk 360 controller copies | The demo duplicated, discarded, removed and restored a controller. With two USB stand-ins, the CLI and service restored all 1666 bytes, including unused settings. We checked undo after restart and refusals for gaps and mixed edits. A restart test covers lost read-back and an interrupted undo. |
| farbwerk 360 removal without a copy | The demo removed its last unique controller, put it back from a backup and undid the put-back. Byte tests removed unique, twin and hidden-difference controllers and restored all 1666 bytes after a service restart. A put-back refused unknown effects, sensor sources, occupied slots, altered requests and protocol 53. No hardware test. |
| farbwerk 360 effect copies | On two USB stand-ins the command line copied all 16 supported effects. We checked every byte, including hidden settings. Stale reports stopped the write. The window restored all 1666 bytes after a service restart. |
| farbwerk 360 lighting | The demo moved a range to LEDs 76–90 and changed its effect and colour. Dragging, arrow keys and numeric entry moved the range between outputs. Warnings identified shared LEDs on the same output. Two USB stand-ins checked selection by serial, unchanged neighbours and a failed read-back. Restore after a service restart matched all 1666 bytes. |
| high flow NEXT lighting | The demo set a colour, a limit and a source. It moved and resized ranges within the strip limits. Report tests duplicated 19 effects and copied them between strips. With two USB stand-ins, the window and CLI copied to the selected meter. The window undid both copies after a restart. Names, LED ranges and the other meter stayed unchanged. Shared LEDs were shown. A failed read-back stopped the save. Older services allowed viewing only. |
| high flow NEXT CLI settings | Two USB stand-ins checked which `set` changes the service wrote. After a restart the window restored every byte on Sensors, Display, Standby and RGBpx. Protocol 41 kept direct writes. Protocol 42 offered undo. A stale review and a lost reply led to no second write. Two simulated meters that left during a settings write kept an exact undo. A file test covers lost read-back and an interrupted undo, for settings and names. |
| high flow NEXT names | The demo renamed a reading and a lighting controller, cleared a software sensor name and restored all three. Two USB stand-ins checked all 23 names, untouched slots and a failed read-back. After a service restart the window undid CLI name changes byte for byte. Names and settings kept separate undo records. |
| high flow NEXT backups | The demo previewed Sensors, Alarms, Display, RGBpx and Names. It restored a display setting and a name. The next export matched the original file. On two USB stand-ins the command line restored all six pages separately. Only the selected meter changed. After a service restart the window undid each restore byte for byte. The wrong device, firmware or checksum blocked the restore. |
| high flow NEXT standby | The demo changed the LED switch and restored it. Two USB stand-ins checked selection, the unknown bit, alarm review, backup restore and undo after a restart. Missing readings and conflicting flow values blocked changes to monitoring in the service and JSON restore. An older service allowed viewing only. |
| high flow NEXT aquabus | Two USB stand-ins checked all addresses from 58 to 61. The service refused a stale review. Undo after a restart restored every byte. JSON restore kept the current address. A raw restore refused an unknown address even with `--force`. |
| high flow NEXT USB current | Two USB stand-ins checked all 16 limits. Undo after a restart restored every byte. JSON restore kept both USB settings. Raw restore refused an invalid permission flag, a limit outside the supported steps and a higher limit without permission, even with `--force`. |
| high flow NEXT volume | The demo cancelled a reset and confirmed one. On two USB stand-ins the window and command line reset only the chosen meter. A changed serial, firmware or falling count blocked the write. An unchanged zero-litre reading left the reset unconfirmed. Neither client sent a save. |
| QUADRO fan settings | The demo changed a preset and restored it. Two controllers kept their settings after a restart in reverse order. A stand-in checked overlapping saves, stale settings and a lost connection. The window’s reads and writes still need hardware checks. |
| QUADRO Automatic Setup | The demo generated a curve for fan 2, showed its follower and restored the original. USB stand-ins checked a read-only preview, low power refusal and the full settings report. Restoring the saved copy matched all 961 bytes. Hardware behaviour and comparison with the Windows software remain open. |
| QUADRO fan readings | The demo showed a curve and its follower returning to different fallback powers when a software reading expired. USB stand-ins checked missing and zero controller output, 188- and 220-byte reports, silence and recovery. No hardware test of this view yet. |
| QUADRO overview pages | Two simulated controllers kept separate fan readings on one page. With a stand-in, the pages kept their sources after a restart in reverse order. A deleted page stayed deleted. No hardware test yet. |
| QUADRO software sensors | The demo scaled a CPU temperature and let it expire. Two USB stand-ins checked packets, a busy interface, missing inputs, a profile change and a service restart without an OCTO. No hardware write yet. |
| QUADRO lighting | The demo moved colours and switches and undid edits to four animations. It duplicated a switch and all four animations. Undo restored the original sequence alongside a shorter copy. Two USB stand-ins checked placement, exact undo, failed read-back and profile changes. Single colours kept their range and raw HSV on duplication. Adding and removing one allowed exact undo after restart. No hardware write yet. |
| QUADRO XML comparison | Two simulated controllers checked changed settings, another serial, damaged reports and refused writes. Only synthetic XML so far. No owner backup or hardware test yet. |
| QUADRO channel names | In the demo, renaming a fan and input changed the labels on one controller. Restore Previous brought both back. A stand-in checked the saved bytes, backup and refusal on a failed read-back. No hardware write yet. |
| QUADRO aquabus | The demo moved one controller from 28 to 29 and back. Two USB stand-ins checked both directions, failed read-back, a profile switch and exact undo after restart. No hardware write or check of a connected aquaero yet. |
| QUADRO calibration and backups | In the demo, a JSON backup restored the offset and flow on one controller. The second refused it. A stand-in kept the current aquabus address and unknown bytes. On two stand-ins the CLI marked all 16 OCTO rates as unverified on QUADRO. No hardware test yet. |
| Delayed CLI saves | A stand-in checked that `coldplatectl` sends no save when the written report changed or went unread during the wait. An unchanged report got one save. Each device's own check has no stand-in. After its save the OCTO's settings are not read: no hardware has shown that read to be safe. No hardware test. |
| Missing sources | In simulation the service waited 10 s at startup for a missing rule value. Keeping the active profile worked. Virtual sensors held the last reading before a fallback or gap. A missing input reappeared by name in the open rule and block editors |
| Global profiles | In simulation the window and CLI showed the first choice pending, no active profile after removal and a device profile waiting for an OCTO. The waiting load ran once on reconnect. A newer choice replaced a waiting one. Older clients and services still worked without the new notices. |
| Run It Now | In simulation the window explained a blocked profile switch, disabled inputs and missing accounts. A failed attempt still updated the time. A fake power handler received no request with a damaged state file or an unwritable shutdown count. |
| Hotkeys | With a simulated desktop, old keys for removed and changed hotkeys did nothing after a restart. Desktop remaps and bindings from older settings still worked. The Test button and both commands reported a refused profile change. An input step on the same hotkey still ran once. Older clients showed the same failure with the new service. |
| Hotkeys from older settings | With a simulated OCTO, saving other hotkeys wrote nothing to the device. Pressing the old hotkey loaded its device profile once. Removing that action stopped the write. New hotkeys skipped names and keys already in use. The service refused seven edits that would have redirected a name to a direct device action in settings with conflicting names or ids. |
| Home Assistant | Home Assistant 2026.12.2 paired with `coldplate --demo`. It read values, chose a profile, set an input and sent room temperature. The room reading and the difference expired together |
| Local discovery | In an isolated network the demo answered mDNS beside a second listener. It stopped announcing when a public address appeared |
| OCTO screen lighting | A Linux guest matched 18 greys recorded in Windows on a virtual OCTO. A rejected packet stopped sharing without losing the device. Private X11 display and mock portal with PipeWire tested. Real portals, Flatpak capture and physical LEDs untested. |
| OCTO sound effects | Unit tests check the packet against those the Windows software sent a simulated OCTO for tones, and the levels, pace and silence. In a Linux guest a synthetic tone matched a recorded Windows packet. Choosing no source or switching off the analysis stopped the packets. Flash, slider and shift together matched the recorded stereo routing. Gain and filter triggers are approximate. No physical LEDs yet. |
| Controller override | On an unused OCTO output a 20 % offset gave 20 % at scale 1 and 0 % at scale 0. The baseline was restored. Profile changes, holding temperatures and wakes for Home Assistant were checked on stand-ins only |

## Updating this file

- **Coldplate does more with a device:** change its feature parity.
- **You tried it on a real device:** change its testing, and name the
  firmware above. The pull request says what you tried.
- **Yes means all of it.** Keep incomplete work In progress.
  A report or simulation cannot verify hardware writes.
