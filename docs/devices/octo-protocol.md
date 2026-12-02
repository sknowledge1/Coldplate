# OCTO USB protocol

What Coldplate knows about how the OCTO fan controller talks over USB, and how
well each fact is established. Firmware 1021, USB ID `0c70:f011`. What
Coldplate itself does with these facts is in `docs/architecture.md`.
"The Windows software" below is the manufacturer's own program for the
device.

Evidence levels:

- **seen**: in recorded USB traffic of the Windows software changing exactly that
  setting, or read from the device.
- **decoded**: the bytes sit where the layout predicts and hold plausible
  values, but the setting was not changed in a recording.
- **open**: not yet looked at.
- **assumed**: not shown itself, but worked out from the pattern of what
  was; the words after it say what it rests on.
- **reported**: from another project's notes, code or captures, named after
  it; not yet seen on Coldplate's own OCTO. The projects are
  [aqdctl](https://github.com/detrophy/aqdctl) (an OCTO with firmware 1020),
  [open-aqua](https://github.com/lamba92/open-aqua) and
  [aquacontrol](https://github.com/raffaele-90/aquacontrol) (a farbwerk 360).

All multi-byte numbers are big-endian. Offsets count from the report ID byte.

## Interfaces

| Interface | Class | Endpoints | Use |
|---|---|---|---|
| 0 | vendor specific | bulk OUT `0x02`, bulk IN `0x81` | values pushed by the host (software sensors, overrides, sound) and the device query `C8 64` |
| 1 | HID | interrupt IN `0x83` | status, settings, names, save command |

Linux binds `usbhid` and the hwmon driver `aquacomputer_d5next` to interface
1; interface 0 has no kernel driver, so it can be claimed through usbfs while
the kernel keeps interface 1.

## Checksum

CRC-16/USB (reflected polynomial `0xA001`, initial value `0xFFFF`, final XOR
`0xFFFF`) over everything between the first byte and the last two, which hold
it. Used by reports `0x03`, `0x08`, `0x02` and the bulk packets `0x04`, `0x0A`
and `0x0C`; not by the device query `C8 64` or its 12-byte answer. **seen**

## Status report `0x01`

Interrupt IN, 327 bytes, about once a second, no checksum. **seen**

| Offset | Size | Meaning |
|---|---|---|
| `0x03` | 4 | serial number, two 16-bit halves printed `AAAAA-BBBBB` (**seen**: as the Windows software's System page shows it) |
| `0x07` | 2 | 1000 (**seen**); the hardware revision is **assumed**: the only value read, next to serial number and firmware |
| `0x0D` | 2 | firmware version |
| `0x0F` | 2 | the checksum (last two bytes) of a saved copy of the settings, not of those in force: a write's checksum shows here only after the next save (**seen**: 578 of 583 recorded writes, 0.02 to 1.04 s after the save; the other five had no save after them, repeated the saved settings, came within 2 s of a save, or had been replaced by a second write). Status and settings reports read from Linux within 0.1 s of each other disagreed four times, two of them after Coldplate's first write tests on 2026-11-14 (`0x19CF` here, settings `0x32E3`). The exact rule is **open** |
| `0x14` | 4 | time since the device started, 0.1 s (**seen**: 185.9 s three minutes after a cold boot) |
| `0x18` | 4 | number of device starts (**seen**: rose with each start of the computer) |
| `0x1C` | 4 | seconds run in all (**assumed**: its value, about 52.6 million s, and a rise of 7204 s over 9267 s that held a half-hour power cut), in steps of 1200 s (**seen**: rises by exactly 1200 each time the time since the start passes a multiple of 1200 s) |
| `0x3D` + 2n | 2 | temperature sensor n (0..3), 0.01 °C; `0x7FFF` = not connected. Signed is **assumed**: no sensor was ever below 0 °C; it rests on the shared encoding of the software sensor slots, which are read signed |
| `0x45` + 2n | 2 | software sensor n (0..15), same encoding: the value last supplied by the host, whatever its unit |
| `0x75` | 2 | supply voltage, 0.01 V (**seen**: 12.17 V while the fans reported 12.17 V) |
| `0x77` | 2 | current of all fans, mA (**seen**: the sum of the fans' currents in 87 % of recorded reports, 1 to 4 mA off in the rest) |
| `0x79` | 2 | electrical power of all fans, 0.01 W (**seen**: the sum of the fans' powers in 86 %, 1 to 4 off in the rest) |
| `0x7B` | 2 | flow (**assumed**: the one word left before the first fan, 0 in every report while the Windows software showed 0.0 l/h). The unit 0.1 l/h is not confirmed here: no flow sensor is fitted, so only 0 was read; open-aqua reads it so (**reported**) |
| fan base + 0, 2, 4, 6, 8 | 2 each | output power 0.01 %, voltage 0.01 V, current mA, electrical power 0.01 W, speed rpm |
| fan base + 10 | 2 | torque, 0.01 Ncm: electrical power over angular speed, worked out by the device (**seen**: the Windows software's chart showed 0.330 Ncm for 33; power / (rpm x 2π / 60) matched 154,285 of 155,904 recorded readings) |
| fan base + 12 | 1 | flags: bit 2 (`0x04`) while the start boost gives full power; bit 3 (`0x08`) while the fan has output but no speed signal, set 5 s after the output rises without speed, cleared in the first report with output 0 (**seen**: `0x0C` with the boost switched on and the fan standing still) |

Fan bases: `0x7D 0x8A 0x97 0xA4 0xB1 0xBE 0xCB 0xD8`.

From `0xE5`, eight bytes per fan: the override the host laid over the fan's
controller (see "Overrides") and what the controller asks for with it
(**seen**: written by bulk packet, read back here). Strips 1 and 2 follow at
`0x125` and `0x12D` in the same shape: the scale laid over their brightness
and, last, the brightness they are lit with, 0.01 % (**assumed** from the
fans' shape and the Windows software's text for the row), seen only as 1000 and 10000
("Output scale factor 1.000 x", "LED output 100.0 %").

| Offset | Size | Meaning |
|---|---|---|
| `0xE5` + 8n + 0 | 2 | input offset, 0.01 K; signed is **assumed**: the Windows software's field goes below 0, but no negative offset was recorded |
| `0xE5` + 8n + 2 | 2 | output offset, 0.01 %; signed is **assumed**, as for the input offset |
| `0xE5` + 8n + 4 | 2 | output scale factor x 1000 |
| `0xE5` + 8n + 6 | 2 | controller output, 0.01 %, override included, before it is fitted between the fan's minimum and maximum power (30.19 % gave 32.28 % output power with minimum 3 % and maximum 100 %) |

Alarms (**seen**: raised on purpose, see `docs/devices/octo-behaviour.md`):

| Offset | Size | Meaning |
|---|---|---|
| `0x137` | 2 | alarms raised now, in the bits of the alarm switches at `0x650` of the settings: bit n fan n+1, bit 8+n temperature sensor n+1, bit 12 flow (**assumed** for the flow: the word was not read during a flow alarm) |
| `0x13B` | 2 | the same bits for alarms raised at least once since the device started; one stays set until its switch is turned off |

## Settings report `0x03`

HID feature report, 1631 bytes. Read with GET_REPORT, written whole with
SET_REPORT. A write takes effect at once. **seen**

### Saving

About 3.8 s after the last settings write (3.73 to 3.99 s, 582 times in the
recordings), and once when its window closes, the Windows software sends HID output
report `0x02`, 11 bytes: `02 00 00 00 02 00 00 00 00 34 C6`, the only output
report seen. **seen**

The save makes the device keep settings through a power loss, but not
always. **seen**: after a suspend to memory that cut its power, the saved
settings came back and unsaved writes were gone. Yet twice it came up with
settings older than the last saved: at its start of 2026-11-26 18:12, after
a restart of the computer, and at its start of 2026-11-28 09:28, after the
computer had been off for about a day. The first time it held, byte for
byte, its settings from before Coldplate first wrote to it (checksum
`0x32E3`); the second time the same pump curve and profile, but no copy was
kept. Why is not known; see `docs/devices/octo-behaviour.md`.

An earlier check on 2026-11-14, ten minutes without power, found settings
written and saved by Coldplate back byte for byte, but cannot tell whether
the save was kept: they were those same early settings (`0x32E3`), and just
before the test the status report gave `0x19CF`, not `0x32E3`, as its saved
checksum.

### Head

| Offset | Size | Meaning | Evidence |
|---|---|---|---|
| `0x01` | 2 | `0x0002` on this device | seen; a structure version is **assumed**: the only value ever read |
| `0x03` | 1 | `0x28`, unknown | open |
| `0x06` | 2 | flow sensor pulses per litre | seen |
| `0x08` | 2 | flow correction factor, 0.01 %, signed | seen |
| `0x0A` + 2n | 2 | offset of temperature sensor n (0..3), 0.01 °C, signed | seen for n = 0, 1, written signed; n = 2, 3 **assumed** from the position; read signed by the firmware **assumed**: never read with a negative offset in force |

### Per-fan setup

Eight 9-byte records, fan n (0..7) at `0x12 + 9n`. **seen** on fan 8, and on
fan 1 written from Coldplate (the fan did as set); fans 2 to 7 **assumed**
from the 9-byte step, every record reading plausibly.

| Offset | Size | Meaning |
|---|---|---|
| +0 | 1 | flags: bit 0 hold minimum power, bit 1 use start boost |
| +1 | 2 | minimum power, 0.01 % |
| +3 | 2 | maximum power, 0.01 % |
| +5 | 2 | fallback power, 0.01 % |
| +7 | 2 | maximum speed for the bar graph and chart, rpm |

### Per-channel controller

Eight 85-byte blocks at `0x5B 0xB0 0x105 0x15A 0x1AF 0x204 0x259 0x2AE`.
**seen** on channel 8 and in parts on 7 (mode), 3 (two curve points) and 1
(written from Coldplate, the fan following); **decoded** on 2, 4, 5 and 6,
whose mode reads 5, "use the settings of fan 3", as the Windows software shows; the rest
of those blocks rests on the 85-byte step.

| Offset | Size | Meaning |
|---|---|---|
| base − 1 | 1 | mode: 0 power preset, 1 target temperature, 2 curve, 3..10 use the settings of fan 1..8. **seen** for 0, 1, 2, 3, 5, 9; 4, 6, 7, 8 and 10 **assumed**: counted on from 3, 5 and 9 |
| +0x00 | 2 | power preset, 0.01 % |
| +0x02 | 2 | controller source: 0..3 temperature sensor 1..4, 4 the flow sensor, 5..20 software sensor 1..16, `0xFFFF` none. **seen** for 0, 1, 3, 5, 6; 2 and 7..20 **assumed**: counted on from those; 4 **reported** by open-aqua (see below) |
| +0x04 | 2 | target temperature, 0.01 °C, signed (see below) |
| +0x06 | 2 | factor P |
| +0x08 | 2 | factor I |
| +0x0A | 2 | factor D: D x D memory / 4096, in 0.01 % with the memory in 0.01 K |
| +0x0C | 2 | reset time (D), 0.1 s: the D memory steps every N-th loop of 25 ms, N this value and at least 1 |
| +0x0E | 2 | hysteresis, 0.01 K (the Windows software's field steps by 0.1 K) |
| +0x10 | 2 | `0x0001` on every channel, unknown (**open**) |
| +0x12 | 2 | curve startup temperature, 0.01 °C, signed |
| +0x14 + 2i | 2 | curve point i (0..15) temperature, 0.01 °C, signed |
| +0x34 + 2i | 2 | curve point i (0..15) controller output, 0.01 % |

The Windows software offers a software sensor as a controller source only when its unit
is a temperature, also after its source was removed.

Source 4 is the flow sensor (**reported**: open-aqua wrote 4 meaning the
first software sensor; with no flow meter fitted, the fan ran at its
fallback power). The LED controllers number their data sources the same way
and take 4 as the flow (**seen**). In which unit the controller then reads
the flow nobody has said. Coldplate **assumes** it reads the number as it
is, in 0.1 l/h, against its temperatures in 0.01 °C, as it reads a software
sensor (see the software sensors packet): a target of 1 °C, or a curve
point at 1 °C, would stand for 10 l/h. Coldplate offers the flow as a source
and says so beside it.

A channel's temperatures are signed: the Windows software writes -0.1 °C as `0xFFF6`
and -1 °C as `0xFF9C`, and the firmware reads them so (**seen**: with points
at -5 and 5 °C, startup -2 °C and target -5 °C, the output followed a
software sensor fed from -40 to 3 °C as signed numbers predict; see
`docs/devices/octo-behaviour.md`).

The Windows software's "Controller speed" list only fills in P, I, D, reset time and
hysteresis; the entry chosen is not stored. **seen**

| Preset | P | I | D | Reset time | Hysteresis |
|---|---|---|---|---|---|
| Fastest (+2) | 4000 | 3500 | 1000 | 0.5 | 0.10 |
| Faster (+1) | 2500 | 2000 | 500 | 1.0 | 0.10 |
| Normal speed | 1400 | 1200 | 0 | 4.0 | 0.20 |
| Slower (−1) | 1000 | 800 | 0 | 8.0 | 0.30 |
| Slowest (−2) | 500 | 300 | 0 | 10.0 | 0.30 |

### RGBpx

| Offset | Size | Meaning | Evidence |
|---|---|---|---|
| `0x304` | 1 | brightness, 0..100 %: the percent × 2.55 as a binary floating-point number, rounded to nearest, a half to even | **seen**: 1 % wrote 3 (not cut off); 50 % 127 and 90 % 229 (the binary products 127.4999… and 229.4999…, not 127.5 and 229.5); 30 % 76 (exactly 76.5, the half to even) |
| `0x305` | 2 | flags; `0x0002` = strips switched off | seen; two bytes is **assumed**: `0x305` was 0 in all 697 recorded settings reports and no control writes it (the page's Strips switch changes `0x306` alone) |
| `0x307` + 70n | 70 | LED controller n (0..11): records 0 to 5 light strip 1, 6 to 11 strip 2 | seen |

An LED controller record. Every field was seen changing with its control in
the Windows software, except the strip (+0), never changed; the number of LEDs (+2),
changed only by removing or adding a controller (dragging the bar's ends
moves the first LED); and parameters 9 to 11 (see +22).

| Offset | Size | Meaning |
|---|---|---|
| +0 | 1 | strip, 0 or 1; follows from the record's place |
| +1 | 1 | first LED, counted from 0 |
| +2 | 1 | number of LEDs; 15 in every record read (the factory state is **assumed**: it was never read). A strip has room for 90 |
| +3 | 1 | effect, see below; 0 = no controller |
| +4 | 2 | flags, their meaning per effect; `0x4000` makes the speed (in some effects the rotation or the brightness) follow the data source, `0x8000` the brightness |
| +6 | 2 | data source: `0xFFFF` none, 0..3 temperature sensors, 4 flow, 5..20 software sensors 1..16, 19 + 2n the speed of fan n (1..8), 20 + 2n its power, `0x25` the sound the computer plays. Seen for sensors 1 and 2, flow, software sensors 1 to 3, fan 1's speed, fan 1's and 8's power and the sound; the others **assumed**, counted on from those. aqdctl's dumps (firmware 1020) hold a sound bars controller with source 43 (`0x2B`) instead (**reported**); what 43 means there is **open** |
| +8, +9 | 1 + 1 | how slowly a rising and a falling source value is followed, 1..100 (10 and 15 when an effect is chosen; Sound bars sets 1 and 1) |
| +10, +12 | 2 + 2 | speed curve: the source values where it starts and ends, signed, whole units of the source; the Windows software takes -10000..10000 and rounds what is typed (25.5 is 26) |
| +14, +15 | 1 + 1 | speed curve: the speed at either end, 0..100 %. Dragging a point below 0 wrote 1; 0 was seen only in the defaults the Windows software writes |
| +16, +18 | 2 + 2 | brightness curve: where it starts and ends, as the speed curve (**assumed**: the range and the rounding were tried on the speed curve only) |
| +20, +21 | 1 + 1 | brightness curve: the brightness at either end, 0..255 |
| +22 + 2i | 2 | parameter i (0..11), in the order of the effect's settings; 9 to 11 unused (**seen**: every control of every effect at its end wrote at most parameter 8, the sound slider's colour rotation). Twelve, counting the six bytes from +40 as three more, is **assumed** from the 2-byte steps up to the colours at +46 |
| +46 + 4c | 4 | colour c (0..5): hue (2 bytes), saturation 0..255, value 0..255 (the brightest of red, green and blue). The hue is the angle in degrees × 1535 / 360, rounded down, taken before red, green and blue are rounded to bytes (**seen**: `00FFFF` gave 767, not 768; blue 0.7 % with red 100 % gave 1533 where its hex `FF0002` gives 1532). The angle stays below 360°, so the Windows software writes 0..1534 (blue 0.1 %, 359.94°, gave 1534); whether the device would take 1535 is **assumed** (six steps of 256 would end there), as nothing writes it. The hue 256 occurs only as a default the Windows software writes (colour change, colour shift), shown as `FFFF00`; typing `FFFF00` gives 255 |

Choosing a data source sets the curves' source values by its unit:
temperature 20 to 70, flow 0 to 300, percentage 0 to 100, speed 0 to 2500, a
software sensor nothing feeds 0 to 1000. Taking it away clears `0x4000` and
`0x8000`, sets source `0xFFFF` and source values 0 and 1000, and keeps the
values at either end.

Choosing an effect writes the whole record anew, with the defaults in
`crates/coldplate-proto/src/octo/rgbpx.rs` (each checked against a recorded
record). A removed controller is left as strip, first LED 0, one LED, effect
0, source `0xFFFF`, attenuation 10 and 15, curves 0 to 100. An added one
takes a free record of its strip (the first free one **assumed**: only one
was free when tried), rotating rainbow on LEDs 1 to 15; its name goes to
names slots 8 to 19.

| Effect | Code | Parameters (range, default when chosen) | Flags |
|---|---|---|---|
| Single colour | `0x01` | none; colour 0 | |
| Breathing | `0x02` | speed 1..100 (60), intensity 1..100 (80), delay at full brightness 1..100 (5), delay at least brightness 1..100 (20) | |
| Rotating rainbow | `0x03` | speed 0..100 (50), colour range 0..100 (100) | `0x02` reverse |
| Blinking | `0x04` | speed 1..100 (40), number of colours (1) | `0x02` fade in, `0x04` fade out, `0x08` random colour, `0x10` slide colours; colour 0 the background |
| Colour change | `0x05` | speed 1..100 (40), number of colours (2) | `0x04` fade, `0x08` random colour, `0x10` slide colours |
| Sequence | `0x07` | speed 1..100 (25), smoothness 0..100 (30), number of colours (2), delay after 1..100 (10), delay before 1..100 (5) | `0x02` reverse, `0x04` fade, `0x08` random colour; colour 0 the background |
| Scanner, laser | `0x08`, `0x09` | speed 0..100 (25), smoothness 0..100 (40), width 1..100 (20); start delay, shortest and longest interval 0..100 (0) (**reported**, see below) | `0x02` reverse, `0x08` random colour, `0x20` colour mode 2, `0x40` colour change, `0x80` circular; colour 0 the background, 1 and 2 fixed |
| Wave | `0x0A` | as the scanner, and the number of colours (1); start delay and longest interval 0..100 (0) in parameters 5 and 7 (**reported**, see below) | `0x02` reverse, `0x08` random colour, `0x80` circular |
| Colour sequence | `0x0B` | speed 1..100 (30), smoothness 0..100 (40), 1 not on the page, number of colours (2), colour change speed 1..100 (80) | `0x02` reverse, `0x08` random colour |
| Colour shift | `0x0C` | speed 0..100 (30), colour range 0..100 (50), total area 1..100 (25) | `0x02` reverse |
| Bar graph | `0x0D` | lowest value (0), highest value (100), rotation 0..100 (**assumed**: recorded only for the colour gradient), number of limits (1), limits (50, …) | `0x01` fade parts, `0x02` show bar, `0x04` show parts (these two **assumed**: recorded only for Sound bars), `0x20` show peak, `0x80` blink; `0x4000` rotation by source; colour 0 the background, 1 the peak (**assumed**: from the page alone), from 2 the parts |
| Flame | `0x0E` | intensity 1..100 (50) | colour 0 the background |
| Rain, snowfall, stardust | `0x0F`, `0x10`, `0x11` | drop speed 1..100, drops 1..4, drop size 1..100, drop smoothness 1..100; run time, shortest and longest interval 0..100 (0) (**reported**, see below) | `0x02` reverse, `0x08` random colour, `0x10` snow |
| Colour switch | `0x12` | number of limits 1..5 (1; **seen**: the field stopped at 5, with the limits in parameters 2 to 6 and the highest value in 7), lowest value (0), limits (25, …), highest value (100) | `0x01` fade, `0x02` blink; `0x4000` brightness by source; a colour per part |
| Swiping rainbow | `0x13` | point speed, point smoothness, point size, colour change speed, colour range, all 1..100 (35, 10, 5, 90, 25) | `0x01` reverse |
| Sound flash, bars, slider, shift | `0x14`..`0x17` | follow the sound the computer plays | |
| AMBIENTpx | `0x18` | follows the computer's screen; its settings stay on the computer | |
| Colour gradient | `0x21` | lowest value (0), highest value (1000) (these two fixed: **reported**, see below), rotation 0..100, number of limits (3), limits (250, 500, 750) | `0x08` reverse, `0x10` reverse rotation |

Effect `0x06` was never seen here. aqdctl wrote `0x06` and `0x19` to `0x20`
to its OCTO: the device stores each, reads it back unchanged, and the LEDs
stay dark (**reported**). Coldplate does not offer them, and shows a record
holding one as an effect it does not know, kept as it is.

The extra settings of some effects (**reported**: aqdctl names them, taken
from the farbwerk 360, and aquacontrol found them in its captures of the
Windows software driving a farbwerk 360). Coldplate's recordings never show
them, and aqdctl's 40 dumps hold 0 in each. Scanner and laser: start delay
in parameter 3, shortest interval in 4, longest in 5, as both projects say.
Rain, snowfall and stardust: run time in 4, shortest interval in 5, longest
in 6, as both say. Wave, from aquacontrol alone: start delay in 5, which the
control for the shortest interval writes too, and the longest interval in 7;
no control moved 4 and 6 there. aquacontrol's controls take 0 to 100; the
unit is not known. Coldplate offers them with that range.

The colour gradient (**reported** by aqdctl, from its dumps and its captures
of the Windows software on a high flow NEXT, which keeps its LED controllers
in the same 70-byte records): the lowest and highest values are 0 and 1000
in every gradient, and the Windows software has no control for them, so
Coldplate does not offer them. Colours 0 and 1 hold `000000` and `050505`
in every gradient, and the Windows software has no control for them either,
aqdctl says; Coldplate's page offers them, as colour and background. The
parts' colours start at colour 2, one more than there are limits. Unused
limits and colours repeat the last one. Adding a limit puts it halfway
between the lowest value and the first limit, the half rounded up (775 gave
388, then 194), and gives the new part the colour of the first part; taking
one away takes the first limit away. Coldplate writes it so. The bar graph and colour switch were
recorded here with a red first part, so whether they too copy the first
part's colour cannot be told.

An added colour is red and raises the count; a
list holds at most six colours (a background counted among them **assumed**:
only colour change, which has none, was filled). Adding a limit puts one
halfway between the lowest value and the first limit, in front of the
others, with a red part above it; colours after the last part stay.

Choosing a sound source writes no report but starts bulk packets `0x0A` of
51 bytes (selector, 48 bytes, CRC), 30.7 a second over 106 s, until the
controller gets an effect without sound; a sound effect without a source
sent none. That the sound effects need them is **assumed** from when they
are sent. The recording VM had no sound and every data byte was 0, so what
the 48 bytes hold is **open**.

### Alarms and profile

| Offset | Size | Meaning | Evidence |
|---|---|---|---|
| `0x64F` | 1 | signal output: 0 speed signal, off on alarm; 1 power switch, 1 s pulse on alarm; 2 on while alarm; 3 on, off while alarm | seen |
| `0x650` | 2 | alarm enable flags: bit 0..7 fan 1..8 speed, bit 8..11 temperature sensor 1..4, bit 12 flow | **seen** for bits 0..9 and 12; bits 10 and 11 **assumed**: counted on from those, not tried because an alarm of an unplugged sensor is raised as soon as its switch is on (sensor 2's row turned red within 3.5 s; no output changed) |
| `0x652` + 2n | 2 | upper limit of temperature sensor n (0..3), 0.01 °C, signed | **seen** for n = 0..3 (sensor 2 at 62.5 °C wrote `0x186A` at `0x654`); written signed (-0.1 °C as `0xFFF6`) seen, read signed by the firmware open |
| `0x65A` | 2 | flow lower limit, 0.1 l/h | seen |
| `0x65C` | 1 | active profile, 1..4 | seen for 1, 2, 3; 4 **assumed**: the Windows software offers four profiles |
| `0x65D` | 2 | checksum | seen |

What the device does when an alarm is raised is in `docs/devices/octo-behaviour.md`.

## Names report `0x08`

HID feature report, 1013 bytes: 42 text slots of 24 bytes from `0x003`, zero
padded, then the checksum at `0x3F3`. Written whole. **seen**

### Names and power loss

The Windows software saves not right after a names write but at the next settings
change or when its window closes.

A device whose last names write had no save after it came back from a power
cut with intact settings but other names: `Fan 5 `, `Fan 6 `, `Fan 7 `,
`Fan 8 ` with a trailing space, `Sensor 1`, a single space in slot 25
(**seen**). That these are the factory names is **assumed**: the device fell
back to them, and its factory state was never read. The lost names were ones
earlier saves should have covered; that a names write makes the stored names
invalid until the next save is **assumed** from the order of writes and
saves before the cut, not tested. A save straight after the names write is
enough: names so saved survived a second power cut byte for byte (**seen**).

Connected to a device in that state, the Windows software showed the factory names and
wrote nothing (so it keeps no copy to put back, **assumed**). Its next names
write strips trailing spaces from every slot.

| Slots | Names |
|---|---|
| 0..7 | fans 1..8 |
| 8..19 | LED controllers 1..12 |
| 20..23 | temperature sensors 1..4 |
| 24 | flow |
| 25 | unknown; a single space from the factory, emptied by the Windows software |
| 26..41 | software sensors 1..16 |

## Bulk packets (interface 0, endpoint `0x02`)

### Software sensors: selector `0x04`

51 bytes, sent once a second while at least one software sensor has a data
source. **seen**: mostly 1.00 to 1.02 s apart, 0.91 to 1.36 s at the extremes.

| Offset | Size | Meaning |
|---|---|---|
| 0 | 1 | `0x04` |
| 1 + 2n | 2 | value of software sensor n (0..15); `0x7FFF` = no value, which leaves the sensor's last value as it is |
| 33 + n | 1 | unit of software sensor n |
| 49 | 2 | checksum |

The unit byte also sets the places the value is sent in. **seen**: the Windows software
fed from sources holding 12.34 (or the value given), scale 1, offset 0:

| Unit | Kind, sent in | Examples |
|---|---|---|
| 0 | number, whole | 12.34 sent as 12; the time values: second, minute, hour, day of month, day of week (6), day of year (332), month, year (2026) |
| 1 | number, tenths | 123 |
| 2 | number, hundredths | 1234; 10 sent as 1000, 2.5 as 250 |
| 3 | temperature, 0.01 °C | 1234; 12.34 °F converted, sent as -1092 |
| 4 | speed, whole rpm | 12 |
| 5 | percent, 0.01 % | 1234; a processor load of 13.85 % sent as 1385 |
| 6 | flow, 0.1 l/h | 123; 12.34 l/min sent as 7404, 12.34 gal/h as 467, 12.34 gal/min as 28027 |
| 7 | power, whole W | 12 |
| 8 | conductivity, 0.1 µS/cm | 123 |

The Windows software offers a software sensor only sources whose unit has a byte here:
its unit-less "integer" (unit 0), rpm, percent, °C, °F, the four flow units,
W and µS/cm. Its other units (K, V, mV, A, mA, kW, mW, Hz to GHz, ms to
days, mbar, bar, MB, GB, fps, ohms, lengths and more) and its unit-less
"rational number" never reach the packet; of a hardware monitor, loads,
temperatures and powers are offered, voltages, clocks and memory sizes not.
Units 1 and 2 belong to unit-less kinds that neither its virtual sensors nor
its inputs list.

The Windows software fills a value so (**seen**, except where marked):

- converted to the byte's unit (°F to °C, l/min and gallons to l/h), times
  the scale, plus the offset unscaled, in the places of the table: 25 °C
  with scale 0.5 and offset 3 sent 1550. Conversion was recorded only with
  scale 1 and offset 0, so whether scale and offset come before it is
  **open**.
- below the last place cut off, negative values toward zero: 25 °C with
  offset -50.006 sent -2500;
- beyond either end sent as the end, `0x7FFE` or `0x8002` (±327.66 for a
  temperature), never as "no value": a Unix time stamp of 1795881469 sent
  `0x7FFE`;
- `0x7FFF` at once when a sensor's source is removed; with no source left
  the packets stop.

A fan controller reads every software sensor as 0.01 °C (**assumed**: the
status report holds the number as sent whatever its unit, and controllers
were only ever fed temperatures), so 45 W would act as 0.45 °C.

A supplied value shows from the next status report. Each sensor keeps its
last value 15.0 to 15.1 s after it was last given one, then reports no
value, and a controller fed by it stops until a value comes (see
`docs/devices/octo-behaviour.md`). The 15 s run per sensor: `0x7FFF` neither clears
nor renews the value, so a sensor sent "no value" keeps showing its last
one until its own 15 s are over. `0x8000` (-327.68) and `0x7FFE` (327.66)
are taken as values, so the host cannot make a value go at once
(**assumed**: from `0x7FFF` with units 0 and 3, `0x8000` and `0x7FFE`, the
values tried). **seen**: sent from Coldplate, watched in the status report.

### Overrides: selector `0x0C`

63 bytes: `0x0C`, ten 16-bit input offsets (0.01 K), ten output offsets
(0.01 %), ten output scale factors (x 1000), CRC as for the software
sensors. Channels 0 to 7 are the fans, 8 and 9 the brightness of strips 1
and 2, which take only the scale (offsets always 0). **seen**: fan 8 set to
input 1, output 1.0 %, scale 2.00 put 100, 100, 2000 in the eighth word of
each block; strip 1's scale 1.2345 put 1235 in the ninth scale word.
The Windows software's field takes 0 to 10 with three decimals. Fans 1 to 7 on
channels 0 to 6 **assumed**: only fan 8 was overridden; strip 2 on channel 9
**assumed** too, never set.

The Windows software sends the packet at its start and whenever a value changes; the
device keeps the values until told otherwise. Not stored in the settings
or the names report (**reported**: aqdctl read both reports with overrides
set on five fans, in its dump 22; the only change from the dump before was a
fan mode it had changed itself; here, no settings write went with these
packets, but the settings were not read back during an override). Lost at
power loss **assumed**: the device never lost power during an override.

Releasing interface 0 straight after a bulk packet made the hidraw feature
report requests that followed fail with `EPROTO` (**reported** by
open-aqua, which keeps the interface claimed for as long as it runs). The
service does the same. Some one-off commands of `coldplatectl` do release it
straight after a packet: `info` after the device query and its answer,
`override` after its last packet, which puts the overrides back to neutral;
`feed` reads a status report after its last packet. No such failure was seen
here.

### Device query: `C8 64`

The host sends `C8 64` on bulk OUT and reads 12 bytes from bulk IN `0x81`.
**seen** before each profile switch, and answered alike when sent from
Coldplate.

| Offset | Size | Meaning |
|---|---|---|
| 0 | 1 | `0x64` |
| 1 | 4 | serial number, two 16-bit halves |
| 5 | 2 | 1000; the hardware revision is **assumed**, as for the status report |
| 7 | 2 | firmware version |
| 9 | 1 | active profile |
| 10 | 2 | zero |

## Profiles

The Windows software keeps the four profiles on the PC as full copies of the settings,
each with its number at `0x65C`, all filled from the device when first met
(**assumed**: profiles 3 and 4 still hold its earlier settings, first saved
0.33 ms apart; 1 and 2 were saved over since).

Switching sends the device query, reads the names report, then writes the
stored settings with the new number at `0x65C` and the save command.
**seen** Choosing the profile the device reports as active sends the query
and reads the names but writes nothing, even when the device's settings
differ from the stored ones. **seen**

## Backup files

"Export Settings to File" causes no USB transfer. It writes an XML file:

```xml
<DeviceBackup>
  <DeviceSerial>AAAAA-BBBBB</DeviceSerial>
  <DeviceType>octo</DeviceType>
  <Software>1021</Software>            <!-- firmware -->
  <DataVersion>2</DataVersion>
  <Time>2026-11-14T19:24:34.2551536Z</Time>
  <Title>…</Title>
  <Comment>…</Comment>
  <!-- one more element names the software that wrote the file -->
  <Hash>…</Hash>                        <!-- 64 bytes, base64 -->
  <Data>
    <DeviceDataItem><Name>settings</Name><Data>…</Data></DeviceDataItem>
    <DeviceDataItem><Name>flash</Name><Data>…</Data></DeviceDataItem>
  </Data>
</DeviceBackup>
```

`settings` is base64 of the 1631-byte settings report, first byte zeroed
(export of 2026-11-14) or left as the report ID `0x03` (export of
2026-11-27). `flash` is base64 of the names report padded with zeros to 1631
bytes. `Title` and `Comment` are the name (offered as "Backup") and
description asked for before the file is chosen; the file name offered is
`octo_profile_` and the date and time, `octo_profile_2026-11-14_19-24-09`.

`Hash` is not SHA-512, SHA3-512 or BLAKE2b of the settings, the names, both
in either order, or their base64 text (checked on both exports). Not a hash
of the data with the obvious fields either is **assumed**: no record says
which combinations were tried. How it is computed is **open**, so no file
the Windows software would accept can be written yet (**assumed**: it refuses a damaged
hash, but was never offered a file from Coldplate).

Import (**seen**): the Windows software shows title, comment, time made (as local time,
**assumed**: its VM seems to run on UTC, so the two could not be told
apart), serial number, firmware and the creating program, and once that is
confirmed writes the names report (even unchanged), 0.9 s later the settings
with the file's profile number as it is, 3.85 s later the save. A file with
another serial number is shown with it and imported alike. A file with a
damaged hash, cut off, or with its settings changed under the old hash is
refused, nothing written; one with `Title` and `Time` changed is accepted,
so the hash covers the data (**assumed**).

## Kept on the computer, not by the device

No USB transfer happens when these change: the device description on the
System page, and the four profiles' contents ("Save device settings into
this profile") and names (see Profiles).

The device does not store these either, but changing them does reach it:

- which host value feeds a software sensor, with scale and offset: the
  device gets only values, so the `0x04` packets start, stop or change; the
  sensor is also renamed after its source (a names report write)
- flow sensor type, coolant and fittings: only the resulting pulses per
  litre are written, and the Windows software rewrites those of its stored choice with
  every flow write (a device holding 169 was given 167 with the first change
  of the correction factor)

Pulses per litre per choice (**seen** for the 16 choices that can be made,
each written at once with only `0x06..0x07` changed, the save 3.83 s later;
the lists never touch the correction factor). The Windows software hides the fittings
row for the Digmesa sensors, so their "≤ 7 mm" cells cannot be chosen; they
repeat the "> 7 mm" values:

| Sensor type | Water, > 7 mm | Water, ≤ 7 mm | DP Ultra, > 7 mm | DP Ultra, ≤ 7 mm |
|---|---|---|---|---|
| high flow 2 (53292) | 144 | 148 | 147 | 151 |
| high flow LT (53291) | 164 | 173 | 167 | 177 |
| high flow (53068) | 153 | 159 | 157 | 163 |
| Digmesa 5.6 mm (53061) | 256 | 256 | 262 | 262 |
| Digmesa 3.3 mm (53024) | 509 | 509 | 522 | 522 |

## What the Windows software does that is worth knowing

- It converts the whole settings report to floating point and back on every
  write (**assumed**: only the one-unit changes are seen): values that do not
  survive the round trip drop by one unit, as two curve points of another
  channel did by 0.01 % in the very first write.
- Choosing "Follow" for a fan also resets that fan's flags, minimum
  power, maximum power and chart speed to their defaults. aqdctl reports
  otherwise, see below.

## Where other projects disagree

Stated as each project states it; neither has been checked here yet.

- **Choosing "use the settings of fan N".** Above: the Windows software
  resets the follower's flags, minimum power, maximum power and chart speed
  to their defaults. aqdctl says it copies the followed fan's power window
  (flags, minimum, maximum) onto the follower; in its dump 21, fan 6 set to
  follow fan 3, fan 6's flags, minimum and maximum came out as fan 3's,
  while its fallback power stayed its own and the chart speeds were equal
  already. That write also changed other fans, so it was not one setting
  alone. Both claims are about what the Windows software writes into the
  follower's own fields. What the device does with them is a separate
  matter, and there they agree: `docs/devices/octo-behaviour.md` measured that a
  follower gets the followed fan's output, worked out with that fan's
  minimum and maximum, and that its own are ignored.
- **The power preset.** `docs/devices/octo-behaviour.md` measured that the fan gets
  the preset exactly, minimum and maximum playing no part. open-aqua says
  the preset is applied as it is but kept between the fan's minimum and
  maximum.

## Not captured yet

- what the 48 bytes of the sound packet `0x0A` hold
- the brightness a strip reports with a scale laid over it
- how the backup file's hash is computed
