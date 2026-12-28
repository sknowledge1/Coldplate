# aquaero 4 USB protocol

Everything here is **reported**. No real aquaero 4 was read.
[aerotools](https://github.com/lynix/aerotools/tree/7109ba7a67416bb6f532cc42ccbeea260c622569)
and [aquaero-info](https://github.com/arne-fuchs/Aquaero-Commandline-Tool/tree/8d77b83071420469670fa7851676e7e841d5b19a)
describe the same places, but both follow the manufacturer's old layout.
Their agreement confirms how to read it, not the device.

`0c70:f0b0` has one interface and no USB serial number. Its descriptors come
from a real device. Its input is exactly 552 bytes without a report ID, so
offsets start at 0. Words are big-endian. For its 376-byte output see
[changing an aquaero 4](#changing-an-aquaero-4).

## Find it here

| Question | Section |
|---|---|
| Which byte holds a reading or setting | [The report](#the-report), then the section it links |
| Which commands Coldplate sends and which never | [Changing an aquaero 4](#changing-an-aquaero-4) |
| When nothing is sent | The second table in [that section](#changing-an-aquaero-4) |
| What a real unit has to show first | [Still needed from a real unit](#still-needed-from-a-real-unit) |

aquaero 5 and 6 speak [another protocol](aquaero-protocol.md).

## The report

| Offset | Field |
|---|---|
| `0x000`, `0x02C`, `0x037` | Names of fans 1–4, flow and sensors 1–6, 11 bytes each. The device name at `0x079` has 9. They end at the first zero. `E1` ä, `E2` ß, `E4` µ, `EF` ö, `F5` ü. |
| `0x082` | Active profile, one byte. 0 means Profile 1 and 1 means Profile 2. |
| `0x08D`, `0x08F` | Fan 4’s pulse count and the flow input’s impulses per litre. See [flow settings](#flow-settings). |
| `0x0BA` | Sensors of fans 1–4, one byte each. The low four bits hold the first sensor, the high four the second. 0–5 are sensors 1–6, 15 is none, 6–14 are **open**. Reported by aquaero-info alone. |
| `0x0BE` | Fixed speeds of fans 1–4 in rpm |
| `0x0C6` | Set power of fans 1–4, one byte each, 255 is 100 %. A setting, not a measured output. Whether it follows automatic control is **open**. |
| `0x0CA` | [Modes](#fan-modes) of fans 1–4 |
| `0x0D2` | Flow mode. Bit 0 shows l/min, reported by aquaero-info alone. Bit 1 uses fan input 4 as a second flow sensor. |
| `0x0DE`, `0x0EA`, `0x0FC` | Start, full power and target temperature of sensors 1–6 in 0.1 °C. 20000 means no value, reported by aquaero-info alone. |
| `0x0F6` | Hysteresis of sensors 1–6, one byte each in 0.1 K |
| `0x108`, `0x10E` | Controller delay in s and factor of sensors 1–6, one byte each |
| `0x171..174` | Hour, minute, second, weekday from Sunday as 0 |
| `0x177` | Bit 0 reports a transmission error on [aquabus](#aquabus). Bit 5 reports busy save memory. |
| `0x178` | Connected devices. Bits 0 and 1 for aquastream 1 and 2, bit 3 for tubemeter, bits 4 and 5 for multiswitch 1 and 2. Other bits are **open**. |
| `0x183` | tubemeter level in mm, one byte |
| `0x195`, `0x1AD` | aquastream 1 and 2. Current in mA, voltage in 0.1 V, then four bytes of power in 0.1 W. |
| `0x1BA` | Speeds of fans 1–4 in rpm. No missing code is known, so 0 can also mean an empty output. |
| `0x1C2` | Flow in 0.01. 20000 means missing in aerotools, 0 in aquaero-info. Coldplate hides 20000 and shows 0. The unit with mode bit 0 set is **open**. |
| `0x1CC` | Temperatures 1–6 in 0.1 °C, unsigned. 20000 means not connected. Values below 0 °C are **open**. |
| `0x1F9` | Firmware name, 6 bytes |
| `0x200`, `0x202`, `0x206` | System, firmware and hardware version, each divided by 100 |
| `0x208` | Serial number, two words |

## Flow settings

The June 2009 manual describes these settings in sections 9.4–9.6.
Only aquaero-info gives the bits at `0x0D2`. Bit 0 clear means l/h.
With it set, the display uses l/min. Whether the number at `0x1C2`
changes unit too is **open**. The window shows any set bits 2–15
as one hexadecimal value alongside the known settings.

With bit 1 set, the second sensor takes its name from `0x021` and
its impulses per litre from `0x08D`. The manual calls for fixed power
on output 4 (both low bits at `0x0D0` set) and 100 % (`0x0C9` is 255).
The scale of its reading at `0x1C0` and the meaning of zero impulses
on either input are **open**.

The service takes both counts and the mode from the same status report.
An older service omits the optional flow settings. Opening **Sensors**
sends no output report.

## Alarms

[The parser](../../crates/coldplate-proto/src/aquaero4.rs) reads these
fields from the same report. The [manual](https://aquacomputer.de/handbuecher.html?file=tl_files/aquacomputer/downloads/manuals/aquaero_400_english_20090626.pdf)
lists the sources in this order in section 12.3. Only aquaero-info gives
the bits. No real alarm was observed.

| Offset | Field |
|---|---|
| `0x0A1` | Six temperature limits in 0.1 °C. 20000 means none. |
| `0x0B7`, `0x0B8` | Fill level and wave limits, one byte each |
| `0x0D4`, `0x0D6` | Flow limits 1 and 2. Published scales disagree. Whether zero disables an alarm is **open**. |
| `0x114` | Alarm switches. Bits 0–3 fans, 4 all temperatures, 5–6 flow, 7 fill level, 8 wave, 9–10 pumps, 15 master switch. |
| `0x116` | Wait before shutdown, 0–180 s |
| `0x12D` | Relay time in seconds, 255 for permanent. The wiring and the use of the relay at `0x12E` are **open**. |
| `0x1D8` | Reported alarms. **Alarm word** keeps bits 0–14, including unknown sources. How the flags clear is **open**. |
| `0x1DB` | Five entries of six bytes each. Source word, sensor number, hour, minute and weekday from Sunday as 0. Bits 0–14 all clear means empty. The order from the pointer at `0x1DA` and sensor numbering are **open**. |

The service sends alarm settings, flags and history in an optional field.
An older service omits it. A missing report gives no alarm word.

## Timer

[Timer](../../crates/coldplate-proto/src/aquaero4/timer.rs) reads the same
552 bytes. The device stores switch-off times first. The window follows the
device menu in section 14 of the manual and shows switch-on times first.

| Offset | Field |
|---|---|
| `0x117`, `0x11C` | Switch off 1 and 2. Each record holds hour, minute, second, day and duration. |
| `0x121`, `0x126` | Switch on 1 and 2, in the same format |
| `0x12E` | Bit 0 set means relay on. Which wiring bit 1 describes is **open**. |
| `0x175` | Device control. 0 means keys unlocked, 1 locked. No other value identifies a key state. |

Only aquaero-info gives the relay bit, key states, day codes above 6 and
255 for permanent. The [day and duration ranges](#changing-an-aquaero-4)
follow the manual. The window keeps the number for 241–254 because the
stored value for permanent is unverified. A duration of 0 is **open**.

The service compares the first report of each device minute with local time
on arrival. It counts whole minutes by the shorter route around the week.
A relay or setting change appears even within that minute. An older service
omits the optional timer field. Opening the page sends no output report.

## Heat measurements

The aquaero reports two estimates of the heat carried by the coolant.
Chapter 16 of the June 2009 manual names the cold side first, then the
warm side. Only aquaero-info gives the sensor and flow bits.

| Offset | Field |
|---|---|
| `0x0B3`, `0x0B4` | Temperature pair for each measurement. Low four bits cold, high four warm. 0–5 select inputs 1–6. Either half at 15 leaves the measurement unused. 6–14 are **open**. |
| `0x0B5` | Bit 0 for measurement 1 and bit 1 for measurement 2. A set bit selects flow 2. |
| `0x1B6`, `0x1B8` | Results in whole watts. Coldplate reads unsigned words. Negative values and any missing code are **open**. |

Both temperatures must be readable. With bit 0 at `0x0D2` set, the
flow unit is uncertain and Coldplate leaves both results blank.
Otherwise it checks only the selected flow input. For flow 2, bit 1
at `0x0D2` must be set. Applying the first input’s rule to the word
at `0x1C0` is **assumed**. Coldplate treats 20000 as missing and
keeps zero. It does not convert that word to a flow rate.

The service sends the assignments and availability in an optional
field. The watts travel with the other readings. Reading them sends
no output report.

## Fan modes

The aquaero 4 has no separate controllers. The temperatures belong to the
sensor, so every fan on that sensor shares them. Only aquaero-info names the
bits of a mode. No real unit confirmed them.

| Bit | Meaning |
|---|---|
| 1 | Set for manual control, with bit 0 for a fixed power and without it for a fixed speed. Clear for automatic control, where bit 0 has no effect on the page. |
| 4, 5 | In automatic control, both clear is linear, 4 progressive and 5 a target temperature. Both together are **open**. aquaero-info also describes bit 5 as control by power or speed. |
| 3 | Test of the highest speed |
| 6 | Ignores the speed signal |
| 7 | Holds the minimum power |
| 8 | No speed test at the start |
| 2, 9–15 | **Open** |

The manufacturer's manual describes what the settings do. With two sensors, the
one that asks for the higher speed wins. Below Start a fan is off, or stays
at its minimum power if that is held. What a fan does without its sensor is
**open**. So is the course between Start and full power. Coldplate therefore
draws no curve and calculates no output.

[The service](../../crates/coldplate-ipc/src/lib.rs) sends these settings beside
the names in an optional field. The set power is not among them, because it
may change all the time. An older service leaves the field out. The page then
asks for an update.

## Aquabus

Only aquaero-info gives the bits and pump units. The aquaero 4 manual
(June 2009, sections 4.9, 4.12, 6.2 and 15) describes the devices and
shows example readings. It does not confirm the offsets. The frequency
shown on the display is **open**. Bytes `0x12B` and `0x12C` are commands.

The service uses the connected bits even if old readings remain in the
report. A connected pump can read zero. The code for an invalid level is
**open**. Two successive reports with the error bit set bring up one
warning for the whole bus. Coldplate keeps the readings while it shows.
The list and warning travel in an optional field. No bus command is sent.

## When a report is accepted

The report has no checksum. Coldplate drops any other length, a clock out of
range and an unprintable firmware name. It accepts a unit after two reports in
a row that agree. Serial number and firmware name must match and the profile be valid.
After that, an unknown profile leaves the readings available. The window
shows the byte plus one and marks neither profile active. An older service
that omits the byte cannot tell the window which profile is active.
Temperatures above 150 °C show no reading. That limit is Coldplate's own.

## Changing an aquaero 4

Everything here is **reported** and untested on hardware. The output has no
report ID and no checksum. Byte 0 is a command. The other 375 bytes repeat
`0x000..0x176` of the status, so output byte n+1 is status byte n.

| Command | Meaning | Coldplate |
|---|---|---|
| 103 | Use these settings. Whether they are lost without power is **open**. | Sends it |
| 102 | Save them in the device | Sends it |
| 100, 200 | Flash or erase the firmware | Never |
| 101 | Load the defaults | Never |
| 104, 105 | Read or write aquabus | Never |
| 106, 109 | Drive the display | Never |
| 107, 108 | Load or copy a profile | Never |
| 110 | Test the highest fan speed | Never |

[One constructor](../../crates/coldplate-proto/src/aquaero4.rs) builds the
output. It takes a status, applies the checks below and replaces only the
bytes of the names. Every write also carries the clock and live states of that
status, so an old one could undo what the device did since.

| Offset | Nothing is sent if |
|---|---|
| `0x0CB`, `0x0CD`, `0x0CF`, `0x0D1` | bit 3 is set, the highest speed is being tested |
| `0x117 + 5n` | One of four switching times is near or unknown. Hour, minute, second, day, duration. Days 0–6 as the clock, 7 daily, 8 Monday to Friday, 9 weekend, 10 never. 1–240 s, above that permanent. Kept clear from one minute before until one minute after the duration. |
| `0x12B`, `0x12C` | 40–75 or 150, commands to an aquastream pump |
| `0x175` | above 1. The value 2 resets the memory. |
| `0x176` | 0, a menu may be open, or 255, USB display mode |
| `0x1D8` | bits 0–14 report an alarm. After it clears, wait the relay time `0x12D` (255 is permanent and counts as 0) plus one minute. |

The minute is Coldplate's own margin. The wait counts from the first report
without an alarm. It also starts anew whenever the service begins to read the
aquaero: after its start, a reconnect, sleep or silence. An alarm may have
ended unseen just before, and the relay may still have to switch back.

[The sequence](../../crates/coldplate-engine/src/aquaero4/names.rs):

1. Keep the whole status once as `original.bin` and the settings before and
   after as `names.pending`, under `before-write/aquaero4-<serial>`.
2. Read a new status. Check serial number, firmware name, profile, the old
   settings and the table above. No other aquaero 4 may be unidentified.
   Send 103 at most 2 s after that status.
3. Read up to 8 reports until one holds the result. If none does, stop. The
   page names the cause only if one of the checks above finds it.
4. Note in `names.pending` that a save may have gone out. Without that note
   nothing is saved. Read a new status, repeat the checks and send 102 with
   the settings of that status. If it was certainly not sent, the note is
   taken back. If the disk refuses that, the save counts as not confirmed.
5. Skip one report. Wait until bit 5 of `0x177` (memory busy) is clear and
   compare again. Then the pair moves to `names.bin`.

The first byte of a pair is 0 for planned, 1 for save sent, 2 for active and
certainly not saved, and 3 for a save that may have gone out. After 3 the
page says that the save was not confirmed, also after a restart, as long as
the aquaero still holds the result. A planned change never counts as lost.

Neither command is ever repeated by itself. After a lost reply the next
reports decide. Comparisons leave out what the device changes itself, and
undo needs the same match. The device list carries a mark of the compared
settings. When it changes, an open page reads the names again and withdraws an
undo that does not match.

- relay state `0x12E`, buffers and clock `0x139..0x174`, screen `0x176`
- the power `0x0C6 + n` of a fan without fixed power (mode bits 0 and 1)
- the brightness `0x0D8 + n` of an LED without a fixed one (mode bit 0)

Open: whether short names end with zeros or spaces (Coldplate writes zeros),
and how long the memory is busy.

Only sensor names can be changed. Any other setting is missing and needs the
same checks before sending.

## Still needed from a real unit

- A read-only report beside the display, with one unconnected sensor, flow at
  rest and running, and a fan in each mode.
- [Heat measurements](#heat-measurements): compare with the display’s Power
  Measurement page while the loop is warm. The sensor assignments and the
  missing code for flow 2 need confirmation.
- [Flow settings](#flow-settings): compare with the display and both pulse
  counts. Keep the second input’s reading hidden until its scale is known.
- [Aquabus](#aquabus): the list of connected devices comes from the
  controller. It gives no USB identity for an aquastream, tubemeter or
  multiswitch.
- Commands 103 and 102: neither was ever sent to a real unit.
