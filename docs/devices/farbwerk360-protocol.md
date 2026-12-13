# farbwerk 360 USB protocol

How the farbwerk 360 RGBpx controller talks over USB, and how well each fact
is established. USB ID `0c70:f010`. Coldplate has not yet seen a farbwerk
360. Every fact comes from other projects:

| Project | Commit | What it gives | How it knows |
|---|---|---|---|
| [aquacontrol](https://github.com/raffaele-90/aquacontrol) | `2299824` | most facts | says it was tested on a farbwerk 360 with **firmware 1025**; worked out its facts from the USB traffic of the Windows software |
| [open-aqua](https://github.com/lamba92/open-aqua) | `ac7ca99` | the status report | has not tried a farbwerk 360 either |
| [aquacomputer_d5next-hwmon](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon), the kernel driver's own repository | `9ae7fd5` | an example status report in `re-docs/PROTOCOLS.md`: 182 bytes, firmware 1022 | the report itself; how it was taken is not stated |

"The Windows software" is the manufacturer's own program for the device.

The farbwerk 360 is much like the OCTO's lighting part
([octo-protocol.md](octo-protocol.md)). These notes say where a fact is the
same or differs.

| Evidence | Meaning |
|---|---|
| **reported** | from aquacontrol's code or notes (or open-aqua's or the kernel driver's, where named); not yet seen on Coldplate's hardware |
| **assumed** | not shown itself, but worked out from the pattern of what was, mostly from the OCTO; the words after it say what it rests on |
| **open** | not known |

All multi-byte numbers are big-endian, as on the OCTO (for the effect
parameters see [their byte order](#byte-order-of-the-parameters)). Offsets
count from the report ID byte.

## Interfaces and checksum

All **reported**.

| Item | Use |
|---|---|
| interface 1 | HID, through hidraw: the only one aquacontrol and Coldplate use |
| interface 0 | vendor specific, for software sensor values, as on the OCTO, says open-aqua. Coldplate does not use it for the farbwerk 360 |
| checksum | CRC-16/USB over bytes 1 to 1663 of the settings report, big-endian in the last two bytes: the OCTO's checksum. aquacontrol writes it as polynomial `0x8005`, reflected input and output, initial value `0xFFFF`, final XOR `0xFFFF`. That is the same CRC as the OCTO's reflected `0xA001` |

## Status report `0x01`

Interrupt IN, 182 bytes (`0xB6`), **reported** by open-aqua. The ID `0x01`
and about once a second are **assumed**: the OCTO's, and open-aqua's offsets
count from the ID byte as for the OCTO. Coldplate takes any report of at
least 90 bytes (`0x5A`), which ends with the last software sensor. The
kernel's `aquacomputer_d5next` driver asks for the same.

| Offset | Size | Meaning |
|---|---|---|
| `0x03` | 4 | serial number, two 16-bit halves, as on the OCTO |
| `0x0D` | 2 | firmware version, as the kernel driver reads it. [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) (commit `9e2d677`, `Farbwerk360.cs`) reads bytes 21 and 22 instead. In the example report of the kernel driver's out-of-tree notes those hold 9, and `0x0D` holds 1022, so Coldplate keeps `0x0D` |
| `0x32` + 2n | 2 | temperature sensor n (0..3), 0.01 °C, signed; `0x7FFF` = not connected. The OCTO's are at `0x3D` |
| `0x3A` + 2n | 2 | software sensor n (0..15), same encoding. The OCTO's are at `0x45` |

All **reported** by open-aqua. Signed is **assumed**, as on the OCTO;
open-aqua reads them signed too. Coldplate treats `0x8000` as missing
as well, as it does for [Linux readings](../architecture.md#what-the-computer-measures).

LibreHardwareMonitor (`Farbwerk360.cs` above) reads colour levels from
byte 73. Those bytes overlap software sensors 8 to 16. Coldplate follows
the kernel driver and open-aqua here. The meaning of the overlapping
bytes needs a hardware check.

## Settings report `0x03`

HID feature report, 1666 bytes. aquacontrol writes it whole with
SET_REPORT, and the change shows at once (**reported**). Coldplate reads it
first with GET_REPORT ([how it differs](#where-coldplate-differs-from-aquacontrol)).
That GET_REPORT works on the farbwerk 360 is **assumed**: it does on the
OCTO, and open-aqua reads it the same way.

The raw restore preview lists each changed temperature offset once in °C.
For bytes outside the known settings it shows the old and new values in
hex. Writing these bytes needs a matching dump or `--unknown-bytes`, as in
[the user guide](../user-guide.md#the-command-line). A Coldplate JSON
backup leaves unknown bytes and unused controllers alone.

### Saving

HID output report `0x02`, 11 bytes, the same as the OCTO's:
`02 00 00 00 02 00 00 00 00 34 C6`. Without it a power loss undoes the
write (**reported**).

### Head and the rest of the report

| Offset | Size | Meaning | Evidence |
|---|---|---|---|
| `0x01` | 2 | `0x0001` in aquacontrol's block. Coldplate takes it for a structure version and refuses a report with another | **assumed**: the OCTO has `0x0002` in the same place |
| `0x03` | 3 | `02 00 A9` in aquacontrol's block | open |
| `0x08` + 2n | 2 | offset of temperature sensor n (0..3), 0.01 °C, signed | **reported** by open-aqua and by the kernel driver `aquacomputer_d5next`, which writes it within ±15 K and with no 200 ms spacing on this device. Coldplate reads and writes `sensor<n+1>.offset` in big-endian order. A change or restore needs both offsets within ±15 °C |
| `0x10` | 1 | brightness of all four strips, 0..255 | **reported** |
| `0x11` | 2 | 0 in aquacontrol's block | open; the OCTO has its strip flags in the same place, right after its brightness and before its first LED controller (**assumed**: from that pattern only) |
| `0x13` + 70n | 70 | LED controller n (0..19) | **reported** |
| `0x58B` + 3m | 3 | placement table (below) | **reported** |
| `0x5C7` | 185 | aquacontrol's block holds zeros up to `0x641`, then ten 6-byte groups `FF FF 00 00 00 00`, the last ending in `78` instead, then `00 01` | open |
| `0x680` | 2 | checksum | **reported** |

Which brightness rounding the Windows software uses on the farbwerk 360 is
open ([the two](#where-coldplate-differs-from-aquacontrol)). So is whether
each strip has a brightness of its own: only this one is known.

### LED controllers

Twenty 70-byte records. Unlike the OCTO's, a record does not say where its
LEDs are: the placement table does. Parameter defaults are the OCTO's,
except the numbers of colours, the laser's delays and the wave's
parameter 4.

| Offset | Size | Meaning | Evidence | On the OCTO |
|---|---|---|---|---|
| +0 | 1 | `0x0F` in a controller in use, 0 in one that is not | **reported**. aquacontrol calls it "on" and says each controller lights 15 LEDs. What it means is open, so Coldplate leaves it alone | strip |
| +1 | 1 | effect, with the OCTO's codes (below); 0 in a controller not in use | **reported** | first LED |
| +2 | 2 | `F0 00` in every record aquacontrol writes | open | 15 (the number of LEDs), then the effect |
| +4 | 1 | 0 in every record aquacontrol writes | open | first byte of the flags |
| +5 | 1 | flags, their meaning per effect (below) | **reported** | second byte of the two-byte flags |
| +6 | 16 | data source (`0xFFFF`), attenuation (10 and 15), speed and brightness curves | the bytes **reported**; their meaning **assumed** from the OCTO. Coldplate does not change them | the same bytes for that effect, in every record aquacontrol writes |
| +22 + 2i | 2 | parameter i (0..8), in the order of the effect's settings | **reported**; byte order below | |
| +40 | 6 | zero | **reported** | |
| +46 + 4c | 4 | colour c (0..5): intensity, green, red, blue. aquacontrol always writes the intensity as `0xFF`, and colours the effect does not use as red (`FF 00 FF 00`). Single colour shows colour 0. Coldplate changes the three colour bytes and the intensity separately | **reported** | hue, saturation and value |

#### Byte order of the parameters

aquacontrol reads parameter i little-endian at +23 + 2i. The OCTO keeps its
parameters big-endian at +22 + 2i. Up to 255 both give the same bytes, as
long as the byte before is 0. Its sliders end at 100, so aquacontrol never
writes more. Coldplate reads them as on the OCTO and writes only 0
to 100, so both readings agree on all it writes. Which one is right is
open.

### Placement table

From `0x58B` (1419), up to 20 records of 3 bytes, one per controller in use
(**reported**). Zeros follow the last record. The records are sorted by
strip, and within a strip by controller number from high to low. Coldplate
refuses controller edits when the table is not in this form. The window
also requires `0x0F` at the start of each placed record and a start LED
from 0 to 75. If the layout fails these checks the window blocks all
lighting edits, including brightness. The command line can still set
brightness. Temperature offsets are independent of this table.

| Byte | Meaning |
|---|---|
| +0 | the controller's number (1..20) |
| +1 | the strip (0..3 for RGBpx 1..4) |
| +2 | first LED, counted from 0. aquacontrol allows up to 75: a strip has 90 LEDs and a controller 15. Coldplate keeps to the same limit |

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

Where aquacontrol goes beyond the OCTO's notes, from settings it changed on
a farbwerk 360:

| Effect | What aquacontrol adds |
|---|---|
| Scanner, laser | a start delay and a shortest and longest delay as parameters 3 to 5. The laser's defaults are 10, 10, 40. The OCTO's notes list only three parameters |
| Rain, snowfall, stardust | a run time and a shortest and longest delay as parameters 4 to 6 |
| Wave | start delay at parameter 5, longest delay at 7. In the Windows software its shortest delay writes the same parameter as the start delay, aquacontrol says. What parameters 4 and 6 hold is open. The OCTO's parameter 3, the number of colours, aquacontrol leaves at 1 and does not explain |
| Wave, colour sequence | flags taken from the scanner and from the sequence, without trying them |

The numbers of colours sit in the parameters as on the OCTO; aquacontrol
sets them to the length of the colour list it writes.

Codes not in the list (`0x06`, `0x0D`, `0x12`, the sound effects `0x14` to
`0x17`, `0x18` and `0x21`) have not been seen on a farbwerk 360. So
`coldplatectl` refuses to write them.

### Copying an effect

Coldplate starts with the destination record. It copies the effect code,
the switches shown for that effect, its visible parameters and the colours
in use with their intensities. Rotating rainbow copies no colours. Wave
leaves parameter 4 alone and colour sequence leaves parameter 2 alone.
Choosing an effect from the menu can set defaults for those parameters.

Both controllers must be in the placement table. The table, data sources,
curves, other flag bits and unused colours stay as they were. Coldplate
checks that the named changes can reproduce the new report and then
restore every byte of the old one.

## Where Coldplate differs from aquacontrol

| Step | aquacontrol | Coldplate |
|---|---|---|
| reading | never reads the report. It sends a fixed block taken from its author's device, with only its own LED controllers filled in, so everything else on the device gets that unit's values | reads the report with GET_REPORT and changes only the bytes asked for |
| after a write | never reads it back | reads it back to compare |
| saving | sends the save right after the write | waits 3.8 s, as the Windows software does on the OCTO |
| a failed write | resets the device's USB connection with `usbreset` | |
| brightness | percent × 255 / 100, rounded (50 % gives 128) | the OCTO's rounding, which the Windows software uses there (50 % gives 127) |
| choosing an effect | writes the effect's whole record with its defaults | `coldplatectl farbwerk360 set` changes only the bytes named, as for the OCTO: after a new effect, set its parameters and colours too |
| controllers | numbered in the order they were made; since it rewrites the whole report, removing one moves the later ones down | adding and removing controllers is not built in: `set` changes only controllers that have a record in the placement table |
