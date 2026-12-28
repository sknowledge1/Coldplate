# D5 NEXT USB protocol

Pump `0c70:f00e`, all hardware evidence **reported**.
Coldplate has no hardware test. A wrong write can stop coolant flow.
Open questions are on [#68](https://github.com/sknowledge1/Coldplate/issues/68).

| Source | Evidence |
|---|---|
| [open-aqua](https://github.com/lamba92/open-aqua) `ac7ca99`, experimental | Most offsets in `DeviceRegistry.kt`, `StatusReportParser.kt`, `ConfigParser.kt` and `docs/devices/SPECIFICATIONS.md` |
| Kernel `aquacomputer_d5next` and [out-of-tree driver](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon) `9ae7fd5`, `re-docs/PROTOCOLS.md` | Coolant offset and range, fan power, curves, status length and supplies. Flow in `264d57c`. [PR 76](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/76) `8522b60` reports alarms. Its author tested only `0x324`. |
| [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) `9e2d677` (`D5Next.cs`), [liquidctl](https://github.com/liquidctl/liquidctl) `292dc56` (`aquacomputer.py`) | Status length, voltages, flow |
| [daisyloop](https://github.com/AAPPHH/daisyloop) `b7c4072849`, `snapshot/d5-control.md` | Writes confirmed the targets `0x46` (fan) and `0x9B` (pump). The pump ran at 4786–4821 rpm at 100%, 2570 rpm at 19.8% and near 1835 rpm at about 15%. 0% was not measured |
| [Recording](https://github.com/sknowledge1/virtual_devices/tree/main/fixtures/d5next-1027), `fixtures/d5next-1027` | An owner used every page of the Windows software. It read a real D5 NEXT on firmware 1027, but its writes went to a copy. It shows which bytes a setting changes, and nothing about how the pump reacts |
| [aquapx](https://github.com/hirparak/aquapx) `5810f1e`, `re/PROTOCOL.md` and [driver](https://github.com/hirparak/aquapx/blob/5810f1e/internal/aqua/d5next.go) | Lighting and effects |

open-aqua's section 7.1 still gives the obsolete controller bases `0x36`
and `0x8B`. daisyloop's writes and the recording confirm `0x41` and `0x96`.
Settings put the fan first, though open-aqua numbers the pump first.

Offsets include ID at zero. Words are big-endian, two bytes.
Temperatures use signed 0.01 °C, powers use 0.01% unless electrical.
Put `--serial NUMBER` after `coldplatectl d5next` and before the subcommand.

## Find it here

| Question | Section |
|---|---|
| A reading | [Status report `0x01`](#status-report-0x01) |
| A setting | [Settings report `0x03`](#settings-report-0x03) |
| What Coldplate may write, with limits and refusals. The coolant limit and its margin | [Editable fields](#editable-fields) |
| Review, save and undo | [Rules](#review-save-and-undo) |
| P, I, D and the five speeds | [Controller speed](#controller-speed) |
| LED defaults | [Default effect settings](#default-effect-settings) |
| Names | [Names report `0x08`](#names-report-0x08) |
| What Coldplate leaves alone | [Not used](#not-used) |

## Status report `0x01`

Interrupt IN about once per second. Firmware 1019 gives 158 bytes
(driver notes, LibreHardwareMonitor, liquidctl).
[Two pumps](https://github.com/sknowledge1/Coldplate/issues/68#issuecomment-7933367564) advertised 162 bytes
on interface 1. Their firmware and the extra four bytes remain open.
The service requires
a unique matching USB serial and ≥118 bytes (open-aqua and kernel minimum,
through pump speed). Sensors falls back to Linux if reports stop.

`dump` accepts shorter matching status. A backup requires full settings
and another status matching serial, firmware and power-up count.
Keep files private.

| Offset | Field |
|---|---|
| `0x03/05`, `0x0D`, `0x18` | Serial halves (five decimal digits each, kernel `serial_number_show`), firmware, power-ups (4 bytes) |
| `0x37/39` | +12/+5 V supplies, 0.01 V |
| `0x3F + 2n`, `0x57` | Software temperatures n=0..7, coolant. Missing `0x7FFF` or `0x8000` (open-aqua) |
| `0x59` | Flow, 0.1 l/h. Missing `0x7FFF` in 1019 sample. LibreHardwareMonitor calls it virtual. In-tree driver omits flow. |
| `0x5B` | Matches flow with sensor on fan connector (driver PR 106), zero in 1019 sample. Meaning open, driver ignores it. |
| `0x5F` fan, `0x6C` pump | Five consecutive words each (open-aqua). Output power, voltage (0.01 V), current (mA), electrical power (0.01 W), speed (rpm). OCTO flags at +12 unconfirmed and unread here. |
| `0x8B` | Four alarm bytes. Sensors and `status` show possible meanings from 143 bytes. PR 76 bits 0/1 supplies +12/+5 V, 2/3 fan short/over-current, 4 pump speed, 8/9/10 flow/coolant/fan speed. |

## Settings report `0x03`

Shared HID feature, 809 bytes.

| Base | Fields |
|---|---|
| `0x01` | Word `0x0003`, structure version **assumed**, in a [recording](https://github.com/sknowledge1/virtual_devices/tree/main/fixtures/d5next-1027) of firmware 1027. The device collector tests no pump with another one |
| `0x06`, `0x07` | Display units. Temperature 0 °C, 1 °F. Flow 0 litres, 4 imperial gallons, 2 US gallons (recording) |
| `0x09`, `0x0A` | Seconds per page 3..29, 30 changes pages by hand. Four bytes of pages: bits 0..14 device information, pump speed/flow, pump power, pump speed/coolant, fan power/speed, fan voltage/power, fan speed/coolant, pump/fan speed, pump/fan power, pump/fan output, coolant/flow, charts 1..4. Bit 30 fan summary, 31 pump summary (recording) |
| `0x12`, `0x13`, `0x18` | Brightness 0 high, 1 medium, 2 low. Idle brightness, also 3 off. Flags 0 rotate, 1 touch, 3 auto invert off, 4 keys off (recording). Flag 2 invert **assumed** from the high flow NEXT, greyed out in the recording |
| `0x19 + 4n` | Charts n=0..3. Source 0..15: coolant, flow, fan output, voltage, current, power, speed and controller, the same six for the pump, 12 V, 5 V. Then the interval in 0.1 s: 1 (named 0.5 s), 10, 50, 100, 300, 600, 3000, 6000 (recording) |
| `0x29` | Pulses per litre of a flow sensor (recording). Zero is the virtual one, 147 a high flow 2 with DP Ultra over 7 mm, 144 with water over 7 mm, 148 with water up to 7 mm. 173 is a high flow LT, 159 a high flow, 256 a Digmesa 5.6 mm, 509 a Digmesa 3.3 mm. Only the high flow 2 had its coolant and fittings changed. That the other counts mean water, and up to 7 mm for both high flows, is **assumed** from the [OCTO](octo-protocol.md) |
| `0x2B` | Signed flow correction in 0.01 %, −2500..2500 (recording) |
| `0x2D` | Signed coolant offset in 0.01 K, −1500..1500 (recording, kernel `temp1_offset` ±15,000 m°C) |
| `0x2F` fan, `0x38` pump | Setup, 9 bytes. Fan flags +0 byte, bit 0 hold minimum, 1 start boost. Driver notes mark pump flags unused. Driver hides both channels’ flag files ([OCTO bit discrepancy](octo-protocol.md#where-other-projects-disagree)). +1/+3/+5 minimum/maximum/fallback power, +7 graph maximum rpm: fan 100..20000, pump 100..10000 (recording). The recording switched both fan flags one by one. |
| `0x41` fan, `0x96` pump | Controllers, 85 bytes each, below |
| `0xED`, `0xEE` | Brightness byte, flags word (bit 1 of `0xEF` disables LEDs) |
| `0xF0 + 70n` | Eight OCTO records of 70 bytes. The recording edited controllers 1 to 6. aquapx wrote controller 7 (n=6, `0x294`), the pump's own: effect +3, hue +46 (1536 steps/turn), saturation +48. The rest of controller 7 is **assumed** from controller 1. |
| `0xEB` | Target flow of the pump, 0.1 l/h, 50..300 l/h (recording) |
| `0x320` | `alarm.enable`, bits 0 flow, 1 pump at 100% on a flow alarm, 2 coolant, 3 fan speed, 14 red flashing, 15 buzzer (recording and PR 76) |
| `0x322/324/326` | `alarm.flow-limit`, 0.1 l/h, 0..300 l/h (recording), signed `alarm.coolant-limit` (PR 76, recording), profile 1..4 (recording) |

Controller offsets include the mode byte (+1 here equals OCTO +0).

| Offset | Field |
|---|---|
| +0, +1 | Mode byte (0 preset, 1 target, 2 curve, 3 flow on the pump only), preset power. A pump on firmware 1019 in mode 3 without a flow reading stayed at its minimum power, not the fallback ([captures](https://gitlab.com/CalcProgrammer1/OpenRGB/-/issues/2111)) |
| +3, +5 | Source, target temperature. Coolant 0, as driver `9ae7fd5` writes. **Assumed** software 1..8 per open-aqua without a flow slot. A missing source reading gives fallback power (driver docs, measured on OCTO only). The window's **Pump** and **Fan** pages name it. |
| +7, +9, +0xB | P, I, D (recording) |
| +0xD, +0xF | D reset in 0.1 s, hysteresis in 0.01 K (recording) |
| +0x11 | Unknown |
| +0x13, +0x15+2i, +0x35+2i | Startup temperature, point temperature and power (i=0..15) |

### Checksum

Coldplate verifies the [OCTO checksum](octo-protocol.md#checksum), CRC-16/USB over bytes 1..806 in the final two bytes.

### Editable fields

A page edit changes only these fields and the checksum.

| Edit | Writable bytes and limits |
|---|---|
| Sensors | `0x2D..2E` offset, ±15 K. `0x29..2A` flow sensor, only the eight counts above. `0x2B..2C` flow correction, ±25 %. Another stored count stays until a sensor is chosen, and only this pump's undo files or a profile bring it back. All three share one undo file. |
| Profile | The whole stored report, with its number at `0x326` |
| Alarms | `0x320` bits 0..3, 14 and 15, `0x322..323` flow limit 0..300 l/h, `0x324..325` coolant limit. A flow or fan alarm needs a reading that would not raise it at once. A raised flow, coolant or fan alarm does not block its switch. The coolant limit takes 5..100 °C, the range in the [recording](https://github.com/sknowledge1/virtual_devices/tree/main/fixtures/d5next-1027). The [D5 NEXT manual](https://aquacomputer.de/tl_files/aquacomputer/downloads/manuals/D5_NEXT_english.pdf) §21.1 rates coolant at 0..50 °C, so the review warns above 50 °C. Which limits the firmware accepts, and what a real pump does above 50 °C, is unmeasured. Previous and original values come from this serial's and firmware's undo files only. A stored limit outside 5..100 °C blocks changes. A new coolant limit needs a clear alarm word and coolant below the active limit. Before writing and before saving, require at least 2 °C below the proposed limit. Raising above 50 °C needs coolant at most 48 °C. A profile switch that changes the limit follows the same range and rules, with the coolant its own offset would give. |
| Display | The display fields above. A field with an unknown value stays. Every page can be off, as in the recording. |
| Fan | `0x2F` bits 0 and 1, `0x36..37` graph maximum, `0x30..35` limits and fallback, `0x41..43` mode and preset (powers 0..100%), `0x46..47` target, `0x48..51` [controller speed](#controller-speed), `0x54..95` startup and curve. Check active mode before and after, increasing active curve temperatures and QUADRO limits −50..150 °C. |
| Pump | `0xEB..EC` target flow, `0x39..3E` minimum, maximum and fallback, `0x3F..40` graph maximum, `0x96..98` mode and preset, `0xA9..EA` startup and curve, `0x9B..9C` target, `0x9D..A6` [controller speed](#controller-speed). Driver `9ae7fd5` writes all but target, controller speed and startup. Target and startup follow the fan's layout. Same ranges and checks as Fan; no pump floor is known. The manual's §10.3 spans percent over about 2000 to 4800 rpm. Needs the window's pump confirmation. The review names the lowest output from preset, curve points, minimum, fallback and maximum. It never raises a preset to the minimum, but caps it at the maximum in case presets are clipped. Target, curve and flow modes may stop the pump: no hold minimum is known. Source and flags `0x38` stay. |
| Lighting | `0xED` brightness 0..255, `0xEF` bit 1, `0x297..2D9` the record from its effect on: effects 1–5, 7–12, 14, 15, 19, first hue 0..1535. A base colour sets only hue, saturation and value at `0x2C2..2C5`, and black only the value, as recorded on controller 1. Strip, first LED and length at `0x294..296` stay. A new effect writes its whole [default set](#default-effect-settings). On Rotating rainbow, speed is `0x2AA..2AB` and colour range `0x2AC..2AD`, both 0..100, and reverse is `0x299` bit 1 (recorded on controller 1). Unknown hue or effect locks the whole record. |

### Review, save and undo

A review holds for one firmware and power-up count.

| Case | Rule |
|---|---|
| Sensors, display, pump, fan and lighting | Nothing is written during an alarm, without a coolant reading or at the coolant limit. |
| Alarms | The alarm word is needed before and after writing. Any alarm without a switch stops the write. |
| Undo choices of the page | They must match the undo files again before writing. |
| `no-write` error | The worker refused before sending settings. |
| Fan or pump | Confirm the fan connector, or the lowest pump output. |
| Flow sensor or correction in flow mode | Confirm the lowest pump output, also in a restore. |
| Undo | Pump and fan are separate groups. The coolant offset, flow sensor and flow correction share one history, so older offset undo files still work. Undo keeps the other groups. A page offers it only while the profile it was made in is active. |
| Profiles | The service keeps all four per serial and firmware. It fills missing ones from the first read. |
| Profile switch | It writes the whole stored report with the new number and stages its own pair. |
| Verified change | It updates the active profile if both matched before. |

From protocol 71 a flow sensor or correction travels in its own request,
with the offset if that changed too. In flow mode it needs
`confirm_pump`, like a pump edit. An offset alone keeps the older
request. With an older service the window locks the flow sensor, and
refuses a backup or profile that would change it. How the pump reacts to
these words is unmeasured. Coldplate does not start the flow calibration.

A new coolant limit above 50 °C needs protocol 74. With an older service
the window stops at 50 °C, asks for an update and refuses a backup's
**Alarms** row with a higher limit. That service still restores a higher
limit from its undo files and switches to a profile that holds one.

Page restore takes only listed fields from Coldplate backups.
For each fan or pump, a target or curve needs the same temperature
source as now. This also applies to Undo and Original Settings.
A power preset needs no source. Keep all other bytes.
The service marks checked snapshots with `control_sources_checked`.
With an older service the window offers only preset restores from history.
Sync the recovery pair. Check both choices again on the edited page.
After each USB wait, check the connection, device and recovery files.
Check each queued status for a restart, alarms and coolant before
taking a fresh reading. Repeat after the final settings read.
Count from the last known empty queue. A reading a second old cannot
authorise a transfer or confirm a save. Check the socket directly
before the write. Once it is sent, the save follows even if the window
closes. Unplugging and sleep still stop it.
After the read-back of a display or lighting change the service sends
`settings-written`. **Display** or **RGBpx** then takes the next change, with
**Review Changes** grey until the final answer. A failed save drops a prepared
change. All other pages stay locked.
Send once. Keep replaced pending files as numbered conflicts outside Undo.

1. Send feature `0x03` and compare all 809 bytes on read-back.
2. Wait 3.8 s as on OCTO. Check queued readings.
   Check fresh status, coolant, alarms and all settings.
3. Save by feature `02 00 00 00 02 00 00 00 00 34 C6`.
   Repeat both checks before replacing the confirmed undo pair.
   Keep the last confirmed pair across interrupted edits. When another edit
   starts, keep matching pairs in `.interrupted`, newest first, until a save
   succeeds. Offer only the pair that matches the live settings.
   Kernel, aquapx and open-aqua Linux report feature
   transport. On Windows, open-aqua uses output.

### Controller speed

A preset in the Windows software writes only the five words from +7 to
+0xF and the checksum. The values equal the
[OCTO's presets](octo-protocol.md#sensors-and-fans). User defined alone writes
nothing.

| Output | Recorded | Assumed from the pump |
|---|---|---|
| Pump | All five presets, each typed field and its limits | |
| Fan | +2 and +1 | Normal, −1, −2 and typed fields |

The recorded limits are P, I and D 0..30000, reset time 0.1..60 s and
hysteresis 0..10 K. The window keeps to them. The service takes any
stored word, so an undo or a backup returns values outside them byte for
byte. What the pump does with these words is unmeasured. The window's
warning about a high P comes from the
[OCTO](octo-protocol.md#target-temperature).

Requests carry the words as `factor-p`, `factor-i`, `factor-d`,
`reset-time` and `hysteresis` from protocol 68. With an older service the
window refuses the change and asks for an update.

### Default effect settings

In the recording a newly chosen effect replaced everything after the
length: flags, source, attenuation, both curves, parameters and colours.
For 13 of the 14 effects Coldplate offers, those bytes match the OCTO's
defaults. Rotating rainbow's own were not recorded, because it was
already active. Coldplate uses the OCTO's for it.

A lighting request carries the record as `record` from protocol 67.
Without it the service changes only the first colour and refuses another
effect. With an older service the window changes only the switch,
brightness and base colour. The brightness of a base colour then goes to
`0xED`, as it did before.

## Names report `0x08`

Shared HID feature, 773 bytes. The recorded report begins `08 00 03`.
Slot `n` starts at `3 + 24n` and holds 24 bytes, padded with zeros.
Coldplate shows its default label for an empty slot. The CRC covers bytes 1 to 770, as in
the settings report.

| Slots | Names |
|---|---|
| 0, 1 | Fan, pump |
| 8 | LED controller 1 |
| 16, 17 | Coolant, flow |
| 22 | LED strip |
| 24..31 | Software sensors 1..8 |

The slots come from the [recording](https://github.com/sknowledge1/virtual_devices/tree/main/fixtures/d5next-1027)
of firmware 1027. The Windows software took up to 23 characters for the
fan, pump, coolant, strip and controller 1. For the other slots that
limit is **assumed**. The remaining slots, the character set and the two
bytes after the ID on other firmware are open.

Coldplate writes 1 to 23 printable ASCII characters, or an empty slot.
A slot with other bytes, or with text after its first zero, stays byte
for byte. The window refuses to edit it, because it could not undo the
change exactly.

Requests to read and change names exist from protocol 72. An older
service gets none, and the window asks for an update. A change names the
reviewed settings, names, firmware and power-up count. The service
refuses it if one of them differs, an alarm is active, the coolant has no
reading, or it is at or above the enabled limit.

1. Send feature `0x08` once and read back `0x08` at once.
2. Wait 3.8 s, then read `0x08` and `0x03` and compare both. Save as for
   settings. The save covers the whole device, so it can also keep an
   earlier unconfirmed settings change. The page and the review say so.
3. Read and compare both reports again.

Every status report that arrives from the first read to the end is
checked for an alarm, a missing coolant reading and the enabled limit, as
in a settings save. After step 1 such a report, a difference or a lost
reply leaves the names unconfirmed. The service does not save or send them
again.

Names have their own first and last pair beside the settings pairs, in
`names-original.bin` and `names.bin`. Undoing one leaves the other alone.
A window that knows the names report puts all of it in a device backup if
the service has protocol 72 and could read it. Otherwise the backup holds
only the settings, and **System** says so. A restore takes the 14 slots
above and skips those it could not undo. Older windows refuse a backup
with names.

## Not used

Remaining bytes are open.
Coldplate skips bulk software sensors `0x04` (open-aqua notes 51 bytes,
code 67).
