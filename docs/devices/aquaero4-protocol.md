# aquaero 4 USB protocol

Everything here is **reported**. No real aquaero 4 was read.
[aerotools](https://github.com/lynix/aerotools/tree/7109ba7a67416bb6f532cc42ccbeea260c622569)
and [aquaero-info](https://github.com/arne-fuchs/Aquaero-Commandline-Tool/tree/8d77b83071420469670fa7851676e7e841d5b19a)
agree, but both follow the manufacturer's old layout, so that confirms how to
read it, not the device. **†** marks what aquaero-info alone reports. “Manual” is
the
[June 2009 manual](https://aquacomputer.de/handbuecher.html?file=tl_files/aquacomputer/downloads/manuals/aquaero_400_english_20090626.pdf).
It describes the settings and, in 4.9, 4.12, 6.2 and 15, the aquabus devices, not
the offsets.

`0c70:f0b0` has one interface and no USB serial number. Its descriptors come from
a real device. Input is exactly 552 bytes without report ID or checksum, so
offsets start at 0. Words are big-endian. The aquaero 5 and 6 have
[another protocol](aquaero-protocol.md).

## The report

20000 means no value (Start, full power and target †).

| Offset | Field |
|---|---|
| `0x000`, `0x02C`, `0x037` | Names of fans 1–4, flow, sensors 1–6, 11 bytes each, ending at the first zero. `E1` ä, `E2` ß, `E4` µ, `EF` ö, `F5` ü. |
| `0x079` | Device name, 9 bytes |
| `0x082` | Active profile byte, 0 is Profile 1, 1 Profile 2 |
| `0x08D`, `0x08F` | Fan 4's pulse count, [flow](#flow-settings) impulses per litre |
| `0x0BA` | Sensors of fans 1–4, one byte each: low four bits first, high four second. 0–5 are sensors 1–6, 15 none, 6–14 **open**. † |
| `0x0BE` | Fixed speeds of fans 1–4 in rpm |
| `0x0C6` | Set power of fans 1–4, one byte each, 255 is 100 %. A setting, not a measured output. Whether it follows automatic control is **open**. |
| `0x0CA` | [Modes](#fan-modes) of fans 1–4 |
| `0x0D2` | [Flow mode](#flow-settings) |
| `0x0DE`, `0x0EA`, `0x0FC` | Start, full power, target of sensors 1–6 in 0.1 °C |
| `0x0F6` | Hysteresis of sensors 1–6, one byte each in 0.1 K |
| `0x108`, `0x10E` | Controller delay in s, factor of sensors 1–6, one byte each |
| `0x171..174` | Hour, minute, second, weekday from Sunday as 0 |
| `0x175` | Device control: 0 keys unlocked, 1 locked † |
| `0x177` | Bit 0 aquabus transmission error †, bit 5 save memory busy |
| `0x178` | Connected: bits 0, 1 aquastream 1, 2, bit 3 tubemeter, bits 4, 5 multiswitch 1, 2. Others **open**. No USB identity for any. † |
| `0x183` | tubemeter level in mm, one byte. Invalid code **open**. |
| `0x195`, `0x1AD` | aquastream 1, 2: mA, 0.1 V, four bytes in 0.1 W (units †). Frequency **open**. A connected pump can read zero. |
| `0x1BA` | Speeds of fans 1–4 in rpm. No missing code is known, so 0 can also mean an empty output. |
| `0x1C2` | Flow in 0.01. Missing is 20000 in aerotools, 0 in aquaero-info. Coldplate hides 20000 and shows 0. |
| `0x1CC` | Temperatures 1–6 in 0.1 °C, unsigned. Below 0 °C **open**. Coldplate hides values above 150 °C, its own limit. |
| `0x1F9` | Firmware name, 6 bytes |
| `0x200`, `0x202`, `0x206` | System, firmware, hardware version, each ×100 |
| `0x208` | Serial number, two words |

Coldplate drops a report with another length, a clock out of range or an
unprintable firmware name. It accepts a unit after two reports in a row with the
same serial number and firmware name and a valid profile.

## Flow settings

Manual 9.4–9.6. Bits at `0x0D2` †:

- Bit 0: display in l/min, clear means l/h. Whether `0x1C2` changes unit too is
  **open**.
- Bit 1: fan input 4 is a second flow sensor, with its name at `0x021`, impulses at
  `0x08D` and reading at `0x1C0`, scale **open**. The manual calls for fixed power
  on output 4 (both low bits at `0x0D0` set) at 100 % (`0x0C9` is 255).

Zero impulses are **open** on either input.

## Heat measurements

Two estimates of the heat carried by the coolant. Manual chapter 16 names the cold
side first. Sensor and flow bits †.

| Offset | Field |
|---|---|
| `0x0B3`, `0x0B4` | Temperature pair of each: low four bits cold, high four warm. 0–5 are sensors 1–6, either at 15 is unused, 6–14 **open**. |
| `0x0B5` | Bits 0, 1 for measurements 1, 2. Set selects flow 2. |
| `0x1B6`, `0x1B8` | Whole watts, read as unsigned. Negative values and a missing code are **open**. |

Coldplate leaves a result blank if a temperature or the selected flow is missing,
if `0x0D2` bit 0 is set (flow unit uncertain), or for flow 2 without bit 1.
Treating 20000 at `0x1C0` as missing and 0 as valid is **assumed**.

## Fan modes

No separate controllers: the temperatures belong to the sensor, so every fan on it
shares them. Bits †.

| Bit | Meaning |
|---|---|
| 1 | Manual control: bit 0 set is fixed power, clear fixed speed. Without bit 1 control is automatic and Coldplate ignores bit 0. |
| 4, 5 | Automatic: both clear linear, 4 progressive, 5 target temperature, both **open**. aquaero-info also describes 5 as control by power or speed. |
| 3 | Test of the highest speed |
| 6 | Ignores the speed signal |
| 7 | Holds the minimum power |
| 8 | No speed test at the start |
| 2, 9–15 | **Open** |

By the manual, the sensor asking for the higher speed wins, and below Start a fan is
off unless minimum power is held. **Open:** what a fan does without its sensor, and
the course between Start and full power.

## Alarms

Sources in the order of manual 12.3. Bits †. No real alarm was observed.

| Offset | Field |
|---|---|
| `0x0A1` | Six temperature limits in 0.1 °C, 20000 is none |
| `0x0B7`, `0x0B8` | Fill level and wave limits, one byte each |
| `0x0D4`, `0x0D6` | Flow limits 1, 2. Published scales disagree. Whether zero disables is **open**. |
| `0x114` | Switches: bits 0–3 fans, 4 all temperatures, 5–6 flow, 7 fill level, 8 wave, 9–10 pumps, 15 master |
| `0x116` | Wait before shutdown, 0–180 s |
| `0x12D` | Relay time in s, 255 permanent. Wiring and use of the relay are **open**. |
| `0x1D8` | Reported alarms, bits 0–14, unknown ones kept. How they clear is **open**. |
| `0x1DB` | Five entries of six bytes: source word, sensor number, hour, minute, weekday from Sunday as 0. Source bits 0–14 clear means empty. Order from the pointer at `0x1DA` and sensor numbering **open**. |

## Timer

Switch off 1, 2 at `0x117`, `0x11C`, switch on 1, 2 at `0x121`, `0x126`. Each holds
hour, minute, second, day, duration. Days 0–6 as the clock, 7 daily, 8 Monday to
Friday, 9 weekend, 10 never. Duration 1–240 s, above that permanent: 255 †,
241–254 unverified, 0 **open**. Ranges follow the manual, day codes above 6 †.

Relay `0x12E`: bit 0 on †, which wiring bit 1 describes is **open**.

## Changing an aquaero 4

**Untested on hardware.** The output is 376 bytes without report ID or checksum. Byte
0 is a command, byte n+1 repeats status byte n, `0x000..0x176`.

| Command | Meaning |
|---|---|
| 103 | Use these settings. Whether they are lost without power is **open**. |
| 102 | Save them in the device |

**Coldplate never sends** 100, 200 (flash or erase firmware), 101 (load defaults),
104, 105 (read or write aquabus), 106, 109 (drive the display), 107, 108 (load or copy
a profile) or 110 (test the highest fan speed).

Every write also carries the clock and live states of its status, so an old one could
undo what the device did since. Nothing is sent if:

| Offset | Condition |
|---|---|
| `0x0CB`, `0x0CD`, `0x0CF`, `0x0D1` | Bit 3 set, a highest speed test runs |
| `0x117 + 5n` | A switching time is near or unknown: from one minute before until one minute after its duration |
| `0x12B`, `0x12C` | 40–75 or 150, commands to an aquastream pump |
| `0x175` | Above 1. **2 resets the memory.** |
| `0x176` | 0, a menu may be open, or 255, USB display mode |
| `0x1D8` | Bits 0–14 report an alarm. After it clears, wait the relay time `0x12D` (255 counts as 0) plus one minute. |

The minute is Coldplate's own margin. The wait starts anew after a service start,
reconnect, sleep or silence: an alarm may have ended unseen and the relay may still
have to switch back.

Only sensor names can be changed. [Sequence](../../crates/coldplate-engine/src/aquaero4/names.rs):

1. Keep the status as `original.bin` and both settings as `names.pending` under
   `before-write/aquaero4-<serial>`.
2. Check a new status: serial number, firmware name, profile, old settings, the table
   above, and no other unidentified aquaero 4. Send 103 at most 2 s after it.
3. Read up to 8 reports until one holds the result, otherwise stop.
4. Note in `names.pending` that a save may have gone out. Repeat the checks on a new
   status and send 102 with its settings.
5. Skip one report, wait until memory is not busy, compare again and move the pair to
   `names.bin`.

The first byte of a pair is 0 planned, 1 save sent, 2 active and certainly not saved,
3 save may have gone out. Neither command is ever repeated by itself.

Comparisons, also for undo, leave out what the device changes itself: relay `0x12E`,
buffers and clock `0x139..0x174`, screen `0x176`, the power `0x0C6 + n` of a fan
without fixed power (mode bits 0 and 1) and the brightness `0x0D8 + n` of an LED
without a fixed one (mode bit 0).

**Open:** whether short names end with zeros or spaces (Coldplate writes zeros), and
how long the memory is busy.

## Still needed from a real unit

- A read-only report beside the display, with one unconnected sensor, flow at rest and
  running, and a fan in each mode.
- [Heat](#heat-measurements) against the display's Power Measurement page with a warm
  loop, and the missing code for flow 2.
- [Flow settings](#flow-settings) and both pulse counts against the display.
- Any answer to commands 103 and 102.
