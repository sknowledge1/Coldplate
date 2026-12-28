# aquaero USB protocol

aquaero 5 and 6, `0c70:f001`. The aquaero 4 has
[another protocol](aquaero4-protocol.md).

Coldplate read two 6 PRO: #13 (firmware 2009, poweradjust 3 on aquabus) and
[#144](https://github.com/sknowledge1/Coldplate/issues/144) (2104, QUADRO). It
wrote to one real aquaero, a 6 PRO on 2104:
[software sensor values](#tried-on-a-real-aquaero),
[their timeout and fallback](#writing-and-saving) and, in an earlier build, the
[speed command](#report-0x06-commands), without effect. Every other write was
tried on simulated devices only.

## Sources

**Seen**: #13, #144, #192, the Windows software and posted capture bytes.
**Reported**: reporters' interpretations and other projects:

- K: kernel `aquacomputer_d5next`
- H: external driver `aquacomputer_d5next-hwmon`, with captures of a 5 and a 6
  on 2104. H#77 is its issue or pull request 77.
- P: pyquaero (Richard Körber)
- T: aerotools-ng, aquaero 5 firmware 1027–1030
- C: [aquacontrol](https://github.com/raffaele-90/aquacontrol) `2299824`, issue
  #3, 6 LT and 5 LT on 2104
- pyaquaero (Eli Skeggs), 6 XT

Offsets include the report ID at 0. Words are big-endian, two bytes. n starts
at 1.

## Interfaces

Only HID interface 2, “aquaero Device”, carries these reports and needs hidraw
(P `usb.py`, pyaquaero). It has only interrupt IN `0x83`
([#144](https://github.com/sknowledge1/Coldplate/issues/144#issuecomment-7486164520)),
so Linux sends output reports as SET_REPORT (`hidraw.c`, `usbhid`). The other two
are keyboard/mouse and system control. The kernel identifies by HID collections.

Since Linux 7.3.5 (`b7743c6dbe3a`) the driver turns down the sensor interface of
some units. `0fa2474dd3d0` takes it back from 7.4-rc5
([H#114](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/114),
[H#115](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/115)).
Secure Boot refuses the external driver until its key is enrolled
([H#111](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/111)).

Reports in #13/#144, bytes including ID:

- Input: `0x01` (871 on 2009, 903 on 2104), `0x03` (8), `0x0C` (1038)
- Output: `0x04` (2114), `0x06` (7), `0x07` (17), `0x09` (1038), `0x0A` (28)
- Feature: `0x08` (2113), `0x0B` (2707)

## Status report `0x01`

Unsolicited input. Coldplate accepts only structure 1200 with 871 or 903 bytes
and ignores bytes 871–902. Windows 11 padded a simulated 903-byte report to the
size of `0x0C`.

- Firmware 2007–2099: 871 bytes (P, #13).
- ≥2100: 903 (P). On 2104 offsets look plausible, the tail is zero except 1 at
  `0x380` (H captures, #144).
- Structure 1013: 661 bytes on 1028–1030, later 709 (1036 tested, P). Fan block
  one byte later, settings 2428 bytes on 1027–1030 (P/T). Flow calibration
  `0x1A0`. T also found a 5 with 2247 bytes after the ID for `0x0B`.

### Identity and time

| Offset | Field |
|---|---|
| `0x01` | Clock, four bytes, seconds since 2009-01-01 (P). #144 read 2014-01-05 00:00:06 at zero uptime and, hours later without restart, 2026-12-06 15:26:59, shortly before posting. Likely set by the [clock command](#report-0x06-commands). |
| `0x05/0B` | Structure (1200 on 2007–2104), firmware (K/P/H) |
| `0x0D/0F` | Bootloader, hardware (H/P). Hardware 5600 is a 5, 6000 a 6. H#68 pairs them with bootloaders 102/200, but #13 read 6000 with 102, #144 6000 with 200. |
| `0x11/15` | Four bytes each, likely uptime and total uptime in seconds (H/P). In #13/#144 the first tracked elapsed time (2223, 2354, 14224 in #144), the second rose in step to 92099221 (≈2.9 years). |
| `0x24` | Possibly a four-byte clock adjustment. In #144 it went from 0 to 407676589. All three reads satisfied clock = uptime + adjustment + 158112006. |

### Sensors and outputs

Temperatures are signed 0.01 °C, fan powers and outputs 0.01%, flows dL/h.
Coldplate treats `7FFF` as missing for temperatures and flows, `FFFF` for fan
rpm.

| First offset | Consecutive words unless stated |
|---|---|
| `0x65` | Inputs 1–8 (K, #13 input 1), then expansion 9–16. #144 confirmed 9–12 on [aquabus](#devices-on-aquabus). 13–16 **inferred** from the space before `0x85` and structure 1013. |
| `0x85` | Eight software sensors, kernel “Virtual sensor”. Unfed ones read their fallback (K/P/#13). |
| `0x95` | Four virtual sensors (K, H#56). All missing in #13. In #144 the first went from −28.81 to 0.46 °C, matching input 1 minus input 11. Later [1 and 2 matched](#virtual-sensors-as-pid-sources) too. |
| `0x9D` | Sixteen aquabus temperatures. H#77 matched D5 NEXT and high flow NEXT USB readings on 6 LT. All missing in #13/#144, even with a QUADRO feeding the expansion inputs. |
| `0xBD` | Twelve fan amplifier temperatures (P). 1/2 and 3/4 formed equal pairs in #13/#144. #13 also had 7, others missing. H counts 20 aquabus sensors, so its 17–20 are amplifiers 1–4 (within 0.1 °C in #144), “Fan VRM” in its branch `aquaero-fan-vrm-temp`. |
| `0xF9` | Fourteen flows (P). 1 and 2 are kernel `fan5_input/fan6_input`. 2 reads zero when disabled at settings `0x20B` (#13/#144). 3–14 are H aquabus flows 1–12: zero, then eleven missing in #144. #13's poweradjust was flow 5. |
| `0x167 + 12(n−1)` | Fans 1–12: rpm, output, 0.01 V, mA, electrical 0.01 W, signed torque 0.01 Ncm (K first four, P, H). #13 saw 1–4 and poweradjust fan 7. Torque = power / (rpm × 2π / 60) within one step in #13/#144. |
| `0x1F7 + 8(n−1)` | Six aquabus pumps: status byte, mode byte, rpm, 0.01 V, mA ([P](https://github.com/shred/pyquaero/blob/52f7cb0b1b065a573d5da45052306a2e402b1677/pyquaero/struct/struct1200.py#L147-L163)). All absent in #13/#144, `02 FF FFFF FFFF FFFF`. [H#77](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/77) locates only pump 1. Coldplate skips mode `FF` (offline), eight zero bytes and each `FFFF` word. Zero rpm is valid. |
| `0x23F` | Three LED channels in [H order](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/re-docs/aquaero/aquaero5_sensors.hexpat#L21-L23). Its 5 and 6 read 10000, 0, then 3421 or 1577. Zero in #13/#144, even as the triplet at `0x31F` changed in #144. |
| `0x245` | Relay. Zero throughout, contact state unknown. |
| `0x247` | Two power outputs. Both 10000 on H's 5, 5882 on its 6, zero in #13/#144, even with preset 3 at 3500 in #144. |
| `0x2DF` | 32 [preset values](#controllers-and-presets) matching settings (H, #13) |

Records from `0x227` are unconfirmed, as are physical order, units and missing
codes of the six words at `0x23F..24A`.

**Zero current beside a speed can be real or missing.** In #13 a 90 mm DC fan and
PWM pumps 3–4 had zero current, power and torque, fans 1 and 7 all three. In #144
pumps 1–2 at 100% read 0 mA and 0 W, also in the Windows software. External power
can leave only PWM and speed connected. A 5 LT on 2104 showed correct speed and
voltage with 0 A and 0 W throughout (H#16, unresolved H#78).

## Names

P reads flash only. Coldplate neither reads nor writes names.

- Output `0x09`: `09 01`, four-byte address, four-byte length, 1024 zeros, packet
  number word, `00 00`.
- Interface 2 input: 1038-byte packets, data at byte 10, packet number word, two
  trailing bytes. Likely `0x0C` by length.
- Zero-padded ISO-8859-15. Structure 1200: two 4096-byte blocks at
  `0x94000/95000`, 24 bytes per name. Structure 1013: one at `0x9C000`, 22.

## Settings report `0x0B`

2707-byte feature without checksum (K/H/P). In #144 reads minutes apart matched
exactly. C reports success on 2104 reading and writing only the first 1025 bytes.

| Offset | Field |
|---|---|
| `0x01` | Structure, 1200 in H captures and #13 |
| `0x03..06` | Timestamp, seconds since 2009-01-01, reportedly written by the Windows software (#144). In #13 the low half changed each save, high half `21B8` gave times shortly before posting. Zero under Linux in #144 before the clock was set. Purpose and reason for zero **open**. |
| `0x27` | Perhaps brightness, 2268 (22.68%) in #13. Keys per P, possibly display. |
| `0xDB`, `0x10B` | Eight input offsets (K, #13 input 1), four virtual offsets (#144, H 6), signed 0.01 °C |
| `0x139` | Four amplifier offsets by H's pattern. Status order from `0xDB` suggests `0x133`, P starts a byte later. **Open.** |
| `0x15B + 7(n−1)` | Four virtual sensors: sources A/B, +4 always `FFFF` (#144: third source blank in the Windows software), P places the third source a byte later. Mode byte +6: 2 average, 3 difference, 4 absolute (P). Mode 3 gave A−B+offset (#144, −4.40 K stored as −440). On H's 6 mode 2 gave A+offset with A alone, but `7FFF` on sensor 2 with A=`0x11`. Missing conditions unknown. |
| `0x177 + 5(n−1)` | Eight software sensors: state byte, fallback +1, timeout in s +3 (P). #13 saw 50 °C and 300 s, #144 `01`, 50 °C, 300 s on all eight. The Windows software confirmed sensor 1 enabled. |
| `0x19F + 6(n−1)` | Fourteen flows: pulses/litre, lower and upper limits (P, #13 calibration 1). C's little-endian reads at 416/422 agree only below 256. |
| `0x20B` | Flow 2 input byte: 0 off (#144, owner never saw it work), 1 pulses on fan 1's connector (#13). The manual suggests the aquabus low pin too, unconfirmed in #13. |

### Fan blocks

Twelve records at `0x20C + 20(n−1)` (K/P/#13). Outputs 1–4 are local.

| Offset | Field |
|---|---|
| +0/+2, +4/+6 | Minimum/maximum rpm and power (P/H/K/#13/#144). Output = minimum + controller fraction × range: in #144 20% over 20–100% gave 36%. |
| +8/+0x0A/+0x0C | Boost power, seconds, pulses/revolution (P). #144 saw 100% for 2 s. |
| +0x0E | Flags byte: 1 hold minimum, 2 fuse, 4 boost (P/T). #144 matched outputs 1–4 with fuse off. |
| +0x0F | Mode byte. #144 read `02` on aquabus slots 5–8, `00` on 9–12, meaning there unverified. |
| +0x10/+0x12 | [Controller ID](#controllers-and-presets), fuse mA (P, #144 showed 1000 as 1.00 A) |

- Modes 0 (DC) and 2 (PWM): H/C. #144 saw PWM on 1–3, DC on 4. H supports PWM on
  output 4 only for a 5, all four for a 6.
- Mode 1 (speed): H. P/T read bit 0 as speed. The Windows software offers
  mutually exclusive choices, this one seen unassigned. Mode 3 is
  [unresolved](https://github.com/sknowledge1/Coldplate/issues/68).
- **PWM at 0% cuts 12 V and stops attached fans** (H#39, citing the manual).
  Externally powered pumps keep power, PWM level unknown. On H's 6, fan 2 at 0%
  with minimum zero read all zeros, PWM fans 1/3 ≈12.1 V.

## Controllers and presets

IDs and layouts per H. Matching block counts suggest ID n uses block n. #144
matched PID 1 and curve 2.

| Controller IDs | Settings base | Fields |
|---|---|---|
| Two-point `0x48..57` | `0x4FC + 6(n−1)` | Source, on and off temperatures, units unconfirmed |
| Preset `0x5C..7B` | `0x55C + 2(n−1)` | 32 power words (K/P/#13) |
| PID `0x40..47` | `0x59C + 16(n−1)` | Source, target, P, I, D, reset time, hysteresis, two unknown bytes |
| Curve `0x58..5B` | `0x61C + 68(n−1)` | Source, Start, 16 temperatures from +4, 16 outputs from +36 |

- `FFFF` is none, reportedly 100%. H#91 writes it for `pwm_enable` 0. Both H
  captures had it on absent fans 5–12 at 100%. #144 output 4 ran at 100% with a
  warning in the Windows software.
- **Source k** is the status word at `0x65 + 2k`. Local, expansion, software and
  virtual sensors start at `0x00/08/10/18` (P, structure 1013). Captures support
  `0x00/07`. #144 confirmed `0x10/15` as software 1/6, `0x18/19` as virtual 1/2
  and the path `temperatures\10` as input 11.
- H#91: curve 1 gave `pwm1_enable` 3, two-point on fan 4 gave 69 (`0x48` minus
  channel 3).
- PID: #144 blocks 1 and 3 had target `0320` (8 °C). Fan 3 followed PID 1, none PID 3.
  #13 and both H captures had eight unassigned targets at 35 °C.
- Curves: in #144 and both H captures 11 of 12 sources were `FFFF` (unassigned)
  and eight curves began at 0%. Signed temperatures and missing `7FFF` follow
  structure 1013, unconfirmed for 1200.
- Their 192 points ran from 20 to 100 °C, rising within each curve, smallest gap
  0.40 °C (#144 curves 1/3), including 32.29 and 38.29 °C (H). Point 1 was 20% on
  all four in #144. Point 16 was above Start at 100%: 40 °C in H, 28/100/28/75 °C
  in #144.
- #144 curve 2: Start 89.45 °C, points 20 °C/20%, 25.30 °C/25.33%, last
  100 °C/100%.

**Presets are shared.** Neither driver write has isolated capture evidence.

- Kernel `pwmN` reads preset N, not the output's own. In #13 outputs 3 and 4
  shared `0x5E`, and `pwm4` tracked preset 4, which drove the poweradjust fan.
  Writing (`aqc_write`) changes the preset for all followers, assigns output N
  and resets its limits to 0–100%.
- [H](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/aquacomputer_d5next.c#L1711)
  `pwmN_enable` 1 changes only the controller word to preset N. Other
  assignments by preset ID are inferred.
- H `pwmN_mode` sets DC or PWM and clears speed regulation. It reads DC with
  speed regulation (`0x01`) as 1, which it calls PWM.

### Virtual sensors as PID sources

In [#144's front panel tests](https://github.com/sknowledge1/Coldplate/issues/144#issuecomment-8004726800)
(6 PRO, 2104, structure 1200) each change altered only the source word's low
byte:

- PID 1, `0x0010` to `0x0018`: fan 3 went from 100% to 20%.
- PID 2, `0x0011` to `0x0019`: the QUADRO fan on aquabus slot 8 went from 100% to
  27.72%.
- PID 3, `0x0010` to `0x0018`: no fan assigned.

Setting virtual 2 to input 8 minus input 11 changed five bytes, from
`FF FF FF FF FF FF 02` to `00 07 00 0A FF FF 03`. With input 11 at 25.68 °C,
virtual 1 gave 8.55 K from input 1 (34.23 °C), virtual 2 3.35 K from input 8
(29.03 °C). Idle and light use, no Coldplate writes or power removal.

## Writing and saving

K and #144 show feature `0x0B` as step 1, then `06 00 02 00 00 00 00` as step 2,
the likely save. **Coldplate sends step 1 alone.** On one 6 PRO with 2104
([#192](#tried-on-a-real-aquaero)) the timeout and fallback of software sensor 8
read back and survived a system restart, and the timeouts of sensors 1 and 2 went
from 300 to 60 s. **Open:** every other field (simulated only), other firmware, an
aquaero 5, and any field after a loss of power.

- [#144 capture](https://github.com/sknowledge1/Coldplate/issues/144#issuecomment-7479332010):
  the Windows software reportedly rewrote settings at startup, changing only the
  timestamp. Six preset 3 changes altered only preset and timestamp. Status
  showed each before step 2, about 4.1 s later. No capture isolates a PID, curve
  or software sensor write.
- Step 2: descriptors list `0x06` only as output. The Windows software used
  SET_REPORT `wValue 0x0206` for it and the clock, K/H send it as feature.
- [open-aqua PR 28](https://github.com/lamba92/open-aqua/pull/28) (`d787af86d9`)
  reports one hardware test of preset base `0x55C`, IDs from `0x5C` and the
  assignment word. Outputs showed 79.0% and 100.0% live, the original report was
  restored byte for byte. Step 2 as feature gave no error, effect unknown. Model,
  firmware and persistence are not given.
- C (issue #3), 5 LT on 2104: PWM/DC worked, the Windows software showed preset
  controllers, settings persisted after quitting. Cutting standby power lost
  virtual sensors.

## Report `0x06` commands

Coldplate sends neither.

- `06 00 (0x63 + n) 00 00 hi lo`: pyaquaero holds fan 1–12 at percent ×100,
  `FF FF` releases it. Speed-regulated response and persistence after restart or
  power loss unknown. In #144 (2104) a request for 50% had no effect at about 2
  and 10 s: fan 4 (DC, `FFFF`) stayed at 100%, 12.05 V, fan 3 (PWM, PID `0x40`) at
  100%, 1480 rpm. Settings unchanged, cause **open**.
- `06 90 88` + four-byte seconds since 2009-01-01 sets the clock (P), seen
  matching capture time in #144.

## Report `0x07`: software sensors

`07`, then eight signed temperature words in 0.01 °C, `7FFF` missing (#144). The
Windows software reportedly sends it as SET_REPORT output `0x0207` about once per
second. Status `0x85` matched the last values throughout 35 idle reports.

In [#192](https://github.com/sknowledge1/Coldplate/issues/192) firmware 2104 kept
the last values after a restart into Linux. After the 300 s timeout sensors 1, 2
and 6 went to their 50 °C fallback, and outputs that read them changed.

Coldplate sends the same way, except while it changes settings on that unit or
when all eight are missing. It needs a status at most 10 s old, structure 1200,
hardware 5600/6000 and a 17-byte `0x07` in the descriptor. It warns if status
`0x85` shows no sent value within 5 s, but goes on. After a failure it retries
after 5 s.

**Safe mode, sleep, ending the service, turning off the last source or aquaero
readings stops the reports.** The aquaero then uses its timeout and fallback.

### Tried on a real aquaero

All in [#192](https://github.com/sknowledge1/Coldplate/issues/192), by one owner on
a 6 PRO with 2104. A sensor that stops being sent keeps its last value until its
timeout, then reads its fallback.

- Sensor 8, read by nothing, 0.8.0: with a 300 s timeout it held its last value at
  135 s and read 50 °C at 302 s, exact moment not measured. Every output kept its
  percentage in the readings taken.
- [Sensor 6](https://github.com/sknowledge1/Coldplate/issues/192#issuecomment-8073575793),
  0.8.0, `(301 + 300) × 120 / 4400` from fans 3 and 8 in rpm: read 16.39 °C. Curve
  2 drove aquabus slots 5–7, QUADRO (1034) outputs 1–3. Fans 6 and 7 slowed to 716
  and 723 rpm, both pumps stayed at 100%. After sending stopped it returned to
  50 °C, and all three fans were near their earlier speeds after roughly 65 s by
  hand count (60 s timeout, set in the Windows software).
- [Ten minutes at a 100% CPU load target](https://github.com/sknowledge1/Coldplate/issues/192#issuecomment-8076141040):
  sensor 6 rose from 16.56 to 28.69 °C, the three fans sped up and slowed again.
  The owner saw no unexpected fallback.
- [At idle](https://github.com/sknowledge1/Coldplate/issues/192#issuecomment-8148825407),
  0.10.0: sensors 1 for PID 1, 2 for PID 2 and 6 for curve 2 at once. Sensor 8's
  settings went from 300 s and 50 °C to 60 s and 25 °C, and it read 25 °C.
- [Version not stated](https://github.com/sknowledge1/Coldplate/issues/192#issuecomment-8158656891):
  two radiator fans follow the changed timeouts of sensors 1 and 2. **Restore
  Previous** switched sensor 8 between 60 and 90 s. Sent as `7FFF` beside live 1, 2
  and 6, sensor 8 held 47.50 °C for 58 to 62 s (recorded every 2 s), then read its
  25 °C fallback. No pump or fan stopped.

### Curve 2 after a restart

**Fans on a curve can stay stopped after a restart.** Two recordings by the same
owner, each after a system restart. Fans 6 and 7 hold no minimum.

| Curve 2 | Sensor 6 | Fans 6 and 7 |
|---|---|---|
| Start 89.45 °C, point 1 at 20 °C | Fell from 80.21 to 20.10 °C in 78 s | 0%, stopped |
| Same | 19.91 °C and below | 10%, then 20%, turning |
| Start 0.01 °C, points 1 and 2 at 0 and 20 °C, both 20% | 23.13 °C in the first reading | 23.12%, turning |

This fits a curve that waits until its source reaches Start or falls to point 1,
then follows its points even below Start. Start and both points changed together,
so this is **not proven**. It would also explain fans 5–7 at the same 50 °C
fallback: 59.98/49.98/49.98% before a likely restart, 20/0/0% after (#192). In
#144 they went from 20/0/0% to 59.98/49.98/49.98% hours later without restart.

The [aquaero 5/6 manual §12.1](https://aquacomputer.de/tl_files/aquacomputer/downloads/manuals/aquaero_5_aquaero_6_english.pdf)
agrees in part: the output stays at 0% until the input first exceeds Start, and
again whenever it has fallen to 0%. It says a first point above 0% turns the wait
off. This unit still waited with point 1 at 20%.

Below Start the curve may hold point 1's output. The Windows software showed in
#144, for fans 5–7 on software 6, that at 16.6 °C below Start, curve output 20% gave
36/20/20%.

### Fallback on a PID controller

In #144 nothing was sending. Sensors 1 and 2 read their 50 °C fallback, fans 3 and
8 on PID 1 and 2 (targets 8 and 13 °C) ran at 100%, 1472 and 1495 rpm. The moment
of the change was not recorded. The manual (§11.3) uses the fallback when no data
is available and after the timeout, until data returns.

### Service and window writes

Coldplate's own limits, also for undo. Writes need structure 1200, hardware
5600/6000 and descriptor lengths 2707 for `0x0B` and 7 for `0x06`. A descriptor
with a long item, push or pop is refused.

| Change | Limits |
|---|---|
| Fan mode | DC/PWM, output 4 of a 5, 1–4 of a 6. **DC can stop a PWM fan or pump.** An unknown mode blocks all edits, speed control that output. |
| Fan to another controller | Local fan between presets, PIDs and curves. Refuses two-point, `FFFF` and an aquabus slot on either PID or curve. A new PID or curve needs a reading, valid settings and no virtual sensor. |
| Preset power | 0.01–100%. Acceptance without timestamp update unknown. |
| PID target | 1–80 °C |
| Curve output | Above 0%. Points 2–15 between neighbours. Point 1 up to point 2, only with Start at or below point 2's temperature. |
| Curve temperature | ≥0.40 °C from neighbours. Points 2–15 within 20–100 °C, staying on their side of Start. Point 16 within 28–100 °C, above Start, at 100%. Point 1 is fixed. |
| Curve Start | Between points 1 and 16, as every recorded Start: 22.00, 22.60, 43.50 and 89.45 °C (#144), 0.01 °C (#192), 22 or 30 °C (H, no source). What the Windows software allows is unknown. |
| Software sensor | 30–3600 s, 0–100 °C, state `01` and a stored fallback |

- Curves: Start and temperatures within 0–100 °C, points strictly increasing,
  outputs nondecreasing.
- Controller changes need known assignments on all 12 slots, at most four local
  DC/PWM fans on the controller, 0% ≤ minimum < maximum ≤ 100% on each, and mode
  `00` or `02` on aquabus slots.
- PID targets and curve points need a live source `0x00..0B` or `0x10..19`. Inputs
  13–16 and virtual sensors 3 and 4 stay read-only, as does Start on all four.
  A curve on one, and fans without its value, are unrecorded.
- **Other outputs and pumps outside these slots cannot be checked.**
- Coldplate compares the whole report before and after its backup, keeps the
  timestamp and unrelated bytes, sends `0x0B` once, compares all 2707 bytes and
  never retries. Undo must reproduce the original report exactly.

Apart from the [confirmed writes](#writing-and-saving), firmware limits, steps,
spacing, side effects, persistence and fan response need hardware checks.

## Devices on aquabus

In #144 the aquaero controlled the [QUADRO](quadro-protocol.md). QUADRO byte `0x03`
and likely its own panel showed 28 (29 offered), the aquaero listed QUADRO 1 at
50..53. [Address mapping](https://github.com/sknowledge1/Coldplate/issues/68) is
unknown. Assignments alone cannot identify connected devices.

QUADRO → aquaero, probe seconds apart:

- Temperatures 1–4 → 9–12: first two missing on both, others within 0.14 °C.
- Flow 1 → 3: both zero.
- Fans 1–4 → 5–8: same rpm, output and voltage, current and power within 3 mA and
  0.04 W. Slots 5–7 held `0059`, 8 `0041`, 9–12 `FFFF`. In #68 (address 28) the
  same rpm in all 10 concurrent samples over about 10 s, two fans turning.
