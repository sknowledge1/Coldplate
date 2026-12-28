# aquaero USB protocol

aquaero 5 and 6 use `0c70:f001`. Coldplate read two 6 PRO units.
Issue #13 covers firmware 2009 with a poweradjust 3 on aquabus.
[Issue #144](https://github.com/sknowledge1/Coldplate/issues/144) covers 2104 with a QUADRO.
An earlier build sent only the speed command to that unit.

**Seen** covers these reads, the manufacturer’s software and posted
capture bytes. Other projects and reporters’ interpretations are
**reported**. Offsets include ID at zero. Words are big-endian, two bytes.
Numbered records below use n starting at 1.

| Source | Evidence |
|---|---|
| Kernel `aquacomputer_d5next` | Sensors, power, write sequence |
| hwmon (`aquacomputer_d5next-hwmon`, external driver) | PWM/DC, aquaero 5 and 6 captures on 2104 |
| pyquaero (Richard Körber), aerotools-ng | Layouts by structure, older aquaero 5 firmware 1027–1030 respectively |
| pyaquaero (Eli Skeggs) | Direct speed command on 6 XT |
| [aquacontrol](https://github.com/raffaele-90/aquacontrol) `2299824`, issue #3 | PWM/DC on 6 LT and 5 LT, firmware 2104 |

## Interfaces

| HID interface | Evidence |
|---|---|
| 2, “aquaero Device” | Only this interface carries these reports and needs hidraw (pyquaero `usb.py`, pyaquaero). Kernel identification uses HID collections. [Descriptors in #144](https://github.com/sknowledge1/Coldplate/issues/144#issuecomment-7486164520) show only interrupt IN `0x83`. |
| Other two | Keyboard/mouse and system control. `coldplatectl probe` lists all three. |

Since Linux 7.3.5 (`b7743c6dbe3a`) the driver turns down the sensor
interface of some units. `0fa2474dd3d0` takes it back from 7.4-rc5.
See external issues [114](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/114) and [115](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/115). Secure Boot refuses the external
driver until its key is enrolled ([issue 111](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/111)).

| Reports seen in #13 and #144 | ID (bytes including ID) |
|---|---|
| Input | `0x01` (871 on 2009, 903 on 2104), `0x03` (8), `0x0C` (1038) |
| Output | `0x04` (2114), `0x06` (7), `0x07` (17), `0x09` (1038), `0x0A` (28) |
| Feature | `0x08` (2113), `0x0B` (2707) |

With several units, `coldplatectl aquaero` reads (`status`, `get`,
`controllers`, `dump`) require `--serial NUMBER`.

## Status report `0x01`

Unsolicited input. Coldplate requires structure 1200 and exactly 871 or
903 bytes. It ignores bytes 871–902.

With a simulated 2104 unit, Windows 11 padded the 903-byte input to
the size of report `0x0C`. The collector removes only zero padding
after the advertised status length when `0x0C` is 1038 bytes.

| Firmware | Layout and evidence |
|---|---|
| 2007–2099 | 871 bytes per pyquaero, seen #13 |
| ≥2100 | 903 per pyquaero. On 2104 offsets look plausible and tail is zero except 1 at `0x380` (hwmon captures, #144). |
| Structure 1013 | Fan block one byte later, settings 2428 bytes on 1027–1030 (pyquaero, aerotools). Flow calibration `0x1A0`. aerotools also found a 5 descriptor with 2247 bytes after ID for `0x0B`. Status 661 bytes on 1028–1030, later 709 (1036 tested, pyquaero). |
| aquaero 4 | Independent `0c70:f0b0`, see [aquaero 4](#aquaero-4) |

### Identity and time

| Offset | Field and evidence |
|---|---|
| `0x01` | Clock, four bytes, seconds since 2009-01-01 per pyquaero. In #144 at zero uptime it started at 2014-01-05 00:00:06. Hours later without restart it read 2026-12-06 15:26:59 shortly before posting. Likely set by the [clock command](#report-0x06-commands). |
| `0x05/0B` | Structure (1200 on 2007–2104), firmware (2009/2104 seen). Kernel, pyquaero, hwmon. |
| `0x0D/0F` | Bootloader, hardware (hwmon, pyquaero). Hardware 5600 identifies 5, 6000 identifies 6. hwmon #68 pairs them with bootloaders 102/200 respectively. Both Coldplate units read 6000 but #13 had 102 and #144 had 200. |
| `0x11/15` | Four bytes each. Likely uptime and total uptime in seconds per hwmon and pyquaero. First tracked elapsed time in both issues. In #144 it read 2223, 2354 and 14224. Second rose in step and reached 92099221 (≈2.9 years). |
| `0x24` | Possible four-byte clock adjustment. In #144 changed from 0 to 407676589. All three reads satisfied clock = uptime + adjustment + 158112006. |

### Sensors and outputs

Temperatures use signed 0.01 °C. Fan power settings and outputs use 0.01%.
`status` skips temperatures and flows of `7FFF` and fans with `FFFF` rpm.
Flows use dL/h, also shown in l/h.

| First offset | Consecutive words unless stated |
|---|---|
| `0x65` | Inputs 1–8 (kernel, #13 input 1), then expansion 9–16. #144 confirmed 9–12 on [aquabus](#devices-on-aquabus). **Inferred** 13–16 from space before `0x85` and structure 1013 [source order](#controllers-and-presets). |
| `0x85` | Eight software sensors, kernel “Virtual sensor”. Unfed values use fallback at settings `0x177` (kernel, pyquaero, #13). |
| `0x95` | Four calculated virtual sensors (kernel, hwmon PR 56). All missing in #13. In #144 the first changed from −28.81 °C to 0.46 °C, matching input 1 minus input 11. [Later readings](#virtual-sensors-as-pid-sources) matched both coolant temperatures minus ambient. |
| `0x9D` | Sixteen aquabus temperatures. hwmon PR 77 matched D5 NEXT and high flow NEXT USB readings on 6 LT. All missing in #13/#144 even with QUADRO feeding expansion inputs. |
| `0xBD..D3` | Twelve fan amplifier temperatures (pyquaero). Slots 1/2 and 3/4 formed equal pairs in both issues. #13 also had slot 7 at `0xC9`, others missing. |
| `0xBD..C3` | hwmon counts 20 aquabus sensors, so its 17–20 duplicate amplifiers 1–4 in the service. In #144 pairs agreed within 0.1 °C. `aquaero5_sensors.hexpat` labels `temp_fan_amp[4]`, branch `aquaero-fan-vrm-temp` calls them Fan VRM. |
| `0xF9/FB` | First two of 14 flows (pyquaero), kernel `fan5_input/fan6_input` unchanged. Flow 2 reads zero when disabled at `0x20B` (#13/#144). |
| `0xFD` | Flows 3–14 are hwmon aquabus flows 1–12. #144 had zero then eleven missing. #13 poweradjust flow at `0x101` (flow 5). |
| `0x167 + 12(n−1)` | Fans 1–12, rpm, output, voltage (0.01 V), current (mA), electrical power (0.01 W), torque (kernel first four, pyquaero, hwmon). #13 saw 1–4 and poweradjust fan 7 at `0x1AF`. |
| `0x171 + 12(n−1)` | Signed torque 0.01 Ncm. Power / (rpm × 2π / 60) matched within one step throughout #13/#144. |
| `0x1F7 + 8(n−1)` | Six aquabus pump slots, status byte, mode byte, rpm, 0.01 V, mA per [pyquaero](https://github.com/shred/pyquaero/blob/52f7cb0b1b065a573d5da45052306a2e402b1677/pyquaero/struct/struct1200.py#L147-L163). All absent `02 FF FFFF FFFF FFFF` in both issues. [hwmon PR 77](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/77) locates only pump 1 at `0x1F9/1FB/1FD`. |
| `0x23F/241/243` | Three LED channels in [hwmon report order](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/re-docs/aquaero/aquaero5_sensors.hexpat#L21-L23). Its 5 and 6 captures read 10000, 0, then 3421 or 1577. All zero in #13 and #144 even as the triplet at `0x31F` changed in #144. |
| `0x245` | Relay. Zero throughout. Contact state unknown. |
| `0x247/249` | Two power outputs. Both 10000 on the hwmon 5 and 5882 on the 6. Both zero in #13 and #144, even with preset 3 at 3500 in #144. |
| `0x2DF` | 32 [preset values](#controllers-and-presets) matching settings (hwmon, #13) |

Zero current beside a speed can be real or missing.

| Case | Observation |
|---|---|
| #13 | Fan 2 (90 mm DC) and pumps 3–4 (PWM) had zero current, power and torque. Fans 1 and 7 reported all three. |
| #144 | Pump-labelled outputs 1–2 read 0 mA and 0 W. External power can leave only PWM and speed connected. |
| 5 LT, 2104 | Correct speed and voltage with 0 A and 0 W throughout (hwmon #16, unresolved #78) |

## Names

pyquaero reads flash only. Coldplate neither reads nor writes names.

| Transfer | Layout |
|---|---|
| Output `0x09` | `09 01`, four-byte address and length each, 1024 zeros, packet number word, `00 00` |
| Interface 2 input | 1038-byte packets, data at byte 10, packet number word and two trailing bytes. Likely `0x0C` by length. |
| Zero-padded ISO-8859-15 | Structure 1200 uses two 4096-byte blocks at `0x94000/95000`, 24 bytes per name. Structure 1013 uses one at `0x9C000`, 22 per name. |

## Settings report `0x0B`

2707-byte feature without checksum (kernel, hwmon, pyquaero).

| Offset | Field and evidence |
|---|---|
| Length | Both descriptors and reads agree. In #144 reads minutes apart matched exactly. aquacontrol reports success on 2104 reading and writing only the first 1025 bytes, leaving the rest unwritten. |
| `0x01` | Structure 1200 in hwmon captures and #13 |
| `0x03..06` | Timestamp, seconds since 2009-01-01. The Windows software reportedly timestamps writes (#144). In #13 low half changed each save and high half `21B8` gave times shortly before posting. Zero under Linux in #144 before clock set. Purpose and reason for zero open. |
| `0x27` | Brightness perhaps, 2268 (22.68%) in #13. Keys per pyquaero, possibly display. |
| `0xDB/10B` | Eight input offsets (kernel, #13 input 1), four virtual offsets (#144, hwmon 6) in signed 0.01 °C |
| `0x139` | Four amplifier offsets per hwmon pattern. Status order from `0xDB` suggests `0x133` instead. pyquaero starts a byte later. Open. |
| `0x15B + 7(n−1)` | Four virtual sensors. Sources A/B at +0/+2. +4 always `FFFF`, pyquaero places third source a byte later. Mode byte +6, 2 average, 3 difference, 4 absolute per pyquaero. [#144](#virtual-sensors-as-pid-sources) mode 3 gave A−B+offset. hwmon 6 mode 2 gave A+offset with A alone but `7FFF` on sensor 2 with A=`0x11`. Missing conditions unknown. |
| `0x177 + 5(n−1)` | Eight software sensors. State byte, fallback and timeout seconds (pyquaero). #13 saw 50 °C and 300 s. All eight #144 had `01`, 50 °C, 300 s. The Windows software confirmed sensor 1 enabled. |
| `0x19F + 6(n−1)` | Fourteen flows. Pulses/litre, lower and upper limits (pyquaero, #13 calibration 1). aquacontrol little-endian reads at 416/422 agree only below 256. |
| `0x20B` | Flow 2 input byte 0 off (#144, owner never saw it work), 1 fan 1 connector pulses (#13). Manual suggests aquabus low pin too, unconfirmed in #13. |

### Fan blocks

Twelve records at `0x20C + 20(n−1)` (kernel, pyquaero, #13).
Outputs 1–4 are local.

| Offset | Field |
|---|---|
| +0/+2, +4/+6 | Minimum/maximum rpm and power (pyquaero, hwmon, kernel, #13/#144). Output = minimum + controller fraction × range. In #144 20% over 20–100% gave 36%. |
| +8/+10/+12 decimal | Boost power, seconds, pulses/revolution per pyquaero. #144 saw 100% for 2 s. |
| +0x0E | Flags byte 1 hold minimum, 2 fuse, 4 boost (pyquaero, aerotools). #144 matched outputs 1–4 with fuse off. |
| +0x0F | Mode byte at `0x21B/22F/243/257` (539/559/579/599) locally. Aquabus slots 5–12 at `0x26B + 20(n−5)`: #144 read `02` on slots 5–8 and `00` on 9–12. Their meaning there is unverified. |
| +0x10/+0x12 | [Controller ID](#controllers-and-presets), fuse mA (pyquaero, #144 showed 1000 as 1.00 A) |

| Mode | Evidence |
|---|---|
| 0 power (DC), 2 PWM | hwmon and aquacontrol. #144 saw PWM 1–3, DC 4. hwmon supports PWM on output 4 only for model 5, all four for 6. |
| 1 speed | hwmon. The Windows software offered this mode without assignment. pyquaero and aerotools read bit 0 as speed. It offers mutually exclusive choices. Mode 3 remains [unresolved](https://github.com/sknowledge1/Coldplate/issues/68). |
| PWM at 0% | hwmon PR 39 cites manual. Output cuts 12 V, stopping attached fans. Externally powered pumps retain power, PWM level unknown. hwmon 6 fan 2 on preset 2 at zero with minimum zero read all zeros. PWM fans 1/3 read ≈12.1 V. |

## Controllers and presets

hwmon reports controller IDs and layouts. Matching block counts suggest
ID n uses block n. [Issue #144](#compared-with-the-manufacturers-software-issue-144) matched PID 1 and curve 2.

| Controller IDs | Settings base | Fields |
|---|---|---|
| PID `0x40..47` | `0x59C + 16(n−1)` | Source, target, P, I, D, reset time, hysteresis, two unknown bytes. Target at `0x59E + 16(n−1)`, PID 8 at `0x60E..60F`. |
| Two-point `0x48..57` | `0x4FC + 6(n−1)` | Source, on and off temperatures, units unconfirmed |
| Curve `0x58..5B` | `0x61C + 68(n−1)` | Source, Start, then 16 temperatures at +4 and 16 outputs at +36. Add 2(j−1) for point j. |
| Preset `0x5C..7B` | `0x55C + 2(n−1)` | 32 power words (kernel, pyquaero, #13) |
| None `FFFF` | — | Reportedly 100%. hwmon PR 91 writes this for `pwm_enable` 0. Both captures had it on absent fans 5–12 at 100%. #144 output 4 ran at 100% with a warning in the Windows software. |

| Evidence | Observations |
|---|---|
| Source k | Status `0x65 + 2k`. Local, expansion, software and virtual start at `0x00/08/10/18` per pyquaero structure 1013. Captures support `0x00/07`, #144 confirmed `0x10/15` as software 1/6 and ambient path `temperatures\10` as input 11 at `0x79`. |
| hwmon PR 91 | Curve 1 gave `pwm1_enable` 3. Two-point on fan 4 gave 69 (`0x48` minus channel 3). |
| PID | #144 blocks 1 and 3 matched with target `0320`. Fan 3 followed PID 1, none followed PID 3. #13 and both hwmon captures had eight unassigned targets at 35 °C. |
| Curves | In #144 and both hwmon captures 11/12 sources were `FFFF` (unassigned), eight curves began at 0%. Keep all pairs. Signed temperatures and missing `7FFF` follow structure 1013, unconfirmed for 1200. |
| Points | Across 192 points, temperatures ranged from 20 to 100 °C and rose within each curve. Smallest gap 0.40 °C (#144 curves 1/3). hwmon included 32.29 and 38.29 °C. #144 curve 2 Start 89.45 °C, first 20 °C/20%, second 25.30 °C/25.33%, last 100 °C/100%. |
| Point 1 | +4/+36, outputs at `0x640/684/6C8/70C`. 20% on all four in #144. No isolated write captured. |
| Point 16 | +34/+66, temperatures at `0x63E/682/6C6/70A`. All ended above Start at 100%, 40 °C throughout hwmon and 28/100/28/75 °C in #144. No isolated write captured. |

**Presets are shared.** Neither driver write has isolated capture evidence.

| Driver operation | Effect |
|---|---|
| Kernel `pwmN` | Reads preset N. In #13 outputs 3 and 4 shared `0x5E` and `pwm4` tracked preset 4 driving the poweradjust fan. Source `aqc_write` changes the preset for all followers, assigns output N and resets its limits to 0–100%. |
| [External driver](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/aquacomputer_d5next.c#L1711) `pwmN_enable` 1 | Changes only the controller word to preset N. Other assignments by preset ID are inferred. |
| External driver `pwmN_mode` | Sets output N to DC or PWM and clears speed regulation. It reads DC with speed regulation (`0x01`) as 1, which hwmon calls PWM. |

### Virtual sensors as PID sources

In [#144’s front panel tests](https://github.com/sknowledge1/Coldplate/issues/144#issuecomment-8004726800)
on a 6 PRO (2104, structure 1200), each PID change altered only the source word’s low byte.
Targets and fan assignments stayed fixed. Coldplate only read settings and status.

| PID | Offset in `0x0B` | Software sensor | Virtual sensor | Output at the switch |
|---|---|---|---|---|
| 1 | `0x59C` | 1 (`0x0010`) | 1 (`0x0018`) | Fan 3 went from 100% to 20% |
| 2 | `0x5AC` | 2 (`0x0011`) | 2 (`0x0019`) | QUADRO fan on aquabus slot 8 went from 100% to 27.72% |
| 3 | `0x5BC` | 1 (`0x0010`) | 1 (`0x0018`) | None assigned |

| Separate check | Observation |
|---|---|
| Set virtual 2 to input 8 minus expansion input 11 | Only five bytes changed. The block at `0x162..0x168` went from `FF FF FF FF FF FF 02` to `00 07 00 0A FF FF 03`. |
| Simultaneous readings with input 11 at 25.68 °C | Virtual 1 gave 8.55 K from input 1 (34.23 °C). Virtual 2 gave 3.35 K from input 8 (29.03 °C). |
| Limits | Idle and light use only. No Coldplate writes or check after power removal. |

## Writing, and the likely save

Kernel and #144 show feature `0x0B` (2707 bytes) then
`06 00 02 00 00 00 00`. **Save and persistence remain unconfirmed.**
Whether a change made without this step survives a power cut is unknown.

[open-aqua PR 28](https://github.com/lamba92/open-aqua/pull/28) (`d787af86d9`)
reports one hardware test of preset base `0x55C`, IDs from `0x5C` and the
assignment word in the fan block. Outputs showed 79.0% and 100.0% live.
The original report was restored byte for byte. It sent step 2 as a feature
report without an error. Model, firmware and persistence are not given.
Coldplate leaves step 2 out, so this does not prove its own sequence.

| Source | Evidence |
|---|---|
| [#144 capture](https://github.com/sknowledge1/Coldplate/issues/144#issuecomment-7479332010) | The Windows software reportedly read and rewrote settings at startup changing only timestamp. Six preset 3 changes altered only preset and timestamp. Status reflected each before step 2 about 4.1 s later. |
| [Interface 2](#interfaces) | Descriptors list `0x06` only as output. The Windows software used SET_REPORT `wValue 0x0206` for step 2 and clock. Kernel and hwmon send step 2 as feature. open-aqua PR 28 saw no error, effect unknown. Coldplate does not send step 2. |
| Linux hidraw | An output report goes via interrupt OUT if present, otherwise SET_REPORT (`hidraw.c`, `usbhid`). No interrupt OUT in #144. |

## Report `0x06` commands

| Seven bytes | Evidence |
|---|---|
| `06 00 (0x63 + n) 00 00 hi lo` | pyaquaero holds fan 1–12 at percent ×100. `FF FF` releases it. Speed-regulated response and persistence after restart or power loss unknown. Coldplate never sends it. |
| #144 tests, 2104 | Requested 50%. At about 2 and 10 s fan 4 (DC, `FFFF`) still showed 100%, 12.05 V, others 100%. Fan 3 (PWM, PID `0x40`) likewise stayed at 100%, 1480 rpm. Settings unchanged. Cause open. |
| `06 90 88` + four-byte seconds since 2009-01-01 | Clock set per pyquaero, seen matching capture time #144. Coldplate never sends it. |

## Report `0x07`: software sensors

Seen in #144, `07` then eight temperature words (`7FFF` missing).
The Windows software reportedly sends SET_REPORT output `0x0207` about once per second.
Status `0x85` matched the last values throughout 35 idle reports.

In [#192](https://github.com/sknowledge1/Coldplate/issues/192) firmware
2104 kept the last values after a restart into Linux. Once the 300 s
timeout passed, software sensors 1, 2 and 6 went to their 50 °C fallback.
Outputs that read them changed. The aquaero holds a plain number as a
temperature. A setpoint of 16.39 showed as about 16.4 °C.

Coldplate can send this report. In #192 Coldplate 0.8.0 fed software sensor 8
on firmware 2104 from a processor temperature. Status `0x85` followed, and
sensors 1 to 7 stayed at 50 °C. After sending stopped, sensor 8 kept its last
value at 135 s and read 50 °C at 302 s, with a 300 s timeout. The exact moment
was not measured. No controller read sensor 8, and every output kept its
percentage in the readings taken.

On the same 6 PRO, [sensor 6](https://github.com/sknowledge1/Coldplate/issues/192#issuecomment-8073575793)
read 16.39 °C for `(301 + 300) × 120 / 4400` from fans 3 and 8 in rpm.
Curve 2 drove QUADRO (1034) outputs 5–7 over aquabus. Fans 6 and 7 slowed
to 716 and 723 rpm. Both pumps stayed at 100% output. After sending stopped,
sensor 6 returned to 50 °C. All three fans returned to about their earlier speeds
after roughly 65 s by hand count. The owner had set the 60 s timeout in the
Windows software.

During [ten minutes at a 100% CPU load target](https://github.com/sknowledge1/Coldplate/issues/192#issuecomment-8076141040),
sensor 6 rose from 16.56 to 28.69 °C. All three fans sped up and slowed
again during recovery. The owner saw no unexpected fallback.

With Coldplate 0.10.0 the owner [fed three sensors at once](https://github.com/sknowledge1/Coldplate/issues/192#issuecomment-8148825407)
at idle: 1 for PID 1, 2 for PID 2 and 6 for curve 2. Coldplate also changed
sensor 8, which nothing read, from 300 s and 50 °C to 60 s and 25 °C. Both
values read back, the sensor showed 25 °C, and both were still there after a
system restart.

Later the owner [stopped sending sensor 8 alone](https://github.com/sknowledge1/Coldplate/issues/192#issuecomment-8158656891),
so it went out as `7FFF` while 1, 2 and 6 went on. A recording every 2 s shows
it at 47.50 °C for 58 to 62 s, then at its 25 °C fallback. Its timeout was 60 s.
The other three kept changing, and no pump or fan stopped.

| Step | Rule |
|---|---|
| Before sending | A status report at most ten seconds old, with structure 1200 and hardware 5600/6000. The descriptor gives output report `0x07` as 17 bytes. |
| Sources | °C and readings without a temperature unit. No remote source, and no software or virtual sensor of an aquaero or QUADRO, not even through a virtual sensor or an OCTO software sensor. |
| Unit | A new source goes only to the unit that edits follow. A saved one stays with its serial after another unit is chosen. |
| Transfer | A write to the hidraw node of interface 2. That interface has no interrupt OUT endpoint, so the kernel sends SET_REPORT output `0x0207`. |
| Rate | About once per second on one open handle. Paused while Coldplate changes settings on the same unit. |
| Values | Signed hundredths. `7FFF` for each sensor without a source or reading. Nothing is sent when all eight are missing. |
| Check | Status `0x85` has to show a sent value within 5 s. Otherwise the window and the log say so. Sending goes on. |
| Failure | Reopen and retry after 5 s. |
| Stop | Turning off the last source, safe mode, sleep, ending the service or switching off aquaero readings stops the reports. The aquaero then uses its timeout and fallback. |

### Curve 2 after a restart

Two recordings by the same owner, each after a system restart. Fans 6 and 7
have no held minimum, so their output shows the curve's own.

| Curve 2 | Sensor 6 | Fans 6 and 7 |
|---|---|---|
| Start 89.45 °C, point 1 at 20 °C | Fell from 80.21 to 20.10 °C in 78 s | 0%, stopped |
| Same | 19.91 °C and below | 10%, then 20%, turning |
| Start 0.01 °C, points 1 and 2 at 0 and 20 °C, both 20% | 23.13 °C in the first reading | 23.12%, turning |

This fits a curve that waits after a restart until its source reaches Start
or falls to point 1, and then follows its points even below Start. It would
also explain why the same 50 °C fallback gave 49.98% before and 0% after a
likely restart. Start and both points changed together, so this is **not
proven**.

The public [aquaero 5/6 manual §12.1](https://aquacomputer.de/tl_files/aquacomputer/downloads/manuals/aquaero_5_aquaero_6_english.pdf)
agrees in part. The output stays at 0% until the input has exceeded Start for
the first time, and again whenever it has fallen to 0%. It says a first point
above 0% turns the wait off. This unit still waited with point 1 at 20%.

### Fallback on a PID controller

In #144 [nothing was sending](#virtual-sensors-as-pid-sources). Sensors 1 and
2 read their 50 °C fallback, and fans 3 and 8 on PID 1 and 2 ran at 100%,
1472 and 1495 rpm. The targets were 8 and 13 °C. The moment of the change was
not recorded. The same manual (§11.3) uses the fallback both when no data is
available and after the timeout, until data returns. On firmware 2104 a sensor
sent as `7FFF` beside live ones [waited for its own timeout](#report-0x07-software-sensors).

## What Coldplate does

| Read | Scope |
|---|---|
| `status`, service | Model, firmware, structure and [readings](#status-report-0x01) including fan electrical power and aquabus pump speed, voltage and current. The [service](../06_architecture.md#what-the-computer-measures) listens on interface 2 of each identified controller without locking or sending. A chosen [software sensor source](#report-0x07-software-sensors) makes it reserve the interface with a shared lock and send. |
| Aquabus pumps | Skip records with mode `FF` (offline) or eight zero bytes. Skip each missing word (`FFFF`) independently. Zero rpm is valid. Ignore unconfirmed records from `0x227`. |
| Raw outputs | Outputs, `status` and the service show all six unsigned words through `0x24A`, including zero and `FFFF`. Physical order, units and missing codes are unconfirmed. |
| `get` | Model, firmware, structure, modes, raw mode bytes, flags and timestamp. Structure 1200 adds speed and power limits, boost and fuse or off, controller IDs, types, numbers, shared assignments, preset values, sources and available PID targets or curve starts. Unknown IDs stay raw. |
| `controllers` | All [controllers](#controllers-and-presets) on structure 1200, grouped local and [aquabus slots](#devices-on-aquabus), unassigned slots and unknown IDs separately. Includes software states, fallbacks and timeouts. Hex for unknown sources, unconfirmed states and outputs above 100%. |
| Software sensors | `controllers` and **Show → Software sensors** trace [controller sources](#controllers-and-presets) to fan slots 1–12. Both virtual inputs A and B count, even in chains. Only [virtual 1 and 2 as PID sources](#virtual-sensors-as-pid-sources) are confirmed on structure 1200. Unknown sources or assignments and a virtual word at +4 other than `FFFF` mark the list incomplete. It excludes aquabus pumps, alarms, LEDs, relay and power outputs. The same page assigns [sources](#report-0x07-software-sensors) to sensors 1–8 and [changes timeout and fallback](#service-and-window-writes). |
| `dump` | Offset-labelled hex status and [settings](#settings-report-0x0b), serial zeroed |
| Window | Outputs and Controllers share a settings read per serial. Opening either page reads again. Each read checks the same connection and editing role before and after the report. Requires running firmware, hardware 5600/6000, structure 1200 and 2707-byte settings descriptor. Failure leaves readings available. |

### Service and window writes

Writes require status structure 1200, hardware 5600/6000 and
descriptor lengths 2707 for `0x0B` and 7 for `0x06`. The descriptor reader
follows no long item, push or pop. It then gives no length, so Coldplate
refuses to write.

| Operation | Coldplate limits, including undo |
|---|---|
| Fan mode | One local DC/PWM fan, model 5 output 4 or model 6 outputs 1–4. Confirm that it drives only a fan: DC can stop a PWM fan or pump. Write 2 for PWM, 0 for DC. Unknown mode blocks all edits, speed control blocks that output. |
| Another preset | Move one local fan. Change only ID at `0x21C/230/244/258`. Preserve limits and both presets (each 0.01–100%). Check full source group before and destination group including moved fan. Use the shared move if either group has another local fan. |
| Another controller | One local fan between a preset, PID `0x40..47` and curve `0x58..5B`, or between two of them. Change only ID at `0x21C/230/244/258`. Keep both controllers' settings. A new PID needs a confirmed source with a reading and a 1–80 °C target. A new curve needs a confirmed source with a reading and valid points. Refuse two-point controllers, `FFFF` and any aquabus slot that follows either controller. The review lists every local fan on both controllers and asks that the output drives only a fan. |
| Preset power | One preset word, old and new 0.01–100%. Acceptance without timestamp update unknown. |
| PID target | One PID target word, old and new 1–80 °C. Preserve source and tuning. |
| Curve edits | One word. Preserve the temperature of point 1. Point edits preserve Start. Start and all temperatures 0–100 °C, points strictly increasing. Outputs nondecreasing within 0–100%. Selected point positive before and after. |
| Point output, alone or shared | Points 2–15 between neighbours inclusive. Point 1 up to point 2's output, only with Start at or below point 2's temperature. Below Start the controller may hold point 1's output. See [#144](#compared-with-the-manufacturers-software-issue-144). |
| Point temperature, alone or shared | Old and new temperatures ≥0.40 °C from neighbours. Points 2–15 within 20–100 °C strictly on same side of Start. Point 16 within 28–100 °C above Start, already at 100%. |
| Curve start, alone or shared | The word at +2, from point 1's to point 16's temperature before and after. Every Start recorded on hardware lay there: 22.00, 22.60, 43.50 and 89.45 °C in #144, 0.01 °C in #192, and 22 or 30 °C on the eight curves of the two hwmon captures, which have no source. All 16 points stay. What the Windows software allows is unknown. No capture isolates a write of this word. |
| All controller changes | Known assignments for all 12 slots. Local followers are DC/PWM fans, each with 0% ≤ minimum < maximum ≤ 100%. Exactly one fan or exact shared group of 2–4, counting both presets for moves. Confirm exclusive use by listed fans on apply and undo. Other outputs and pumps outside these slots cannot be checked. |
| Software sensor | Fallback word at `0x178 + 5(n−1)`, timeout word at `0x17A + 5(n−1)`, or both, of one sensor 1–8. Old and new 30–3600 s and 0–100 °C. State byte `01` and a stored fallback required. No live reading needed. Confirm every affected output on apply and undo. Its own undo record. No capture isolates a write of these words. |
| Aquabus followers | A preset, PID target, curve point or curve start that slots 5–12 follow can change. The group lists every local fan and slot on that controller. Each slot needs mode byte `00` or `02` and 0% ≤ minimum < maximum ≤ 100%. A second confirmation names each slot. Undo keeps the group. |
| Service transaction | Exclusive lock. Check status and entire reviewed report before and after backup. PID and curve edits require source `0x00..0B` (inputs 1–12) or `0x10..17` (software sensors 1–8). Inputs 13–16 and virtual sensors stay read-only. Missing `7FFF` at either check or latest status before send blocks writing. Preserve timestamp and unrelated bytes. Send `0x0B` once without `0x06`, compare all 2707 bytes, never retry. |
| Undo | It must reproduce the original report exactly. Curve temperature and power share one history. A software sensor's timeout and fallback share another and need protocol 70. A curve's Start has its own and needs protocol 76. |

Firmware limits, steps, spacing, side effects, persistence and fan response
need hardware checks. The preset capture covers no PID or point change.

## Seen with aquacontrol (issue #3)

Reported on 5 LT firmware 2104 after Linux changes.
PWM/DC worked and the Windows software showed preset controllers.
Settings persisted after quitting. Cutting standby power lost virtual sensors.

## Compared with the manufacturer's software (issue #144)

Readings were taken at different times.

| Windows software | Reports under Linux |
|---|---|
| Pump-labelled 1/2 followed 100% presets, 0 A | `0x5C/5D`, both 100%, 0 mA and 0 W |
| Fan 3 at 20%, target 8 °C. Software 1 “Delat T CPU” read 8.1 °C from Temp CPU Rad minus ambient (QUADRO 3 → input 11). | PID 1 at `0x59C`, source `0x10`, target 8 °C. Fallback 50 °C, output 100%. |
| Fan 8 at 301 rpm | PID 2 (`0x41`), source `0x11`, target 13 °C, output 100% |
| Fans 5–7 used software 6 from two fan speeds. At 16.6 °C below Start, curve output 20% gave 36/20/20%. | Curve 2 (`0x59`), source `0x15` at fallback 50 °C. Fan 5 held minimum 20%, 6/7 stopped. Hours later without restart, same fallback, 59.98/49.98/49.98% near expected curve values. [#192](https://github.com/sknowledge1/Coldplate/issues/192) saw 59.98/49.98/49.98% before and 20/0/0% after a likely restart at the same fallback. [Likely cause](#curve-2-after-a-restart). Clock and virtual reading changed, settings never reread. |
| Virtual 1 “Delta T CPU” unused, misconfigured, 18.4 °C. Difference of Temp CPU Rad and Delat T CPU, third source blank, −4.40 K. | `0x15B` sources `0x00/10`, +4 `FFFF`, mode 3, offset −440 at `0x10B` |

## Devices on aquabus

In #144 the aquaero controlled the [QUADRO](quadro-protocol.md).
QUADRO byte `0x03` and likely its own panel showed 28 (29 offered).
The aquaero listed QUADRO 1 at 50..53.
[Address mapping](https://github.com/sknowledge1/Coldplate/issues/68) remains unknown. Assignments alone cannot identify connected devices.

| QUADRO → aquaero | Probe seconds apart |
|---|---|
| Temperatures 1–4 → 9–12 | First two missing on both, others within 0.14 °C |
| Flow 1 → 3 (`0xFD`) | Both zero |
| Fans 1–4 → 5–8 | Same rpm, output and voltage. Current and power within 3 mA and 0.04 W. Slots 5–7 held `0059`, 8 held `0041`, 9–12 held `FFFF`. |
| Fans 1–4 → 5–8, #68 | Same rpm in all 10 concurrent samples over about 10 s, two fans turning. The QUADRO reported address 28. |

## aquaero 4

Everything here is **reported**. No real aquaero 4 was read.
[aerotools](https://github.com/lynix/aerotools/tree/7109ba7a67416bb6f532cc42ccbeea260c622569)
and [aquaero-info](https://github.com/arne-fuchs/Aquaero-Commandline-Tool/tree/8d77b83071420469670fa7851676e7e841d5b19a)
describe the same places, but both follow the manufacturer's old layout.
Their agreement confirms how to read it, not the device.

`0c70:f0b0` has one interface and no USB serial number. Its input is exactly
552 bytes without a report ID, so offsets start at 0. Words are big-endian.
For its 376-byte output see [changing an aquaero 4](#changing-an-aquaero-4).

| Offset | Field |
|---|---|
| `0x000`, `0x02C`, `0x037` | Names of fans 1–4, flow and sensors 1–6, 11 bytes each. The device name at `0x079` has 9. They end at the first zero. `E1` ä, `E2` ß, `E4` µ, `EF` ö, `F5` ü. |
| `0x082` | Active profile, one byte. 0 means Profile 1 and 1 means Profile 2. |
| `0x08D`, `0x08F` | Fan 4’s pulse count and the flow input’s impulses per litre. See [flow settings](#aquaero-4-flow-settings). |
| `0x0BA` | Sensors of fans 1–4, one byte each. The low four bits hold the first sensor, the high four the second. 0–5 are sensors 1–6, 15 is none, 6–14 are **open**. Reported by aquaero-info alone. |
| `0x0BE` | Fixed speeds of fans 1–4 in rpm |
| `0x0C6` | Set power of fans 1–4, one byte each, 255 is 100 %. A setting, not a measured output. Whether it follows automatic control is **open**. |
| `0x0CA` | [Modes](#aquaero-4-fan-modes) of fans 1–4 |
| `0x0D2` | Flow mode. Bit 0 shows l/min, reported by aquaero-info alone. Bit 1 uses fan input 4 as a second flow sensor. |
| `0x0DE`, `0x0EA`, `0x0FC` | Start, full power and target temperature of sensors 1–6 in 0.1 °C. 20000 means no value, reported by aquaero-info alone. |
| `0x0F6` | Hysteresis of sensors 1–6, one byte each in 0.1 K |
| `0x108`, `0x10E` | Controller delay in s and factor of sensors 1–6, one byte each |
| `0x171..174` | Hour, minute, second, weekday from Sunday as 0 |
| `0x177` | Bit 0 reports a transmission error on [aquabus](#aquaero-4-aquabus). Bit 5 reports busy save memory. |
| `0x178` | Connected devices. Bits 0 and 1 for aquastream 1 and 2, bit 3 for tubemeter, bits 4 and 5 for multiswitch 1 and 2. Other bits are **open**. |
| `0x183` | tubemeter level in mm, one byte |
| `0x195`, `0x1AD` | aquastream 1 and 2. Current in mA, voltage in 0.1 V, then four bytes of power in 0.1 W. |
| `0x1BA` | Speeds of fans 1–4 in rpm. No missing code is known, so 0 can also mean an empty output. |
| `0x1C2` | Flow in 0.01. 20000 means missing in aerotools, 0 in aquaero-info. Coldplate hides 20000 and shows 0. The unit with mode bit 0 set is **open**. |
| `0x1CC` | Temperatures 1–6 in 0.1 °C, unsigned. 20000 means not connected. Values below 0 °C are **open**. |
| `0x1F9` | Firmware name, 6 bytes |
| `0x200`, `0x202`, `0x206` | System, firmware and hardware version, each divided by 100 |
| `0x208` | Serial number, two words |

### aquaero 4 flow settings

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

### aquaero 4 alarms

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

### aquaero 4 timer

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

### aquaero 4 heat measurements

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

### aquaero 4 fan modes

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

### aquaero 4 aquabus

Only aquaero-info gives the bits and pump units. The aquaero 4 manual
(June 2009, sections 4.9, 4.12, 6.2 and 15) describes the devices and
shows example readings. It does not confirm the offsets. The frequency
shown on the display is **open**. Bytes `0x12B` and `0x12C` are commands.

The service uses the connected bits even if old readings remain in the
report. A connected pump can read zero. The code for an invalid level is
**open**. Two successive reports with the error bit set bring up one
warning for the whole bus. Coldplate keeps the readings while it shows.
The list and warning travel in an optional field. No bus command is sent.

### aquaero 4 checks

The report has no checksum. Coldplate drops any other length, a clock out of
range and an unprintable firmware name. It accepts a unit after two reports in
a row that agree. Serial number and firmware name must match and the profile be valid.
After that, an unknown profile leaves the readings available. The window
shows the byte plus one and marks neither profile active. An older service
that omits the byte cannot tell the window which profile is active.
Temperatures above 150 °C show no reading. That limit is Coldplate's own.

Still needed is a read-only report beside the display of a real unit, with one
unconnected sensor, flow at rest and running, and a fan in each mode.

### Changing an aquaero 4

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
