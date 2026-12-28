# D5 NEXT USB protocol

Pump `0c70:f00e`. All hardware evidence is **reported**, Coldplate has no
hardware test. A wrong write can stop coolant flow.
Open questions: [#68](https://github.com/sknowledge1/Coldplate/issues/68).

| Source | Evidence |
|---|---|
| [open-aqua](https://github.com/lamba92/open-aqua) `ac7ca99`, experimental | Most offsets: `DeviceRegistry.kt`, `StatusReportParser.kt`, `ConfigParser.kt`, `docs/devices/SPECIFICATIONS.md` |
| Kernel `aquacomputer_d5next`, [out-of-tree driver](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon) `9ae7fd5`, `re-docs/PROTOCOLS.md` | Coolant offset and range, fan power, curves, status length, supplies. Flow in `264d57c`. Alarms in [PR 76](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/76) `8522b60`, its author tested only `0x324` |
| [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) `9e2d677` (`D5Next.cs`), [liquidctl](https://github.com/liquidctl/liquidctl) `292dc56` (`aquacomputer.py`) | Status length, voltages, flow |
| [daisyloop](https://github.com/AAPPHH/daisyloop) `b7c4072849`, `snapshot/d5-control.md` | Writes confirmed targets `0x46` (fan) and `0x9B` (pump). Pump 4786–4821 rpm at 100%, 2570 at 19.8%, near 1835 at about 15%. 0% not measured |
| **Recording** [`fixtures/d5next-1027`](https://github.com/sknowledge1/virtual_devices/tree/main/fixtures/d5next-1027) | The Windows software read a real pump on firmware 1027 but wrote to a copy. Shows which bytes a setting changes, nothing about how the pump reacts |
| [aquapx](https://github.com/hirparak/aquapx) `5810f1e`, `re/PROTOCOL.md`, [driver](https://github.com/hirparak/aquapx/blob/5810f1e/internal/aqua/d5next.go) | Lighting, effects |

open-aqua's section 7.1 gives obsolete controller bases `0x36` and `0x8B`.
daisyloop's writes and the recording confirm `0x41` and `0x96`.
Settings put the fan first, open-aqua numbers the pump first.

Offsets include the ID at zero. Words are big-endian, two bytes.
Temperatures are signed 0.01 °C, powers 0.01% unless electrical.

## Status report `0x01`

Interrupt IN, about once per second. 158 bytes on firmware 1019 (driver
notes, LibreHardwareMonitor, liquidctl).
[Two pumps](https://github.com/sknowledge1/Coldplate/issues/68#issuecomment-7933367564)
advertised 162 on interface 1, their firmware and the extra four bytes are
open. Coldplate needs ≥118 (open-aqua and kernel minimum, through pump speed).

| Offset | Field |
|---|---|
| `0x03/05`, `0x0D`, `0x18` | Serial halves (five decimal digits each, kernel `serial_number_show`), firmware, power-ups (4 bytes) |
| `0x37/39` | +12/+5 V supplies, 0.01 V |
| `0x3F + 2n`, `0x57` | Software temperatures n=0..7, coolant. Missing `0x7FFF` or `0x8000` (open-aqua) |
| `0x59` | Flow, 0.1 l/h. Missing `0x7FFF` in 1019 sample. LibreHardwareMonitor calls it virtual, the in-tree driver omits it |
| `0x5B` | Matches flow with a sensor on the fan connector (driver PR 106), zero in 1019 sample. Meaning open |
| `0x5F` fan, `0x6C` pump | Five words each (open-aqua): output power, voltage (0.01 V), current (mA), electrical power (0.01 W), speed (rpm). OCTO flags at +12 unconfirmed |
| `0x8B` | Four alarm bytes, read from 143 bytes on. PR 76 bits: 0/1 supplies +12/+5 V, 2/3 fan short/over-current, 4 pump speed, 8/9/10 flow/coolant/fan speed |

## Settings report `0x03`

Shared HID feature, 809 bytes.

| Base | From the recording |
|---|---|
| `0x01` | Word `0x0003`, structure version **assumed**. The device collector tests no pump with another one |
| `0x06`, `0x07` | Units. 0 °C, 1 °F. Flow 0 litres, 4 imperial, 2 US gallons |
| `0x09` | Seconds per page 3..29, 30 changes pages by hand |
| `0x0A` | Four bytes of pages, all may be off. Bits 0..14: device information, pump speed/flow, pump power, pump speed/coolant, fan power/speed, fan voltage/power, fan speed/coolant, pump/fan speed, pump/fan power, pump/fan output, coolant/flow, charts 1..4. Bit 30 fan summary, 31 pump summary |
| `0x12`, `0x13` | Brightness 0 high, 1 medium, 2 low. Idle brightness, also 3 off |
| `0x18` | Flags 0 rotate, 1 touch, 3 auto invert off, 4 keys off. Flag 2 invert **assumed** from the high flow NEXT, greyed out in the recording |
| `0x19 + 4n` | Charts n=0..3. Source 0..15: coolant, flow, fan output, voltage, current, power, speed and controller, the same six for the pump, 12 V, 5 V. Then interval in 0.1 s: 1 (named 0.5 s), 10, 50, 100, 300, 600, 3000, 6000 |
| `0x29` | Pulses per litre of the [flow sensor](#flow-sensors) |
| `0x2B` | Signed flow correction in 0.01%, ±2500 |
| `0x2D` | Signed coolant offset in 0.01 K, ±1500 (also kernel `temp1_offset` ±15,000 m°C) |
| `0x2F` fan, `0x38` pump | 9 bytes. Fan flags bit 0 hold minimum, 1 start boost, each switched alone. Driver notes mark pump flags unused, the driver hides both flag files ([OCTO bit discrepancy](octo-protocol.md#where-other-projects-disagree)). Words +1/+3/+5 minimum/maximum/fallback power, +7 graph maximum rpm, fan 100..20000, pump 100..10000 |
| `0xEB` | Target flow of the pump, 0.1 l/h, 50..300 l/h |
| `0x320` | Alarms, bits 0 flow, 1 pump at 100% on a flow alarm, 2 coolant, 3 fan speed, 14 red flashing, 15 buzzer (also PR 76) |
| `0x322` | Flow limit, 0.1 l/h, 0..300 l/h |
| `0x324` | Signed [coolant limit](#coolant-limit), 5..100 °C (also PR 76) |
| `0x326` | Profile 1..4 |

| Base | Other fields |
|---|---|
| `0x41` fan, `0x96` pump | Controllers, 85 bytes each, below |
| `0xED`, `0xEE` | Brightness byte 0..255, flags word (bit 1 of `0xEF` disables LEDs) |
| `0xF0 + 70n` | Eight [OCTO LED records](octo-protocol.md#rgbpx). The recording edited controllers 1 to 6. aquapx wrote controller 7 (n=6, `0x294`), the pump's own: effect +3, hue +46 (1536 steps/turn), saturation +48. Its other fields are **assumed** from controller 1 |
| Last word | [OCTO checksum](octo-protocol.md#checksum) over bytes 1..806 |

Controller offsets include the mode byte (+1 here equals OCTO +0).

| Offset | Field |
|---|---|
| +0 | 0 preset, 1 target, 2 curve, 3 flow (pump only). A pump on firmware 1019 in mode 3 without a flow reading stayed at its minimum power, not the fallback ([captures](https://gitlab.com/CalcProgrammer1/OpenRGB/-/issues/2111)) |
| +1, +5 | Preset power, target temperature |
| +3 | Source. Coolant 0, as driver `9ae7fd5` writes. **Assumed** software 1..8 per open-aqua, without a flow slot. A missing source gives fallback power (driver docs, measured on OCTO only) |
| +7..+0xF | P, I, D 0..30000, D reset 0.1..60 s in 0.1 s, hysteresis 0..10 K in 0.01 K (recording) |
| +0x11 | Unknown |
| +0x13, +0x15+2i, +0x35+2i | Startup temperature, point temperature and power (i=0..15) |

Driver `9ae7fd5` writes the pump's fields except target, controller speed and
startup. Pump target and startup follow the fan's layout.

Remaining bytes are open. Coldplate does not send software sensors
(bulk `0x04`, open-aqua notes 51 bytes, code 67).

### Flow sensors

| Count | Sensor |
|---|---|
| 0 | Virtual |
| 144 / 148 / 147 | high flow 2: water over 7 mm / water up to 7 mm / DP Ultra over 7 mm |
| 173, 159 | high flow LT, high flow |
| 256, 509 | Digmesa 5.6 mm, 3.3 mm |

Only the high flow 2 had its coolant and fittings changed. That the other
counts mean water, and up to 7 mm for both high flows, is **assumed** from
the [OCTO](octo-protocol.md#flow-calibration).

### Coolant limit

The [D5 NEXT manual](https://aquacomputer.de/tl_files/aquacomputer/downloads/manuals/D5_NEXT_english.pdf)
§21.1 rates coolant at 0..50 °C. Which limits the firmware accepts, and what
a real pump does above 50 °C, is unmeasured. A new limit needs a clear alarm
word, coolant below the active limit and, before writing and before saving,
at least 2 °C below the new one. Raising it above 50 °C needs coolant at
most 48 °C. A profile switch follows the same rules, with the coolant its
own offset would give. A stored limit outside 5..100 °C blocks changes.

### Controller speed

A preset in the Windows software writes only words +7..+0xF and the
checksum, with the [OCTO's values](octo-protocol.md#sensors-and-fans).
User defined alone writes nothing.
Recorded: all pump presets, typed fields and limits, and the fan's +2 and +1.
**Assumed** from the pump: the fan's Normal, −1, −2 and typed fields.
What the pump does with these words is unmeasured. The warning about a high
P comes from the [OCTO](octo-protocol.md#target-temperature).

### Lighting

A newly chosen effect replaced everything after the record's length. For 13
of the 14 effects Coldplate offers (1–5, 7–12, 14, 15, 19) those bytes match
the OCTO's defaults. Rotating rainbow's were not recorded, Coldplate
**assumes** the OCTO's. Recorded on controller 1, in controller 7's place:

| Bytes | Field |
|---|---|
| `0x294..296` | Strip, first LED, length. Coldplate keeps them |
| `0x2C2..2C5` | Base colour: hue 0..1535, saturation, value. Black changes only the value |
| `0x2AA`, `0x2AC`, `0x299` bit 1 | Rotating rainbow speed and colour range, words 0..100, reverse |

### Review, save and undo

A page changes only its own fields and the checksum. A review holds for one
firmware and power-up count.

- **Refused:** any write during an alarm, without a coolant reading or at the
  coolant limit. Only a raised flow, coolant or fan alarm leaves its own
  switch usable. A flow or fan alarm needs a reading that would not raise it
  at once.
- **Pump:** no floor or hold minimum is known, so target, curve and flow
  modes may stop it. The manual's §10.3 spans percent over about 2000 to
  4800 rpm. The user confirms the lowest possible output, also in a restore
  and for a flow sensor or correction in flow mode. It counts a preset below
  the minimum as is, but capped at the maximum in case presets are clipped.
- **Fan:** the user confirms that no pump or flow sensor is on its connector.
- **Curves:** increasing temperatures, −50..150 °C.
- **Kept:** controller source and pump flags `0x38`. A target or curve is
  restored only with the same source as now, a preset with any.
- **Undo:** pump and fan are separate. Offset, flow sensor and correction
  share one history. A page offers undo only while the profile it was made in
  is active, and only if the pair matches the live settings.
- **Profiles:** four per serial and firmware, kept by the service. A switch
  writes the whole stored report. A verified change updates the active
  profile if both matched before.

1. Send feature `0x03` once and compare the read-back.
2. Wait 3.8 s as on OCTO. Check settings and a fresh status. A reading a
   second old cannot authorise a write or confirm a save.
3. Save by feature `02 00 00 00 02 00 00 00 00 34 C6` and repeat the checks.
   Kernel, aquapx and open-aqua on Linux use feature transport, open-aqua on
   Windows uses output.

Once sent, the save follows even if the window closes. Unplugging and sleep
still stop it.

To a copy of the pump, the Windows software sent for **Start calibration** output report
`02 00 00 00 09 00 00 00 00 F5 63` ([recording](https://github.com/sknowledge1/virtual_devices/tree/main/fixtures/d5next-1027-2)).
Coldplate does not. Firmware 1027 also lists feature `0x0C` (1025 bytes),
probably the display picture (**inferred**).

## Names report `0x08`

Shared HID feature, 773 bytes, begins `08 00 03`. Slot `n` at `3 + 24n` holds
24 bytes, padded with zeros. The CRC covers bytes 1 to 770.

| Slots (recording) | Names |
|---|---|
| 0, 1 | Fan, pump |
| 8 | LED controller 1 |
| 16, 17 | Coolant, flow |
| 22 | LED strip |
| 24..31 | Software sensors 1..8 |

The Windows software took up to 23 characters for the fan, pump, coolant,
strip and controller 1, **assumed** for the others. The remaining slots, the
character set and the two bytes after the ID on other firmware are open.

Coldplate writes 1 to 23 printable ASCII characters or an empty slot. A slot
with other bytes, or text after its first zero, stays byte for byte.
The refusals above apply.

Write `0x08` once and save as for settings, comparing both reports. The save
covers the whole device, so it can also keep an unconfirmed settings change.
An alarm, missing coolant reading, reached coolant limit, difference or lost
reply after the write leaves the names unconfirmed: neither saved nor sent
again. Names have their own undo, `names-original.bin` and `names.bin`.
