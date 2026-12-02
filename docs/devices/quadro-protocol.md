# QUADRO USB protocol

How the QUADRO fan controller talks over USB, and how well each fact is
established. USB ID `0c70:f00d`. Coldplate has not yet seen a QUADRO. Every
fact comes from [open-aqua](https://github.com/lamba92/open-aqua) (commit
`ac7ca99`): its code, its notes (`docs/devices/SPECIFICATIONS.md`) and its
issues. Or it is carried over from the OCTO
([octo-protocol.md](octo-protocol.md)). "The Windows software" is the
manufacturer's own program for the device.

| Evidence | Meaning |
|---|---|
| **reported** | from open-aqua's code or notes; not yet seen on Coldplate's hardware |
| **assumed** | not reported either, but worked out from the OCTO, whose layout the reported parts follow byte for byte; the words after it say what it rests on |
| **open** | not known |

All multi-byte numbers are big-endian. Offsets count from the report ID
byte.

## What users of open-aqua confirmed

open-aqua calls its QUADRO support "full protocol and limits support". What
its users said:

| Topic | What happened | Source |
|---|---|---|
| Readings | **confirmed** by one user: speed, power, voltage and current of all four fans, the temperature sensors and the flow matched the Windows software | issue #8, firmware 1033 |
| Reading the settings | crashed: fan 1 held mode 4. open-aqua then took modes 3 to 6 as "use the settings of fan 1 to 4", as on the OCTO. The user had guessed a mode bound to a temperature sensor; which it is was never checked on the device | issue #8; commit `1925e8b` |
| Writing | **claimed, not confirmed**. A fan could not be set to a fixed 100 %. Put down to the Windows build losing quotes on the engine's command line | issue #2 (Windows, firmware 1034); commit `5b7ed66` |
| Writing | **claimed, not confirmed**. The same failure, put down to reading the settings report one byte too long | issue #17 (Linux, firmware 1034); commit `183316a` |

Both issues were closed without the reporters saying the fix worked. The
Linux user said open-aqua 1.0.1 had worked. That version read 962 bytes and
wrote all 962 back, with the checksum at offset 959. That is its place in a
961-byte report. Later versions put it in the last two of the 962 bytes, and
those writes failed. Since `183316a` open-aqua reads and writes 961 bytes.

## Interfaces and checksum

As on the [OCTO](octo-protocol.md#interfaces) (**reported**):

| Item | Use |
|---|---|
| interface 0 | vendor specific, bulk OUT `0x02`: software sensor values |
| interface 1 | HID: status, settings and the save command |
| checksum | CRC-16/USB over everything between the first byte and the last two, which hold it |

## Status report `0x01`

Interrupt IN, 165 bytes, about once a second (**reported**; confirmed by
the user of issue #8 except where marked).

| Offset | Size | Meaning |
|---|---|---|
| `0x03` | | serial number, as on the OCTO: **open** |
| `0x0D` | 2 | firmware version (1033 and 1034 seen by open-aqua's users) |
| `0x14` .. `0x1F` | | counters, as on the OCTO: **open** |
| `0x34` + 2n | 2 | temperature sensor n (0..3), 0.01 °C, signed; `0x7FFF` = not connected |
| `0x3C` + 2n | 2 | software sensor n (0..15), same encoding (not confirmed) |
| `0x5C` + n | 1 | unit of software sensor n (not confirmed) |
| `0x6E` | 2 | flow, 0.1 l/h |
| `0x70` + 13n | 2 each | fan n (0..3): output power 0.01 %, voltage 0.01 V, current mA, electrical power 0.01 W, speed rpm, at +0, 2, 4, 6, 8 |
| `0x70` + 13n + 12 | 1 | flags; `0x0C` read by open-aqua as a stopped or missing fan (not confirmed) |

## Settings report `0x03`

HID feature report, 961 bytes (`0x3C1`), read with GET_REPORT and written
whole with SET_REPORT (**reported**). What `0x01` holds (the OCTO's
structure version) is **open**. So Coldplate checks only the length, the
report ID and the checksum.

### Head

| Offset | Size | Meaning | Evidence |
|---|---|---|---|
| `0x06` | 2 | flow sensor pulses per litre | reported |
| `0x08` | 2 | flow correction factor, 0.01 %, signed | assumed: the OCTO's place, between two reported fields that sit where the OCTO has them |
| `0x0A` + 2n | 2 | offset of temperature sensor n (0..3), 0.01 °C, signed; open-aqua writes at most ±15 °C | reported |
| `0x18B` .. | | the rest: RGBpx settings (the QUADRO has one RGBpx port), alarms and the profile | open |

### Per-fan setup

Four 9-byte records, fan n (0..3) at `0x12 + 9n` (**reported**), as on the
OCTO:

| Offset | Size | Meaning |
|---|---|---|
| +0 | 1 | flags: bit 0 hold minimum power, bit 1 use start boost |
| +1 | 2 | minimum power, 0.01 % |
| +3 | 2 | maximum power, 0.01 % |
| +5 | 2 | fallback power, 0.01 % |
| +7 | 2 | maximum speed for charts, rpm (open-aqua leaves it as it is) |

### Per-channel controller

Four 85-byte blocks at `0x37 0x8C 0xE1 0x136`, the mode byte before each
(**reported**, except where marked).

| Offset | Size | Meaning |
|---|---|---|
| base − 1 | 1 | mode: 0 power preset, 1 target temperature, 2 curve, 3..6 use the settings of fan 1..4. Mode 4 was seen on a device (issue #8); its meaning, and 3, 5 and 6, rest on the OCTO's numbering |
| +0x00 | 2 | power preset, 0.01 % |
| +0x02 | 2 | controller source: 0..3 temperature sensor 1..4, 4 the flow sensor, 5..20 software sensor 1..16, `0xFFFF` none |
| +0x04 | 2 | target temperature, 0.01 °C, signed |
| +0x06 .. +0x11 | 12 | the controller's factors and times. **assumed** as on the OCTO: factor P, I, D, reset time (0.1 s), hysteresis (0.01 K), then a word of unknown use |
| +0x12 | 2 | curve startup temperature, 0.01 °C, signed |
| +0x14 + 2i | 2 | curve point i (0..15) temperature, 0.01 °C, signed |
| +0x34 + 2i | 2 | curve point i (0..15) controller output, 0.01 % |

open-aqua writes temperatures from -50 to 150 °C and percentages from 0 to
100 %. It writes `0xFFFF` as the source when a fan follows another.
Coldplate leaves the source as it is, as on the OCTO.

### Saving

The same 11 bytes as on the OCTO: `02 00 00 00 02 00 00 00 00 34 C6`.
open-aqua sends them as feature report `0x02` with SET_REPORT straight
after the settings (**reported**). The OCTO's Windows software sends them
as an output report. Whether a QUADRO keeps saved settings through a power
loss is **open**. The user of issue #17 said 1.0.1 worked, but not that a
change survived one.

## Names report

**open**. open-aqua does not read or write names on any device.

## Software sensor packet `0x04`

67 bytes on bulk OUT `0x02`, unlike the OCTO's 51 (**reported**). Coldplate
does not send it yet.

| Bytes | Meaning |
|---|---|
| 0 | `0x04` |
| 1 .. 32 | sixteen values, 0.01 °C |
| 33 .. 48 | sixteen unit bytes, 3 for a temperature |
| 49 .. 64 | sixteen bytes `0x64` |
| 65 .. 66 | checksum over bytes 1 to 64 |

## What Coldplate does with it

`coldplatectl quadro` has `status`, `get`, `set`, `dump` and `restore`. It
warns that its QUADRO support is not yet tested on real hardware. Every
change reads the settings from the device first. It changes only the bytes
asked for, sets the checksum, writes the report, reads it back and compares
it byte for byte. Then, unless `--no-save` is given, it waits 3.8 s and
sends the save.

A QUADRO may drive a pump from any of its four outputs, and Coldplate cannot
tell which. So `set` and `restore --apply` refuse, unless `--force` is
given:

- a minimum, maximum or fallback power, a power preset, or a curve point's
  output below 20 %, on any fan;
- switching off "hold minimum power", which lets the output stop when the
  controller asks for nothing.

`restore` applies the rule to the values that would change.
