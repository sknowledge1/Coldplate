# high flow NEXT USB protocol

What Coldplate knows about how the high flow NEXT flow sensor talks over USB,
and how well each fact is established. USB ID `0c70:f012`. Every fact here
comes from [aqdctl](https://github.com/detrophy/aqdctl) (commit `7283d18`),
whose author worked with one device on firmware 1017. Coldplate has not yet
seen a high flow NEXT, so all of it is **reported**. "The Windows software"
below is the manufacturer's own program for the device.

Evidence levels:

- **reported**: from aqdctl's notes, code or captures; not yet seen on
  Coldplate's hardware. The words after it say what aqdctl rests it on:
  - *recorded*: in aqdctl's USB recordings of the Windows software writing
    to the device;
  - *read*: aqdctl read the report before and after the Windows software
    changed exactly that setting, or compared a reading with the kernel
    driver's;
  - *decoded*: the bytes sit where aqdctl's layout puts them and hold
    plausible values, but no change of that setting was read.
- **assumed**: Coldplate's own guess; the words after it say what it rests
  on.
- **open**: not known.

aqdctl's readings were used on the real device. Its writes were checked only
against the reports and recordings above: aqdctl never wrote to a high flow
NEXT itself. What Coldplate builds on this is marked 🧪 in `TESTED.md`.

All multi-byte numbers are big-endian. Offsets count from the report ID byte.

## Reports

| ID | Kind | Size | Use |
|---|---|---|---|
| `0x01` | input | 164 | status, about once a second, no checksum |
| `0x02` | output | 11 | commands: save, reset the volume counter |
| `0x03` | feature | 682 | settings |
| `0x08` | feature | 773 | names |
| `0x0C` | feature | 1025 | the display's picture, no checksum |

**reported**, *read* from the device's HID report descriptor. The HID
interface has only an interrupt IN endpoint, which carries report `0x01`; so
report `0x02` goes out as a SET_REPORT control transfer, as on the OCTO. The
vendor interface's bulk endpoints (IN `0x81`, OUT `0x02`) carried nothing in
any recording (**reported**, *recorded*).

## Checksum

CRC-16/USB over everything between the first byte and the last two, which
hold it, as on the OCTO (see `docs/devices/octo-protocol.md`). Used by reports
`0x02`, `0x03` and `0x08`. **reported**, *recorded*; every settings and names
report aqdctl read carries a valid one.

## Status report `0x01`

164 bytes. `0x7FFF` marks a reading that is not there. The kernel's
`aquacomputer_d5next` driver reads the same report; the last column names
its value where aqdctl compared the two over eleven reports in a row
(**reported**, *read*).

| Offset | Size | Meaning | Kernel driver |
|---|---|---|---|
| `0x03` | 4 | serial number, two 16-bit halves printed `AAAAA-BBBBB` | |
| `0x0D` | 2 | firmware version (1017) | |
| `0x51` | 2 | flow, 0.1 l/h | `fan1_input` |
| `0x53` | 2 | flow again; equal to `0x51` in every report. Perhaps before the calibration (**open**: all corrections were 0) | |
| `0x55` | 2 | internal temperature, 0.01 °C, signed, offset included | `temp1_input` |
| `0x57` | 2 | external temperature, the same; `0x7FFF` without a sensor | `temp2_input` (no data) |
| `0x59` | 2 | water quality, 0.01 % | `fan2_input` |
| `0x5B` | 2 | power dissipation, W, signed; 0 without the external sensor, as on the display (**decoded**) | `power1_input` |
| `0x5F` | 2 | conductivity, 0.1 µS/cm | `fan3_input` |
| `0x61` | 2 | 5 V supply, 0.01 V | `in0_input` |
| `0x63` | 2 | USB 5 V, 0.01 V | `in1_input` |
| `0x65` | 4 | volume counter, litres | |
| `0x69` | 4 | impulse count of the counter, about 666 per litre | |
| `0x6D` | 4 | seconds since the counter was last reset | |

The counter values match what the owner read in the Windows software, and
rise as expected (1 l in 10 s, 38.2 impulses a second at 206 l/h, 1 a
second). **reported**, *read*.

Not taken over by Coldplate (**reported**, *decoded* at best):

- `0x14`, 4 bytes, rising by 10 a second: time since the device started in
  0.1 s; `0x18`, 4 bytes, 246: the number of starts. Both as on the OCTO.
- `0x2F` to `0x3E`: eight times `0x7FFF`, perhaps software sensors 1 to 8.
- `0x94` to `0x9B`: internal and external temperature, 5 V and USB 5 V
  again, offsets included.
- `0x07` (1000), `0x0B` (100), `0x23` to `0x2E` and `0x49` (jittering, raw
  measurements perhaps), `0x4B`, `0x5D`, `0x7E` to `0x83`: unknown.

The kernel driver's `fan3_input` is in 0.1 µS/cm, not the nS/cm its label
says, and without the external sensor `power1_input` reads 4294967235: the
error code -61 (no data) as an unsigned number. **reported**, *read*.

Water quality is linear in conductivity between the two points of the
settings: (0 % point − conductivity) / (0 % point − 100 % point). aqdctl
predicted 85.48 % where the device said 85.49 %. **reported**, *read*.

## Settings report `0x03`

682 bytes, read with GET_REPORT and written whole with SET_REPORT. A write
takes effect at once: an internal offset of +1.00 showed in the next status
report, 0.83 s after the write and 3 s before the save. **reported**,
*recorded*.

The Windows software never reads the report before a write; it keeps its own
copy, and its writes differ from the device's state only in the setting
changed (**reported**, *recorded*). Coldplate reads the report first,
changes only the bytes of the settings asked for, writes, and reads it back.

Bytes `0x01..0x02` are `00 01` in every report aqdctl read. Coldplate takes
them as a structure version, as on the OCTO (where they read `00 02`), and
refuses a report that holds anything else (**assumed**).

### Saving

The Windows software sends output report `0x02`
`02 00 00 00 02 00 00 00 00 34 C6`, the OCTO's save command, 3.62 to 3.84 s
after the last settings write; several quick changes get one save. It never
sends it after a names write. **reported**, *recorded*.

That the command makes the device keep its settings through a power loss is
**assumed**: it changes nothing at once, and nobody has cut the power to
check. Coldplate saves 3.8 s after a settings write, unless told not to, and
also after every names write: on the OCTO, names written without a save were
lost at a power cut (see `docs/devices/octo-protocol.md`). Whether the high flow NEXT
needs that is **open**.

### Display

| Offset | Size | Meaning | Evidence |
|---|---|---|---|
| `0x003` | 1 | temperature unit: 0 °C, 1 °F | read |
| `0x004` | 1 | flow and volume unit on the display: 0 litres, 2 US gallons. The Windows software offers no more and never writes 1, so neither does Coldplate | read, recorded |
| `0x006` | 1 | seconds between pages, 3..60; 61 = no page change. Switching the change back on writes 60, not the earlier value | read |
| `0x009` | 2 | pages shown, bit n−1 for page n (1..16) | read, recorded for page 4 |
| `0x00F` | 1 | brightness: 0 high, 1 medium, 2 low | read |
| `0x010` | 1 | brightness when idle: 0 high, 1 medium, 2 low, 3 off | read, recorded |
| `0x015` | 1 | flags: `0x01` turned upside down, `0x04` inverted, `0x08` inverted half of the time, against wear; `0x10` keys on the device disabled, `0x20` menu locked; `0x02` unknown | read |
| `0x016` + 4n | 2 | source of chart n (0..3): 0 flow, 1 internal temperature, 2 external temperature, 3 conductivity, 4 water quality, 5 power dissipation, 6 supply voltage | read |
| `0x018` + 4n | 2 | time between the points of chart n | read |

Pages (**reported**, *read* from the display's picture with one page on):
1 logo, 2 flow, 3 internal temperature, 4 external temperature, 5
conductivity, 6 water quality, 7 volume, 8 power dissipation, 9 flow and
internal temperature, 10 conductivity and water quality, 11 both
temperatures, 12 flow and volume, 13 to 16 charts 1 to 4. A display with no
page at all was never tried; Coldplate refuses to switch off the last one
(**assumed** safe).

The chart time is stored in 0.1 s, except 0.5 s, stored as 1. The Windows
software offers 0.5, 1, 5, 10, 30, 60, 300 and 600 s; the device's rule for
other values is **open**, so Coldplate writes only these eight.

### Sensors and flow

| Offset | Size | Meaning | Evidence |
|---|---|---|---|
| `0x02B` | 2 | internal temperature offset, 0.01 °C, signed | recorded (+1.00), read (-0.50 wrote `FF CE`) |
| `0x02D` | 2 | external temperature offset, the same | read (-0.80 to -1.30) |
| `0x02F` | 1 | coolant: 0 DP Ultra, 1 distilled water; other values **open** | read |
| `0x030` | 1 | connectors: 0 wider than 7 mm, 1 narrower; other values **open** | read |
| `0x031` + 2i | 2 | flow correction at point i (0..9), × 100, signed | read, recorded |
| `0x045` + 2i | 2 | flow at point i, 0.1 l/h; 20, 30, 50, 70, 100, 125, 150, 200, 250 and 300 l/h from the factory | recorded |
| `0x292` | 2 | conductivity at 100 % water quality, 0.1 µS/cm | read (12.8 to 13.3) |
| `0x294` | 2 | conductivity at 0 % water quality, 0.1 µS/cm | read (50.0 to 50.5) |

- Offsets: ±15.00 °C is the range aqdctl allows.
- Flow corrections: the Windows software takes -50 to +50 (both ends
  recorded). The unit next to its field was not noted.
- Flow points: the Windows software takes 0 to 750 l/h (read off its window,
  not recorded). They rose in every report; Coldplate refuses points that do
  not rise (**assumed**: the device interpolates between them). Whether the
  table can hold other than ten points is **open**.
- Water quality: Coldplate keeps the 100 % point below the 0 % point, as
  the formula needs.

### RGBpx

| Offset | Size | Meaning | Evidence |
|---|---|---|---|
| `0x059` | 1 | brightness of all LEDs, 0..255 | read, recorded |
| `0x05A` | 1 | 0, unknown | open |
| `0x05B` | 1 | `0x02` = LEDs switched off, as on the OCTO | read |
| `0x05C` + 70n | 70 | LED controller n (0..7), in the OCTO's 70-byte form | decoded |

- The Windows software's slider moves the brightness byte by one per step;
  the percentage it shows covers several bytes ("45 %" wrote 115). No
  conversion rule is known (**reported**, *recorded*), so Coldplate takes the
  byte itself.
- Controllers 1 to 6 drive the header for external LEDs (strip byte 0, up to
  90 LEDs); 7 and 8 drive the ten LEDs built into the top (strip byte 1).
  Every record read carries its strip's byte. **reported**, *read*.
- The record is the OCTO's (see `docs/devices/octo-protocol.md`): aqdctl reads it
  with the OCTO's code. Only the colour gradient (`0x21`) was seen on this
  device, recorded with its rotation speed, reverse flags and limits; the
  other effects are **assumed** from the OCTO.
- How the device numbers the data sources an effect can follow is **open**:
  no recording set one. Coldplate writes only "no source" (`0xFFFF`).

### System

| Offset | Size | Meaning | Evidence |
|---|---|---|---|
| `0x027` | 1 | 1 = more than 500 mA may be drawn from USB | read |
| `0x028` | 2 | USB current limit for the LEDs, mA: 500 from the factory, 2000 at the top of the Windows software's slider; aqdctl allows steps of 100 | read |
| `0x02A` | 1 | aquabus address, 58..61 (58 from the factory) | read |
| `0x28D` | 1 | standby flags, below | read |

The Windows software sets `0x027` with a check box of its own (**reported**,
*read*). Coldplate refuses a limit above 500 mA unless `0x027` is set too,
and asks for `--force`: more than USB 2.0 allows can damage the mainboard's
USB header.

Standby flags at `0x28D` (`0xF3` from the factory): standby is allowed when
`0x01` USB is not connected, `0x02` a USB suspend comes, `0x04` there is no
aquabus connection; in standby `0x10` alarms are not watched, `0x20` the
display is off, `0x40` the LEDs are off, `0x80` the volume counter stops.
`0x08` is unknown.

### Alarms and signal output

| Offset | Size | Meaning | Evidence |
|---|---|---|---|
| `0x29A` | 1 | what an alarm does: `0x80` sound the buzzer, `0x40` blink the internal LED red, `0x20` drop the speed or flow signal; `0x01..0x10` unknown | read |
| `0x29B` | 1 | alarms switched on: `0x01` flow, `0x02` internal temperature, `0x04` external temperature, `0x08` water quality; `0x10..0x80` unknown | read |
| `0x29D` | 1 | seconds alarms are ignored after the start, 5..100 | read |
| `0x29E` | 2 | flow alarm limit, 0.1 l/h, 0..1000 l/h; raised below it | decoded |
| `0x2A0` | 2 | internal temperature limit, 0.01 °C, 5..100 °C; raised above it | decoded |
| `0x2A2` | 2 | external temperature limit, the same | decoded |
| `0x2A4` | 2 | water quality limit, 0.01 %, 5..100 %; raised below it | decoded |
| `0x2A6` | 1 | signal output, below | read |
| `0x2A7` | 1 | 1, unknown; where the OCTO keeps its profile number | open |

No recording moved a limit: their places come from four values matching the
limits the owner noted (45 l/h, 40 °C, 45 °C, 30 %), in the order of the
switch bits. The ranges are those the Windows software offers. **reported**.

An alarm whose condition already holds is raised as soon as it is switched
on: the external temperature alarm, switched on without a sensor, was
raised at once (**reported**, *read*). Coldplate asks for `--force` before it
switches on an alarm, or moves its limit, offset or water quality points,
while the reading is missing or past the limit.

Signal output modes at `0x2A6` (all six **reported**, *read*; 1 from the
factory):

| Value | Coldplate's name | What the output does |
|---|---|---|
| 0 | `speed-signal` | a fan speed signal |
| 1 | `flow-signal` | the signal of a high flow sensor |
| 2 | `speed-from-flow` | a fan speed signal from the flow, 1000 rpm per 100 l/h |
| 3 | `power-switch` | a 1 s pulse at an alarm, which switches the computer off through its power button header |
| 4 | `on-during-alarm` | on during an alarm: an add-on on the power header shuts the computer down |
| 5 | `off-during-alarm` | on, and off during an alarm: an add-on that cuts the power when the signal goes cuts it during every alarm |

**Modes 3 to 5 can switch the computer off or cut its power.** Leaving mode
5 is dangerous too: modes 3 and 4 keep the output off outside alarms, so the
power is cut at once, and how such an add-on answers the pulses of modes 0
to 2 is **open**. The device cannot tell what is connected to the output.
So Coldplate asks for `--force`, with a warning, for any change of the
signal output, and for any change of an alarm setting while the output is
in mode 3, 4 or 5.

With `0x20` of `0x29A` set, modes 0 to 2 drop their signal during an alarm:
a mainboard reading it as a fan sees that fan stop.

### Not known

Bytes `0x001..0x002` (see above), `0x005`, `0x007..0x008`, `0x00B..0x00E`,
`0x011..0x014` (`02 BC 02 58`: 700 and 600), `0x026`, `0x05A`, `0x28C`,
`0x28E..0x291`, `0x296..0x299` (`00 00 00 96`), `0x29C` and `0x2A7`, and
the unknown bits above. The alarm screen of aqdctl's device was in German,
so a display language may hide among them.

## Names report `0x08`

773 bytes: 32 slots of 24 bytes from `0x003`, zero padded, then the checksum
at `0x303`. Written whole. **reported**, *read*; a rename was also
*recorded*.

| Slots | Names |
|---|---|
| 0 | the device ("high flow NEXT") |
| 1, 2 | 5 V supply ("VCC5"), USB 5 V ("VCC5 USB") |
| 3..5 | empty, unknown |
| 6, 7 | the external LED header ("Strip"), the built-in LEDs ("Sensor") |
| 8..15 | LED controllers 1..8 |
| 16..22 | internal temperature, external temperature, flow, conductivity, power dissipation, volume, water quality |
| 23 | empty, unknown |
| 24..31 | software sensors 1..8 |

The display takes its page titles from these slots. Coldplate names slots 8
to 22 and 24 to 31, those the Windows software lets you change.

## Commands: output report `0x02`

11 bytes: report ID, three zeros, the command, four zeros, then the checksum
over bytes 1 to 8.

| Command | Report | Meaning |
|---|---|---|
| `0x02` | `02 00 00 00 02 00 00 00 00 34 C6` | save (see Saving) |
| `0x64` | `02 00 00 00 64 00 00 00 00 3C CE` | reset the volume counter |

**reported**, *recorded*. After `0x64` the next status report, 0.26 s later,
read 0 l, 10 impulses and 1 s since the reset. It cannot be undone, so
Coldplate sends it only with `--yes`.

## Display picture: report `0x0C`

1025 bytes, no checksum: 128 × 64 pixels at one bit each, in eight bands of
128 columns, the lowest bit at the top. It holds the picture before turning
and inverting, and changes all the time. What writing it does is **open**;
Coldplate does not use it. **reported**, *read*.

## Differences from the OCTO

- No fans, no profiles; display, flow calculation, water quality, USB
  current, standby, aquabus address and the signal output modes 1 and 2 are
  new.
- 8 LED controllers at `0x05C` (the OCTO has 12 at `0x307`); the built-in
  strip has only 10 LEDs.
- 32 name slots, grouped differently.
- The settings report starts with `00 01`, the OCTO's with `00 02`.

## Not captured yet

- whether the save command keeps settings and names through a power loss
- a write of any alarm limit, and of an LED data source
- the effects other than the colour gradient on this device
- the unknown bytes and bits listed above
