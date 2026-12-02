# D5 NEXT USB protocol

How the D5 NEXT pump (USB ID `0c70:f00e`) talks over USB. Coldplate has
never been connected to a D5 NEXT. Every fact comes from
[open-aqua](https://github.com/lamba92/open-aqua) (commit `ac7ca99`), which
lists the D5 NEXT as "experimental":

| open-aqua file | What it is |
|---|---|
| `DeviceRegistry.kt` | device table |
| `StatusReportParser.kt`, `ConfigParser.kt` | code that reads the reports |
| `docs/devices/SPECIFICATIONS.md` | notes |

Evidence levels, as in `docs/devices/octo-protocol.md`, with one more:

| Level | Meaning |
|---|---|
| **reported** | from open-aqua's code or notes; not yet seen on Coldplate's hardware |
| **assumed** | not shown itself, but worked out from the pattern of what was; the words after it say what it rests on |
| **open** | not yet looked at |

All multi-byte numbers are big-endian. Offsets count from the report ID byte.

## What Coldplate does with it

`coldplatectl d5next status`, `get` and `dump` only read. Coldplate writes
nothing to a D5 NEXT; its service and window do not use it. Writing is left
out on purpose:

- The D5 NEXT is a pump. A wrong write can stop the coolant.
- open-aqua first had the pump's and fan's offsets wrong (its issue #1,
  fixed in commit `94bb613`). No owner has confirmed the fixed ones since.
- Its notes (section 7.1, "Fan Control Base") still give the old offsets,
  `0x36` and `0x8B`. Coldplate follows the code.

## Checksum

The settings report ends in the OCTO's CRC-16/USB, over everything between
the first byte and the last two, which hold it (`docs/devices/octo-protocol.md`,
"Checksum"). **reported**. Coldplate checks it when reading the settings.

## Status report `0x01`

Interrupt IN, 118 bytes, about once a second. **reported**

| Offset | Size | Meaning |
|---|---|---|
| `0x0D` | 2 | firmware version |
| `0x3F` + 2n | 2 | software sensor n (0..7), 0.01 °C, signed; `0x7FFF` or `0x8000` = no value |
| `0x57` | 2 | coolant temperature, 0.01 °C, signed; same "no value" codes |
| `0x5F` | 10 | fan output, see below |
| `0x6C` | 10 | pump, see below |

Pump and fan, from their offset:

| Offset | Size | Meaning |
|---|---|---|
| +0 | 2 | output power, 0.01 % |
| +2 | 2 | voltage, 0.01 V |
| +4 | 2 | current, mA |
| +6 | 2 | electrical power, 0.01 W |
| +8 | 2 | speed, rpm |

The OCTO's fan blocks go on to flags at +12
(`docs/devices/octo-protocol.md`). The fan's block here may too; the pump's
cannot, as the report ends at its speed. Coldplate reads +0 to +8 only.
**assumed** from the report length.

## Settings report `0x03`

HID feature report, 809 bytes. **reported**

| Offset | Size | Meaning |
|---|---|---|
| `0x2D` | 2 | coolant temperature offset, 0.01 °C, signed |
| `0x2F` | 9 | fan setup, see below |
| `0x38` | 9 | pump setup |
| `0x41` | 85 | fan controller, see below |
| `0x96` | 85 | pump controller |

The fan comes before the pump here, but open-aqua numbers its channels
pump 0, fan 1.

Setup, shaped like the OCTO's per-fan setup:

| Offset | Size | Meaning |
|---|---|---|
| +0 | 1 | flags: bit 0 hold minimum power, bit 1 use start boost |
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

open-aqua saves the D5 NEXT's settings with the OCTO's 11-byte output
report `0x02` (`02 00 00 00 02 00 00 00 00 34 C6`). **reported**. Coldplate
does not.

## Not known

| What | Status |
|---|---|
| A names report, as the OCTO has (`0x08`): open-aqua describes none for the D5 NEXT | **open** |
| The serial number, and what the rest of both reports holds | **open** |
| The software sensors packet (bulk `0x04`): open-aqua's notes give 51 bytes for the D5 NEXT, its code 67; Coldplate does not send it | **open** |
