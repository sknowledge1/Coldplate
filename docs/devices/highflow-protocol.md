# high flow NEXT USB protocol

How the high flow NEXT flow sensor talks over USB, and how well each fact
is established. USB ID `0c70:f012`. Coldplate has not yet seen a high flow
NEXT, so all of it is **reported**. "The Windows software" is the
manufacturer's own program for the device.

| Source | What it gives |
|---|---|
| [aqdctl](https://github.com/detrophy/aqdctl) (commit `7283d18`; one device, firmware 1017) | every fact not marked otherwise |
| [HighFlowNext](https://github.com/Bergmann89/HighFlowNext) (commit `c50dc59`, MIT; `doc/SPECIFICATION` and four settings reports read from a device, `tests/assets`) | facts marked "HighFlowNext" |
| [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) (commit `9e2d677`, MPL-2.0, `HighFlowNext.cs`) | the alarm byte of the status report |
| [aquapx](https://github.com/hirparak/aquapx) (commit `5810f1e`, `re/PROTOCOL.md`) | where the LED records lie |
| [aquacomputer_d5next-hwmon](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon) ([issue 8](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/8), PRs [34](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/34) and [36](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/36)) | names of flow values in the status report, marked "d5next-hwmon". Names only: no report with flow corrections set was posted |
| [aquacomputer_d5next-hwmon](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon), the kernel driver's own repository: issues [8](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/8), [33](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/33) and [35](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/35), pull request [34](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/34) | facts marked "hwmon" with the number |

| Evidence | Meaning |
|---|---|
| **reported** | from aqdctl's notes, code or captures; not yet seen on Coldplate's hardware. The word after it says what aqdctl rests it on |
| *recorded* | in aqdctl's USB recordings of the Windows software writing to the device |
| *read* | aqdctl read the report before and after the Windows software changed exactly that setting, or compared a reading with the kernel driver's |
| *decoded* | the bytes sit where aqdctl's layout puts them and hold plausible values, but no change of that setting was read |
| **assumed** | Coldplate's own guess; the words after it say what it rests on |
| **open** | not known |

aqdctl's readings were used on the real device. Its writes were checked
only against the reports and recordings above: aqdctl never wrote to a high
flow NEXT itself. What Coldplate builds on this is untested on real
hardware.

All multi-byte numbers are big-endian. Offsets count from the report ID
byte.

## Reports

| ID | Kind | Size | Checksum | Use |
|---|---|---|---|---|
| `0x01` | input | 164 | no | status, about once a second |
| `0x02` | output | 11 | yes | commands: save, reset the volume counter |
| `0x03` | feature | 682 | yes | settings |
| `0x08` | feature | 773 | yes | names |
| `0x0C` | feature | 1025 | no | the display's picture |

**reported**, *read* from the device's HID report descriptor. The HID
interface's only endpoint is interrupt IN, which carries report `0x01`. So
report `0x02` goes out as a SET_REPORT control transfer, as on the OCTO.
The vendor interface's bulk endpoints (IN `0x81`, OUT `0x02`) carried
nothing in any recording (**reported**, *recorded*).

The checksum is CRC-16/USB over everything between the first byte and the
last two, which hold it, as on the [OCTO](octo-protocol.md#checksum)
(**reported**, *recorded*). Every settings and names report aqdctl read
carries a valid one.

## Status report `0x01`

aqdctl's device sent 164 bytes. Coldplate takes any report of at least 117
(`0x75`), which ends with the alarm byte. `0x7FFF` marks a reading that is
not there. The kernel's
`aquacomputer_d5next` driver reads the same report. The last column names
its value where aqdctl compared the two over eleven reports in a row
(**reported**, *read*).

| Offset | Size | Meaning | Kernel driver |
|---|---|---|---|
| `0x03` | 4 | serial number, two 16-bit halves printed `AAAAA-BBBBB` | |
| `0x0D` | 2 | firmware version (1017) | |
| `0x51` | 2 | flow, 0.1 l/h. d5next-hwmon: FlowWithoutUserCompensation (issue 8), "raw data from the sensors" (PR 36) | `fan1_input` |
| `0x53` | 2 | flow again, 0.1 l/h. d5next-hwmon: Flow (issue 8). Equal to `0x51` in every aqdctl report, with all corrections 0. Equal in PR 34's dump too, whose author set no calibration. Which of the two carries the flow corrections is **open**. `coldplatectl highflow status` shows `0x53` only when it differs | |
| `0x55` | 2 | internal temperature, 0.01 °C, signed, offset `0x02B` included | `temp1_input` |
| `0x57` | 2 | external temperature, the same, offset `0x02D` included; `0x7FFF` without a sensor | `temp2_input` (no data) |
| `0x59` | 2 | water quality, 0.01 %: (0 % point − conductivity) / (0 % point − 100 % point), the points from the settings. aqdctl predicted 85.48 % where the device said 85.49 % | `fan2_input`, in 0.01 %: 10000 while the device showed 100 % (hwmon issue 33) |
| `0x5B` | 2 | power dissipation, W, read as signed; 0 without the external sensor, as on the display (**decoded**). With the external sensor fitted, every reading in hwmon issues 33 and 35 and pull request 34 was above 0. External sensor colder than the internal one: the kernel driver read 152 at 25.5 against 26.1 °C (issue 33) and 108 W at 27.2 against 27.7 °C (issue 35). External sensor warmer: the word held 4 at 25.91 against 25.86 °C and 76 to 79 at about 25.38 against 25.07 °C (pull request 34's reports). Issue 35 also saw it shrink toward 0 as the two temperatures met, watched in a virtual machine. So it looks like a magnitude. Whether it goes below 0 is **open** | `power1_input`, the word read unsigned by the current kernel, so a value below 0 would show as a huge power; without the external sensor 4294967235, the error code -61 (no data) as an unsigned number |
| `0x5F` | 2 | conductivity, 0.1 µS/cm | `fan3_input`, in 0.1 µS/cm, not the nS/cm its label says |
| `0x61` | 2 | 5 V supply, 0.01 V | `in0_input` |
| `0x63` | 2 | USB 5 V, 0.01 V | `in1_input` |
| `0x65` | 4 | volume counter, litres; rose 1 l in 10 s | |
| `0x69` | 4 | impulse count of the counter, about 666 per litre; 38.2 a second at 206 l/h | |
| `0x6D` | 4 | seconds since the counter was last reset; rises 1 a second | |
| `0x74` | 1 | alarms raised: `0x02` flow, `0x04` internal temperature, `0x08` external temperature, `0x10` water quality. From LibreHardwareMonitor; not compared with a raised alarm. Raised now, or raised at least once since the start, as the [OCTO](octo-protocol.md#status-report-0x01) also keeps: **open** | |

The counters match what the owner read in the Windows software, and rise
as expected (**reported**, *read*).

Not taken over by Coldplate (**reported**, *decoded* at best):

| Offset | Meaning |
|---|---|
| `0x07` | 1000; unknown |
| `0x0B` | 100; unknown |
| `0x14` | 4 bytes, rising by 10 a second: time since the device started in 0.1 s, as on the OCTO |
| `0x18` | 4 bytes, 246: the number of starts, as on the OCTO |
| `0x23` to `0x2E` | jittering, raw measurements perhaps; unknown |
| `0x2F` to `0x3E` | eight times `0x7FFF`, perhaps software sensors 1 to 8 |
| `0x47`, `0x4B`, `0x4F` | d5next-hwmon: FlowRaw, FlowCalibration, SensorDiff (issue 8). The next name after FlowRaw starts at `0x4B`, so `0x49` may belong to it |
| `0x5D`, `0x7E` to `0x83` | unknown |
| `0x47` | 4 bytes, "FlowRaw" in hwmon issue 8's list of fields. It falls as the flow rises, about 44000 at 102 l/h and 20700 at 216 l/h in hwmon pull request 34's reports: a raw period, perhaps. Its low half, `0x49`, jitters |
| `0x4B` | 2 bytes, "FlowCalibration" in that list; 1603 to 1610 in those reports |
| `0x4F` | 2 bytes, "SensorDiff" in that list; -5 at 102 l/h and -31 to -32 at 216 l/h in those reports, read as signed |
| `0x5D` | 2 bytes, "ConductivityUncompensate" in that list: conductivity before the compensation, perhaps. 349 to 351 in those reports, where `0x5F` held 345 to 349 |
| `0x79` | 1 byte, "CurrentProfile" in that list; 1 in those reports |
| `0x7E` to `0x83` | unknown |
| `0x94` to `0x9B` | internal and external temperature, 5 V and USB 5 V again, offsets `0x02B` and `0x02D` included |

## Settings report `0x03`

682 bytes, read with GET_REPORT and written whole with SET_REPORT. A write
takes effect at once (**reported**, *recorded*). An internal offset of
+1.00 showed in the next status report, 0.83 s after the write and 3 s
before the save.

The Windows software never reads the report before a write. It keeps its
own copy, and its writes differ from the device's state only in the setting
changed (**reported**, *recorded*). Coldplate reads the report first,
changes only the bytes of the settings asked for, writes, and reads it
back.

| What `restore` checks | What it does |
|---|---|
| bytes outside the known settings | lists each with the device's and the file's value. `--apply` needs `--unknown-bytes`, unless the file is the device's own dump: an `input-01.bin` beside it, as `dump` saves it, holds the serial number the device reports |
| the `--force` rules below | apply to the values that would change |

Bytes `0x01..0x02` are `00 01` in every report aqdctl read. Coldplate takes
them as a structure version, as on the OCTO (where they read `00 02`). It
refuses a report that holds anything else (**assumed**).

### Saving

The Windows software sends output report `0x02`
`02 00 00 00 02 00 00 00 00 34 C6`, the OCTO's save command. It comes 3.62
to 3.84 s after the last settings write; several quick changes get one
save. It never comes after a names write (**reported**, *recorded*).

That the command keeps the settings through a power loss is **assumed**.
It changes nothing at once, and nobody has cut the power to check. Coldplate saves 3.8 s after a settings write, unless told not to. It
also saves after every names write: on the OCTO, names written without a
save were lost at a power cut
([names and power loss](octo-protocol.md#names-and-power-loss)). Whether
the high flow NEXT needs that is **open**.

### Display

| Offset | Size | Meaning | Evidence |
|---|---|---|---|
| `0x003` | 1 | temperature unit: 0 °C, 1 °F | read |
| `0x004` | 1 | flow and volume unit on the display: 0 litres, 2 US gallons. The Windows software offers no more and never writes 1, so neither does Coldplate | read, recorded |
| `0x006` | 1 | seconds between pages, 3..60; 61 = no page change. Switching the change back on writes 60, not the earlier value | read |
| `0x009` | 2 | pages shown, bit n−1 for page n (1..16): 1 logo, 2 flow, 3 internal temperature, 4 external temperature, 5 conductivity, 6 water quality, 7 volume, 8 power dissipation, 9 flow and internal temperature, 10 conductivity and water quality, 11 both temperatures, 12 flow and volume, 13 to 16 charts 1 to 4 | read, recorded for page 4; pages read from the display's picture with one page on |
| `0x00F` | 1 | brightness: 0 high, 1 medium, 2 low | read |
| `0x010` | 1 | brightness when idle: 0 high, 1 medium, 2 low, 3 off | read, recorded |
| `0x015` | 1 | flags: `0x01` turned upside down, `0x04` inverted, `0x08` inverted half of the time, against wear; `0x10` keys on the device disabled, `0x20` menu locked; `0x02` unknown | read |
| `0x016` + 4n | 2 | source of chart n (0..3): 0 flow, 1 internal temperature, 2 external temperature, 3 conductivity, 4 water quality, 5 power dissipation, 6 supply voltage | read |
| `0x018` + 4n | 2 | time between the points of chart n, in 0.1 s, except 0.5 s, stored as 1. The Windows software offers 0.5, 1, 5, 10, 30, 60, 300 and 600 s. The device's rule for other values is **open**, so Coldplate writes only these eight | read |

A display with no page at all was never tried. Coldplate refuses to switch
off the last one (**assumed** safe).

### Sensors and flow

| Offset | Size | Meaning | Evidence |
|---|---|---|---|
| `0x02B` | 2 | internal temperature offset, 0.01 °C, signed; aqdctl allows ±15.00 °C | recorded (+1.00), read (-0.50 wrote `FF CE`) |
| `0x02D` | 2 | external temperature offset, the same | read (-0.80 to -1.30) |
| `0x02F` | 1 | coolant: 0 DP Ultra, 1 distilled water; other values **open** | read |
| `0x030` | 1 | connectors: 0 wider than 7 mm, 1 narrower; other values **open** | read |
| `0x031` + 2i | 2 | flow correction at point i (0..9), signed, -5000 to +5000. The Windows software takes -50 to +50 (both ends recorded). Whether the unit is 0.01 % (aqdctl; HighFlowNext's code) or 0.1 % (HighFlowNext's SPECIFICATION file only) is **open** | read, recorded |
| `0x045` + 2i | 2 | flow at point i, 0.1 l/h; 20, 30, 50, 70, 100, 125, 150, 200, 250 and 300 l/h from the factory. The Windows software takes 0 to 750 l/h (read off its window, not recorded) | recorded |
| `0x290` | 2 | conductivity offset, 0.1 µS/cm, signed, ±50.0 | HighFlowNext: 12.3 in its reports |
| `0x292` | 2 | conductivity at 100 % water quality, 0.1 µS/cm | read (12.8 to 13.3) |
| `0x294` | 2 | conductivity at 0 % water quality, 0.1 µS/cm | read (50.0 to 50.5) |
| `0x297` | 1 | bit 0: automatic power offset compensation in standby | HighFlowNext |
| `0x298` | 2 | power damping. HighFlowNext's code allows 0 to 10000 (mW, its comment says); its reports hold 0 and 616, aqdctl's 150 | HighFlowNext |

`get` and `set` show and write none of `0x290`, `0x297` and `0x298`.
`restore` names them when they differ.

The flow points rose in every report. Coldplate refuses points that do not
rise (**assumed**: the device interpolates between them). Whether the table
can hold other than ten points is **open**. Coldplate keeps the 100 % water
quality point below the 0 % point, as the formula needs.

### RGBpx

| Offset | Size | Meaning | Evidence |
|---|---|---|---|
| `0x059` | 1 | brightness of all LEDs, 0..255. The Windows software's slider moves it by one per step and shows a percentage ("45 %" wrote 115). HighFlowNext gives round(255 × percent / 100), which fits. Coldplate takes the byte itself | read, recorded |
| `0x05A` | 1 | 0, unknown | open |
| `0x05B` | 1 | `0x02` = LEDs switched off, as on the OCTO | read |
| `0x05C` + 70n | 70 | LED controller n (0..7), in the OCTO's 70-byte form. HighFlowNext's notes put the first at `0x05D`, but its own reports hold the effect codes at `0x05C` + 3 + 70n. aquapx agrees with `0x05C` | decoded |

| Controllers | Drive | Strip byte, in every record read (*read*) |
|---|---|---|
| 1 to 6 | the header for external LEDs, up to 90 LEDs | 0 |
| 7 and 8 | the ten LEDs built into the top | 1 |

The record is the [OCTO's](octo-protocol.md#rgbpx): aqdctl reads it with
the OCTO's code. The colour gradient (`0x21`) was recorded by aqdctl with
its rotation speed, reverse flags and limits. HighFlowNext's reports hold
all 24 effects Coldplate knows, stored on a device and read back: `0x01` to
`0x18` (there is no `0x06`) and `0x21`. Their parameters are **assumed**
from the OCTO.

Data sources an effect can follow, from HighFlowNext. The OCTO's numbers
differ (its sound is `0x25`). Coldplate writes only "no source" (`0xFFFF`).

| Value | Source | Evidence |
|---|---|---|
| 0 | flow | in a report |
| 1 | internal temperature | in a report |
| 2, 3 | external temperature, conductivity | its code |
| 4 | water quality | in a report |
| 5 | power dissipation | its code |
| 6 to 13 | software sensors 1 to 8 | its code |
| `0x1C` | sound | in a report |

### System

| Offset | Size | Meaning | Evidence |
|---|---|---|---|
| `0x027` | 1 | 1 = more than 500 mA may be drawn from USB; the Windows software sets it with a check box of its own | read |
| `0x028` | 2 | USB current limit for the LEDs, mA: 500 from the factory, 2000 at the top of the Windows software's slider; aqdctl allows steps of 100 | read |
| `0x02A` | 1 | aquabus address, 58..61 (58 from the factory). `set` and `restore` warn before it changes | read |
| `0x28D` | 1 | standby flags, below; `0xF3` from the factory | read |

Coldplate refuses a limit above 500 mA unless `0x027` is set too, and asks
for `--force`. More than USB 2.0 allows can damage the mainboard's USB
header.

| Standby flag | Meaning |
|---|---|
| `0x01` | standby is allowed when USB is not connected |
| `0x02` | standby is allowed when a USB suspend comes |
| `0x04` | standby is allowed when there is no aquabus connection |
| `0x08` | unknown |
| `0x10` | in standby, alarms are not watched |
| `0x20` | in standby, the display is off |
| `0x40` | in standby, the LEDs are off |
| `0x80` | in standby, the volume counter stops |

| Standby change | Why Coldplate asks for `--force` |
|---|---|
| the flow alarm switched on, or `0x01`, `0x02` or `0x10` cleared, leaving the alarm on and one of these three clear | with the computer off and its pump stopped, the device may raise the flow alarm |
| `0x04` switched on | the device may go to standby whenever no aquabus is connected. It cannot tell Coldplate whether one is |

### Alarms and signal output

| Offset | Size | Meaning | Evidence |
|---|---|---|---|
| `0x29A` | 1 | what an alarm does: `0x80` sound the buzzer, `0x40` blink the internal LED red, `0x20` drop the speed or flow signal (in modes 0 to 2: a mainboard reading it as a fan sees that fan stop); `0x01..0x10` unknown | read |
| `0x29B` | 1 | alarms switched on: `0x01` flow, `0x02` internal temperature, `0x04` external temperature, `0x08` water quality; `0x10..0x80` unknown | read |
| `0x29D` | 1 | seconds alarms are ignored after the start, 5..100 | read |
| `0x29E` | 2 | flow alarm limit, 0.1 l/h, 0..1000 l/h; raised below it | decoded |
| `0x2A0` | 2 | internal temperature limit, 0.01 °C, 5..100 °C; raised above it | decoded |
| `0x2A2` | 2 | external temperature limit, the same | decoded |
| `0x2A4` | 2 | water quality limit, 0.01 %, 5..100 %; raised below it | decoded |
| `0x2A6` | 1 | signal output, below | read |
| `0x2A7` | 1 | 1, unknown; where the OCTO keeps its profile number | open |

No recording moved a limit. Their places come from four values that match
the limits the owner noted (45 l/h, 40 °C, 45 °C, 30 %). They follow the
order of the switch bits. The ranges are those the Windows software offers.
**reported**.

An alarm whose condition already holds is raised as soon as it is switched
on (**reported**, *read*). The external temperature alarm, switched on
without a sensor, was raised at once. While a reading is missing or past
the limit, Coldplate asks for `--force` to switch on its alarm. The same
goes for moving its limit, offset or water quality points.

Signal output modes at `0x2A6` (all six **reported**, *read*; 1 from the
factory):

| Value | Coldplate's name | What the output does |
|---|---|---|
| 0 | `speed-signal` | a fan speed signal |
| 1 | `flow-signal` | the signal of a high flow sensor |
| 2 | `speed-from-flow` | a fan speed signal from the flow, 1000 rpm per 100 l/h |
| 3 | `power-switch` | at an alarm, a 1 s pulse on the power button header. It can shut the computer down or suspend it, as its operating system decides |
| 4 | `on-during-alarm` | on during an alarm. What the computer then does depends on what is connected to it |
| 5 | `off-during-alarm` | on, and off during an alarm: an add-on that cuts the power when the signal goes cuts it during every alarm |

**Modes 3 to 5 can switch the computer off or cut its power.** Leaving
mode 5 is dangerous too. Modes 3 and 4 keep the output off outside alarms,
so the power is cut at once. How such an add-on answers the pulses of
modes 0 to 2 is **open**. The device cannot tell what is connected to the
output. So Coldplate asks for `--force`, with a warning, for any change of
the signal output. It does the same for any change of an alarm setting
while the output is in mode 3, 4 or 5. Standby flags `0x01`, `0x02`, `0x04`
and `0x10` count as alarm settings there.

### Not known

| Bytes | Seen |
|---|---|
| `0x001..0x002` | see above |
| `0x005`, `0x007..0x008`, `0x00B..0x00E` | |
| `0x011..0x014` | `02 BC 02 58`: 700 and 600 |
| `0x026`, `0x05A`, `0x28C`, `0x28E..0x28F` | |
| `0x296` | 0 |
| `0x29C`, `0x2A7` | |

So are the unknown bits above. The alarm screen of aqdctl's
device was in German, so a display language may hide among them.

## Names report `0x08`

773 bytes: 32 slots of 24 bytes from `0x003`, zero padded, then the
checksum at `0x303`. Written whole. **reported**, *read*; a rename was also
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

11 bytes: report ID, three zeros, the command, four zeros, then the
checksum over bytes 1 to 8.

| Command | Report | Meaning |
|---|---|---|
| `0x02` | `02 00 00 00 02 00 00 00 00 34 C6` | save (see Saving) |
| `0x64` | `02 00 00 00 64 00 00 00 00 3C CE` | reset the volume counter |

**reported**, *recorded*. After `0x64` the next status report, 0.26 s
later, read 0 l, 10 impulses and 1 s since the reset. It cannot be undone,
so Coldplate sends it only with `--yes`.

## Display picture: report `0x0C`

1025 bytes, no checksum: 128 × 64 pixels at one bit each, in eight bands of
128 columns, the lowest bit at the top. It holds the picture before turning
and inverting, and changes all the time. What writing it does is **open**;
Coldplate does not use it. **reported**, *read*.

## Differences from the OCTO

| | high flow NEXT | OCTO |
|---|---|---|
| fans, profiles | none | yes |
| new here | display, flow calculation, water quality, USB current, standby, aquabus address, signal output modes 1 and 2 | |
| LED controllers | 8 at `0x05C`; the built-in strip has only 10 LEDs | 12 at `0x307` |
| name slots | 32, grouped differently | |
| settings report starts with | `00 01` | `00 02` |

## Not captured yet

A row that reads leaves the device as it is: `restore` without `--apply`
only compares. Rows that write are not asked for yet. Send what Coldplate
prints, never the files: a dump holds the serial number.

| What | How | Reads or writes | Settles |
|---|---|---|---|
| standby while Linux runs | with no Coldplate command running, watch whether the display or the built-in LEDs go off, as `coldplatectl highflow get system` says they do in standby. Note `power/control` and `power/runtime_status` of the USB device in sysfs, and whether the kernel driver is loaded. Only then `coldplatectl probe --seconds 10`: do status reports keep coming? | reads | whether the device goes to standby while Linux runs. With the factory flags it then watches no alarm |
| the alarm byte `0x74` | while the device raises an alarm by itself, `coldplatectl highflow status` and `coldplatectl probe --seconds 5`; again once it has ended | reads | what `0x74` holds, and whether another byte keeps the alarms raised at least once since the start, as on the OCTO |
| the power sign | `coldplatectl highflow status` with the external sensor warmer than the internal one, then colder | reads | whether `0x5B` ever goes below 0 |
| the flow corrections | on a device whose flow corrections are not all 0, as `coldplatectl highflow get correction` shows them: `coldplatectl highflow status` and `coldplatectl probe --seconds 5`, with the flow on the device's display | reads | whether `0x51` or `0x53` carries the corrections |
| one setting changed in the Windows software: an alarm limit, an LED data source, the automatic power offset compensation, an unknown switch | `coldplatectl highflow dump` into a private folder, the change, then `coldplatectl highflow restore <folder>/feature-03.bin` without `--apply` | reads | the places of the limits, of `0x290`, `0x297` and `0x298`, and of the unknown bytes and bits |
| a firmware other than 1017 | `coldplatectl probe --seconds 10` and `coldplatectl highflow get` | reads | the status length, and whether the settings layout holds |
| the kernel's values | the `sensors` block beside `coldplatectl highflow status`, with and without the external sensor | reads | the kernel column above, on a current kernel |
| saving through a power loss | `set` and `name`, a power cut, then `get` | writes, not asked for yet | whether the save command keeps settings and names |
| standby without aquabus | with no aquabus and the signal output in mode 0, 1 or 2, `set --no-save --force system.standby.without-aquabus=on`, then `restore --apply --no-save` of a dump made before | writes, not asked for yet | what flag `0x04` does |
