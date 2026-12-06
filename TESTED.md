# What has been tested

What Coldplate has done on real hardware, and what still waits for a test.
Tests ran on one OCTO (firmware 1021) and one desktop, unless a row says
otherwise.

| Mark | Meaning |
|---|---|
| ✅ | **Tested.** Coldplate did this on real hardware, and it worked. |
| 🧪 | **To test.** Built, but not yet checked on real hardware. It may come from another project that says it works. |
| 🚧 | **Not built yet.** Planned or wanted. |
| — | **Left out on purpose.** |

Tested something? See [Updating this file](#updating-this-file).

## OCTO: readings

| Feature | Status | Notes |
|---|---|---|
| Temperatures, fan speed, power, voltage and current | ✅ | |
| Software sensors fed from the computer | ✅ | Sent once a second, read back in the status report |
| Temperature and fan speed alarms | ✅ | |
| Flow reading and flow alarm | 🧪 | No flow sensor attached |
| Temperatures below 0 °C | 🧪 | A software sensor at −5 °C reads back as −5 °C; no real sensor has been below 0 °C. The in-tree kernel driver reads that value as 650.36 °C ([driver issue 116](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/116)) |
| Status reports longer than 327 bytes read alike; shorter ones named in the window, and nothing sent | 🧪 | |
| The service only listens until a status report shows firmware 1000 or more; three odd reports in a row let the device go | ✅ | It heard 1021 and connected; settings and names reports unchanged byte for byte after a 90 s run. Not tried on a device that reports another number |
| `coldplatectl` listens before a change and refuses a device that sends no status report, a short one, or firmware below 1000, for every device; the LEAKSHIELD's row is below | 🧪 | |
| No override packets below firmware 1017; the window and `override` refuse one | 🧪 | |
| A firmware change is named in the event log | 🧪 | |
| A device of the vendor without a HID interface is named in the window and by `probe` | 🧪 | |
| Software sensor values missing from 20 status reports in a row: an event log warning and a notification | 🧪 | This OCTO always showed the values sent |
| A firmware other than 1020 and 1021: an event log line, a line on the System page and in `status`; `status` of the other devices names their known numbers | 🧪 | |
| An import offer from another firmware names both numbers | 🧪 | In a demo run, light and dark: exports changed to firmware 1020 and 1022 named both numbers; backups from 1021, 1 and 999 named none. Not tried on a connected OCTO |
| A bulk interface that fails to open or answer for another reason than busy, permission, a missing device or an odd answer is named as such in the window | 🧪 | |
| A device lost within 30 s of opening three times in a row: one event log line until it stays for a minute | 🧪 | |
| A device that then stays away for more than 30 s: its loss is logged too | 🧪 | |
| Firmware below 1019 named in the event log, once per service start | 🧪 | This OCTO runs 1021 |
| An aquaero on USB too: an event log line; `set`, `restore --apply` and `override` warn | 🧪 | No aquaero here. The effect of a bus link is from the maker's product page |

## OCTO: settings

| Feature | Status | Notes |
|---|---|---|
| Fan modes: power preset, target temperature, curve, use the settings of another fan | ✅ | Written to all eight fans |
| Minimum, maximum and fallback power, start boost, hold minimum | ✅ | |
| Controller speeds (P, I, D, reset time, hysteresis) | ✅ | |
| Names, kept after a power cut | ✅ | |
| The service marks an unmarked fan whose name holds "pump" as a pump, so it stays one if the device loses its names | ✅ | Fan 7 got its mark when the service started; nothing was written to the device. Not tried with a fan marked as no pump |
| Saving, so settings survive a power cut | ✅ | Twice the device still started with older settings; the service puts the profile back |
| Saving and restoring all settings (`dump`, `restore`) | ✅ | |
| The service keeps the settings and names a device had at its first connection on each firmware, and settings that differed from its profile before a put-back | 🧪 | |
| A save whose checksum the status report does not show within 5 s: an event log warning | 🧪 | |
| `dump` saves the settings and names reports as sent, then says whether Coldplate understands them. Bytes it does not understand are asked for again at the length the report descriptor gives, if that differs | 🧪 | Not run on a device yet |
| Reading the Windows software's backup files | ✅ | |
| Device profiles 1 to 4 | ✅ | |
| Controller override (offsets and scale) | ✅ | |
| Temperature sensor offsets | ✅ | |
| Flow calibration | ✅ | |
| Alarm limits below 0 °C | ✅ | A limit of −5 °C raised sensor 1's alarm at 35 °C within 3 s; no fan or pump output changed |
| RGBpx lighting | 🧪 | No LEDs attached: the bytes match recordings, but how it looks is unchecked |
| Signal output | 🧪 | Nothing attached |
| Outside the speed signal mode, an alarm change, import or switch on the Profiles page that would act on the signal output at once is asked about first; `coldplatectl` needs `--alarm-now` | 🧪 | |
| Forget on an alarm raised earlier: switched off unsaved, back on when the mark is gone or after 5 s; a pump's speed alarm, the flow alarm and a pulsing signal output asked about first | 🧪 | Unit tests; the button looked at in a demo run |
| A fan output's settings copied into the other stored device profiles, after a question naming outputs that could run lower | 🧪 | Unit tests |
| Choosing to follow a fan copies its flags, minimum, maximum and chart speed to the follower and to that fan's other followers that are not pumps | 🧪 | Unit test; looked at in a demo run |
| RGBpx effects that follow sound or the screen | 🚧 | |
| Writing backup files for the Windows software | 🚧 | Its checksum is unknown |
| Firmware updates and factory reset | — | |
| Flow pulses per litre limited to 10–1000, temperature sensor offsets to ±15 K | ✅ | Limits from the kernel driver. −15.00 K written to sensors 2 and 4 and +15.00 K to sensor 3, and the kernel driver read them back; 9, 1001 and ±15.01 refused. Pulses of 10 and 1000 not written |
| A restore that brings new out-of-range pulses or offsets is refused; values the device holds are kept | ✅ | Nothing sent for a refused file, even with a valid change in it. A 20 K offset put on sensor 4 by a raw write stayed through a `set` and a restore that changed other offsets; the device reports 20 K back |
| Settings Coldplate did not write: the notice names running fan programs and other holders of the device | ✅ | A `pwm8` write through the kernel driver; the fan program and the holder were stand-ins, and only the holder had the device open |
| Unsaved settings from another program are told once until Coldplate writes; the 5 s re-read logs them at most once a minute | ✅ | Four unsaved writes 12 s apart gave one notice and one re-read line. A Coldplate write and a restore after them gave none. Two more unsaved writes gave one notice |

## Other devices

Built from other projects' work, for the command line only
(`coldplatectl quadro`, `highflow`, `farbwerk360`, `d5next`, `aquaero`,
`leakshield`).
The window shows their kernel readings, but no settings pages yet.

| Feature | Status | Notes | From |
|---|---|---|---|
| QUADRO readings | 🧪 | One open-aqua user found they match the Windows software (firmware 1033) | open-aqua |
| QUADRO fan modes, powers, start boost, hold minimum, sensor offsets, flow pulses | 🧪 | open-aqua's fixes for saving on firmware 1034 were never confirmed | open-aqua |
| QUADRO controller speeds and flow correction | 🧪 | Places reported by leoratte and the kernel repository; the sign of the flow correction is assumed | leoratte, kernel driver |
| QUADRO asks for `--force` before a pump could go below 20 % | 🧪 | | |
| QUADRO status reports of 188 and 220 bytes: 12 V supply, controller output, active profile | 🧪 | Layouts from captures at firmware 1028, 1033 and 1034 | aquacontrol (stefanriegel), acm-quadro, quadroctl, kernel driver |
| QUADRO refuses settings and names reports of a structure version other than 3 | 🧪 | | acm-quadro |
| QUADRO names: `get` and `dump` read them; `name` writes, reads back and saves | 🧪 | acm-quadro wrote names on firmware 1034 | aquacontrol (stefanriegel), acm-quadro |
| QUADRO flow pulses per litre limited to 10–1000 | 🧪 | | kernel driver |
| QUADRO `get` names the flow sensor a pulse rate belongs to; `set` notes a rate of no sensor in the table, and writes it | 🧪 | The table is the OCTO's; that a QUADRO's rates match is assumed | |
| QUADRO `restore` refuses a file's new out-of-range pulses or offsets; values the device holds are kept | 🧪 | | kernel driver |
| QUADRO `restore` keeps the device's aquabus address; `--file-address` writes the file's; `get` shows the address byte | 🧪 | | kernel driver repository, leoratte |
| QUADRO `restore --apply` needs `--unknown-bytes` for bytes Coldplate does not know, unless the file is the device's own dump | 🧪 | "Own": the `input-01.bin` beside it holds the device's serial number | |
| QUADRO warns when an aquaero is connected, and when a fan's power does not follow a changed power preset | 🧪 | The reasons it names: limits, start boost, an aquaero, or another fan program | kernel driver repository, issue 113 |
| high flow NEXT readings | 🧪 | | aqdctl |
| high flow NEXT settings, names and volume counter reset | 🧪 | aqdctl checked these writes only against recordings (firmware 1017) | aqdctl |
| high flow NEXT asks for `--force` for the signal output, high USB current, alarms raised at once, the flow alarm watched with the computer off, standby without aquabus | 🧪 | Standby flags as aqdctl read them | aqdctl |
| high flow NEXT `restore --apply` needs `--unknown-bytes` for bytes Coldplate does not know, unless the file is the device's own dump | 🧪 | "Own": the `input-01.bin` beside it holds the device's serial number | |
| high flow NEXT alarms raised (status byte `0x74`); status reports of 117 bytes or more | 🧪 | | LibreHardwareMonitor |
| farbwerk 360 readings | 🧪 | | open-aqua |
| farbwerk 360 lighting: brightness, effect, colours and place of LED controllers in use | 🧪 | Firmware 1025. Adding or removing LED controllers is not built | aquacontrol |
| farbwerk 360 status reports of 90 bytes or more | 🧪 | | kernel driver |
| D5 NEXT readings and settings | 🧪 | Only reads: it drives a pump | open-aqua |
| D5 NEXT +12 V, +5 V and flow; status reports of 118 bytes or more | 🧪 | 158 bytes at firmware 1019 | kernel driver, LibreHardwareMonitor, liquidctl |
| D5 NEXT `get` shows hold minimum and start boost for the fan only; the pump block has no flags | 🧪 | | kernel driver repository |
| aquaero 6 LT: PWM or DC per output | 🧪 | Firmware 2104 | aquacontrol |
| aquaero `get` reads PWM or DC per output | ✅ | aquaero 6 PRO, firmware 2009 (issue #13): fans on DC, D5 pumps on PWM | aquacontrol |
| aquaero model, firmware and structure version from status report `0x01` | ✅ | aquaero 6 PRO (issue #13): `get` printed "aquaero 6, firmware 2009, structure version 1200" | pyquaero, kernel driver repository |
| aquaero `get` prints each output's mode byte, whether it regulates speed or power, and its flags | 🧪 | | pyquaero, aerotools |
| aquaero `get` prints each output's min and max power and controller, a preset with its value, and names outputs that follow the same controller | 🧪 | Parser checked against issue #13's settings report: outputs 3 and 4 follow preset 3. Not run on a device yet | kernel driver, kernel driver repository |
| aquaero `status` prints temperature inputs 1–8, fan amplifier temperatures 1–12, flows 1–14 and fans 1–12, each only when present; refused unless the status report is 871 bytes with structure 1200 | 🧪 | Parser checked against slices of issue #13's status reports: input 1, amplifier slots 1–4 and 7, flows 1, 2 and 5, fans 1–4 and 7. Not run on a device yet | kernel driver, pyquaero |
| aquaero `set` writes the whole 2707-byte settings report, then feature report `06 00 02 00 00 00 00` as the kernel driver does, and reads back even if that report is refused | 🧪 | Whether that report saves through a power cut is open | kernel driver, pyquaero |
| aquaero `set --no-save` writes the settings report and sends no report `0x06` | 🧪 | Whether the change lasts through a power-off is open | |
| aquaero PWM switch writes mode byte `0x02` or `0x00`, and leaves `0x01` under DC; PWM refused on an output that regulates speed (`0x01`); refused on a mode byte other than `0x00` to `0x02`, on outputs 1–3 of an aquaero 5, and for a structure other than 1200 or unknown hardware | 🧪 | | pyquaero, kernel driver repository, aquacontrol |
| aquaero reports sent only to USB interface 2 | 🧪 | | pyquaero, pyaquaero |
| aquaero `dump` prints the status and settings reports, serial number set to zero | ✅ | aquaero 6 PRO, firmware 2009 (issue #13): 871 and 2707 bytes; status bytes `0x07` to `0x0A` zero | |
| aquaero `speed` sets an output's power directly; `--unrecorded` for every value, `--force` below 100 % | 🧪 | Whether a held speed lasts after a restart is open | pyaquaero |
| VISION (`0c70:f00c`) and aquaero 4 (`0c70:f0b0`) recognised by USB ID | 🧪 | | visioncli, aerotools |
| LEAKSHIELD `status`: firmware version, pressure, its limits and changes, two electronics temperatures, the pump speed and flow sent, the reservoir | 🧪 | Firmware offset taken from the kernel driver | kernel driver, lnleakshield |
| LEAKSHIELD `feed` sends pump speed and flow to bulk endpoint 2; refused when the device lists none, or for `--rpm` below 1000 without `--force`; warns when the status report does not show the values sent | 🧪 | | kernel driver repository, aquacomputer_leakshield-update |
| LEAKSHIELD `feed` listens first: refused on firmware version 1, no status report or a short one; another number below 1000 only warns | 🧪 | | kernel driver |
| aquaero, LEAKSHIELD and others: the kernel's readings in the window, in a folder named after the device | 🧪 | Stand-in chips for the aquaero, LEAKSHIELD, QUADRO and high flow NEXT, each in its folder under Mainboard. The real OCTO's chip shows in an OCTO folder while Coldplate has the OCTO closed. Never tried with the other real devices | |
| QUADRO, OCTO, aquaero and high flow NEXT flow from the kernel also in l/h, as `…/flowN`; the old `…/fanN` listed only while something uses it | 🧪 | Stand-in QUADRO, aquaero and high flow NEXT chips: flow in l/h. The QUADRO's and aquaero's old `…/fanN` listed at once when a log or export added while running used it, and gone within 3 s of the use going. The real OCTO's chip did the same, but read 0 with no flow sensor, so only the unit was seen. The aquaero 6 PRO in issue #13 has a real chip named `aquaero`, with the label "Flow sensor 1 [dL/h]". Never tried in the window with a real QUADRO, aquaero or high flow NEXT | kernel driver |
| LEAKSHIELD readings from the kernel also in their units: pressure in mbar, flow sent in l/h, reservoir in ml as a plain number; a software sensor takes the pressure as whole mbar; the old pressure, flow and reservoir `…/fanN` listed only while something uses it | 🧪 | A stand-in chip: each reading in its unit. The old pressure, flow and fill `…/fanN` listed only while a log, an export or a software sensor used them. Whole mbar sent only in a unit test, since no device received software sensor values. Never tried with the real device | kernel driver |
| aquastream ULTIMATE flow from the kernel also in l/h, as `…/flow4`; the old `…/fan4` listed only while something uses it; the pressure stays `…/fan3` alone | 🧪 | Never tried with the real device | kernel driver |
| high flow NEXT power from the kernel without the external sensor: no reading, where it was 4294.97 W | 🧪 | A stand-in chip holding the kernel's error number: no reading in the window or `coldplatectl`, the other readings still there. Never tried with the real device | aqdctl |
| Settings pages in the window for these devices | 🚧 | The service handles one OCTO for now | |

## All devices

| Feature | Status | Notes | From |
|---|---|---|---|
| Control reports at least 200 ms apart, one at a time per handle | 🧪 | OCTO: feature reads and writes at least 200.0 ms apart on each handle in a trace of 19 `coldplatectl` runs; a second writer was refused before it sent anything. Saves and the service's shared handle not traced. The OCTO took a read-back after 150 ms on firmware 1021 | kernel driver, liquidctl |
| Read-back 200 ms after a write; QUADRO and high flow NEXT 500 ms | 🧪 | OCTO: 200.1 ms after each of 13 writes | acm-quadro, rgb-studio |
| D5 NEXT, high flow NEXT, farbwerk 360, QUADRO, LEAKSHIELD: longer status reports read alike; shorter ones refused | 🧪 | Unit tests with made-up reports | kernel driver |
| A refused control read is tried once more after 200 ms (QUADRO 1 s); a write refused with EPIPE or EAGAIN is sent once more, then read back | 🧪 | The OCTO refused none of 112 requests that overlapped the kernel driver's | acm-quadro |
| `coldplatectl probe` asks high flow USB, aquastream XT and poweradjust 3 once for their feature report | 🧪 | | kernel driver, LibreHardwareMonitor |
| QUADRO, high flow NEXT, farbwerk 360 and aquaero writes take the device lock the OCTO takes, so two Coldplate programs never write at once | 🧪 | | aquapx |
| `coldplatectl probe` reports the kernel driver (in-tree or out-of-tree), hwmon chips with `pwmN_enable`, fan programs, other holders of device nodes, a fan program next to an aquaero chip, and a QUADRO, OCTO or D5 NEXT with an aquaero | 🧪 | In-tree driver, the OCTO's hwmon chip, stand-in fan programs and holders right. The aquaero 6 PRO in issue #13: its `aquaero` chip seen with the in-tree driver, `pwmN_enable` absent. Out-of-tree driver and a QUADRO, OCTO or D5 NEXT with an aquaero not tried. Inside the Flatpak it says it cannot see programs outside, and reads "none seen" | kernel driver repository |
| `coldplatectl probe` prints each hwmon reading's label and raw value, what kind each HID interface is, and the USB power state | 🧪 | Not run on a device yet | |
| `coldplatectl record` writes every input report with its time into a new file, serial bytes set to zero; `--changes` prints the bytes that change. Status report serial bytes from 3 (aquaero: 7) set to zero; without them or a readable serial number it refuses | 🧪 | Not run on a device yet | kernel driver |
| `coldplatectl` keeps the settings or names report it read before each direct write, the newest 20 of each; a copy that cannot be written stops the write unless `--no-keep` is given | 🧪 | | |
| Before a write to a device other than the OCTO, `coldplatectl` names running fan programs and programs holding that device; from the Flatpak it says it cannot see them. Before an aquaero's `set` or `speed` it then adds that a write to the driver's `pwm` files changes a controller preset | 🧪 | | kernel driver |

## The computer and the desktop

| Feature | Status | Notes |
|---|---|---|
| AMD processor and graphics card temperatures | ✅ | |
| NVIDIA graphics card temperatures | ✅ | RTX 5090, driver 620.73.04 (open kernel module), outside the Flatpak: temperature, load, fan, power, both clocks and memory read and moved. With the Graphics group off they left and the library was let go; on again, they were back within a second |
| Intel processor and graphics temperatures | 🧪 | Stand-in coretemp and xe chips only: shown under Processor and Graphics card, gone with those groups off. Not tried on an Intel computer |
| USB sensor chips keep their ID across replug and reboot; saved IDs of the older form are moved | 🧪 | |
| A sensor chip slower than 0.5 s is left out and tried again later; software sensors are still sent | 🧪 | A stand-in chip taking 0.8 s: left out for 10 s, then 20, 40 and on up to 600 s, while other values came every second. Fast again, it came back after the current rest, and the next rest started at 10 s. Software sensors during a rest not tried |
| A drive whose fill takes over 0.5 s to read is left out the same way | 🧪 | Not tried with a slow drive |
| NVIDIA readings on a thread of their own; a card slower than 0.5 s is left out the same way | ✅ | The thread on the RTX 5090. No real slow card: a stand-in library taking 0.7 s a call was left out for 10 s, then 20 s, and came back once fast; other values came every second. Without the library or the device nodes nothing waited |
| Sensor chips found again after waking and when chips come or go | ✅ | Come and go: `spd5118` unloaded and loaded, its chips left and came back with the same IDs. Waking: all 70 host sensors kept their IDs and read again within a second; no chip left during sleep |
| Only the opened OCTO's kernel readings are hidden; a second OCTO's show | 🧪 | |
| `install-udev-rule.sh --group NAME` for access without a local seat | 🧪 | Idea from liquidctl |
| Desktop pages kept behind other windows on KDE Plasma | ✅ | |
| The same on other desktops | 🚧 | They show as a frameless window |
| 240 frames a second at 3840×2160 | ✅ | Frame-time test |
| AppImage and Flatpak install | ✅ | |
| Exporting a log to a file from the Flatpak | 🧪 | |
| Flatpak: start at login through the desktop's portal (service, window, both, wait, refusal) | 🧪 | |
| Flatpak: black or white window icon in KDE Plasma's window switcher; the task bar keeps the copper icon | 🧪 | Flatpak 0.4.0 on Plasma 6.8.1 Wayland, in a VM: Alt+Tab and the tray turn black or white, also after a restart. The Icons-only Task Manager keeps the copper icon. X11 not tried |
| Flatpak without permission to run programs outside it: "Allow Access" shows the commands, Copy works, actions and rules say why they fail | 🧪 | Try with `flatpak override --user --no-talk-name=org.freedesktop.Flatpak io.github.sknowledge1.Coldplate` |
| Flatpak built without the GitHub mark: no update check, Updates points to the software centre | 🧪 | |
| Flatpak: screenshots in Coldplate's own folder, or a folder chosen in Settings | 🧪 | |
| Flatpak: automatic exports in Coldplate's own folder, or a folder chosen through the file dialog, still written after a reboot | 🧪 | |
| Flatpak: drive space of the home drive | 🧪 | |
| Flatpak: NVIDIA graphics card values, through the runtime's NVIDIA driver extension | ✅ | RTX 5090 with `org.freedesktop.Platform.GL.nvidia-620-73-04`: the same eight values from `coldplated sensors` and from a service; the Graphics group off and on too |
| Help → Open Project Page opens the browser from the AppImage and the Flatpak | 🧪 | |
| The star note: days counted, shown once when calm, every close final | 🧪 | The look only, with `--demo-star-ask`; the trigger not run outside a test build |
| The tray icon from the service: menu, "Open Coldplate" with the click's activation token, "Quit Coldplate" | 🧪 | D-Bus calls answered as meant on KDE Plasma, without the device; not tried from the packages |
| Flatpak: the stop button of GNOME's background apps stops the service cleanly, and the entry shows the status line; KDE Plasma shows only the service's tray icon, without its own background-app entry | 🧪 | |
| GNOME without tray icons: the note in Settings and the notice | 🧪 | |
| Tray icon asks for attention during a device alarm | ✅ | Its status over D-Bus on KDE Plasma; not looked at on screen |
| Plasma colour scheme in "Follow the system", followed when it changes | ✅ | Breeze Dark, in a demo run |
| High contrast and reduced motion from the desktop | 🧪 | A demo run with a private portal, KDE and GTK backends. Plasma's animation speed at Instant stilled the icons live, and raising it brought them back, also after a start at Instant. GNOME's high contrast through the GTK backend worked live, on and off. The GTK backend alone: reduced motion not followed. Not tried on a real desktop, with GNOME's portal or Plasma's high-contrast scheme, or in dark |
| The desktop's font size, and the zoom as a scale on top of it | ✅ | Plasma with Noto Sans 11 pt; zoom by `--zoom` in a demo run |
| Keyboard shortcuts, zoom by keys and by Ctrl with the mouse wheel, changing shortcuts in Settings | ✅ | In a nested KWin 6.8 session on this desktop, UK and German layouts, without the OCTO: the keys, zoom by keys and wheel, rebinding and Reset. A new key and 130 % kept across a restart. Not tried in the desktop's own session |
| A second start brings the window to the front with its activation token | 🧪 | The second start handed over and quit; the raise not checked on screen |
| The window's size kept between starts | ✅ | In a nested KWin 6.8 session on this desktop at scale 1 and 1.25, at 100 % and 130 % zoom: a set size, a maximised window and its size before kept across starts. Not tried in the desktop's own session |
| Every control reached and used by keyboard; roles and names passed to AT-SPI | 🧪 | A demo run on a private X display with no window manager, at 1600×1000 and 1900×1250. On eight pages Tab and Shift+Tab reached every control, scrolled into view, each with a role and a name. Arrows move through the Fans mode cards; Space or Return chooses. Esc closed pop-ups and a confirmation dialog; inline forms close with Done or Cancel. Screen readers are not supported ([why](docs/screen-readers.md)) |
| AppImage and Flatpak both installed: Coldplate asks which one to use | ✅ | |
| Switching between them while both run; only one service drives the device | ✅ | Settings unchanged byte for byte after each switch |
| The package not chosen starts no service, and its `coldplatectl` refuses writes | ✅ | Start at login not tried |
| A second service, with the choice file missing, never takes the device and runs no automation | ✅ | |
| Settings, profiles and logs in `Coldplate` in the documents folder; an older set moved there once, compared byte for byte, then removed | 🧪 | A made-up set in a sandbox without device nodes, by the service and by the window alone: every file arrived alike, `accounts.json` kept its mode, the update note stayed. Not tried on a real set of settings or with the OCTO |
| An older set that finds settings in the folder goes to `kept/` whole; a copy that fails removes nothing | 🧪 | Unit tests |
| A move cut off after the copy, or an older file that cannot be removed: the folder's set and its pump marks are used, and the next start removes what is left without copying it again. Files changed in the older folders after the copy go to `kept/` first | 🧪 | In a sandbox without device nodes, with a made-up set. The window and the service were killed as `taking` said copied, before the removal and during it, with 6000 extra files. `coldplatectl` between changed nothing. The window or the service started again removed the rest and copied nothing; every file was there byte for byte, with the pump mark. With a read-only older folder, the window and its service each logged the line naming that folder at both starts and made no `kept/` folder; made writable, the next start finished. After such a start, the released 0.3.1 service saved its default `engine.toml` in the older folders. The next start put it in one `kept/` folder; the folder's `engine.toml` and pump mark stayed byte for byte. A further start made no second one, also with the older folder still read-only. A development build's mark over emptied older folders: the 0.3.1 service's default `engine.toml` there went to `kept/`, and with nothing there the mark went. This build's mark of a copy cut off: a file written there by hand was copied in. The earlier update scenarios passed again. The other installation on a whole copy whose removal was cut off, on a copy cut off while copying, and on a whole copy marked on another computer: by unit test only. No real crash or power loss, no Flatpak, no device |
| A service from before the folder still running, as after an update: the window stops it before the move, so what it saved at its stop arrives and nothing goes to `kept/`. One that stays holds the window back with a notice | 🧪 | In a sandbox without device nodes, with a made-up set and the service of the released 0.3.1 AppImage. The window stopped that service within 0.4 seconds. The set arrived byte for byte, with the service's last state and event log line. A new service answered about 0.1 seconds after the old one's end. The same with this tree's version left at 0.3.1, and with a stand-in that says protocol 1. A start at login beside that service left it running and moved nothing. A stand-in that ignored the request: the notice came after about seven seconds and named `kill` with that process's PID, looked at light and dark. Nothing was written meanwhile, and the window went on once the stand-in had gone. The 0.3.1 service halted by a signal: `kill` left it there, `kill -KILL` ended it, and the window went on by itself. A stand-in that agreed but went late: after "Quit Coldplate", and from a window nobody attends, a new service answered within two seconds of its end. The offer to bring newer settings back showed with the new service running, and "Bring Them Back" worked beside it. A second start while the first window waited brought the first to the front. Two started at the same moment both stay open, as before. No real update, no built AppImage or Flatpak, no systemd unit and no device: what a fan does across the gap was not measured |
| The folder missing: the service waits and writes nothing, the window says so, `coldplatectl` refuses a pump write | 🧪 | In the sandbox: nothing was written while the folder was away, and the service went on when it was back. The window looked at light and dark. `coldplatectl` by a unit test only: without a device it stops before it reads the marks |
| `coldplatectl` reads the folder's pump marks also while files in the older folders wait to be moved, and refuses a pump write when the folder is missing then | 🧪 | Unit test with made-up folders. Not tried with a device or a real package |
| Flatpak: the same folder with the permission its manifest asks for; without it its own folders, and Settings names the command; the permission taken away later makes it wait | 🧪 | A stand-in sandbox with a made-up `/.flatpak-info`, without the device: the Flatpak's set moved alike, and the service waited and wrote nothing once the permission was gone. Both window texts looked at light and dark. Another Flatpak application showed the permission line as it is read. Coldplate's own Flatpak not built or run |
| Both installed: nothing moves before the choice; the kept one's settings move in, the other's go to `kept/` once it is used; a held-back window saves nothing; Settings opens `kept/` | 🧪 | In the sandbox with the AppImage and the stand-in Flatpak, each with a made-up set and its own pump mark: the question and the Settings row looked at light and dark, "Keep This AppImage" and "Use This Flatpak Instead" clicked. The Flatpak's service was not started there, and no real package was used |
| After a switch the start at login follows: the AppImage writes its entries from the shared switches and removes none; the Flatpak asks the portal; `--login` of the one not chosen starts nothing | 🧪 | The AppImage's side in the sandbox: an entry written after the Flatpak, an existing entry kept, entries from before mirrored into the switches. The Flatpak's side and a real login not tried |
| An export into a folder chosen in the Flatpak is written by the AppImage's service to the same place; a new export starts in `exports` | 🧪 | The real path behind a document portal entry was read from outside a sandbox on this desktop. No export written this way |
| An automatic export into the older `exports` folder, where an older Flatpak put a new one, is written to `exports` in Coldplate's folder after the move, with one notification; a missing folder inside `exports` is made; other paths stay | 🧪 | Throwaway tests on made-up folders, with the Flatpak's folder names and the AppImage's: JSON, CSV and XML files were written after the move and named once in the event log. One notification was asked for, also with the service event log off, and none at the next start. Settings put into the folder with the old path followed at the next start. `exports` removed between two writes was made again. A path elsewhere, one with `..`, one into an older folder still there and a shared-memory export stayed. No service, package or older version was run, and no notification shown on a desktop |
| Settings a newer version had saved, after an older one used them: offered back once; both answers keep both sets | 🧪 | In the sandbox with made-up settings of two versions and their pump marks: the question looked at light and dark, both buttons clicked, the files compared. No older build was run |
| A second service on the same folder waits for the first to stop, and tells a window why | 🧪 | Two services in the sandbox, without the device |
| Settings last used on another computer: the service waits, the window asks, "Use Them Here" starts it | 🧪 | In the sandbox with a made-up mark, light and dark; no second computer and no synced folder tried |
| A shutdown or restart action waits until every value it reads has been read once since the service started; the event log and the action's page say so | 🧪 | Unit tests; not tried with the OCTO unplugged |
| At a start the rules wait up to 10 s for a value they compare that is not read yet, so no other profile is loaded first | 🧪 | Unit tests |
| Alert actions wait the alert delay (15 s, set on the Service page) after each service start | ✅ | A service on this computer, without the OCTO: a log-line alert after 15 s at each of two starts, after 30, 5 or 0 s when set so, and after 20 s behind a 5 s start delay. A notification reached a stand-in server; a run-command action ran at once |
| Rules: a comparison's hysteresis and release delay; "When no rule holds" can keep the active profile | ✅ | A service on this computer, without the OCTO, on an input and on Tctl under CPU load: the band held, a dip shorter than the release did not switch, and the release delayed the way back. "Keep" kept the active profile, also one chosen by hand. One event log line per switch, naming what chose it. Not tried from the tray, an output action or the web page |
| Blocks: rate limit and hysteresis | ✅ | A service on this computer, without the OCTO, on an input and on Tctl under CPU load: the rate limit held each step to its rate up and down, and hysteresis switched at its two thresholds and held between them |
| Virtual sensor files of the Windows software imported: blocks, settings, wires, unit, clock sources | 🧪 | Read back from files the Windows software wrote in a VM, where each block was compared on test inputs; no file from a real setup tried |
| Virtual sensors exported for the Windows software: every kind it has, inputs set to numbers, unit, keeping the value, clock sources | 🧪 | The Windows software imported Coldplate's files in a VM and showed the same values on test inputs; the export button tried in a demo run; OCTO sources not tried |
| A data source set to give no value: the virtual sensor on it sends its software sensor nothing while the source is missing | 🧪 | Unit test; looked at in a demo run |
| Values for the time since the service started, since waking, and whether the OCTO is open | 🧪 | |
| `coldplatectl profile`, `input`, `hotkey`, `values` and `service` through the running service | 🧪 | A service on this computer, without the OCTO: each command, `values` also with a filter, `--json` and `--watch`. Input values held at the range's ends; unknown names, NaN, inf and 1e999 refused. `service` exited 1, and 2 with no service. Not tried with the OCTO open |
| A service that ended without a stop: an event log line and a notification at the next start in the same boot, a line after a reboot | 🧪 | |
| AppImage: a stop of the login entry lets the service finish, though it ends the AppImage's mount too | ✅ | Two restarts of the login entry's systemd unit: the stop noted in the event log each time, no core dump, the OCTO found again. A logout and a shutdown not tried |
| Web page: sensors, fans, profiles and global profiles in a browser in the same network, opened by the code on the Remote page; requests signed with the password | 🧪 | Tried in Chrome against the demo device, also served out of the Flatpak; not with a phone or the OCTO |
| Web page: the window finds a port firewalld keeps shut; "Open the Port" opens it | 🧪 | firewalld on Fedora: a test program opened port 1024 and it was removed again. The button, a password prompt and ufw not tried |

## Ideas from other projects

Found in [aqdctl](https://github.com/detrophy/aqdctl),
[open-aqua](https://github.com/lamba92/open-aqua) and
[aquacontrol](https://github.com/raffaele-90/aquacontrol), which say it
works on their hardware. Built ones are 🧪 until tested here.

| Idea | Status | From |
|---|---|---|
| OCTO controller source 4 is the flow sensor, offered with a warning on the fan page only while a fan uses it (read as 10 l/h per 1 °C, assumed) | 🧪 | open-aqua |
| OCTO overrides are not stored in the settings (docs only) | ✅ | aqdctl |
| OCTO RGBpx effects `0x06` and `0x19` to `0x20` stay dark, so they are not offered | 🧪 | aqdctl |
| OCTO colour gradient `0x21`: fixed ends, and adding a limit as recorded | 🧪 | aqdctl |
| More RGBpx effect settings: start delay, interval, run time | 🧪 | aqdctl, aquacontrol |
| What the Windows software writes when a fan follows another: aqdctl says it copies the other fan's limits, Coldplate's notes say it resets them | ✅ | aqdctl |
| `coldplatectl` asks for `--force` before changing a fan marked or named as a pump, or a fan the pump follows | 🧪 | aqdctl |
| Unsaved settings are saved before the computer sleeps; after it wakes, the usual check puts back what the device lost | 🧪 | aquacontrol |
| Alert actions wait a moment after the computer wakes (15 s, set on the Service page) | 🧪 | aquacontrol |
| "Allow Access" button installs the udev rule with one password prompt, also from the Flatpak | 🧪 | open-aqua |

## Updating this file

- **You tested something:** change its mark to ✅. Name any other
  hardware or firmware in Notes.
- **It failed:** keep 🧪 and say what went wrong in Notes, or link an
  issue.
- **You built something:** add a row marked 🧪, or change 🚧 to 🧪.
- **You took it from another project:** name the project, as in the last
  section, and add it to `CREDITS.md`.
