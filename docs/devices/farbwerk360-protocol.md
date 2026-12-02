# farbwerk 360 USB protocol

What Coldplate knows about how the farbwerk 360 RGBpx controller talks over
USB, and how well each fact is established. USB ID `0c70:f010`. No farbwerk
360 has been connected to Coldplate yet: everything here comes from other
projects, mostly from [aquacontrol](https://github.com/raffaele-90/aquacontrol)
(commit `2299824`), which says it was tested on a farbwerk 360 with
**firmware 1025** and worked out its facts from the USB traffic of the
Windows software. The status report comes from
[open-aqua](https://github.com/lamba92/open-aqua) (commit `ac7ca99`), which
has not tried a farbwerk 360 either. "The Windows software" below is the
manufacturer's own program for the device.

The farbwerk 360 is much like the OCTO's lighting part; where a fact is the
same as or differs from the OCTO, this says so. The OCTO's own facts are in
`docs/devices/octo-protocol.md`.

Evidence levels:

- **reported**: from aquacontrol's code or notes (or open-aqua's, where
  named); not yet seen on Coldplate's hardware.
- **assumed**: not shown itself, but worked out from the pattern of what
  was, mostly from the OCTO; the words after it say what it rests on.
- **open**: not known.

All multi-byte numbers are big-endian, as on the OCTO (for the effect
parameters see "Byte order of the parameters"). Offsets count from the
report ID byte.

## Interfaces

aquacontrol and Coldplate use only the HID interface (interface 1), through
hidraw. open-aqua says the device has a vendor interface 0 for software
sensor values, as the OCTO does; Coldplate does not use it for the farbwerk
360. **reported**

## Checksum

CRC-16/USB over bytes 1 to 1663 of the settings report, stored big-endian in
the last two bytes: the same checksum as the OCTO's. aquacontrol writes it as
polynomial `0x8005` with reflected input and output, initial value `0xFFFF`
and final XOR `0xFFFF`, which is the same CRC as the OCTO's reflected
`0xA001`. **reported**

## Status report `0x01`

Interrupt IN, 182 bytes (`0xB6`). **reported** by open-aqua. That its ID is
`0x01` and that it comes about once a second is **assumed**: the OCTO's, and
open-aqua's offsets count from the ID byte as for the OCTO.

| Offset | Size | Meaning |
|---|---|---|
| `0x03` | 4 | serial number, two 16-bit halves, as on the OCTO |
| `0x0D` | 2 | firmware version |
| `0x32` + 2n | 2 | temperature sensor n (0..3), 0.01 °C, signed; `0x7FFF` = not connected |
| `0x3A` + 2n | 2 | software sensor n (0..15), same encoding |

All **reported** by open-aqua. The OCTO has its sensors further on, at
`0x3D` and `0x45`. Signed is **assumed**, as on the OCTO; open-aqua reads
them signed too.

## Settings report `0x03`

HID feature report, 1666 bytes. aquacontrol writes it whole with SET_REPORT,
and the change shows at once. **reported**

aquacontrol never reads the report. It sends a fixed block taken from its
author's device, with only its own LED controllers filled in, so everything
else on the device is overwritten with that unit's values. Coldplate does not
do this: it reads the report with GET_REPORT, changes only the bytes asked
for, writes it, and reads it back to compare. That GET_REPORT works on the
farbwerk 360 is **assumed**: it does on the OCTO, and open-aqua reads it the
same way.

### Saving

HID output report `0x02`, 11 bytes, the same as the OCTO's:
`02 00 00 00 02 00 00 00 00 34 C6`. Without it a power loss undoes the
write. **reported**. aquacontrol sends it right after the write; Coldplate
waits 3.8 s, as the Windows software does on the OCTO.

### Head and the rest of the report

| Offset | Size | Meaning | Evidence |
|---|---|---|---|
| `0x01` | 2 | `0x0001` in aquacontrol's block. Coldplate takes it for a structure version and refuses a report with another | **assumed**: the OCTO has `0x0002` in the same place |
| `0x03` | 3 | `02 00 A9` in aquacontrol's block | open |
| `0x08` + 2n | 2 | offset of temperature sensor n (0..3), 0.01 °C, signed | **reported** by open-aqua; Coldplate does not write it |
| `0x10` | 1 | brightness of all four strips, 0..255 | **reported** |
| `0x11` | 2 | 0 in aquacontrol's block | open; the OCTO has its strip flags in the same place, right after its brightness and before its first LED controller (**assumed**: from that pattern only) |
| `0x13` + 70n | 70 | LED controller n (0..19) | **reported** |
| `0x58B` + 3m | 3 | placement table (below) | **reported** |
| `0x5C7` | 185 | aquacontrol's block holds zeros up to `0x641`, then ten 6-byte groups `FF FF 00 00 00 00`, the last ending in `78` instead, then `00 01` | open |
| `0x680` | 2 | checksum | **reported** |

Brightness: aquacontrol turns a percentage into the byte as
percent × 255 / 100, rounded (50 % gives 128). Coldplate uses the OCTO's
rounding, which the Windows software uses there (50 % gives 127). Which one
the Windows software uses on the farbwerk 360 is open, and so is whether
each strip has a brightness of its own: only this one is known.

### LED controllers

Twenty 70-byte records. Unlike the OCTO's, a record does not say where its
LEDs are: that is in the placement table. From +6 to +21, every record
aquacontrol writes holds the bytes the OCTO's record holds for that effect:
data source `0xFFFF`, attenuation 10 and 15, and the speed and brightness
curves. Its parameter defaults are the OCTO's too, except the numbers of
colours, the laser's delays and the wave's parameter 4. The first four bytes
differ: `0F`, the effect, `F0 00` here; strip, first LED, 15 and the effect
on the OCTO.

| Offset | Size | Meaning | Evidence |
|---|---|---|---|
| +0 | 1 | `0x0F` in a controller in use, 0 in one that is not | **reported**. aquacontrol calls it "on" and says each controller lights 15 LEDs; on the OCTO, 15 is the number of LEDs, kept at +2 of its record. What it means is open, so Coldplate leaves it alone |
| +1 | 1 | effect, with the OCTO's codes (below); 0 in a controller not in use | **reported** |
| +2 | 2 | `F0 00` in every record aquacontrol writes | open |
| +4 | 1 | 0 in every record aquacontrol writes | open; on the OCTO the first byte of the flags |
| +5 | 1 | flags, their meaning per effect (below) | **reported**. On the OCTO the second byte of its two-byte flags |
| +6 | 16 | data source, attenuation, speed and brightness curves, as on the OCTO | the bytes **reported**; their meaning **assumed** from the OCTO. Coldplate does not change them |
| +22 + 2i | 2 | parameter i (0..8), in the order of the effect's settings | **reported**; byte order below |
| +40 | 6 | zero | **reported** |
| +46 + 4c | 4 | colour c (0..5): intensity, green, red, blue | **reported** |

Colours: the OCTO keeps a colour as hue, saturation and value; the farbwerk
360 keeps red, green and blue, in the order green, red, blue, after an
intensity byte. aquacontrol always writes the intensity as `0xFF`, and leaves
colours the effect does not use red (`FF 00 FF 00`). The single colour effect
shows colour 0. **reported**. Coldplate changes the three colour bytes and the
intensity separately.

#### Byte order of the parameters

aquacontrol reads parameter i little-endian at +23 + 2i; the OCTO keeps its
parameters big-endian at +22 + 2i. For a value up to 255 the two give the
same bytes, as long as the byte before is 0, and aquacontrol never writes
more than 100 (its sliders end there). Coldplate reads them as on the OCTO
and writes only 0 to 100, so both readings agree on everything it writes.
Which one is right is open.

### Placement table

From `0x58B` (1419), up to 20 records of 3 bytes, one per controller in use:
the controller's number (1..20), the strip (0..3 for RGBpx 1..4) and the
first LED, counted from 0. Zeros follow the last record. The records are
sorted by strip, and within a strip by controller number from high to low.
**reported**

aquacontrol lets the first LED go up to 75: a strip has 90 LEDs and a
controller 15. Coldplate keeps to the same limit, and refuses to change
anything when the table is not in the form above.

aquacontrol numbers controllers in the order they were made and, since it
rewrites the whole report, removing one moves the later ones down. Adding
and removing controllers is not built in Coldplate: `coldplatectl farbwerk360
set` changes only controllers that have a record here.

### Effects

aquacontrol names these effects, with the OCTO's codes, parameter order and
flags for each. Parameter 0 is `p1` in `coldplatectl`. Defaults are those
aquacontrol writes when an effect is chosen.

| Effect | Code | Parameters (default) | Flags | Colours |
|---|---|---|---|---|
| Single colour | `0x01` | none | | 0 |
| Breathing | `0x02` | speed (60), intensity (80), delay at full brightness (5), delay at least brightness (20) | | 0 |
| Rotating rainbow | `0x03` | speed (50), colour range (100) | `0x02` reverse | none |
| Blinking | `0x04` | speed (40), number of colours (1) | `0x02` fade in, `0x04` fade out, `0x08` random colour, `0x10` slide colours | 0 the background, from 1 the list |
| Colour change | `0x05` | speed (40), number of colours (2) | `0x04` fade, `0x08` random colour, `0x10` slide colours | from 0 the list |
| Sequence | `0x07` | speed (25), smoothness (30), number of colours, delay after (10), delay before (5) | `0x02` reverse, `0x04` fade, `0x08` random colour | 0 the background, from 1 the list |
| Scanner, laser | `0x08`, `0x09` | speed (25), smoothness (40), width (20), start delay, shortest delay, longest delay | `0x02` reverse, `0x08` random colour, `0x20` colour mode 2, `0x40` colour change, `0x80` circular | 0 the background, 1 and 2 |
| Wave | `0x0A` | speed (25), smoothness (40), width (20), number of colours (1), parameter 4 (80), start delay, parameter 6, longest delay | `0x02` reverse, `0x08` random colour, `0x80` circular | 0 the background, from 1 the list |
| Colour sequence | `0x0B` | speed (30), smoothness (40), 1, number of colours, colour change speed (80) | `0x02` reverse, `0x08` random colour | from 0 the list |
| Colour shift | `0x0C` | speed (30), colour range (50), total area (25) | `0x02` reverse | 0 |
| Flame | `0x0E` | intensity (50) | | 0 the background, 1 and 2 |
| Rain, snowfall, stardust | `0x0F`, `0x10`, `0x11` | drop speed, drops, drop size, drop smoothness, run time, shortest delay, longest delay | `0x02` reverse, `0x08` random colour, `0x10` snow | 0 the background, 1 |
| Swiping rainbow | `0x13` | point speed (35), point smoothness (10), point size (5), colour change speed (90), colour range (25) | `0x01` reverse | 0 the point, 1 the strip |

Where aquacontrol goes beyond the OCTO's notes, from settings it changed on a
farbwerk 360:

- Scanner and laser have a start delay and a shortest and longest delay as
  parameters 3 to 5. aquacontrol's laser default fills them with 10, 10, 40;
  the OCTO's notes list only three parameters.
- Rain, snowfall and stardust have a run time and a shortest and longest
  delay as parameters 4 to 6.
- Wave has its start delay at parameter 5 and its longest delay at 7; in the
  Windows software its shortest delay writes the same parameter as the start
  delay, aquacontrol says. What parameters 4 and 6 hold is open. The OCTO's
  parameter 3, the number of colours, aquacontrol leaves at 1 and does not
  explain.
- aquacontrol took the flags of the wave from the scanner and those of the
  colour sequence from the sequence, without trying them.

The numbers of colours sit in the parameters as on the OCTO; aquacontrol
sets them to the length of the colour list it writes.

Codes not in the list (`0x06`, `0x0D`, `0x12`, the sound effects `0x14` to
`0x17`, `0x18` and `0x21`) have not been seen on a farbwerk 360, and
`coldplatectl` refuses to write them.

Choosing an effect in aquacontrol writes the effect's whole record with its
defaults. `coldplatectl farbwerk360 set` changes only the bytes named, as it
does for the OCTO: after a new effect, set its parameters and colours too.

## What aquacontrol does that Coldplate does not

- It writes a fixed block without reading the device first (see "Settings
  report `0x03`").
- It never reads a write back.
- When a write fails it resets the device's USB connection with `usbreset`.
