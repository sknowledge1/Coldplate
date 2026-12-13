# D5 NEXT USB protocol

D5 NEXT pump (`0c70:f00e`). All evidence comes from other projects.
Coldplate has yet to test this pump.

| Source | What it gives |
|---|---|
| [open-aqua](https://github.com/lamba92/open-aqua) (commit `ac7ca99`; lists the D5 NEXT as "experimental"): `DeviceRegistry.kt`, `StatusReportParser.kt`, `ConfigParser.kt`, `docs/devices/SPECIFICATIONS.md` | most offsets |
| the kernel's `aquacomputer_d5next` driver, and its out-of-tree repository ([aquacomputer_d5next-hwmon](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon), commit `9ae7fd5`, `re-docs/PROTOCOLS.md`) | coolant offset and range, fan power and curve locations, status length and supply voltages; flow in its commit `264d57c`; alarms in its open [PR 76](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/76) (commit `8522b60`), whose author tested only the limit at `0x324` |
| [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) (commit `9e2d677`, `D5Next.cs`), [liquidctl](https://github.com/liquidctl/liquidctl) (commit `292dc56`, `aquacomputer.py`) | status length, voltages, flow |
| [aquapx](https://github.com/hirparak/aquapx) (commit `5810f1e`, `re/PROTOCOL.md` and [the driver](https://github.com/hirparak/aquapx/blob/5810f1e/internal/aqua/d5next.go)) | lighting fields and effect codes |

## Evidence

| Level | Meaning |
|---|---|
| **reported** | from the projects above; not yet seen on Coldplate's hardware |
| **assumed** | not shown itself, but worked out from the pattern of what was; the words after it say what it rests on |
| **open** | not yet looked at |

All multi-byte numbers are big-endian. Offsets count from the report ID byte.

## What Coldplate does with it

Sensors falls back to Linux when USB reports stop.
Pump, Fan, RGBpx and Alarms share report `0x03`.
`coldplatectl d5next` takes `--serial NUMBER` before the command.
[#60](https://github.com/sknowledge1/Coldplate/issues/60) tracks readings and settings.
The service writes only the fields below. Pump control stays read-only.

- The D5 NEXT is a pump. A wrong write can stop the coolant.
- open-aqua first had the pump's and fan's offsets wrong (its issue #1,
  fixed in commit `94bb613`). No owner has confirmed the fixed ones since.
- Its notes (section 7.1, "Fan Control Base") still give the old offsets,
  `0x36` and `0x8B`. Coldplate follows the code.

## Checksum

Coldplate verifies the [OCTO checksum](octo-protocol.md#checksum).
CRC-16/USB covers bytes 1 to 806. The last two hold it. **reported**.

## Status report `0x01`

Interrupt IN, about once a second. **reported**

| Length | Source |
|---|---|
| 158 bytes (`0x9E`), firmware 1019 | out-of-tree driver notes, LibreHardwareMonitor, liquidctl |
| 118 bytes | open-aqua; the kernel driver's least length, ending with the pump's speed |

The service needs a unique matching USB serial and at least 118 bytes.
`dump` can save a shorter report with a matching serial number.
For a backup it needs the full settings report and a second status reading.
The serial, firmware and power-up count must still match.
Keep these files private.

| Offset | Size | Meaning | Source |
|---|---|---|---|
| `0x03`, `0x05` | 2 each | two halves of the serial number, each printed as five decimal digits | kernel driver, `serial_number_show` |
| `0x0D` | 2 | firmware version | all |
| `0x18` | 4 | number of power-ups | kernel driver |
| `0x37` | 2 | +12 V supply, 0.01 V | kernel driver, LibreHardwareMonitor, liquidctl |
| `0x39` | 2 | +5 V supply, 0.01 V | the same |
| `0x3F` + 2n | 2 | software sensor n (0..7), 0.01 °C, signed; `0x7FFF` or `0x8000` = no value | open-aqua |
| `0x57` | 2 | coolant temperature, 0.01 °C, signed; same "no value" codes | open-aqua |
| `0x59` | 2 | flow, 0.1 l/h; `0x7FFF` = none (**reported**: in the out-of-tree driver's firmware 1019 example report) | offset: out-of-tree driver, LibreHardwareMonitor ("virtual flow"). The in-tree kernel driver shows no flow |
| `0x5B` | 2 | the same value as `0x59` with a flow sensor on the fan connector; `0` in the firmware 1019 example. What it means is **open** | out-of-tree driver's pull request 106 and example report; the driver does not read it |
| `0x5F` | 10 | fan output, see below | open-aqua |
| `0x6C` | 10 | pump, see below | open-aqua |
| `0x8B` | 4 | alarm word. Bits: 0 +12 V, 1 +5 V, 2 fan short circuit, 3 fan over-current, 4 pump speed, 8 flow, 9 water temperature, 10 fan speed (**reported**). Sensors and `status` show the word and possible meanings from 143 bytes on | PR 76 |

Pump and fan, from their offset:

| Offset | Size | Meaning |
|---|---|---|
| +0 | 2 | output power, 0.01 % |
| +2 | 2 | voltage, 0.01 V |
| +4 | 2 | current, mA |
| +6 | 2 | electrical power, 0.01 W |
| +8 | 2 | speed, rpm |

The OCTO's fan blocks go on to flags at +12
(`docs/devices/octo-protocol.md`). Whether the D5 NEXT's do is **open**;
Coldplate reads +0 to +8 only.

## Settings report `0x03`

HID feature report, 809 bytes. **reported**

| Offset | Size | Meaning |
|---|---|---|
| `0x2D` | 2 | coolant temperature offset, 0.01 °C, signed, −1500 to 1500. The kernel driver limits `temp1_offset` to ±15,000 millidegrees |
| `0x2F` | 9 | fan setup, see below |
| `0x38` | 9 | pump setup |
| `0x41` | 85 | fan controller, see below |
| `0x96` | 85 | pump controller |
| `0xED` | 1 | LED brightness, 0..255 (aquapx) |
| `0xEE` | 2 | LED flags: `0x02` in `0xEF` = LEDs off (aquapx) |
| `0xF0` + 70n | 70 | LED records in the OCTO's form. aquapx wrote record 6 (`0x294`): effect at +3, hue at +46 (1536 steps a turn), saturation at +48. Their count is **assumed**: eight end exactly at `0x320`, where the alarm settings start |
| `0x320` | 2 | alarm enable bits: 0 and 1 flow, 2 water temperature, 3 fan speed, 14 blink the LEDs, 15 buzzer (**reported**: PR 76, whose author says "need to test more"). Alarms marks these meanings as unconfirmed. `get` prints the mask as `alarm.enable` |
| `0x322` | 2 | **open** |
| `0x324` | 2 | water temperature alarm limit, 0.01 °C, signed (**reported**: PR 76). `get` shows it as `alarm.coolant-limit` |
| `0x326` | 1 | **open**; the closed PR 2 calls it the profile ID |

The fan comes first here. open-aqua numbers the pump first.

Setup, shaped like the OCTO's per-fan setup:

| Offset | Size | Meaning |
|---|---|---|
| +0 | 1 | fan only, flags: bit 0 hold minimum power, bit 1 use start boost. The pump has none: the out-of-tree driver notes mark them unused for it. Coldplate shows them for the fan alone. The out-of-tree driver's files for them, one bit too high on the [OCTO](octo-protocol.md#where-other-projects-disagree), are hidden on both channels here |
| +1 | 2 | minimum power, 0.01 % |
| +3 | 2 | maximum power, 0.01 % |
| +5 | 2 | fallback power, 0.01 % |
| +7 | 2 | maximum speed for the bar graph, rpm |

Controller. open-aqua counts from the mode byte; on the OCTO Coldplate
counts from the byte after it, so +1 here is +0x00 there.

| Offset | Size | Meaning |
|---|---|---|
| +0x00 | 1 | mode: 0 power preset, 1 target temperature, 2 curve |
| +0x01 | 2 | power preset, 0.01 % |
| +0x03 | 2 | controller source: 0 the coolant sensor, 1..8 software sensor 1..8 (**assumed**: open-aqua's general rule, with no flow sensor slot on this device) |
| +0x05 | 2 | target temperature, 0.01 °C, signed |
| +0x07 | 12 | controller speed (P, I, D and timing); not broken down by open-aqua |
| +0x13 | 2 | curve startup temperature, 0.01 °C, signed |
| +0x15 + 2i | 2 | curve point i (0..15) temperature, 0.01 °C, signed |
| +0x35 + 2i | 2 | curve point i (0..15) power, 0.01 % |

### Saving

Each write updates the checksum. Other bytes stay as read.

| Page and command | Writable offsets | Meaning |
|---|---|---|
| Sensors, `calibrate` | `0x2D..0x2E` | coolant offset, ±15 °C |
| Fan, `fan` | `0x30..0x35` | minimum, maximum and fallback, each from 0 to 100% |
| | `0x41..0x43` | mode and preset from 0 to 100% |
| | `0x46..0x47` | target temperature |
| | `0x54..0x95` | startup temperature and all 16 curve points |
| RGBpx, `lighting` | `0xED` and bit 1 of `0xEF` | brightness and the master switch |
| | `0x297` | effect codes 1–5, 7–12, 14, 15 and 19 |
| | `0x2C2..0x2C4` | hue 0–1535 and saturation 0–255 |

Save bytes are **reported**.

| Coldplate | Check |
|---|---|
| Restore a page | Take only the fields above from a Coldplate backup. Keep the rest from the pump. A target or curve needs the same fan source. |
| Review fan settings | Check the active mode before and after. An active curve needs increasing temperatures. Use the QUADRO editor's limits of −50 to 150 °C. |
| Review lighting | An unknown effect or hue locks both the effect and colour. Brightness and the switch remain available. |
| Send feature `0x03` | Compare all 809 bytes on read-back |
| Wait 3.8 s as on the OCTO | Discard queued readings. Check a new status report, coolant, alarms and all settings |
| Save with feature `0x02` | Repeat both checks |

| Bytes | Sent as | Source |
|---|---|---|
| `02 00 00 00 02 00 00 00 00 34 C6` | feature report `0x02` | aquapx; open-aqua on Linux; the kernel driver's source |
| the same | output report `0x02` | open-aqua on Windows |

## Not known

| What | Status |
|---|---|
| A names report, as the OCTO has (`0x08`): open-aqua describes none for the D5 NEXT | **open** |
| The remaining bytes in both reports | **open** |
| The software sensors packet (bulk `0x04`): open-aqua's notes give 51 bytes for the D5 NEXT, its code 67; Coldplate does not send it | **open** |
