# QUADRO USB protocol

What Coldplate knows about how the QUADRO fan controller talks over USB, and
how well each fact is established. USB ID `0c70:f00d`. Nothing here has been
seen on a QUADRO by Coldplate: every fact comes from
[open-aqua](https://github.com/lamba92/open-aqua) (commit `ac7ca99`), its
code, its notes (`docs/devices/SPECIFICATIONS.md`) and its issues, or is
carried over from the OCTO (`docs/devices/octo-protocol.md`). "The Windows software"
below is the manufacturer's own program for the device.

Evidence levels:

- **reported**: from open-aqua's code or notes; not yet seen on Coldplate's
  hardware.
- **assumed**: not reported either, but worked out from the OCTO, whose
  layout the reported parts follow byte for byte; the words after it say
  what it rests on.
- **open**: not known.

All multi-byte numbers are big-endian. Offsets count from the report ID
byte.

## What users of open-aqua confirmed

open-aqua calls its QUADRO support "full protocol and limits support". What
its users have said about it:

- **Readings: confirmed** by one user (open-aqua issue #8, firmware 1033):
  speed, power, voltage and current of all four fans, the temperature
  sensors and the flow matched the Windows software.
- **Reading the settings** crashed on that device: fan 1 held mode 4.
  open-aqua then took modes 3 to 6 as "use the settings of fan 1 to 4", as
  on the OCTO (commit `1925e8b`). The user had guessed a mode bound to a
  temperature sensor; which it is was never checked on the device.
- **Writing: claimed, not confirmed.** Two users, both with firmware 1034,
  could not change a fan to a fixed 100 %: issue #2 (Windows), put down to
  the Windows build losing quotes on the engine's command line (commit
  `5b7ed66`), and issue #17 (Linux), put down to reading the settings
  report one byte too long (commit `183316a`). Both were closed without the
  reporters saying the fix worked. The Linux user said open-aqua 1.0.1 had
  worked. That version read 962 bytes and wrote all 962 back, but put the
  checksum at offset 959, where it belongs in a 961-byte report; the later
  versions put it in the last two of the 962 bytes, and those writes
  failed. Since `183316a` open-aqua reads and writes 961 bytes.

## Interfaces

As on the OCTO (**reported**): interface 0 vendor specific with bulk OUT
`0x02`, for software sensor values; interface 1 HID, for status, settings
and the save command.

## Checksum

CRC-16/USB over everything between the first byte and the last two, which
hold it, as on the OCTO (**reported**).

## Status report `0x01`

Interrupt IN, 165 bytes, about once a second (**reported**; confirmed by
the user of issue #8 except where marked).

| Offset | Size | Meaning |
|---|---|---|
| `0x0D` | 2 | firmware version (1033 and 1034 seen by open-aqua's users) |
| `0x34` + 2n | 2 | temperature sensor n (0..3), 0.01 °C, signed; `0x7FFF` = not connected |
| `0x3C` + 2n | 2 | software sensor n (0..15), same encoding (not confirmed) |
| `0x5C` + n | 1 | unit of software sensor n (not confirmed) |
| `0x6E` | 2 | flow, 0.1 l/h |
| `0x70` + 13n | 2 each | fan n (0..3): output power 0.01 %, voltage 0.01 V, current mA, electrical power 0.01 W, speed rpm, at +0, 2, 4, 6, 8 |
| `0x70` + 13n + 12 | 1 | flags; `0x0C` read by open-aqua as a stopped or missing fan (not confirmed) |

The serial number at `0x03` and the counters at `0x14` to `0x1F`, as on the
OCTO, are **open**.

## Settings report `0x03`

HID feature report, 961 bytes (`0x3C1`), read with GET_REPORT and written
whole with SET_REPORT (**reported**). What `0x01` holds (the OCTO's
structure version) is **open**, so Coldplate checks only the length, the
report ID and the checksum.

### Head

| Offset | Size | Meaning | Evidence |
|---|---|---|---|
| `0x06` | 2 | flow sensor pulses per litre | reported |
| `0x08` | 2 | flow correction factor, 0.01 %, signed | assumed: the OCTO's place, between two reported fields that sit where the OCTO has them |
| `0x0A` + 2n | 2 | offset of temperature sensor n (0..3), 0.01 °C, signed; open-aqua writes at most ±15 °C | reported |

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
100 %. It writes `0xFFFF` as the source when a fan is set to follow another;
Coldplate leaves the source as it is, as it does on the OCTO.

The rest of the report, from `0x18B`, is **open**: the RGBpx settings (the
QUADRO has one RGBpx port), alarms and the profile.

### Saving

The same 11 bytes as on the OCTO, `02 00 00 00 02 00 00 00 00 34 C6`, which
open-aqua sends as feature report `0x02` with SET_REPORT straight after the
settings (**reported**). The OCTO's Windows software sends them as an output
report instead. Whether a QUADRO keeps saved settings through a power loss
is **open**: the user of issue #17 said 1.0.1 worked, but not that a change
survived one.

## Names report

**open**. open-aqua does not read or write names on any device.

## Software sensor packet `0x04`

67 bytes on bulk OUT `0x02`, unlike the OCTO's 51: `0x04`, sixteen values
(0.01 °C), sixteen unit bytes (3 for a temperature), sixteen bytes `0x64`,
then the checksum over bytes 1 to 64 (**reported**). Coldplate does not send
it yet.

## What Coldplate does with it

`coldplatectl quadro` has `status`, `get`, `set`, `dump` and `restore`. Every
change reads the settings from the device first, changes only the bytes of
the settings asked for, sets the checksum, writes the report, reads it back
and compares it byte for byte, and then, unless `--no-save` is given, waits
3.8 s and sends the save. Before writing it says that its QUADRO support is
not yet tested on real hardware.

A QUADRO may drive a pump from any of its four outputs, and Coldplate cannot
tell which. So `set` and `restore --apply` refuse, unless `--force` is
given:

- a minimum, maximum or fallback power, a power preset, or a curve point's
  output below 20 %, on any fan;
- switching off "hold minimum power", which lets the output stop when the
  controller asks for nothing.

`restore` applies the rule to the values that would change.
