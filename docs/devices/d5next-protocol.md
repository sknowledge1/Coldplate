# D5 NEXT USB protocol

What Coldplate knows about how the D5 NEXT pump talks over USB, and how well
each fact is established. USB ID `0c70:f00e`. Coldplate has never been
connected to a D5 NEXT; every fact here comes from
[open-aqua](https://github.com/lamba92/open-aqua) (commit `ac7ca99`): its
device table (`DeviceRegistry.kt`), the code that reads the reports
(`StatusReportParser.kt`, `ConfigParser.kt`) and its notes
(`docs/devices/SPECIFICATIONS.md`). open-aqua lists the D5 NEXT as
"experimental".

Evidence levels, as in `docs/devices/octo-protocol.md`, with one more:

- **reported**: from open-aqua's code or notes; not yet seen on Coldplate's
  hardware.
- **assumed**: not shown itself, but worked out from the pattern of what
  was; the words after it say what it rests on.
- **open**: not yet looked at.

All multi-byte numbers are big-endian. Offsets count from the report ID byte.

## What Coldplate does with it

`coldplatectl d5next status`, `get` and `dump` only read. Coldplate writes
nothing to a D5 NEXT, and its service and window do not use it. Writing is
left out on purpose:

- The D5 NEXT is a pump. A wrong write can stop the coolant.
- open-aqua first had the pump's and the fan's offsets wrong (its issue #1,
  fixed in commit `94bb613`), and no owner has confirmed the fixed ones since.
- The fixed offsets are in open-aqua's code, but the table in its notes
  (section 7.1, "Fan Control Base") still gives the old ones, `0x36` and
  `0x8B`. Coldplate follows the code.

## Checksum

The settings report ends in the same CRC-16/USB as the OCTO's: over
everything between the first byte and the last two, which hold it
(`docs/devices/octo-protocol.md`, "Checksum"). **reported**. Coldplate checks it
when it reads the settings.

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

On the OCTO each fan's block goes on to +12, with flags at +12
(`docs/devices/octo-protocol.md`). The fan's block here may do the same; the pump's
cannot, because the report ends at its speed. Coldplate reads +0 to +8 only.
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

Note that the fan comes before the pump in the settings, and the other way
round in open-aqua's channel numbers (pump 0, fan 1).

Setup, the same shape as the OCTO's per-fan setup:

| Offset | Size | Meaning |
|---|---|---|
| +0 | 1 | flags: bit 0 hold minimum power, bit 1 use start boost |
| +1 | 2 | minimum power, 0.01 % |
| +3 | 2 | maximum power, 0.01 % |
| +5 | 2 | fallback power, 0.01 % |
| +7 | 2 | maximum speed for the bar graph, rpm |

Controller. open-aqua's offsets count from the mode byte; on the OCTO,
Coldplate counts from the byte after it, so +1 here is +0x00 there.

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
does not send it.

## Not known

- A names report, as the OCTO has (`0x08`): open-aqua does not describe one
  for the D5 NEXT. **open**
- The serial number, and what the rest of both reports holds. **open**
- The software sensors packet (bulk `0x04`): open-aqua's notes give 51 bytes
  for the D5 NEXT, its code 67. Coldplate does not send it. **open**
