# QUADRO USB protocol

How the QUADRO fan controller talks over USB, and how well each fact is
established. USB ID `0c70:f00d`. Coldplate has read one QUADRO, firmware
1034, in Coldplate's issues #142 and #144, and written to none. The other
facts come from the projects below, or are carried over from the OCTO
([octo-protocol.md](octo-protocol.md)). "The Windows software" is the
manufacturer's own program for the device.

| Source | Licence | Firmware it ran on | What it adds |
|---|---|---|---|
| [open-aqua](https://github.com/lamba92/open-aqua), commit `ac7ca99` | Apache-2.0 | 1033, 1034 (its users) | the first layout Coldplate followed; issues |
| [aquacontrol (stefanriegel)](https://github.com/stefanriegel/aquacontrol) | MIT | 1033 | tested on a device: writes, save, power cut; names report |
| [acm-quadro](https://github.com/roadhero/acm-quadro) | MIT | 1034 | tested on a device: writes, save, power cycle, names |
| [quadroctl](https://github.com/TimSC/quadroctl) | BSD-3-Clause | 1033 | report layout notes |
| [quadro-ctl](https://github.com/DanielRamosAcosta/quadro-ctl), commit `4b5cd91` | none given: facts only | 1033 | tested on a device: software sensor values, their path and expiry, which sources reach a curve |
| [aquacomputer-quadro-control](https://github.com/leoratte/aquacomputer-quadro-control) | GPL-3.0 | 1028 | settings layout; a factory settings capture |
| [liquidctl](https://github.com/liquidctl/liquidctl) | GPL-3.0-or-later | not stated | status report length |
| kernel driver `aquacomputer_d5next` and its [out-of-tree repository](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon) | GPL-2.0-or-later | 1028, 1032 | limits; captures of each report, with notes naming their fields; the out-of-tree driver checks no status length |

| Evidence | Meaning |
|---|---|
| **seen** | read by Coldplate on a user's QUADRO; the row names the issue |
| **reported** | from the sources above |
| **assumed** | not reported, but worked out from the OCTO, whose layout the reported parts follow byte for byte |
| **open** | not known |

All multi-byte numbers are big-endian. Offsets count from the report ID
byte.

## What users of open-aqua confirmed

| Topic | What happened | Source |
|---|---|---|
| Readings | **confirmed** by one user: fans, temperature sensors and flow matched the Windows software | issue #8, firmware 1033 |
| Reading the settings | crashed: fan 1 held mode 4, which open-aqua did not know | issue #8; commit `1925e8b` |
| Writing | a fan could not be set to a fixed 100 % | issue #2 (Windows, firmware 1034) |
| Writing | "Verification failed" for two owners. open-aqua put #17 down to reading 962 bytes and writing the checksum in the wrong place | issues #11 and #17 (Linux, firmware 1034); commit `183316a` |

[#225](https://github.com/sknowledge1/Coldplate/issues/225) tracks flow sensor choices and aquabus slots.
Compare the stored rate with the owner’s selection in the Windows software.
A name inferred from the OCTO table cannot confirm the rate.

## Interfaces and checksum

As on the [OCTO](octo-protocol.md#interfaces) (**reported**):

| Item | Use |
|---|---|
| interface 0 | vendor specific, bulk OUT `0x02`: software sensor values |
| interface 1 | HID: status, settings, names and the save command |
| checksum | CRC-16/USB over everything between the first byte and the last two, which hold it |

## Status report `0x01`

Interrupt IN, about once a second (**reported**). Its length depends on the
firmware:

| Length | Firmware | Source |
|---|---|---|
| 165 | not known | open-aqua expects this many |
| 188 | 1028 | kernel repository capture |
| 220 | 1032, 1033, 1034 | the kernel repository's example report in `re-docs/PROTOCOLS.md` (1032); aquacontrol, quadroctl, acm-quadro, liquidctl; Coldplate's issue #142 reached `0xDB` on 1034 (**seen**) |

Coldplate takes any report from 161 bytes (`0xA1`) on, the end of fan 4's
speed, like the in-tree kernel driver. Fields past the end are left out.

| Offset | Size | Meaning |
|---|---|---|
| `0x03` | 4 | serial number |
| `0x0D` | 2 | firmware version |
| `0x14` | 4 | time since the device started, 0.1 s as on the OCTO (**assumed**). The kernel repository's 188-byte capture holds 33068: 3306.8 s |
| `0x18` | 4 | power-up count |
| `0x34` + 2n | 2 | temperature sensor n (0..3), 0.01 °C, signed; `0x7FFF` = not connected (confirmed, issue #8) |
| `0x3C` + 2n | 2 | software sensor n (0..15), same encoding |
| `0x5C` + n | 1 | unit of software sensor n |
| `0x6C` | 2 | 12 V supply, 0.01 V |
| `0x6E` | 2 | flow, 0.1 l/h (confirmed, issue #8). The kernel driver shows it as `fan5_input` "Flow speed [dL/h]", as sent |
| `0x70` + 13n | 2 each | fan n (0..3): output power 0.01 %, voltage 0.01 V, current mA, electrical power 0.01 W, speed rpm, at +0, 2, 4, 6, 8 (confirmed, issue #8). On 1034, in one probe, they matched the aquaero's readings of the same fans ([aquaero](aquaero-protocol.md#devices-on-aquabus)), Coldplate's issue #144 (**seen**) |
| `0x70` + 13n + 12 | 1 | flags |
| `0xA4` + 8n | 8 | 220 bytes only. Controller n: input offset 0.01 K, output offset 0.01 %, scale ×1000, controller output 0.01 %. |
| `0xA4` + 2n | 2 | 188 bytes only. The kernel repository's notes call it `pwm[4]`. Its capture holds 2580, 5500, 2580, 2580; only fan 2's output power, 5500, matches. Meaning **open** |
| `0xB8` | 1 | 188 bytes only. Brightness in the kernel repository's notes; `0xFF` in its capture. Meaning **open** |
| `0xDB` | 1 | 220 bytes only. Active profile; 1 in Coldplate's issue #142 (**seen**) |

The controller output is what the controller asks for. The device maps it
linearly onto minimum..maximum power (aquacontrol, firmware 1033).

## Settings report `0x03`

HID feature report, 961 bytes (`0x3C1`), read with GET_REPORT and written
whole with SET_REPORT (**reported**). Coldplate refuses any structure
version but 3, as it refuses all but 2 on the OCTO.

### Head

| Offset | Size | Meaning | Source |
|---|---|---|---|
| `0x01` | 2 | structure version, `00 03` | acm-quadro, kernel repository, leoratte |
| `0x03` | 1 | aquabus address. The Windows software offered 28 and 29. How these match the [aquaero’s list](aquaero-protocol.md#devices-on-aquabus) is **open** | kernel repository, leoratte. Coldplate’s issues #142 and #144 show 28 in the report. Issue #144 shows both choices (**seen**) |
| `0x06` | 2 | flow sensor pulses per litre, 10..1000. On the OCTO the Windows software writes the rate of the sensor chosen ([table](octo-protocol.md#kept-on-the-computer-not-by-the-device)); that it does so here is **assumed**. `get` names the sensor of a rate in that table as `flow.sensor`; `set` notes a rate in none, but writes it | kernel driver limits; the OCTO's table |
| `0x08` | 2 | flow correction, 0.01 %, ±10 %. Signed encoding is **assumed** | kernel repository, leoratte, [manual §9.2](https://aquacomputer.de/tl_files/aquacomputer/downloads/manuals/QUADRO_english.pdf) |
| `0x0A` + 2n | 2 | offset of temperature sensor n (0..3), 0.01 K, signed, ±15 K | kernel driver limits |
| `0x18A` | 1 | RGBpx strip brightness | kernel repository, aquacontrol |
| `0x18B` | 2 | strip flags: `0x0002` = off | aquacontrol, confirmed by eye |
| `0x18D` + 70n | 70 | LED controller n (0..7) | aquacontrol |
| `0x3BD` | 1 | profile | kernel repository, aquacontrol |
| `0x3BF` | 2 | checksum | all |

The Windows software's profile backups hold the settings padded with zeros
to 1013 bytes (acm-quadro).

### RGBpx

Each offset below starts at the LED controller's first byte.
[aquacontrol's captures](https://github.com/stefanriegel/aquacontrol/blob/428bcd7388c4c95f73bbfee78aaa73ea74a47eba/docs/led-layout.md)
show individual changes on firmware 1033. The
[manual, §§5.8 and 11](https://aquacomputer.de/tl_files/aquacomputer/downloads/manuals/QUADRO_english.pdf)
allows up to 90 LEDs. Ranges can overlap.

| Offset | Bytes | Meaning and evidence |
|---|---|---|
| +0, +1, +2 | 1 each | Strip 0, first LED from 0, number of LEDs. Positions **assumed** from the displayed ranges and the OCTO. |
| +3 | 1 | `0x01` single colour, `0x12` colour switch. Zero appears in unused slots. |
| +4 | 2 | For a colour switch, `0x0001` fade, `0x0002` blink, `0x4000` brightness follows the source. |
| +6 | 2 | Source 0 is temperature input 1, 4 is flow and `0xFFFF` is none. Inputs 2 to 4 at 1 to 3 are **assumed**. |
| +10, +12 | 2 each | Signed lower and upper limits in whole °C or l/h. Coldplate leaves both ranges and the source filter alone. |
| +22, +26 onwards | 2 each | Threshold count at +22. Signed thresholds start at +26. The first two are **reported**. Further pairs are **assumed**. |
| +46 onwards | 4 each | Six colours. Hue 0 to 1535 in two bytes, saturation and value 0 to 255 in one each. A single colour uses the first. A switch uses one more colour than thresholds. |

### Per-fan setup

Four 9-byte records, fan n (0..3) at `0x12 + 9n` (**reported**), as on the
OCTO:

| Offset | Size | Meaning | Factory value |
|---|---|---|---|
| +0 | 1 | flags: bit 0 hold minimum power, bit 1 start boost. The out-of-tree driver reads them one bit higher ([OCTO](octo-protocol.md#where-other-projects-disagree)); `get` shows other bits in hex | `0x02` |
| +1 | 2 | minimum power, 0.01 % | 5 % |
| +3 | 2 | maximum power, 0.01 % | 100 % |
| +5 | 2 | fallback power, 0.01 % | 100 % |
| +7 | 2 | maximum speed for charts, rpm | 2000 |

Start boost on a fan without a speed signal can hold it at 100 % whatever
its controller asks for (quadroctl).

### Per-channel controller

Four 85-byte blocks at `0x37 0x8C 0xE1 0x136`, the mode byte before each
(**reported**).

| Offset | Size | Meaning | Factory value |
|---|---|---|---|
| base − 1 | 1 | mode: 0 power preset, 1 target temperature, 2 curve, 3..6 use the settings of fan 1..4 | 0 |
| +0x00 | 2 | power preset, 0.01 % | 100 % |
| +0x02 | 2 | source: 0..3 temperature sensor 1..4, 4 flow, 5..20 software sensor 1..16, `0xFFFF` none | `0xFFFF` |
| +0x04 | 2 | target temperature, 0.01 °C, signed | 35.00 °C |
| +0x06 | 2 | factor P | 1400 |
| +0x08 | 2 | factor I | 1200 |
| +0x0A | 2 | factor D | 0 |
| +0x0C | 2 | reset time, 0.1 s (named "D2" by leoratte) | 4.0 s |
| +0x0E | 2 | hysteresis, 0.01 K | 0.20 K |
| +0x10 | 2 | **open** | 1 |
| +0x12 | 2 | curve startup temperature, 0.01 °C, signed | |
| +0x14 + 2i | 2 | curve point i (0..15) temperature, 0.01 °C, signed | |
| +0x34 + 2i | 2 | curve point i (0..15) output, 0.01 % | |

| Fact | Source |
|---|---|
| order of the controller words | aquacontrol, kernel repository, leoratte |
| modes 3..6 follow fan 1..4 | leoratte names them so; a backup of the Windows software holds fan 2 in mode 5 (aquacontrol) |
| factory values; flow pulses 169, strip brightness 255 | leoratte's factory capture, firmware 1028 |
| On 1034, all four fan records held the factory values: start boost alone set, 5 %, 100 %, 100 % and 2000 rpm | Coldplate's issue #142 (**seen**) |
| On 1034, all four controllers were in mode 0 with presets 0.00, 20.00, 50.20 and 20.00 %: the controller values the status had shown hours before. Source none, target 35.00 °C, P, I, D, reset time and hysteresis at their factory values, startup temperature 28.00 °C | Coldplate's issue #142 (**seen**) |
| Linux 6.0 itself writes `pwmN` one byte early, at `0x36 0x8B 0xE0 0x135`. The high byte of the 0.01 % value lands on the mode byte, the low byte on the preset's high byte. `get` then shows the mode as another mode or a number up to 39, and a changed power preset. Fixed in 6.0.1 and 6.1-rc1 | commit `b7f3e9650f12` in Linux |

### Saving

The same 11 bytes as on the OCTO: `02 00 00 00 02 00 00 00 00 34 C6`.
Coldplate sends them as feature report `0x02`, 3.8 s after the settings
were written and read back.

| Firmware | Save sent as | Kept through a power cut | Source |
|---|---|---|---|
| 1028 | output report | not reported | leoratte |
| 1033 | feature report | yes, power-up count 220 → 221 | aquacontrol |
| 1034 | output report | yes | acm-quadro |
| 1034 | its report descriptor gives `0x02` only as an 11-byte output report, besides input `0x01` (220 bytes) and feature `0x03` (961) and `0x08` (1013) | not known | issue #144 (**seen**) |
| not stated | feature report, at once after each settings write | not reported | kernel driver, `aqc_send_ctrl_data` |

Without the save a QUADRO may change nothing visible. In aquacontrol's
test, a written report read back intact. The LEDs kept their colour until
the save.

### aquabus

A QUADRO connected to an aquaero by aquabus stores what is written, but
does not act on it. Sources: aquacomputer_d5next-hwmon issue #113,
CoolerControl issue 607, and Coldplate's issue #142, where the outputs did
not follow the controller values. With an aquaero 4, 5 or 6 on USB,
`coldplatectl quadro set` and `restore --apply` warn, and `quadro status`
says so below the controller values.

## Names report `0x08`

HID feature report, 1013 bytes: structure version `00 03`, 42 slots of 24
bytes from byte 3, checksum at 1011 (**reported**: aquacontrol, acm-quadro,
quadroctl). A name holds at most 23 ASCII characters.

| Slots | Name of |
|---|---|
| 0..3 | fan 1..4 |
| 4..7 | empty |
| 8..15 | LED controller 1..8 |
| 16 | flow sensor |
| 17..20 | temperature sensor 1..4 |
| 23 | RGBpx strip |
| 24..39 | software sensor 1..16 |

quadroctl numbers the slots from 1.

Names in the window and `coldplatectl quadro name` can change 34 slots.
Coldplate keeps the other eight and all unedited bytes outside the checksum.
It checks the new report before sending the same save as for settings.
Writes still need a hardware test.

## Software sensor packet `0x04`

67 bytes on bulk OUT `0x02` (**reported**). The service claims interface 0
without detaching a driver. Each packet replaces all 16 readings.
Coldplate sends temperatures only. There is no save command.

| Bytes | Meaning |
|---|---|
| 0 | `0x04` |
| 1 .. 32 | sixteen signed values, 0.01 °C, big-endian. `0x7FFF` means off |
| 33 .. 48 | sixteen unit bytes: 0 off, 3 temperature, 5 percent, 7 power (kernel repository notes) |
| 49 .. 64 | sixteen bytes `0x64` |
| 65 .. 66 | CRC-16/USB over bytes 1 to 64, big-endian |

| Fact | Source |
|---|---|
| Sent through hidraw instead of interface 0, the packet fails with EPIPE | quadro-ctl |
| Detaching a kernel driver from interface 0 once left the device needing re-enumeration. Claiming the interface without a detach works | quadro-ctl |
| Without a new packet, a value lapses after about 5 to 10 s: the status shows none, and a fan using it goes to its fallback power. On the OCTO a value lasts 15 s | quadro-ctl, firmware 1033 |
| Sources 5..12 (software sensors 1..8) reach a curve: shown by a sweep of these eight | quadro-ctl |
| Sources 13..20 (software sensors 9..16) are said not to reach a curve; not shown. Coldplate's `set` accepts 5..20 | quadro-ctl |

## What Coldplate does with it

The [user guide](../user-guide.md#the-command-line) covers device
selection and when `coldplatectl quadro` uses the service.

| Step | Check |
|---|---|
| Before changing settings or names | Coldplate warns that writes are untested. The [service](../architecture.md) checks both serials, firmware, power-up count and profile when present. The report must still match the one shown. |
| Aquabus address | The window and `set` allow only a move between 28 and 29. The address must change on its own. `get` lists it as `aquabus.address`. |
| Fan settings | The window, `set` and `restore --apply` refuse loops and reversed power limits on affected outputs. A target or curve needs a source. Curve temperatures must increase. |
| Lighting | The strip has a switch and brightness from 0 to 255. Each edited range must fit. A colour switch needs one to five increasing thresholds within the stored limits. Source changes stay among temperature inputs. |
| Pump risk | Any output may drive a pump. Minimum, maximum, fallback, preset or curve power below 20 %, or switching off hold minimum, needs `--force`. Changing mode also checks the power settings it activates. Calibrating an input checks the active settings of outputs using it. The window asks about every affected output, including followers. |
| Write | The window and `set` change only the requested fields and the checksum. Each write is read back and compared byte for byte. |
| Save | Wait 3.8 s unless `--no-save` was given. Names are always saved. The service compares settings before and after sending the save. This cannot prove persistence after power loss. |
| After a preset change | `set` watches the status for 4 s. It warns if the fan power stays put. |

| What `restore` checks | What it does |
|---|---|
| Coldplate JSON backup | checks device, firmware, profile, demo flag and report checksum. Applies only known fields. Keeps the current address and unknown bytes. |
| RGBpx in a JSON backup | restores a slot only if its supported effect, source units, limits and threshold count still match |
| raw report, aquabus address at `0x03` | keeps the current address. With `--file-address`, the same limits apply as for `set`. Every byte outside the address and checksum must match for a move |
| the pump rule above | applies to the values that would change |
| pulses per litre, flow correction, sensor offsets | refuses a value outside the limits, unless the device already holds it |
| raw report, bytes outside the known settings | lists each with the device's and the file's value. `--apply` needs `--unknown-bytes`, unless [the dump matches](../user-guide.md#the-command-line) |
