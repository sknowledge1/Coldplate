# aquaero USB protocol

How an aquaero 5 or 6 (USB ID `0c70:f001`) takes settings over USB.
Coldplate has read two aquaero 6 PRO: firmware 2009 in issue #13 and
firmware 2104 in issue #144. To the second it sent only the speed command. The other facts come from these projects, named in the
"Source" columns below:

| Source | Project | What it covers |
|---|---|---|
| kernel | Linux driver `aquacomputer_d5next` | sensors, fan power, the write sequence |
| hwmon | its out-of-tree version, `aquacomputer_d5next-hwmon` | PWM/DC switch; settings and status reports of an aquaero 5 and 6, firmware 2104 |
| pyquaero | pyquaero (Richard Körber) | report layouts by structure version |
| aerotools | aerotools-ng | aquaero 5, firmware 1027 to 1030 |
| pyaquaero | pyaquaero (Eli Skeggs) | direct speed command, used on an aquaero 6 XT |
| aquacontrol | [aquacontrol](https://github.com/raffaele-90/aquacontrol), commit `2299824`, and its issue #3 | PWM/DC switch, used on an aquaero 6 LT and 5 LT, firmware 2104 |

Evidence levels: **seen** means read from one of those two, shown by the
manufacturer's software, or bytes posted from a USB capture in issue #144. Issue #13's had a poweradjust 3
on aquabus, issue #144's a QUADRO. **reported** means from those projects,
or a reporter's own analysis, only. Numbers are big-endian; offsets count from the report ID.

## Interfaces

The aquaero shows three HID interfaces under one product ID. Only USB
interface 2, "aquaero Device", carries the reports below. The other two
are a keyboard/mouse and a system control.

| Fact | Source |
|---|---|
| Reports go to interface 2 | pyquaero (`usb.py`), pyaquaero |
| Interface 2's report descriptor gives, with the ID: input `0x01` (871 bytes on firmware 2009, 903 on 2104), `0x03` (8) and `0x0C` (1038); output `0x04` (2114), `0x06` (7), `0x07` (17), `0x09` (1038) and `0x0A` (28); feature `0x08` (2113) and `0x0B` (2707). Nothing else differs between the two | issues #13 and #144 (**seen**) |
| Interface 2 on the aquaero 6 PRO with firmware 2104 had only interrupt IN `0x83` | [Linux USB descriptors in #144](https://github.com/sknowledge1/Coldplate/issues/144#issuecomment-7486164520) (**seen**) |
| The kernel tells it from the other two by its HID collections | kernel |

Only interface 2 needs a hidraw node. `coldplatectl probe` lists all three.
With several aquaeros, `status`, `get`, `controllers` and `dump` require
`--serial NUMBER`. Direct `set` and `speed` require one aquaero.

## Status report `0x01`

An input report the aquaero sends by itself.

Temperatures are signed, in 0.01 °C. Temperatures and flows read `7FFF`
with no sensor.

| Offset | Field | Source |
|---|---|---|
| `0x01` | clock, seconds since 2009-01-01, 32 bits. In issue #144 it first counted from 2014-01-05 00:00:06 when `0x11` read 0. Hours later, with no restart, it read 2026-12-06 15:26:59, minutes before the read was posted. Something had set it, likely the manufacturer's software, which sends the [clock command](#report-0x06-commands); Coldplate never does | pyquaero; issue #144 (**seen**) |
| `0x05` | structure version: 1200 on firmware 2007 to 2104 | pyquaero, hwmon captures; 1200 in issues #13 and #144 (**seen**) |
| `0x0B` | firmware version | kernel, pyquaero; 2009 in issue #13, 2104 in issue #144 (**seen**) |
| `0x0D` | bootloader version: 102 on hardware 5600 and 200 on hardware 6000 in hwmon issue 68. Issue #13's aquaero 6 reads 102 and issue #144's 200, so it does not tell an aquaero 5 from a 6 | hwmon, pyquaero (**reported**); 102 in issue #13, 200 in issue #144 (**seen**) |
| `0x0F` | hardware version: 5600 aquaero 5, 6000 aquaero 6 | hwmon, pyquaero; 6000 in issues #13 and #144 (**seen**) |
| `0x11` | a count of seconds, 32 bits, likely since power-on; hwmon and pyquaero name it uptime. It rose with the time between reads in both issues, and read 2223, 2354 and 14224 in issue #144 | hwmon, pyquaero (**reported**); issues #13 and #144 (**seen**) |
| `0x15` | a count of seconds, 32 bits; hwmon and pyquaero name it total uptime. It rose in step with `0x11`, and read 92099221, about 2.9 years, in issue #144 | hwmon, pyquaero (**reported**); issue #144 (**seen**) |
| `0x24` | 32 bits, likely how far the clock was moved when it was set. In issue #144 it read 0 before and 407676589 after, and `0x01` read `0x11` plus `0x24` plus 158112006 in all three reads | issue #144 (**seen**) |
| `0x65 + 2(n-1)`, n 1 to 8 | temperature input n; the kernel's "Sensor n" | kernel; input 1 in issue #13 (**seen**) |
| `0x65 + 2(n-1)`, n 9 to 12 | expansion temperature sensor n. In issue #144 these slots held the QUADRO's sensors 1 to 4 ([devices on aquabus](#devices-on-aquabus)) | issue #144 (**seen**) |
| `0x65 + 2(n-1)`, n 13 to 16 | expansion temperature sensor n | **inferred** from the four words before `0x85` and [the source order in structure 1013](#controllers-and-presets). No reading verified on hardware |
| `0x85 + 2(n-1)`, n 1 to 8 | software sensor n, a value the computer sends; the kernel's "Virtual sensor n". Unfed, it reads its fallback from settings `0x177` | kernel, pyquaero; issue #13 (**seen**) |
| `0x95 + 2(n-1)`, n 1 to 4 | virtual sensor n, a value the aquaero calculates from other sensors; the kernel's "Calc. virtual sensor n" | kernel, hwmon (PR 56); all `7FFF` in issue #13; in issue #144, 1 read -28.81 °C at first and 0.46 °C hours later, which is input 1 less sensor 11 (**seen**); its settings had likely changed |
| `0x9D + 2(n-1)`, n 1 to 16 | aquabus sensor n, a temperature from a device on aquabus. In PR 77 they matched a D5 NEXT's and a high flow NEXT's temperatures read over USB, on an aquaero 6 LT | hwmon (PR 77); all `7FFF` in issues #13 and #144. In issue #144 a QUADRO on aquabus fed sensors 9 to 12 instead (**seen**) |
| `0xBD + 2(n-1)`, n 1 to 12 | fan amplifier temperature n | pyquaero |
| `0xBD` to `0xC3` | hwmon reads 20 aquabus sensors from `0x9D`, so its "Aquabus sensor 17" to "20" are fan amplifier temperatures 1 to 4. Its pattern file `aquaero5_sensors.hexpat` has `temp_fan_amp[4]` at `0xBD`; its branch `aquaero-fan-vrm-temp` names them "Fan VRM" | hwmon; in issue #144 its "Aquabus sensor 17" to "20" read in the same pairs as `0xBD` to `0xC3`, within 0.1 °C (**seen**) |
| `0xBD` to `0xD3` in issues #13 and #144 | slots 1 and 2 read the same, as did 3 and 4. In issue #13 slot 7 (`0xC9`) held a value too; the others read `7FFF` | issues #13 and #144 (**seen**) |
| `0xF9 + 2(n-1)`, n 1 to 14 | flow n, dL/h | pyquaero; flows 1, 2 and 5 in issue #13 (**seen**) |
| `0xF9` | flow 1 is flow sensor 1. The kernel driver shows it as `fan5_input` "Flow sensor 1 [dL/h]", as sent | kernel; issue #13 (**seen**) |
| `0xFB` | flow 2 is flow sensor 2: 0 while its input is off (settings `0x20B`). The kernel driver shows it as `fan6_input` "Flow sensor 2 [dL/h]", as sent | kernel; issues #13 and #144 (**seen**) |
| `0xFD + 2(n-1)`, n 1 to 12 | flows 3 to 14; hwmon's "Aquabus flow n [dL/h]" | hwmon; in issue #144 its "Aquabus flow 1" read 0 and the others no data, as flow 3 read 0 and flows 4 to 14 `7FFF` (**seen**) |
| `0x101` | flow 5: in issue #13, the poweradjust's flow sensor | issue #13 (**seen**) |
| `0x167 + 12(n-1)`, n 1 to 12 | fan n: speed in rpm (`FFFF` with no fan), output 0.01 %, 0.01 V, mA, 0.01 W | kernel (fans 1 to 4), pyquaero; fans 1 to 4 and 7 in issue #13 (**seen**) |
| `0x171 + 12(n-1)`, n 1 to 12 | fan n's torque, signed, 0.01 Ncm as on the OCTO: power / (rpm × 2π / 60). In issues #13 and #144 that formula gives the value to within 1 in every fan record | hwmon, pyquaero (**reported**); issues #13 and #144 (**seen**) |
| fans 2 to 4 in issue #13 | current, power and torque read 0; fans 1 and 7 sent all three. Output 2 drove a 90 mm fan in DC mode, outputs 3 and 4 pumps in PWM mode | issue #13 (**seen**) |
| an output whose load takes its power elsewhere, such as a pump on the power supply that takes only the PWM signal and gives its speed | reads 0 A and 0 W, as outputs 3 and 4 did in issue #13, and outputs 1 and 2, named as pumps, in issue #144. So 0 A beside a speed can be true or a missing reading | issues #13 and #144 (**seen**) |
| aquaero 5 LT, firmware 2104 | reads 0 A and 0 W on every fan while voltage and speed are right (hwmon issue 16); hwmon issue 78 tracks it and is open | hwmon (**reported**) |
| `0x1AF` | fan 7: in issue #13, the poweradjust's fan | issue #13 (**seen**) |
| `0x1F7 + 8(n-1)`, n 1 to 6 | aquabus pump n: status byte, mode byte, speed in rpm, 0.01 V, mA | pyquaero (**reported**); with no pump on aquabus all six read `02 FF FFFF FFFF FFFF` in issues #13 and #144 (**seen**) |
| `0x1F9`, `0x1FB`, `0x1FD` | pump 1's speed, voltage and current, read from a D5 NEXT on an aquaero 6 LT's aquabus in hwmon PR 77 | hwmon (**reported**) |
| `0x23F + 2(n-1)`, n 1 to 3 | LED n | hwmon (**reported**) |
| `0x245` | relay | hwmon (**reported**) |
| `0x247 + 2(n-1)`, n 1 and 2 | power output n | hwmon (**reported**) |
| `0x23F` to `0x24A` in issues #13 and #144 | all 0 | issues #13 and #144 (**seen**) |
| `0x2DF + 2(n-1)`, n 1 to 32 | preset n's value, the same as in the settings report ([presets](#controllers-and-presets)) | hwmon; issue #13 (**seen**) |

| Firmware | Length | Source |
|---|---|---|
| 2007 to 2099 | 871 bytes | pyquaero; 2009 in issue #13, report and descriptor (**seen**) |
| 2100 and later | 903 bytes. In the firmware 2104 captures and issue #144, each offset above holds a plausible value. Bytes 871 to 902 read 0 but `0x380`, which reads `01` | pyquaero; hwmon captures of an aquaero 5 and 6, firmware 2104; 2104 in issue #144, report and descriptor (**seen**) |

| Older firmware | Source |
|---|---|
| structure version 1013 (firmware 1027 to 1030): fan block one byte later, settings report 2428 bytes | pyquaero, aerotools |
| structure version 1013: flow calibration at `0x1A0` | aerotools |
| structure version 1013: status report 661 bytes on firmware 1028 to 1030, 709 bytes on later ones (1036 tested) | pyquaero |
| an aquaero 5 descriptor giving report `0x0B` as 2247 bytes after the ID | aerotools |

## Names

| Fact | Source |
|---|---|
| Names sit in the aquaero's flash memory, not in report `0x0B` | pyquaero |
| Read with output report `0x09`: `09 01`, a 32-bit start address, a 32-bit length, 1024 zero bytes, a 16-bit packet number and `00 00` | pyquaero |
| The answer comes on interface 2's input endpoint in packets of 1038 bytes: data from byte 10, then the 16-bit packet number and two more bytes | pyquaero. Input report `0x0C` is the descriptor's only one of 1038 bytes, so it is likely the answer |
| Structure 1200: two 4096-byte blocks from `0x94000` and `0x95000`, 24 bytes a name. Structure 1013: one block from `0x9C000`, 22 bytes a name | pyquaero |
| ISO-8859-15, filled with zero bytes | pyquaero |
| pyquaero does not write names | pyquaero |

Coldplate neither reads nor writes names.

## Settings report `0x0B`

A feature report of 2707 bytes, report ID included, with no checksum
(kernel, hwmon, pyquaero). aquacontrol reads and writes only the first
1025 bytes. That works on firmware 2104 per its author and issue #3. The
rest of the report is then never written.

| Seen | Source |
|---|---|
| 2707 bytes on firmware 2009, as the report descriptor gives | issue #13 (**seen**) |
| 2707 bytes on firmware 2104; 0.4.0's `aquaero get` found the descriptor giving that length | issue #144 (**seen**) |
| Two reads minutes apart were the same byte for byte | issue #144 (**seen**) |

| Offset | Field | Source |
|---|---|---|
| `0x03` to `0x06` | time stamp, seconds since 2009-01-01, 32 bits. The manufacturer's software sets it to the time of each write | issue #144's USB capture (**reported**); in issue #13, `0x05` and `0x06` changed at each save (**seen**); with `21B8` as the high half they fit times minutes before they were posted. In issue #144's dumps under Linux they read 0 (**seen**) |
| `0xDB + 2(n-1)`, n 1 to 8 | temperature input n's offset, signed, 0.01 °C | kernel; input 1 in issue #13 (**seen**) |
| `0x139 + 2(n-1)`, n 1 to 4 | fan amplifier temperature n's offset | hwmon pattern file (**reported**) |
| `0x10B + 2(n-1)`, n 1 to 4 | virtual sensor n's offset, signed, 0.01 °C | issue #144, hwmon aquaero 6 capture (**seen**) |
| `0x15B + 7(n-1)`, n 1 to 4 | virtual sensor n: source A at +0, source B at +2, mode at +6; +4 read `FFFF` in every capture. pyquaero names a third source a byte later, and modes 2, 3 and 4 average, difference and absolute. In issue #144, virtual sensor 1 (mode `0x03`) read A less B plus its offset. In the hwmon aquaero 6 capture, virtual sensor 1 (mode `0x02`, A alone) read A plus its offset; virtual sensor 2 (mode `0x02`, A `0x11`) read `7FFF` | pyquaero; issue #144, hwmon captures (**seen**) |
| `0x177 + 5(n-1)`, n 1 to 8 | software sensor n: state byte, fallback in 0.01 °C, timeout in s | pyquaero; 50.00 °C and 300 s in issue #13 (**seen**). In issue #144 all eight read `01`, 50.00 °C and 300 s; the manufacturer's software showed sensor 1 as "Sensor enabled", fallback 50.0, timeout 300 (**seen**) |
| `0x19F + 6(n-1)`, n 1 to 14 | flow n: calibration in pulses per litre, lower limit, upper limit | pyquaero; flow 1's calibration in issue #13 (**seen**). aquacontrol's little-endian reads at 416 and 422 agree only below 256 |
| `0x20B` | flow sensor 2's input: `00` off, `01` the pulses on fan 1's connector | issue #13 (**seen**); `00` in issue #144, where its owner says flow sensor 2 never worked (**seen**) |
| `0x20C + 20(n-1)`, n 1 to 12 | fan n's block, below. Fans 1 to 4 are the aquaero's own outputs | kernel, pyquaero; issue #13 (**seen**) |

| In a fan block | Field | Source |
|---|---|---|
| `+0x00`, `+0x02` | minimum and maximum speed, rpm | pyquaero, hwmon; issue #144 (**seen**) |
| `+0x04`, `+0x06` | minimum and maximum power, 0.01 % | kernel, pyquaero; issues #13 and #144 (**seen**). In issue #144 an output ran at its minimum plus the controller's output times its range: the manufacturer's software showed a curve output of 20 % running fan 5 (20 % to 100 %) at 36 % (**seen**) |
| `+0x08`, `+0x0A` | start boost power, 0.01 %, and its duration in seconds | pyquaero; 100 % and 2 s in issue #144 (**seen**) |
| `+0x0C` | pulses per revolution | pyquaero |
| `+0x0E` | flags: hold minimum power `0x01`, fuse `0x02`, start boost `0x04` | pyquaero, aerotools; in issue #144, hold minimum power and start boost matched the software on outputs 1 to 4, and the fuse bit was clear with its switch off (**seen**) |
| `+0x0F` | output mode, below | below |
| `+0x10` | controller ([below](#controllers-and-presets)) | kernel, pyquaero; issue #13 (**seen**) |
| `+0x12` | fuse, mA | pyquaero; 1000 shown as 1.00 A in issue #144 (**seen**) |

The output mode byte of outputs 1 to 4:

| Output | Offset |
|---|---|
| 1 | 539 (`0x21B`) |
| 2 | 559 (`0x22F`) |
| 3 | 579 (`0x243`) |
| 4 | 599 (`0x257`) |

| Value | The manufacturer's software shows | Source |
|---|---|---|
| `0x00` | "Power controlled" | hwmon, aquacontrol; output 4 in issue #144 (**seen**) |
| `0x01` | "Speed controlled" | hwmon; the label is shown in issue #144, where no output read `0x01`; pyquaero and aerotools read bit 0 as speed |
| `0x02` | "PWM controlled" | hwmon, aquacontrol; outputs 1 to 3 in issue #144 (**seen**) |

The software offers the three as one choice, never speed with PWM. That
fits hwmon's number and pyquaero's bit 0 alike; they differ only on
`0x03`. aquacontrol writes `0x02` for PWM and `0x00` for DC.

| Model | Outputs that take PWM | Source |
|---|---|---|
| aquaero 5 | 4 only | hwmon (docs and code) |
| aquaero 6 | 1 to 4 | hwmon |

| Output in PWM mode (`0x02`) at 0 % | Source |
|---|---|
| The output's 12 V supply is switched off. A fan powered from the output stops. A pump powered elsewhere keeps its power; what its PWM signal then reads is not known | **reported**: hwmon PR 39, which cites the manual; in hwmon's aquaero 6 captures in `re-docs/aquaero/`, fan 2 is in PWM mode on preset 2 at 0 % with minimum power 0, and its status record is all zero; PWM fans 1 and 3 read about 12.1 V |

## Controllers and presets

| Fact | Source |
|---|---|
| Preset n's value: `0x55C + 2(n-1)`, n 1 to 32, 0.01 % | kernel, pyquaero; issue #13 (**seen**) |
| Controller `0x5C + (n-1)` in a fan block is preset n | kernel; issue #13 (**seen**) |
| PID controller n is `0x40 + (n-1)`, n 1 to 8; two-point n is `0x48 + (n-1)`, n 1 to 16; curve n is `0x58 + (n-1)`, n 1 to 4. The counts match the blocks below, so block n is taken to serve controller n | hwmon (**reported**). In issue #144, PID block 1 held the source and target, and curve block 2 the source, start and points, that the manufacturer's software showed for `0x40` and `0x59` (**seen**) |
| hwmon PR 91 backs the curve and two-point IDs: fan 1's `pwm1_enable` read 3, curve 1 (`0x58`). Fan 4's read 69 with a two-point controller attached: `0x48` less channel 3 | hwmon PR 91 (**reported**) |
| Controller `FFFF`: the output follows no controller and runs at 100 % | hwmon PR 91: `pwm_enable` 0 writes `FFFF`, documented as 100 % (**reported**). Both hwmon captures hold `FFFF` in the eight 20-byte blocks after fan block 4. Fans 5 to 12 there have no fan and read 100.00 %. In issue #144, output 4 read 100.00 %, and the manufacturer's software warned that it runs at 100 % without a controller (**seen**) |
| A virtual sensor's or controller's source k is the temperature at status `0x65 + 2k`: inputs 1 to 8 from `0x00`, sensors 9 to 16 from `0x08`, software sensors from `0x10`, virtual sensors from `0x18` | pyquaero, structure 1013 (**reported**); `0x00` and `0x07` in virtual sensor records of issue #144 and the hwmon aquaero 6 capture (**seen**). In issue #144 the manufacturer's software named sources `0x10` and `0x15` as software sensors 1 and 6. It gave "T° Ambient" the path "temperatures\10", and `0x79`, sensor 11, read a temperature (**seen**) |
| Two outputs can follow one controller: outputs 3 and 4 both on `0x5E` | issue #13 (**seen**) |
| The kernel driver's `pwmN` reads preset N, not output N. In issue #13, `pwm4` followed preset 4, which drove the poweradjust's fan | kernel; issue #13 (**seen**) |
| Writing 1 to `pwmN_enable` selects preset N by changing the controller word alone. | hwmon at [9ae7fd5](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/aquacomputer_d5next.c#L1711) (**reported**). Selecting another preset by its ID is **inferred**. No capture of this write alone. |
| A write to `pwmN` sets preset N, points output N at it, and sets output N's minimum power to 0 % and maximum to 100 % | from the driver's source (`aqc_write`); not seen on a device |

| Settings offset | Controller block | Source |
|---|---|---|
| `0x4FC + 6(n-1)`, n 1 to 16 | two-point controller n: temperature source, switch-on and switch-off temperature | hwmon pattern file (**reported**) |
| `0x59C + 16(n-1)`, n 1 to 8 | PID controller n has a temperature source, target, P, I, D, reset time, hysteresis and two unnamed bytes. | hwmon pattern file (**reported**) |
| `0x59E + 16(n-1)` | Target in 0.01 °C. PID 8 uses `0x60E` and `0x60F`. | In [issue #144](#compared-with-the-manufacturers-software-issue-144), PID 1 and 3 had identical blocks with target `0320`. Fan 3 followed PID 1. No fan followed PID 3. In issue #13 and both hwmon captures, all eight targets were 35.00 °C with no source assigned (**seen**). |
| `0x61C + 68(n-1)`, n 1 to 4 | Curve n has a source at +0 and a start temperature at +2. For point j from 1 to 16, read temperature at `+4 + 2(j-1)` and controller output at `+36 + 2(j-1)`. Units are 0.01 °C and 0.01 %. | hwmon pattern file (**reported**). In issue #144, curve 2’s 89.45 °C matched the “Start” mark. Its points ran from 20.00 °C at 20.00 % to 100.00 °C at 100.00 %. Point 2 was 25.30 °C at 25.33 % (**seen**). |
| Curve block +0 | Coldplate shows `FFFF` as no assigned source. It keeps all 16 pairs, including zero outputs. | In issue #144 and both hwmon captures, 11 of 12 curves had source `FFFF`. Eight curves began at 0 %. |
| Curve block +2 to +35 | Coldplate treats temperatures as signed and `7FFF` as unavailable. | pyquaero for structure 1013. Negative points and `7FFF` remain **open** for structure 1200. |
| Curve block +4 to +35 | The 192 stored point temperatures ranged from 20 to 100 °C. They rose along each curve. The smallest gap was 0.40 °C. | The hwmon captures include 32.29 and 38.29 °C. Curves 1 and 3 in issue #144 had the smallest gap (**seen**). |
| Curve block +34 and +66 | Point 16 temperature and output. The temperature words begin at `0x63E`, `0x682`, `0x6C6` and `0x70A`. All 12 curves ended at 100 % above Start. | Both hwmon reports ended each curve at 40 °C. In issue #144 the last points were at 28, 100, 28 and 75 °C (**seen**). No write to this point alone has been captured. |

## Writing, and the likely save

| Step | Report | Source |
|---|---|---|
| 1 | feature report `0x0B`, all 2707 bytes | kernel; issue #144's USB capture (**seen**) |
| 2 | report `0x06`: `06 00 02 00 00 00 00` | kernel; issue #144's USB capture (**seen**) |

The manufacturer's software sends step 2 after every change, so it is
most likely the save. Whether the change lasts after a power loss is
**open**.

| In issue #144's USB capture, firmware 2104 | Source |
|---|---|
| The manufacturer's software changed preset 3 six times. Each time it sent step 1, then step 2 about 4.1 s later | **reported** |
| Each new preset value showed in the status report before step 2 | **reported** |
| Between two writes, only the preset value and settings `0x03` to `0x06` changed | **reported** |
| When it started, it read the settings and wrote them back, changing only `0x03` to `0x06` | **reported** |

| How report `0x06` is sent | Source |
|---|---|
| step 2 as a feature report; Coldplate does this | kernel, hwmon |
| step 2 and the clock command as an output report, in a SET_REPORT control transfer (`wValue` `0x0206`) to interface 2; the manufacturer's software does this | issue #144's USB capture (**seen**) |
| `0x06` given only as a 7-byte output report; no feature report `0x06` | report descriptor of firmware 2009 and 2104, issues #13 and #144 (**seen**) |
| other `0x06` commands as an output report, 7 bytes | report descriptor, pyquaero, pyaquaero |
| A write to a hidraw node goes out on the interface's interrupt OUT endpoint if it has one. Only if not does it go as an output report in a SET_REPORT control transfer, as the manufacturer's software sends it. Coldplate's `speed` writes so | Linux (`hidraw.c`, `usbhid`) |

## Report `0x06` commands

| Bytes | Does | Source |
|---|---|---|
| `06 00 (0x63 + n) 00 00 hi lo` | holds fan *n* (1 to 12) at percent × 100 | pyaquaero. In issue #144, on firmware 2104, 50 % on output 4 (DC, controller `FFFF`) read 100.00 % and 12.05 V about 2 s and 10 s later; outputs 1 to 3 stayed at 100.00 %. 50 % on output 3 (PWM, PID controller `0x40`) left it at 100.00 % and 1480 rpm in the same way, and the settings read after matched those before (**seen**) |
| the same with `FF FF` | gives fan *n* back to the aquaero's own control | pyaquaero |
| `06 90 88` + seconds since 2009-01-01 (32 bits) | sets the clock; Coldplate never sends it | pyquaero; issue #144's USB capture, at the capture's time (**seen**) |

## Report `0x07`: software sensors

| Fact | Source |
|---|---|
| `07`, then eight 16-bit values, `7FFF` for none; 17 bytes. Coldplate never sends it ([#192](https://github.com/sknowledge1/Coldplate/issues/192)) | issue #144's USB capture (**seen**) |
| The values are software sensors 1 to 8, in 0.01 °C | issue #144's USB capture: status `0x85` matched (**reported**) |
| The manufacturer's software sends it about once a second, as an output report in a SET_REPORT control transfer (`wValue` `0x0207`) | issue #144's USB capture (**reported**) |
| Status `0x85` showed the values last sent, in all 35 status reports of the idle capture | issue #144's USB capture (**reported**) |

Whether a held speed lasts after a restart or power loss is **open**.

## What Coldplate does

| Command | What it does |
|---|---|
| `coldplatectl aquaero status` | Prints the model, firmware and structure version from [report `0x01`](#status-report-0x01). Lists local temperature inputs 1 to 8 and expansion sensors 9 to 16. Includes software sensors 1 to 8, virtual sensors 1 to 4 and aquabus sensors 1 to 16. Also lists fan amplifier temperatures 1 to 12, flows 1 to 14 in l/h and dL/h, and fans 1 to 12. Each fan has speed, output, voltage, current and power. Skips temperatures and flows of `7FFF` and fans with `FFFF` rpm. Requires structure 1200 and 871 or 903 bytes. Ignores bytes 871 to 902. Only reads |
| `coldplatectl aquaero get` | prints model, firmware, structure version, and each output's mode, mode byte and flags. When the settings report holds structure 1200 at `0x01`, as in the hwmon captures and issue #13, it also prints each output's min and max power (fan block `+0x04` and `+0x06`, 0.01 %) and controller (`+0x10`). Controller `0x5C` to `0x7B` is preset 1 to 32, shown with its value from `0x55C`. A PID, two-point or curve controller is printed with its number and ID, such as "two-point controller 1 (0x0048)". `FFFF` is printed as none, running at 100 % (reported). Any other ID is printed as it is. It lists speed limits and marks a disabled start boost or fuse as off. Otherwise it shows boost power and duration or fuse current. For a [temperature controller](#controllers-and-presets) it prints the source. It also gives a PID target or a curve start temperature unless the word is `7FFF`. The units of the two-point thresholds still need confirmation. A line names outputs that follow the same controller. Every report also gets a line with settings bytes `0x03` to `0x06`, the [time stamp](#settings-report-0x0b). Only reads |
| `coldplatectl aquaero controllers` | Reads [settings](#settings-report-0x0b) with structure 1200. Prints all four curves, eight PID sources and targets, 16 two-point sources and 32 presets. Lists local outputs 1 to 4 and [aquabus slots 5 to 12](#devices-on-aquabus) by controller. Lists unassigned slots and unknown controller IDs separately. Also prints all eight software sensors’ states, fallbacks and timeouts. Unknown sources, unconfirmed state bytes and outputs above 100 % appear in hex. Only reads |
| `coldplatectl aquaero assign-preset`, `assign-shared-preset` and the window’s Outputs | Move one local fan between two presets. Use the shared command if another local fan uses either preset. Check the complete source group before the move and the complete destination group with the fan added. Change only the [controller ID](#controllers-and-presets) at `0x21C`, `0x230`, `0x244` or `0x258`. Keep both preset values and all limits. Both values must be within 0.01 to 100 %. |
| `coldplatectl aquaero preset`, `shared-preset` and the window’s Presets | Change one [preset word](#controllers-and-presets) at `0x55C + 2(n-1)`. Both values must be within 0.01 to 100 % for undo. Whether the device accepts a preset without a new time stamp remains **open**. |
| `coldplatectl aquaero target`, `shared-target` and the window’s PID controllers | Change only the [target word](#controllers-and-presets) of the selected PID controller. Keep its source and tuning. Coldplate requires both the old and new values to be within 1 to 80 °C for undo. |
| The window’s Curves and the point commands | Change one [word](#controllers-and-presets) at a time. Keep point 1 and Start. Coldplate requires Start and all points within 0 to 100 °C. Point temperatures must rise strictly. Outputs must stay level or rise within 0 to 100 %. The selected point must have positive power before and after the change. |
| `coldplatectl aquaero point` and `shared-point` | Change only the controller output at points 2 to 15. It must stay between the two neighbouring outputs, including either limit. |
| `coldplatectl aquaero point-temperature` and `shared-point-temperature` | Change only the temperature at points 2 to 16. Keep both values at least 0.40 °C from each neighbour. At points 2 to 15 both must stay within 20 to 100 °C and strictly on the same side of Start. At point 16 both must stay within 28 to 100 °C and above Start. Its output must already be 100 %. These are Coldplate limits. |
| All controller changes | Require known assignments for all 12 fan slots. Only local DC or PWM fans may follow the controller. A shared change needs an exact match for two to four fans. For a move, count the fans on both presets together. All other changes need one fan. Each fan needs both power limits within 0 to 100 %, with the minimum below the maximum. Coldplate cannot check assignments to pumps or other outputs outside the fan slots. Confirm that only the listed fans use it on both apply and undo. |
| `coldplatectl aquaero dump` | prints reports `0x01` and `0x0B` as hex, each line with its offset, the serial number set to zero. Only reads |
| `coldplatectl aquaero set output1=pwm` | writes report `0x0B` and then `0x06` |
| `coldplatectl aquaero set --no-save output1=pwm` | writes report `0x0B` only, then reads back and checks as `set` does |
| `coldplatectl aquaero speed --unrecorded 1 60` | sends the speed command for outputs 1 to 4; `auto` gives an output back. It says so when the output regulates speed, and what is reported for 0 % on an output in PWM mode. It says the command was sent, not that the output follows it |
| the service | Reads the same slots as `coldplatectl aquaero status` from one aquaero. It chooses the lowest serial number among those with a node on interface 2. It offers the readings as [computer values](../architecture.md#what-the-computer-measures). The listener takes no lock and sends nothing. Outputs and Controllers [share one settings read](../architecture.md#what-the-computer-measures). Read Again refreshes both. It needs hardware 5600 or 6000, running firmware, structure 1200 and a descriptor giving 2707 bytes for report `0x0B`. A failed settings read leaves live readings available |
| the window, Apply Mode | Changes one local fan between DC and PWM. Only output 4 on a 5 and outputs 1 to 4 on a 6 qualify. An unknown mode blocks all edits. A speed controller blocks that output. |
| the service, applying a fan mode, assignment, preset, PID target or curve point | Under an exclusive lock the service checks status and the whole reviewed report before and after backup. PID targets and curve points require a local input from 1 to 8 with a reading. A `7FFF` at either check or in the latest status at send time stops the change. The service keeps the time stamp and all unrelated bytes. It sends `0x0B` once, skips `0x06` and compares all 2707 bytes on read-back. No retries. Persistence and fan response still need a hardware test. |
| the service, with the out-of-tree driver loaded | shows fan amplifier temperatures 1 to 4 twice: in "aquaero, read by Coldplate", and as the driver's "Aquabus sensor 17" to "20" ([status report](#status-report-0x01)) |

| `set` and `speed` refuse when | Why |
|---|---|
| the descriptor does not give report `0x0B` as 2707 bytes and `0x06` as 7 | other firmware, such as the 2247-byte one above |
| the status report does not give structure 1200 and hardware 5600 or 6000 | other layout or model; the speed command is known only from structure 1200 |

| `set` also refuses when | Why |
|---|---|
| a key other than `output1` to `output4`, such as `preset3` or `output1.min` | use `aquaero assign-preset` or `aquaero assign-shared-preset` to move one local fan. For a single fan use `aquaero preset`, `aquaero target`, `aquaero point` or `aquaero point-temperature` through the service. Each of these four also takes `shared-` after `aquaero` for several local fans. Writes of limits, calibration and offsets have no capture |
| a mode byte is not `0x00`, `0x01` or `0x02`, such as `0x03` | unknown meaning |
| PWM is asked for on an output that regulates speed (`0x01`) | the manufacturer's software offers speed and PWM control only as two different choices |
| PWM is asked for on outputs 1 to 3 of an aquaero 5 | it has PWM on output 4 only |
| an output goes from PWM to DC without `--force` | a pump or fan that needs PWM can stop |

It writes `0x02` for PWM and `0x00` for DC, and keeps every other byte.
DC leaves `0x01` as it is. Then it reads the report back and checks the
mode bytes, also when report `0x06` is refused. It says which step
failed, and the offsets of other bytes that read back differently.

| `speed` also refuses when | Why |
|---|---|
| `--unrecorded` is not given, for any value | Coldplate knows the command only from pyaquaero; no recording backs it |
| a value is below 100 % without `--force` | Coldplate cannot tell which output drives a pump; a lower value could slow or stop one |

## Seen with aquacontrol (issue #3)

An aquaero 5 LT on firmware 2104, changed from Linux:

| Seen | Status |
|---|---|
| The PWM/DC switch works | **reported** |
| The manufacturer's software then shows the controllers as "Preset Values" | **reported** |
| The aquaero does not fall back to its earlier settings when aquacontrol quits | **reported** |
| Virtual sensors are lost after standby power is cut | **reported** |

## Compared with the manufacturer's software (issue #144)

| Shown, at another time than the reads | Read |
|---|---|
| Outputs 1 and 2 follow presets at 100 %, output 3 a "set point controller" with target 8.0 °C | controllers `0x5C` and `0x5D`, presets 1 and 2 at 100.00 %, and `0x40` |
| Outputs 1 and 2 are named as pumps and read 0.00 A | 0 mA and 0 W in their fan records |
| The set point controller's data source "Delat T CPU", software sensor 1, read 8.1 °C; output 3 ran at 20 %. The manufacturer's software fed that sensor "Temp CPU Rad" less "T° Ambient", sensor 11, which the QUADRO's sensor 3 feeds | PID controller 1 (settings `0x59C`) read source `0x0010` and target 8.00 °C. Under Linux the source read its fallback, 50.00 °C, and output 3 ran at 100 % |
| Fan 8 ran at 301 rpm | It follows PID controller 2 (`0x41`), source `0x0011`, target 13.00 °C. Under Linux it ran at 100 % |
| Fans 5 to 7 follow a curve controller on software sensor 6, which the manufacturer's software fed from two fan speeds. At 16.6 °C, below the curve's start, its output was 20 % and fans 5 to 7 ran at 36 %, 20 % and 20 % | They follow curve controller 2 (`0x59`), source `0x0015`. Under Linux, with the source at its 50.00 °C fallback, fan 5 first held its 20 % minimum and fans 6 and 7 stopped. Hours later, with no restart and the same fallback, fans 6 and 7 ran at 49.98 %, about the value at 50 °C of the curve read earlier, and fan 5 at 59.98 % |
| Virtual sensor 1 "Delta T CPU" read 18.4 °C, as set up in the settings read earlier: "Temperature difference" of "Temp CPU Rad" and "Delat T CPU", offset -4.40 K, its third source box empty. Its owner set it up wrong and uses it nowhere | settings `0x15B`: sources `0x00` and `0x10`, `FFFF` at +4, mode `0x03`; offset -440 at `0x10B` |

## Devices on aquabus

| Fact | Source |
|---|---|
| A QUADRO's settings byte `0x03` read 28. A software panel named "aquabus", likely the QUADRO's own, showed "QUADRO 1, bus address: 28" chosen and "QUADRO 2, bus address: 29" offered. The aquaero's list of connected aquabus devices showed "QUADRO 1, Bus address: 50..53" | issue #144 (**seen**) |
| Settings store a controller ID at fan block `+0x10` for all 12 slots. In issue #144, slots 5 to 7 held `0059` (curve 2), slot 8 held `0041` (PID 2) and slots 9 to 12 held `FFFF`. An assignment alone cannot identify a connected device | issue #144 (**seen**) |
| That list said what the QUADRO gives the aquaero: temperature sensors 1 to 4 as 9 to 12, flow sensor 1 as flow 3 (`0xFD`), fans 1 to 4 as fans 5 to 8 | issue #144 (**seen**) |
| In one probe, read seconds apart, the aquaero's fans 5 to 8 read the same speed, output and voltage as the QUADRO's fans 1 to 4; current and power were within 3 mA and 0.04 W. Its temperatures 9 and 10 read `7FFF`, as the QUADRO's sensors 1 and 2 did; 11 and 12 were within 0.14 °C of its sensors 3 and 4. Flow 3 read 0, as the QUADRO's flow did ([QUADRO](quadro-protocol.md)) | issue #144 (**seen**) |

## Not known

| What | Status |
|---|---|
| aquaero 4 (`0c70:f0b0`): one interface, 552-byte status report | another device; not built here |
| Which PID targets, curve outputs and point temperatures the firmware accepts. Allowed steps, minimum spacing and effects on other settings. | **open**. The [preset capture in issue #144](https://github.com/sknowledge1/Coldplate/issues/144#issuecomment-7479332010) shows no target or point change. |
| Whether report `0x06` with `02` is a save | **open** |
| Whether the aquaero takes step 2 as a feature report, as Coldplate and the kernel send it | **open** |
| Whether mode byte `0x03` exists, and what it does | **open** in [#55](https://github.com/sknowledge1/Coldplate/issues/55) |
| What the speed command does on an output that regulates speed (`0x01`) | **open** |
| Whether a device's slots follow its aquabus address, and what "50..53" counts | **open** in [#225](https://github.com/sknowledge1/Coldplate/issues/225) |
| Why curve controller 2 first gave 0 % and hours later its curve's value, with its source at 50.00 °C both times and no restart. The clock was set and virtual sensor 1's reading changed in between; the settings were not read again | **open** |
| Why the speed command changed neither output on firmware 2104 ([results](#report-0x06-commands)). [Interface 2](#interfaces) had no interrupt OUT endpoint on that device. | **open** in [#144](https://github.com/sknowledge1/Coldplate/issues/144) |
| When a virtual sensor reads `7FFF` | **open** |
| Whether the offsets from `0xDB` run in status order, as pyquaero's do a byte later. That puts the fan amplifier offsets at `0x133`, where the hwmon pattern file says `0x139` | **open** |
| Whether flow sensor 2 can count pulses from the aquabus's low pin; the manual says so, issue #13 saw nothing | **open** |
| What the aquaero does with the time stamp at settings `0x03` to `0x06`, and why it read 0 in issue #144, at a time the clock had not been set since power-on | **open** |
| Whether settings `0x27` is the display's or the keys' brightness, 0.01 %: 2268 (22.68 %) in issue #13. pyquaero calls it the keys' | **open** |
