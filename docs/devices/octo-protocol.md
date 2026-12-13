# OCTO USB protocol

What Coldplate knows about how the OCTO fan controller talks over USB, and how
well each fact is established. Firmware 1021, USB ID `0c70:f011`. What
Coldplate does with these facts is in `docs/architecture.md`. "The Windows
software" is the manufacturer's own program for the device.

| Evidence | Meaning |
|---|---|
| **seen** | in recorded USB traffic of the Windows software changing exactly that setting, or read from the device |
| **decoded** | the bytes sit where the layout predicts and hold plausible values, but the setting was not changed in a recording |
| **open** | not yet looked at |
| **assumed** | not shown itself, but worked out from the pattern of what was; the words after it say what it rests on |
| **reported** | from another project's notes, code or captures, named after it; not yet seen on Coldplate's own OCTO |

| Project | Device |
|---|---|
| [aqdctl](https://github.com/detrophy/aqdctl) | an OCTO with firmware 1020 |
| [open-aqua](https://github.com/lamba92/open-aqua) | |
| [aquacontrol](https://github.com/raffaele-90/aquacontrol) | a farbwerk 360 |
| [aquacomputer_d5next-hwmon](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon), the kernel driver's own repository | an OCTO with firmware 1019: one status and one settings report in [`re-docs/PROTOCOLS.md`](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/re-docs/PROTOCOLS.md). Both decode with this page's layout, and the settings checksum `0xAB59` matches. The author's own OCTO in [PR 95](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/95) |

All multi-byte numbers are big-endian. Offsets count from the report ID byte.

## Interfaces

| Interface | Class | Endpoints | Use | Linux driver |
|---|---|---|---|---|
| 0 | vendor specific | bulk OUT `0x02`, bulk IN `0x81` | values pushed by the host (software sensors, overrides, sound) and the device query `C8 64` | none, so it can be claimed through usbfs while the kernel keeps interface 1 |
| 1 | HID | interrupt IN `0x83` | status, settings, names, save command | `usbhid` and the hwmon driver `aquacomputer_d5next` |

## Checksum

**seen**

| Property | Value |
|---|---|
| Algorithm | CRC-16/USB: reflected polynomial `0xA001`, initial value `0xFFFF`, final XOR `0xFFFF` |
| Covers | everything between the first byte and the last two, which hold it |
| Used by | reports `0x03`, `0x08`, `0x02`; bulk packets `0x04`, `0x0A`, `0x0B`, `0x0C` |
| Not used by | the device query `C8 64` or its 12-byte answer |

## Status report `0x01`

Interrupt IN, 327 bytes, no checksum. The mean interval over 300 reports
was 1.010 s (**seen** on firmware 1021).

Fields can show different stages of a change. A software sensor update
finished 19 ms before a report. The controller word had changed, yet the
sensor and fan power still showed their old values. All three agreed in
the next report (**seen** on software sensor 16 and output 8).

Coldplate reads a longer report alike, as the kernel driver does, and
refuses a shorter one. While the device is open, it leaves out a report
with another serial number or firmware than the first one. After two
losses of the device that way, it takes every report until the service
restarts.

| Offset | Size | Meaning |
|---|---|---|
| `0x03` | 4 | serial number, two 16-bit halves printed `AAAAA-BBBBB` (**seen**: as the Windows software's System page shows it) |
| `0x07` | 2 | 1000 (**seen**); the hardware revision is **assumed**: the only value read, next to serial number and firmware |
| `0x0D` | 2 | firmware version |
| `0x0F` | 2 | the checksum (last two bytes) of a saved copy of the settings, not of those in force: a write's checksum shows here only after the next save (**seen**: 578 of 583 recorded writes, 0.02 to 1.04 s after the save; the other five had no save after them, repeated the saved settings, came within 2 s of a save, or had been replaced by a second write). Status and settings reports read from Linux within 0.1 s of each other disagreed four times, two of them after Coldplate's first write tests on 2026-11-14 (`0x19CF` here, settings `0x32E3`). A write without a save changes it too: it then holds the checksum of the settings in force before that write (**seen** on 2026-12-03, firmware 1021, for each of a row of unsaved writes; a save after them set it to the checksum in force). So a changed value does not mean that something saved. Whether a write stores the settings before it is **open**: only a power cut would tell. The exact rule is **open**. The kernel driver repository's status report from firmware 1019 reads `0x0000` here (**reported**). Whether firmware 1019 or 1020 fills it after a save is **open**: that report may come from before any save |
| `0x14` | 4 | time since the device started, 0.1 s (**seen**: 185.9 s three minutes after a cold boot) |
| `0x18` | 4 | number of device starts (**seen**: rose with each start of the computer) |
| `0x1C` | 4 | seconds run in all (**assumed**: its value, about 52.6 million s, and a rise of 7204 s over 9267 s that held a half-hour power cut), in steps of 1200 s (**seen**: rises by exactly 1200 each time the time since the start passes a multiple of 1200 s) |
| `0x3D` + 2n | 2 | temperature sensor n (0..3), 0.01 °C; `0x7FFF` = not connected. Signed is **assumed**: no sensor was ever below 0 °C; it rests on the shared encoding of the software sensor slots, which are read signed |
| `0x45` + 2n | 2 | software sensor n (0..15), same encoding: the value last supplied by the host, whatever its unit |
| `0x65` + n | 1 | unit of software sensor n (0..15). For sensor 16, `0x74` echoed 3, 5 and 8 and cleared when the value expired (**seen**). All three units gave the same curve output for the same number. Other slots are **assumed**. |
| `0x75` | 2 | supply voltage, 0.01 V (**seen**: 12.17 V while the fans reported 12.17 V) |
| `0x77` | 2 | current of all fans, mA (**seen**: the sum of the fans' currents in 87 % of recorded reports, 1 to 4 mA off in the rest) |
| `0x79` | 2 | electrical power of all fans, 0.01 W (**seen**: the sum of the fans' powers in 86 %, 1 to 4 off in the rest). The maker's product page allows at most 100 W for all fans together and 25 W per fan output; the System and fan pages name these limits |
| `0x7B` | 2 | flow (**assumed**: the one word left before the first fan, 0 in every report while the Windows software showed 0.0 l/h). The unit 0.1 l/h is not confirmed here: no flow sensor is fitted, so only 0 was read. open-aqua reads it so, and the kernel driver shows it as `fan9_input` "Flow speed [dL/h]", as sent (**reported**). The author of the kernel driver's PR 95 compared what that driver shows from here with the Windows software on their own OCTO; no numbers were posted (**reported**) |
| fan base | 13 each | fans 1 to 8 at `0x7D 0x8A 0x97 0xA4 0xB1 0xBE 0xCB 0xD8` |
| fan base + 0, 2, 4, 6, 8 | 2 each | output power 0.01 %, voltage 0.01 V, current mA, electrical power 0.01 W, speed rpm |
| fan base + 10 | 2 | torque, 0.01 Ncm: electrical power over angular speed, worked out by the device (**seen**: the Windows software's chart showed 0.330 Ncm for 33; power / (rpm x 2π / 60) matched 154,285 of 155,904 recorded readings) |
| fan base + 12 | 1 | flags: bit 2 (`0x04`) while the start boost gives full power; bit 3 (`0x08`) while the fan has output but no speed signal, set 5 s after the output rises without speed, cleared in the first report with output 0 (**seen**: `0x0C` with the boost switched on and the fan standing still) |

From `0xE5`, eight bytes per fan: the host's override of the fan's
controller (see "Overrides") and what the controller asks for with it.
**seen**: written by bulk packet, read back here.

| Offset | Size | Meaning |
|---|---|---|
| `0xE5` + 8n + 0 | 2 | input offset, 0.01 K; signed is **assumed**: the Windows software's field goes below 0, but no negative offset was recorded |
| `0xE5` + 8n + 2 | 2 | output offset, 0.01 %; signed is **assumed**, as for the input offset |
| `0xE5` + 8n + 4 | 2 | output scale factor x 1000 |
| `0xE5` + 8n + 6 | 2 | controller output, 0.01 %, override included, before it is fitted between the fan's minimum and maximum power (30.19 % gave 32.28 % output power with minimum 3 % and maximum 100 %) |
| `0x125`, `0x12D` | 8 each | strips 1 and 2 in the same shape: the scale laid over their brightness and, last, the brightness they are lit with, 0.01 % (**assumed** from the fans' shape and the Windows software's text for the row). Seen only as 1000 and 10000 ("Output scale factor 1.000 x", "LED output 100.0 %") |

Alarms (**seen**: raised on purpose, see `docs/devices/octo-behaviour.md`):

| Offset | Size | Meaning |
|---|---|---|
| `0x137` | 2 | alarms raised now, in the bits of the alarm switches at `0x650` of the settings: bit n fan n+1, bit 8+n temperature sensor n+1, bit 12 flow (**assumed** for the flow: the word was not read during a flow alarm) |
| `0x13B` | 2 | the same bits for alarms raised at least once since the device started; one stays set until its switch is turned off |

The tests read two recorded status reports from
`crates/coldplate-proto/testdata`. Each is as an OCTO with firmware 1021
sent it: 327 bytes, in hexadecimal, the serial number replaced by
12345-00042.

| Recording | What it holds |
|---|---|
| `status-firmware-1021.hex` | fans 1 to 6 ran at about 30 %, the pump (fan 7) at 30 % and 800 rpm, fan 8 was off |
| `status-after-restart.hex` | five minutes after the device had started again with the computer. It counts 4192 starts and 299.0 s since this one. Its settings checksum at `0x0F` is `32 E3`: older settings than it had been given and had kept before |

## Settings report `0x03`

HID feature report, 1631 bytes. Read with GET_REPORT, written whole with
SET_REPORT. A write takes effect at once. **seen**

### Saving

The save is HID report `0x02`, 11 bytes:
`02 00 00 00 02 00 00 00 00 34 C6`. Coldplate sends it as an output report.

| Sender | Sent as | When | Evidence |
|---|---|---|---|
| the Windows software | output report, the only output report seen | once when its window closes; also 3.73 to 3.99 s after the last settings write, 582 times in the recordings | seen |
| the kernel driver `aquacomputer_d5next`, in-tree and out-of-tree | feature report | at once after each settings write, such as a `pwmN` write | from `aqc_send_ctrl_data` in the driver's source; not tried by Coldplate |

The save keeps settings through a power loss, but not always. Why is not
known; see `docs/devices/octo-behaviour.md`.

| Power loss | Settings found afterwards | Evidence |
|---|---|---|
| suspend to memory that cut its power | the saved settings; unsaved writes gone | seen |
| start of 2026-11-26 18:12, after a restart of the computer | older than the last saved: byte for byte those from before Coldplate first wrote to it (checksum `0x32E3`) | seen |
| start of 2026-11-28 09:28, after the computer had been off for about a day | older than the last saved: the same pump curve and profile as above; no copy was kept | seen |
| 2026-11-14, ten minutes without power | written and saved by Coldplate, back byte for byte. Whether the save was kept cannot be told: they were those same early settings (`0x32E3`), and just before the test the status report gave `0x19CF` as its saved checksum | seen |

### Head

| Offset | Size | Meaning | Evidence |
|---|---|---|---|
| `0x01` | 2 | `0x0002` on this device | seen; a structure version is **assumed**: the only value ever read |
| `0x03` | 1 | `0x28`, unknown. The QUADRO keeps its aquabus address at this offset ([quadro-protocol.md](quadro-protocol.md)) | open |
| `0x06` | 2 | flow sensor pulses per litre. Coldplate takes 10 to 1000, the kernel driver's limits | seen; the limits **reported** |
| `0x08` | 2 | flow correction factor, 0.01 %, signed | seen |
| `0x0A` + 2n | 2 | offset of temperature sensor n (0..3), 0.01 °C, signed. Coldplate takes ±15.00 °C, the kernel driver's limits | seen for n = 0, 1, written signed; n = 2, 3 **assumed** from the position; read signed by the firmware **assumed**: never read with a negative offset in force |

### Per-fan setup

Eight 9-byte records, fan n (0..7) at `0x12 + 9n`. **seen** on fan 8, and on
fan 1 written from Coldplate (the fan did as set). Fans 2 to 7 **assumed**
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

| Channel | Evidence |
|---|---|
| 8 | **seen** |
| 7 | **seen** for the mode |
| 3 | **seen** for two curve points |
| 1 | **seen**: written from Coldplate, the fan following |
| 2, 4, 5, 6 | **decoded**: the mode reads 5, "use the settings of fan 3", as the Windows software shows; the rest of those blocks rests on the 85-byte step |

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

The Windows software offers a software sensor as a controller source only
when its unit is a temperature, also after its source was removed.

Source 4 is the flow sensor. **reported**: open-aqua wrote 4 meaning the
first software sensor; with no flow meter fitted, the fan ran at its
fallback power. The LED controllers also take 4 as the flow (**seen**).
Nobody has said in which unit the controller reads the flow. Coldplate
**assumes** it reads the number as it is, 0.1 l/h against 0.01 °C, as for a
software sensor. A target or curve point at 1 °C would then stand for
10 l/h. Coldplate offers the flow as a source only while a fan uses it,
with a warning. `coldplatectl set` warns when it sets one.

A channel's temperatures are signed: the Windows software writes -0.1 °C as
`0xFFF6` and -1 °C as `0xFF9C`, and the firmware reads them so. **seen**
with points at -5 and 5 °C, startup -2 °C and target -5 °C. The output
followed a software sensor fed from -40 to 3 °C as signed numbers predict
(see `docs/devices/octo-behaviour.md`).

The Windows software's "Controller speed" list only fills in P, I, D, reset
time and hysteresis; the entry chosen is not stored. **seen**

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
| `0x305` | 2 | flags; `0x0002` = strips switched off. `restore` and `diff` list a change in any other bit as a byte outside the known settings | seen; two bytes is **assumed**: `0x305` was 0 in all 697 recorded settings reports and no control writes it (the page's Strips switch changes `0x306` alone) |
| `0x307` + 70n | 70 | LED controller n (0..11): records 0 to 5 light strip 1, 6 to 11 strip 2 | seen |

An LED controller record. **seen** means seen changing with its control in
the Windows software.

| Offset | Size | Meaning | Evidence |
|---|---|---|---|
| +0 | 1 | strip, 0 or 1; follows from the record's place | never changed |
| +1 | 1 | first LED, counted from 0 | seen |
| +2 | 1 | number of LEDs; 15 in every record read (the factory state is **assumed**: it was never read). A strip has room for 90 | changed only by removing or adding a controller (dragging the bar's ends moves the first LED) |
| +3 | 1 | effect, see below; 0 = no controller | seen |
| +4 | 2 | flags, their meaning per effect; `0x4000` makes the speed (in some effects the rotation or the brightness) follow the data source, `0x8000` the brightness | seen |
| +6 | 2 | data source: `0xFFFF` none, 0..3 temperature sensors, 4 flow, 5..20 software sensors 1..16, 19 + 2n the speed of fan n (1..8), 20 + 2n its power, `0x25` the sound the computer plays | seen for sensors 1 and 2, flow, software sensors 1 to 3, fan 1's speed, fan 1's and 8's power and the sound; the others **assumed**, counted on from those. aqdctl's dumps (firmware 1020) hold a sound bars controller with source 43 (`0x2B`) instead (**reported**); what 43 means there is **open** |
| +8, +9 | 1 + 1 | how slowly a rising and a falling source value is followed, 1..100 (10 and 15 when an effect is chosen; Sound bars sets 1 and 1) | seen |
| +10, +12 | 2 + 2 | speed curve: the source values where it starts and ends, signed, whole units of the source; the Windows software takes -10000..10000 and rounds what is typed (25.5 is 26) | seen |
| +14, +15 | 1 + 1 | speed curve: the speed at either end, 0..100 %. Dragging a point below 0 wrote 1; 0 was seen only in the defaults the Windows software writes | seen |
| +16, +18 | 2 + 2 | brightness curve: where it starts and ends, as the speed curve | seen; the range and the rounding **assumed**: tried on the speed curve only |
| +20, +21 | 1 + 1 | brightness curve: the brightness at either end, 0..255 | seen |
| +22 + 2i | 2 | parameter i (0..11), in the order of the effect's settings; 9 to 11 unused | seen: every control of every effect at its end wrote at most parameter 8, the sound slider's colour rotation. Twelve, counting the six bytes from +40 as three more, is **assumed** from the 2-byte steps up to the colours at +46 |
| +46 + 4c | 4 | colour c (0..5): hue (2 bytes), saturation 0..255, value 0..255 (the brightest of red, green and blue). The hue is the angle in degrees × 1535 / 360, rounded down, taken before red, green and blue are rounded to bytes. The angle stays below 360°, so the Windows software writes 0..1534. The hue 256 occurs only as a default the Windows software writes (colour change, colour shift), shown as `FFFF00`; typing `FFFF00` gives 255 | seen: `00FFFF` gave 767, not 768; blue 0.7 % with red 100 % gave 1533 where its hex `FF0002` gives 1532; blue 0.1 %, 359.94°, gave 1534. That the device would take 1535 is **assumed** (six steps of 256 would end there), as nothing writes it |

Choosing a data source sets the curves' source values by its unit:

| Data source | Curves' source values |
|---|---|
| temperature | 20 to 70 |
| flow | 0 to 300 |
| percentage | 0 to 100 |
| speed | 0 to 2500 |
| a software sensor nothing feeds | 0 to 1000 |
| taken away | 0 and 1000; also clears `0x4000` and `0x8000` and sets source `0xFFFF`; the values at either end are kept |

| Action | Record written |
|---|---|
| choosing an effect | the whole record anew, with the defaults in `crates/coldplate-proto/src/octo/rgbpx.rs` (each checked against a recorded record) |
| removing a controller | strip kept, first LED 0, one LED, effect 0, source `0xFFFF`, attenuation 10 and 15, curves 0 to 100 |
| adding a controller | a free record of its strip (the first free one **assumed**: only one was free when tried), rotating rainbow on LEDs 1 to 15; its name goes to names slots 8 to 19 |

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
| Sound bars | `0x15` | as the bar graph's: lowest value (0), highest value (100), number of limits (1), limits (25, …); the page offers neither end (**assumed**: the page's limit and colours sit where the bar graph keeps them) | `0x02` show bar, `0x04` show parts; colour 0 the background, from 2 the parts; follows its [sound level](#sound-selector-0x0a) |
| Sound flash | `0x14` | none | colour 0 the background, 1..4 the effects |
| Sound slider | `0x16` | 0..3 direction per effect (0 outwards, 1 or 2 inwards A or B, 3 from left, 4 from right, 5 all LEDs), 4..7 speed 1..10 (5), 8 rotation 0..100 (10) | colours as for Sound flash. Colour 5 has no control |
| Sound shift | `0x17` | 0 rotation 0..100 (10), 1 and 2 length 1..10 (2), 3 idle and 4 activity speed 0..100 (10 and 50) | `0x01` reverse, `0x02` and `0x04` random colour per effect. Colour 0 the background, 1 and 2 the effects |
| AMBIENTpx | `0x18` | colour 0 is the background. The computer keeps the screen area and sends [colours](#screen-selector-0x0b) | |
| Colour gradient | `0x21` | lowest value (0), highest value (1000) (these two fixed: **reported**, see below), rotation 0..100, number of limits (3), limits (250, 500, 750) | `0x08` reverse, `0x10` reverse rotation |
| none known | `0x06`, `0x19` to `0x20` | stored and read back unchanged, the LEDs dark (**reported**: aqdctl wrote them to its OCTO; `0x06` never seen here). Coldplate does not offer them; it shows a record holding one as an effect it does not know, kept as it is | |

The extra settings of some effects are **reported**: aqdctl names them,
taken from the farbwerk 360. The aquacontrol project found them in its
captures of the Windows software driving a farbwerk 360. Coldplate's
recordings never show them, and aqdctl's 40 dumps hold 0 in each. The
aquacontrol controls take 0 to 100, unit unknown; Coldplate offers that
range.

| Effects | Parameter | Setting | Source |
|---|---|---|---|
| Scanner, laser | 3, 4, 5 | start delay, shortest interval, longest interval | both projects |
| Rain, snowfall, stardust | 4, 5, 6 | run time, shortest interval, longest interval | both projects |
| Wave | 5, 7 | start delay (the control for the shortest interval writes it too), longest interval; no control moved 4 and 6 | aquacontrol alone |

The colour gradient is **reported** by aqdctl, from its dumps and its
captures of the Windows software on a high flow NEXT. That device keeps its
LED controllers in the same 70-byte records. Colour lists and limits:

| Field or action | Colour gradient (aqdctl) | Other effects |
|---|---|---|
| lowest and highest value | 0 and 1000 in every gradient; the Windows software has no control for them, so Coldplate does not offer them | |
| colours 0 and 1 | `000000` and `050505` in every gradient, no control for them either; Coldplate's page offers them, as colour and background | |
| parts' colours | from colour 2, one more than there are limits | |
| unused limits and colours | repeat the last one | |
| adding a colour | | red, raising the count; at most six colours in a list (a background counted among them **assumed**: only colour change, which has none, was filled) |
| adding a limit | halfway between the lowest value and the first limit, the half rounded up (775 gave 388, then 194); the new part gets the first part's colour. Coldplate writes it so | halfway between the lowest value and the first limit, in front of the others, with a red part above it; colours after the last part stay. The bar graph and colour switch were recorded with a red first part, so whether they copy its colour cannot be told |
| taking a limit away | takes the first limit away | |

### Alarms and profile

| Offset | Size | Meaning | Evidence |
|---|---|---|---|
| `0x64F` | 1 | signal output: 0 speed signal, off on alarm; 1 power switch, 1 s pulse on alarm; 2 on while alarm; 3 on, off while alarm | seen |
| `0x650` | 2 | alarm enable flags: bit 0..7 fan 1..8 speed, bit 8..11 temperature sensor 1..4, bit 12 flow. `restore` and `diff` list a change in bit 13..15 as a byte outside the known settings | **seen** for bits 0..9 and 12; bits 10 and 11 **assumed**: counted on from those, not tried because an alarm of an unplugged sensor is raised as soon as its switch is on (sensor 2's row turned red within 3.5 s; no output changed) |
| `0x652` + 2n | 2 | upper limit of temperature sensor n (0..3), 0.01 °C, signed | **seen** for n = 0..3 (sensor 2 at 62.5 °C wrote `0x186A` at `0x654`); written signed (-0.1 °C as `0xFFF6`) seen, read signed by the firmware open |
| `0x65A` | 2 | flow lower limit, 0.1 l/h | seen |
| `0x65C` | 1 | active profile, 1..4 | seen for 1, 2, 3; 4 **assumed**: the Windows software offers four profiles |
| `0x65D` | 2 | checksum | seen |

What the device does when an alarm is raised is in
`docs/devices/octo-behaviour.md`.

## Names report `0x08`

HID feature report, 1013 bytes: 42 text slots of 24 bytes from `0x003`, zero
padded, then the checksum at `0x3F3`. Written whole. **seen**

| Slots | Names |
|---|---|
| 0..7 | fans 1..8 |
| 8..19 | LED controllers 1..12 |
| 20..23 | temperature sensors 1..4 |
| 24 | flow |
| 25 | unknown; a single space from the factory, emptied by the Windows software |
| 26..41 | software sensors 1..16 |

### Names and power loss

The Windows software saves not right after a names write but at the next
settings change or when its window closes.

| Case | Result | Evidence |
|---|---|---|
| power cut, the last names write not followed by a save | settings intact, but other names: `Fan 5 `, `Fan 6 `, `Fan 7 `, `Fan 8 ` with a trailing space, `Sensor 1`, a single space in slot 25 | seen; that these are the factory names is **assumed**: the device fell back to them, and its factory state was never read |
| the same cut | names earlier saves should have covered were lost too, so a names write makes the stored names invalid until the next save | **assumed** from the order of writes and saves before the cut, not tested |
| whether a names save was taken | not shown: `0x0F` of the status report follows the settings only, and no field is known to follow the names | open |
| a save straight after the names write | enough: names so saved survived a second power cut byte for byte | seen |
| the Windows software connected to a device in that state | showed the factory names and wrote nothing, so it keeps no copy to put back (**assumed**). Its next names write strips trailing spaces from every slot | seen |

## Bulk packets (interface 0, endpoint `0x02`)

### Software sensors: selector `0x04`

51 bytes, sent once a second while at least one software sensor has a data
source. **seen**: mostly 1.00 to 1.02 s apart, 0.91 to 1.36 s at the
extremes.

| Offset | Size | Meaning |
|---|---|---|
| 0 | 1 | `0x04` |
| 1 + 2n | 2 | value of software sensor n (0..15); `0x7FFF` = no value, which leaves the sensor's last value as it is |
| 33 + n | 1 | unit of software sensor n |
| 49 | 2 | checksum |

The unit byte also sets the places the value is sent in. **seen**: the
Windows software fed from sources holding 12.34 (or the value given), scale
1, offset 0:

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

The Windows software offers a software sensor only sources whose unit has a
byte here. Units 1 and 2 belong to unit-less kinds that neither its virtual
sensors nor its inputs list.

| Offered | Not offered |
|---|---|
| unit-less "integer" (unit 0), rpm, percent, °C, °F, the four flow units, W, µS/cm | K, V, mV, A, mA, kW, mW, Hz to GHz, ms to days, mbar, bar, MB, GB, fps, ohms, lengths and more; the unit-less "rational number" |
| of a hardware monitor: loads, temperatures, powers | of a hardware monitor: voltages, clocks, memory sizes |

The Windows software fills a value so (**seen**, except where marked):

| Step | Rule | Example |
|---|---|---|
| conversion | to the byte's unit: °F to °C, l/min and gallons to l/h | |
| scale and offset | times the scale, plus the offset unscaled, in the places of the table above | 25 °C with scale 0.5 and offset 3 sent 1550 |
| order | whether scale and offset come before the conversion is **open**: conversion was recorded only with scale 1 and offset 0 | |
| below the last place | cut off, negative values toward zero | 25 °C with offset -50.006 sent -2500 |
| beyond either end | sent as the end, `0x7FFE` or `0x8002` (±327.66 for a temperature), never as "no value" | a Unix time stamp of 1795881469 sent `0x7FFE` |
| source removed | `0x7FFF` at once; with no source left the packets stop | |

A fan controller reads every software sensor as 0.01 °C, so 45 W would act
as 0.45 °C. That is **assumed**: the status report holds the number as sent
whatever its unit, and controllers were only ever fed temperatures.

How the device keeps the values (**seen**: sent from Coldplate, watched in
the status report, except where marked):

| Case | Result |
|---|---|
| a value supplied | shows from the next status report |
| no value given for 15.0 to 15.1 s | the sensor reports no value, and a controller fed by it stops until a value comes (see `docs/devices/octo-behaviour.md`) |
| `0x7FFF` sent | neither clears nor renews the value: the 15 s run per sensor, so it keeps showing its last one until its own 15 s are over |
| `0x8000` (-327.68) or `0x7FFE` (327.66) sent | taken as values, so the host cannot make a value go at once (**assumed**: from `0x7FFF` with units 0 and 3, `0x8000` and `0x7FFE`, the values tried) |

### Overrides: selector `0x0C`

63 bytes, ten 16-bit words per block, CRC as for the software sensors.

| Offset | Size | Meaning |
|---|---|---|
| 0 | 1 | `0x0C` |
| 1 + 2n | 2 | input offset of channel n (0..9), 0.01 K |
| 21 + 2n | 2 | output offset, 0.01 % |
| 41 + 2n | 2 | output scale factor x 1000; the Windows software's field takes 0 to 10 with three decimals |
| 61 | 2 | checksum |

| Channel | Output | Evidence |
|---|---|---|
| 0..6 | fans 1 to 7 | **assumed**: only fan 8 was overridden |
| 7 | fan 8 | **seen**: input 1, output 1.0 %, scale 2.00 put 100, 100, 2000 in the eighth word of each block |
| 8 | brightness of strip 1, scale only (offsets always 0) | **seen**: scale 1.2345 put 1235 in the ninth scale word |
| 9 | brightness of strip 2, scale only | **assumed**, never set |

The Windows software sends the packet at its start and whenever a value
changes; the device keeps the values until told otherwise. They are not
stored in the settings or the names report. **reported**: aqdctl read both
reports with overrides set on five fans, in its dump 22. The only change
from the dump before was a fan mode it had changed itself. Here no settings
write went with these packets, but the settings were not read back during
an override. Lost at power loss is **assumed**: the device never lost power
during an override.

Releasing interface 0 straight after a bulk packet made the hidraw feature
report requests that followed fail with `EPROTO`. That is **reported** by
open-aqua, which keeps the interface claimed while it runs; the service
does the same. Some one-off commands of `coldplatectl` release it straight
after a packet, with no such failure seen here:

- `info`, after the device query and its answer;
- `override`, after checking its last packet against a fresh status report;
- `feed`, which reads a status report after its last packet.

### Sound: selector `0x0A`

51 bytes. Choosing a source started the stream without a settings write.
**Seen** with stereo tones and a simulated OCTO. CRC as for the software sensors.

| Offset | Bytes | Meaning |
|---|---|---|
| 0 | 1 | `0x0A` |
| 1 + 4n | 4 | Controller n (0..11). Seen on 0..4 and 6. Unused slots are zero on a fresh selection |
| 49 | 2 | Checksum of bytes 1 to 48 |

| Effect | Controller bytes, numbered from 0 |
|---|---|
| Bars | Level in byte 0 |
| Flash and slider | One trigger per input in order |
| Shift | Trigger and level for input 1, then trigger and level for input 2 |

Volume triggers varied with gain. Band triggers reached 255 briefly at
tone edges. In 889 packets, reversing all four inputs reversed the bytes.
Shift's Low and Mid triggers matched Flash's. The trigger formula is **open**.
Switching Flash to Shift kept hidden inputs active in the Windows software.

| Level | Byte | Evidence |
|---|---|---|
| A channel's volume | 255 × (1 + peak / 45 dB), rounded down; the peak in dB of full scale | fitted: peaks of −5.20, −6.45, −11.22 and −12.47 dB gave 225, 218, 191 and 184. Any range from 44.8 to 45.4 dB fits them too |
| Both channels' volume | the same, of the peak of their mean | seen: a tone on one channel gave 191 there and 225 on that channel |
| A frequency band | about 214 for a tone inside a low or a middle band, 236 for a louder one, 0 outside; rising over about four packets, falling over two or three. The scale is **open** | seen for two bands |
| Silence | 0 | seen |

| When | Packets | Evidence |
|---|---|---|
| A level above 0 | about every 32 ms | seen: median 32.1 ms |
| After the last level above 0 | 49 more packets of zeros 32 ms apart, then one every 620 ms | seen in both runs |

### Screen: selector `0x0B`

**Seen** with the Windows software and a simulated OCTO. Each AMBIENTpx
controller gets 364 bytes about every 32 ms, in record order.

| Offset | Bytes | Meaning |
|---|---|---|
| 0 | 1 | `0x0B` |
| 1 | 1 | Controller index, 0..11. Seen on 0, 1 and 6 |
| 2 | 1 | Its LED count. Seen with 15 and 24 |
| 3 | 1 | Zero |
| 4 + 4n | 4 | Zero, green, red, blue. Slot 0 is the controller's first LED. Unused slots up to 89 are zero |

| Observation | Result |
|---|---|
| First packet | All slots zero |
| Checksum or reply | Neither |
| White at 100% | `00 D8 FE A0` per LED after settling. At 50% the panel gave `00 36 3A 2E`. Strip brightness left the packets unchanged |
| Edge | Top and bottom run left to right, sides from the top down. Reverse swaps the ends |
| Sampling at 1920 × 1080 | A 240 × 135 grid. Depth 15% took 20 rows or 36 columns. Black cells did not lower the mean |
| Window closed | Stream continued |
| Different effect chosen | Packets for that controller stopped without a final packet |
| **Open** | Physical LEDs, exact colour curves, averaging, bar detection and smoothing |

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

The Windows software keeps the four profiles on the PC as full copies of
the settings, each with its number at `0x65C`. All were filled from the
device when first met. That is **assumed**: profiles 3 and 4 still hold its
earlier settings, first saved 0.33 ms apart; 1 and 2 were saved over since.
The OCTO's manual (section 13.3) says every change goes into the active
profile.

Switching sends the device query and reads the names report. It then writes
the stored settings with the new number at `0x65C`, and the save command.
**seen**

Choosing the profile the device reports as active sends the query and reads
the names. It writes nothing, even when the device's settings differ from
the stored ones. **seen**

Its background service once wrote the stored default profile when it
started with the device present, and saved, without reading the device
first. **seen** on 2026-12-03, firmware 1021; the device then reported
profile 2, the default being 1. In three later starts it wrote nothing,
once with the device on profile 2. When it writes is **open**.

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

| Part | Content |
|---|---|
| `settings` | base64 of the 1631-byte settings report, first byte zeroed (export of 2026-11-14) or left as the report ID `0x03` (export of 2026-11-27) |
| `flash` | base64 of the names report padded with zeros to 1631 bytes |
| `Title`, `Comment` | the name (offered as "Backup") and description asked for before the file is chosen |
| file name offered | `octo_profile_` and the date and time, `octo_profile_2026-11-14_19-24-09` |
| `Hash` | not SHA-512, SHA3-512 or BLAKE2b of the settings, the names, both in either order, or their base64 text (checked on both exports). Not a hash of the data with the obvious fields either is **assumed**: no record says which combinations were tried. How it is computed is **open** |

So no file the Windows software would accept can be written yet. That is
**assumed**: it refuses a damaged hash, but was never offered a file from
Coldplate.

Import (**seen**, except where marked):

| Case | What the Windows software does |
|---|---|
| a file is opened | shows title, comment, time made (as local time, **assumed**: its VM seems to run on UTC, so the two could not be told apart), serial number, firmware and the creating program |
| the import is confirmed | writes the names report (even unchanged), 0.9 s later the settings with the file's profile number as it is, 3.85 s later the save |
| another serial number | shows it and imports alike |
| a damaged hash, a cut-off file, or settings changed under the old hash | refuses it, writes nothing |
| `Title` and `Time` changed | accepts it, so the hash covers the data (**assumed**) |

## Kept on the computer, not by the device

The device stores none of these.

| Setting | What reaches the device |
|---|---|
| the device description on the System page | no USB transfer |
| the four profiles' contents ("Save device settings into this profile") and names | no USB transfer (see Profiles) |
| which host value feeds a software sensor, with scale and offset | only values: the `0x04` packets start, stop or change. The sensor is also renamed after its source (a names report write) |
| flow sensor type, coolant and fittings | only the resulting pulses per litre. The Windows software rewrites those of its stored choice with every flow write (a device holding 169 was given 167 with the first change of the correction factor) |

Pulses per litre per choice, **seen** for the 16 choices that can be made.
Each was written at once with only `0x06..0x07` changed, the save 3.83 s
later; the lists never touch the correction factor. The Windows software
hides the fittings row for the Digmesa sensors. So their "≤ 7 mm" cells
cannot be chosen; they repeat the "> 7 mm" values.

| Sensor type | Water, > 7 mm | Water, ≤ 7 mm | DP Ultra, > 7 mm | DP Ultra, ≤ 7 mm |
|---|---|---|---|---|
| high flow 2 (53292) | 144 | 148 | 147 | 151 |
| high flow LT (53291) | 164 | 173 | 167 | 177 |
| high flow (53068) | 153 | 159 | 157 | 163 |
| Digmesa 5.6 mm (53061) | 256 | 256 | 262 | 262 |
| Digmesa 3.3 mm (53024) | 509 | 509 | 522 | 522 |

## What the Windows software does that is worth knowing

- It converts the whole settings report to floating point and back on every
  write (**assumed**: only the one-unit changes are seen). Values that do
  not survive the round trip drop by one unit. Two curve points of another
  channel did so, by 0.01 %, in the very first write.
- Choosing "use the settings of fan N" copies fan N's flags, minimum
  power, maximum power and chart speed onto the follower. Its fallback power
  stays its own. The same write gives these four values to every other fan
  that follows fan N, and the save follows 3.9 s later. Only fans that
  follow no one are offered. **seen** on 2026-12-03, firmware 1021: fan 8
  set to follow fan 3, with its own values different from fan 3's and from
  the defaults. That write also dropped two of fan 3's curve points by one
  unit, as above.

## Where other projects disagree

Stated as each project states it; neither has been checked here yet.

| Question | Here | Other project |
|---|---|---|
| What the device does with a follower | `docs/devices/octo-behaviour.md` measured that it gets the followed fan's output, worked out with that fan's minimum and maximum; its own are ignored | aqdctl agrees |
| The power preset | `docs/devices/octo-behaviour.md` measured that the fan gets the preset exactly, minimum and maximum playing no part | open-aqua: the preset is applied as it is but kept between the fan's minimum and maximum |
| The flags of each fan's setup (OCTO, QUADRO) | bit 0 (`0x01`) holds the minimum power, bit 1 (`0x02`) starts with a boost. Seen here; [issue 112](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/112)'s OCTO captures and the driver repository's own `re-docs/quadro/quadro_contol.hexpat` agree. Coldplate's switches change their own bit and keep the others; `get` shows any other bit set, in hex, and `restore` and the OCTO's `diff` list a change in one as a byte outside the known settings | the out-of-tree driver ([PR 62](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/62)): hold at bit 1, boost at bit 2. Its `curveN_power_hold_min` sets `0x02`, which is start boost; its `curveN_start_boost` sets `0x04` |

## Not captured yet

[#62](https://github.com/sknowledge1/Coldplate/issues/62) tracks flow as a controller source,
the signal output and RGBpx during an alarm. Other open questions follow.

- how the LEDs answer the sound levels
- the brightness a strip reports with a scale laid over it
- how the backup file's hash is computed
- a status report from firmware 1019 or 1020 taken after a save, to show what `0x0F` holds there
