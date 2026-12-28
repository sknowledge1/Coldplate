# OCTO USB protocol

USB `0c70:f011`, firmware 1021. Unless qualified, fields were **seen**
on this OCTO or recorded while changing one setting in the Windows software.
Sound and screen captures used a simulated OCTO. For hardware results
see [Measured behaviour](#measured-behaviour) and [TESTED.md](../../TESTED.md).

See the [evidence labels](adding-a-device.md#evidence) for decoded,
assumed, open and reported results.

| Source | Evidence |
|---|---|
| [aqdctl](https://github.com/detrophy/aqdctl) | OCTO 1020 and high flow NEXT |
| [open-aqua](https://github.com/lamba92/open-aqua) | OCTO sources and transfers |
| [aquacontrol](https://github.com/raffaele-90/aquacontrol) | farbwerk 360 captures |
| [aquacomputer_d5next-hwmon](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon) | [OCTO 1019 samples](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/re-docs/PROTOCOLS.md) fit both layouts. Settings CRC matches `0xAB59`. [PR 95](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/95) compares flow on another OCTO |

## Find it here

Offsets include the report ID or selector at byte 0. Numbers are
big-endian, words two bytes, indices start at zero.

| Looking for | Section |
|---|---|
| A reading: temperature, flow, fan speed, power, current | [Status report `0x01`](#status-report-0x01) |
| Where a fan's mode, minimum, maximum, fallback or curve is | [Sensors and fans](#sensors-and-fans) |
| LED strips and effects | [RGBpx](#rgbpx) |
| Alarm switches and limits, the active profile | [Alarms and profile](#alarms-and-profile) |
| How and when settings are saved | [Saving](#saving) and [names and power loss](#names-and-power-loss) |
| The checksum | [Checksum](#checksum) |
| Values the computer sends | [Software sensors](#software-sensors-selector-0x04), [overrides](#overrides-selector-0x0c), [sound](#sound-selector-0x0a), [screen](#screen-selector-0x0b) |
| What a real OCTO does | [Measured behaviour](#measured-behaviour): [power and curves](#power-and-curves), [target temperature](#target-temperature), [followers](#followers), [fallback](#fallback-and-expiry), [override arithmetic](#override-arithmetic), [boost and alarms](#boost-and-alarms), [restart](#restart) |
| What Coldplate keeps or calculates itself | [Settings kept on the computer](#settings-kept-on-the-computer) |
| Firmware 1019 or 1020 differing | [Flow scale](#flow-scale) |

## Interfaces

| Interface | Endpoints | Use |
|---|---|---|
| 0, vendor | Bulk OUT `0x02`, IN `0x81` | Host values and device query. Claim through usbfs while Linux keeps interface 1 |
| 1, HID | Interrupt IN `0x83` | Status. HID control transfers carry settings, names and saves. Linux uses `usbhid` and `aquacomputer_d5next` |

Open-aqua reports hidraw feature requests failing with `EPROTO` after
immediate release of interface 0. The service keeps it claimed.
No such failure here with `coldplatectl info` or `override`.
Each reads a reply or status before release, unless Ctrl-C ends it first.

### Device query `C8 64`

Send those two bytes on bulk OUT. Expect exactly 12 bytes on bulk IN.
Seen before profile switches and reproduced from Coldplate.

| Byte | Reply |
|---|---|
| 0 | `0x64` |
| 1, 3, 5, 7 | Words for serial halves, apparent hardware revision and firmware, as in status |
| 9 | Active profile |
| 10..11 | Zero |

## Checksum

CRC-16/USB uses reflected polynomial `0xA001`, initial value and final
XOR both `0xFFFF`. Exclude byte 0 and the final two bytes. Store the
CRC in those last two bytes, high byte first.

| CRC | Transfers |
|---|---|
| Yes | HID `0x02`, `0x03`, `0x08` and bulk `0x04`, `0x0A`, `0x0C` |
| No | Status, screen `0x0B`, device query and reply |

## Status report `0x01`

Interrupt IN, 327 bytes. Mean interval 1.010 s over 300 reports.
[A Linux report on 1020](https://github.com/sknowledge1/Coldplate/issues/68#issuecomment-7952510434)
confirms the length. The owner also reports correct custom sensors and curves.
Collector 0.5.1 stopped at the firmware check, before reading settings.
Coldplate requires ID `0x01` and at least 327 bytes. The service
requires firmware ≥1000. The serial must match USB. Both serial and
firmware must match the bulk reply. A conflicting running status closes
the connection. A short report or lower firmware suspends writes.
Three consecutive failures release the device.

| Offset | Bytes | Field and evidence |
|---|---|---|
| `0x03` | 4 | Serial, two words printed in decimal as `AAAAA-BBBBB` |
| `0x07` | 2 | Always 1000. Hardware revision **assumed** from position |
| `0x0D` | 2 | Firmware |
| `0x0F` | 2 | Settings CRC, sometimes stale. See [Saving](#saving) |
| `0x14` | 4 | Uptime in 0.1 s. Read 185.9 s three minutes after cold boot |
| `0x18` | 4 | Start count, rose each computer start |
| `0x1C` | 4 | **Assumed** lifetime seconds. About 52.6 million, up 7204 over 9267 s including half an hour unpowered. Rises 1200 at each 1200 s uptime boundary |
| `0x3D + 2n` | 2 | Four probes, 0.01 °C. Signed **assumed** by analogy with software slots. Only nonnegative readings seen |
| `0x45 + 2n` | 2 | Sixteen signed software values as supplied. Both sensor banks use `0x7FFF` for missing |
| `0x65 + n` | 1 | Software unit. Sensor 16 at `0x74` echoed 3, 5 and 8, cleared on expiry. Others **assumed** by stride |
| `0x75` | 2 | Supply, 0.01 V. Matched fans at 12.17 V |
| `0x77`, `0x79` | 2 each | Total fan current (mA) and power (0.01 W). Matched sums in 87% and 86% of reports respectively, otherwise off by 1..4 counts |
| `0x7B` | 2 | Flow, the only remaining word before the fans. Always zero with no meter. On 1020 in 0.01 l/h: [aqdctl's recordings](https://github.com/detrophy/aqdctl/commit/d94cba2c998696ce7662ca813efaf10358689a32) read 19117–19119 for 191 l/h. Other firmware 0.1 l/h, as open-aqua and Linux read it. PR 95 gives no numbers. [What the Windows software shows](#flow-scale) agrees on 1019 and 1021 and disagrees on 1020. We measured no scale with a meter. By aqdctl's reading, Linux (`fan9_input`) shows ten times too much on 1020. Whether the flow alarm limit changed scale too is **open** |
| `0x7D + 13n` | 13 | Eight fans. Words at +0/2/4/6/8/10 give output (0.01%), voltage (0.01 V), current (mA), power (0.01 W), speed (rpm), torque (0.01 N·cm) |
| Fan +12 | 1 | `0x04` boosting, `0x08` powered without speed. Both seen together as `0x0C` |
| `0xE5 + 8n` | 8 | Eight fan controllers. First three words echo [overrides](#overrides-selector-0x0c). Last is controller demand including override, before power limits, 0.01% |
| `0x125`, `0x12D` | 8 each | **Assumed** same layout for strips by position and labels. Only scale 1000 and brightness 10000 (100%) seen. Response under scaling **open** |
| `0x137`, `0x13B` | 2 each | Active alarms and alarms since start, same bits as `0x650`. Flow bit **assumed**. Switching an alarm off clears its history |

Torque in N·m matched `watts / (rpm × 2π / 60)` for 154,285 of
155,904 readings. The Windows software showed 0.330 N·cm for 33.

Fields can disagree within a report. Software sensor 16 received an update
19 ms before one sample. Controller 8 had changed but sensor and fan output
caught up only in the next report.

The [firmware 1021 recordings](../../crates/coldplate-proto/testdata)
are complete status reports with a replacement serial.

| Test input | Observation |
|---|---|
| `status-firmware-1021.hex` | Fans 1–6 around 30%, pump on 7 at 30% and 800 rpm, fan 8 off |
| `status-after-restart.hex` | Start 4192, uptime 299.0 s, CRC `0x32E3`. See [older settings after a restart](#restart) |

## Settings report `0x03`

HID feature, 1631 bytes. Read with GET_REPORT. A whole SET_REPORT
takes effect immediately. Check ID, exact length and CRC for settings and
names. Preserve unknown bytes and bits, reseal and compare read-back.
Coldplate's `diff` and `restore` flag unknown changes, including spare
fan, strip and alarm bits.
Coldplate spaces control transfers by at least 200 ms like the kernel
driver. Between Coldplate programs it holds while each has write access
to the device file. Older versions, and a program without it, keep it
per handle only. A read-back after 150 ms worked once. The minimum is **open**.

The manufacturer specifies **25 W per output and 100 W total**.
Follow [testing on a real device](../../CONTRIBUTING.md#testing-on-a-real-device).
Stop if an alarm changes an output.

### Saving

Send the 11-byte HID output report `02 00 00 00 02 00 00 00 00 34 C6`.
The Windows software sent this on close and 3.73–3.99 s after the last
settings write (582 saves). No other output report was seen.
The service waits 3.8 s, saving sooner on sleep, stop or a names write.
Both kernel driver variants use a feature report immediately after each
write, including PWM changes (`aqc_send_ctrl_data`, **reported**).

**Status `0x0F` cannot prove a save or identify the live settings.**

| Observation | Result |
|---|---|
| 578 of 583 writes | New CRC appeared 0.02–1.04 s after save. Exceptions involved no save, unchanged settings, another write or a save within 2 s |
| Four Linux reads within 0.1 s of status | CRCs differed. Twice after first writes on 2026-11-14, status held `0x19CF`, settings `0x32E3` |
| Unsaved series, 2026-12-03 | Each write exposed the preceding settings CRC. Saving exposed the current CRC. Whether a write also persists its predecessor needs a power cut |
| Firmware 1019 | Sample reads `0x0000`. Post-save values on 1019 and 1020 **open** |

### Sensors and fans

Ranges include Coldplate window limits where narrower than the wire
format. They do not establish firmware limits.

| Offset | Field |
|---|---|
| `0x01` | Word `0x0002`, structure version **assumed** from constancy |
| `0x03` | Byte `0x28`, unknown. [QUADRO](quadro-protocol.md) stores its aquabus address here |
| `0x06`, `0x08` | Words for pulses/litre (10..1000) and signed correction (0.01%) |
| `0x0A + 2n` | Four signed probe offsets, 0.01 °C, ±15 °C. First two seen, others **assumed** by stride. Firmware interpretation below zero unconfirmed. Pulse and offset bounds from Linux |
| `0x12 + 9n` | Eight setups. Byte +0 holds minimum (`0x01`) and enables boost (`0x02`). Words +1/3/5 give minimum, maximum and fallback in 0.01%. Minimum ≤ maximum. Word +7 sets manual chart top, 100..20000 rpm |
| `0x5B + 85n` | Eight controller bases. Mode precedes each base by one byte |

Setup seen on fans 1 and 8, others inferred by stride. Controller writes
confirmed on 1 and 8, mode on 7, two points on 3. Channels 2, 4, 5 and 6
**decoded** as mode 5, matching their displayed leader.

| Relative offset | Controller field (words except mode) |
|---|---|
| −1 | 0 preset, 1 target, 2 curve, 3..10 follow fans 1..8. Seen 0,1,2,3,5,9. Other codes inferred in sequence |
| +0 | Preset. All fan power fields span 0..100% in 0.01% |
| +2 | Source 0..3 probes, 4 flow, 5..20 software sensors, `0xFFFF` none. Writes from the Windows software seen for 0,1,3,5,6. Other sensor positions inferred, software sensor 16 tested from Coldplate |
| +4 | Signed target, 0.01 °C, −40..120 °C |
| +6/8/10 | P, I, D, integers 0..30000 |
| +12/14 | D reset in 0.1 s (0.1..60 s), hysteresis in 0.01 K (0..10 K, steps 0.1 K) |
| +16 | Always `0x0001`, unknown |
| +18, +20 + 2i | Startup and 16 curve temperatures, signed 0.01 °C, −20..110 °C |
| +52 + 2i | Sixteen curve powers |

Controller speed presets in the Windows software write only these five values.

| Preset | P | I | D | Reset (s) | Hysteresis (K) |
|---|---|---|---|---|---|
| +2 | 4000 | 3500 | 1000 | 0.5 | 0.10 |
| +1 | 2500 | 2000 | 500 | 1 | 0.10 |
| Normal | 1400 | 1200 | 0 | 4 | 0.20 |
| −1 | 1000 | 800 | 0 | 8 | 0.30 |
| −2 | 500 | 300 | 0 | 10 | 0.30 |

### RGBpx

| Offset | Field |
|---|---|
| `0x304` | Brightness byte. Multiply 0..100% by 2.55 in binary floating point, round nearest, ties even. 1/30/50/90% gave 3/76/127/229. Only 76.5 was an exact tie |
| `0x305` | Flags, `0x0002` disables both strips. Word width **assumed**. Only `0x306` changed, high byte zero in all 697 reports |
| `0x307 + 70n` | Twelve records. First six on strip 1, rest on strip 2 |

| Record offset | Field |
|---|---|
| +0/1/2/3 | Bytes for strip (0/1, never changed), first LED (0..89), count (1..90 within strip), effect (0 empty). Runs may overlap. All occupied records initially held 15 LEDs, factory state unknown |
| +4 | Flag word. `0x4000` follows source for speed unless specified below, `0x8000` for brightness. Which controls single colour and flame brightness remains **open** |
| +6 | Source word as for fans, plus speed and power of fan j (1..8) at `19 + 2j` and `20 + 2j`, sound `0x25`. Seen probes 1–2, flow, software 1–3, speed 1, power 1/8 and sound. Rest inferred. aqdctl reports unexplained `0x2B` for sound bars on 1020 |
| +8/9 | Rise/fall attenuation bytes 1..100, normally 10/15, sound bars 1/1 |
| +10, +16 | Speed and brightness curves. Each starts with two signed source words in whole units, ±10000 (25.5 became 26, brightness rounding and range inferred). Two bytes follow for endpoint outputs. Speed 0..100%, dragging below zero wrote 1, zero only in defaults. Brightness 0..255, Coldplate truncates percent × 2.55 here |
| +22 + 2i | Twelve signed parameter words in Coldplate. Highest observed change at i=8 (slider rotation). Last three **assumed** from remaining space |
| +46 + 4c | Six HSV colours. Hue word, saturation and value bytes. For RGB bytes, V=max, S=floor(255 × (max−min)/max), zero for black |

The Windows software writes hue as `floor(degrees × 1535 / 360)` before RGB rounding.
Seen 0..1534. Acceptance of 1535 is **assumed** from six 256-step sectors.
Cyan gave 767. Yellow defaults included 256, typing `FFFF00` gave 255.
With full red, 0.7% blue gave 1533 but `FF0002` gave 1532.
At 0.1% blue (359.94°) it wrote 1534.

Changing effect replaces the record except placement. See
[record defaults](../../crates/coldplate-proto/src/octo/rgbpx.rs)
for full bytes. Parameters follow wire order from index 0. Parentheses
give defaults. Effect codes and flag masks below are hexadecimal. Colour 0 is the
background where marked BG.

| Code and effect | Parameters | Flags and colours |
|---|---|---|
| 01 Single colour | None | Colour 0 |
| 02 Breathing | Speed, intensity, high and low delays 1..100 (60,80,5,20) | |
| 03 Rotating rainbow | Speed, range 0..100 (50,100) | 02 reverse |
| 04 Blinking | Speed 1..100 (40), colour count (1) | 02/04 fade in/out, 08 random, 10 slide, BG |
| 05 Colour change | Speed 1..100 (40), count (2) | 04 fade, 08 random, 10 slide |
| 07 Sequence | Speed 1..100, smoothing 0..100, count, after/before delays 1..100 (25,30,2,10,5) | 02 reverse, 04 fade, 08 random, BG |
| 08 Scanner, 09 Laser | Speed and smoothing 0..100, width 1..100 (25,40,20), timing below | 02 reverse, 08 random, 20 colour mode 2, 40 change colour, 80 circular, BG, fixed colours 1/2 |
| 0A Wave | Scanner first three, count (1), timing below | 02 reverse, 08 random, 80 circular, BG |
| 0B Colour sequence | Speed 1..100, smoothing 0..100, constant 1, count, change speed 1..100 (30,40,1,2,80) | 02 reverse, 08 random |
| 0C Colour shift | Speed and range 0..100, area 1..100 (30,50,25) | 02 reverse |
| 0D Bar graph | Low, high, rotation, limit count, limits (0,100,0,1,50,…). Rotation 0..100 inferred from gradient | 01 fade parts, 02 bar and 04 parts inferred from sound bars, 20 peak, 80 blink, 4000 source rotation. BG, peak 1 inferred, parts from 2 |
| 0E Flame | Intensity 1..100 (50) | BG |
| 0F Rain, 10 Snowfall, 11 Stardust | Speed, count, size, smoothing 1..100 except count 1..4. Timing below | 02 reverse, 08 random, 10 snow |
| 12 Colour switch | Limit count 1..5, low, limits 2..6, high at 7 (1,0,25,…,100) | 01 fade, 02 blink, 4000 source brightness. Parts from 0 |
| 13 Swiping rainbow | Point speed, smoothing, size, change speed, range 1..100 (35,10,5,90,25) | 01 reverse |
| 14 Sound flash | [Sound stream](#sound-selector-0x0a) for effects 14..17 | BG, effects 1..4 |
| 15 Sound bars | Bar layout inferred, ends fixed in captures (0,100,0,1,25,…) | 02 bar, 04 parts, BG, parts from 2 |
| 16 Sound slider | Four directions (0 outward, 1/2 inward A/B, 3/4 from left/right, 5 all), four speeds 1..10 (5), rotation 0..100 (10) | As flash, colour 5 unused by controls |
| 17 Sound shift | Rotation 0..100, two lengths 1..10, idle/activity speeds 0..100 (10,2,2,10,50) | 01 reverse, 02/04 random per effect, BG, effects 1/2 |
| 18 AMBIENTpx | [Screen stream](#screen-selector-0x0b) | BG |
| 21 Colour gradient | Fixed ends, rotation 0..100, count, limits (0,1000,0,3,250,500,750) | 08 reverse, 10 reverse rotation |
| 06, 19..20 | Unknown, preserved. aqdctl reports unchanged read-back with dark LEDs | |

| Record changes | Evidence |
|---|---|
| Source | Both input ranges become 20..70 for temperature, 0..300 flow, 0..100 percentage, 0..2500 rpm, 0..1000 unfed. Removal uses that last range, preserves outputs, clears both follow bits and sets `0xFFFF` |
| Add/remove | Rotating rainbow on LEDs 1..15 in first free strip record (only one free when measured). Removal keeps strip, first 0, count 1, effect 0, no source, attenuation 10/15, curves 0..100. Dragging in the Windows software moved the first LED. Exact end behaviour **open** |
| Timing | **Reported** on farbwerk 360 by aquacontrol and described by aqdctl. Scanner/laser 3/4/5 start delay, shortest/longest interval. Rain/snowfall/stardust 4/5/6 duration, shortest/longest interval. Wave 5/7 start delay/longest interval (aquacontrol only, shortest also wrote 5, 4/6 unchanged). Range 0..100, units unknown. No local changes seen, zero in 40 aqdctl dumps |
| Lists | Append red. Six colours maximum, including background by inference from colour change. Coldplate allows three limits for bars and gradient. For bars and switch it halves the first interval, rounds down and inserts red above, keeping unused colours. Recordings started red, so copying is possible |
| Gradient | **Reported** by aqdctl from dumps and high flow NEXT captures. Colours 0/1 always `000000`/`050505`, parts from 2, one more than limits. Fill unused slots with the last limit or colour. Insert halfway, round up (775→388→194), copy first part colour. Remove first limit. OCTO removal unverified |

### Alarms and profile

| Offset | Field |
|---|---|
| `0x64F` | Signal byte. 0 speed signal interrupted on alarm, 1 power switch pulse for 1 s, 2 on during alarm, 3 off during alarm |
| `0x650` | Enable word. Bits 0..7 fan speed, 8..11 probes, 12 flow. Bits 10/11 inferred to avoid alarms on unplugged probes |
| `0x652 + 2n` | Four signed upper limits in 0.01 °C (−20..100 °C). Probe 2 at 62.5 °C wrote `0x186A`. Negative writes seen, interpretation **open**. Unsigned −1 °C would mean 654.36 °C |
| `0x65A` | Lower flow limit word, 0.1 l/h (0..300 l/h) |
| `0x65C` | Profile byte, 1..3 seen, 4 inferred from profile count |
| `0x65D` | CRC |

Coldplate converts °F to the nearest 0.01 °C (100→37.78, 121→49.44).
Differences stay in K. Flow rounds to 0.1 l/h. Input precision is
three decimals for l/min, two for US gal/h and four for US gal/min.
1 l/min gives 60.0 l/h. In gal/h, 10 gives 37.9 l/h, 79.25 gives
300.0 and 79.26 is refused.

## Names report `0x08`

HID feature, 1013 bytes, written whole. From `0x003`, 42 zero-padded
24-byte slots, then CRC at `0x3F3`. Coldplate writes up to 23 printable
ASCII characters. The hardware limit for controller names is **open**.

| Slots | Names |
|---|---|
| 0..7, 8..19 | Fans, LED controllers |
| 20..23, 24 | Probes, flow |
| 25 | Unknown, emptied by the Windows software |
| 26..41 | Software sensors |

### Names and power loss

The Windows software waits for another settings change or close to save names.
A cut before that save left settings intact but lost even earlier saved
names. Fans 5–8 regained trailing spaces, probe 1 became `Sensor 1`
and slot 25 held one space. Factory origin and invalidation of the stored
copy on write are **assumed**. The Windows software showed those names without
restoring any and stripped trailing spaces everywhere on its next edit.
An immediate save preserved names byte for byte through a second cut.
Coldplate saves at the next control interval, including pending settings.
No known status field confirms names.

## Bulk packets

Send on interface 0, endpoint `0x02`. Offsets below are decimal.

### Software sensors selector `0x04`

51 bytes while any source is assigned. The Windows software sent packets
every 1.00–1.02 s, with extremes of 0.91–1.36 s. For n=0..15 send a signed word at
`1 + 2n` and unit byte at `33 + n`. CRC at 49. Missing means
`0x7FFF`, unit 0 in Coldplate. See [expiry](#fallback-and-expiry).

| Unit | Quantum | Windows software with input 12.34 unless stated |
|---|---|---|
| 0 | Whole number | 12. Also calendar and clock fields including weekday 6, day 332 and year 2026 |
| 1, 2 | 0.1, 0.01 unitless | 123, 1234. Unit 2 sent 10 as 1000 and 2.5 as 250 |
| 3 | 0.01 °C | 1234, or −1092 from °F |
| 4 | rpm | 12 |
| 5 | 0.01% | 1234. CPU load 13.85% gave 1385 |
| 6 | 0.1 l/h | 123, or 7404 from l/min, 467 from US gal/h, 28027 from US gal/min |
| 7 | W | 12 |
| 8 | 0.1 µS/cm | 123 |

| Conversion | Rule |
|---|---|
| Windows software | Multiply by scale, then add offset. 25 °C × 0.5 + 3 gave 1550. Conversion order for other units **open**, only unity scale and zero offset tested there |
| Quantisation | Truncate towards zero (25 °C with offset −50.006 gave −2500). Saturate at ±32766 (`0x8002`..`0x7FFE`). Unix time 1795881469 gave `0x7FFE` |
| Source choices | The Windows software offered encoded units except 1/2, absent from virtual sensors and inputs. No K, voltages, clocks or memory sizes. Removal sent missing immediately. Packets stopped after the last removal |
| Coldplate | Apply finite scale and offset before conversion. Convert K and °F to °C. Send 3..7 or whole numbers with 0 for other units. NaN gives missing. For slots selected by fan controllers, even inactive ones, send missing unless temperature or percentage |

### Overrides selector `0x0C`

63 bytes. Three banks of ten words, CRC at 61. Offsets are signed
by assumption from permitted negative inputs. No negative capture.

| Byte for channel n | Field | Neutral |
|---|---|---|
| `1 + 2n` | Input offset, 0.01 K, ±100 K | 0 |
| `21 + 2n` | Output offset, 0.01%, ±100% | 0 |
| `41 + 2n` | Scale × 1000, factor 0..10 | 1000 |

| Channel | Evidence |
|---|---|
| 0..7 | Fans 1..8. Fan 8 at 1 K, 1%, ×2 gave 100/100/2000 in eighth words. Other positions inferred |
| 8..9 | Strip brightness, zero offsets. Strip 1 at ×1.2345 gave 1235. Strip 2 inferred |

The Windows software sends at startup and on change without a settings write.
With five overrides, aqdctl dump 22 showed only an unrelated mode
change across settings and names. Neither report was checked locally
under override. The service skips overrides below firmware 1017.
Otherwise it checks status each second and resends on mismatch.

### Sound selector `0x0A`

51 bytes. Controller n=0..11 gets four bytes at `1 + 4n` (seen on
0..4 and 6). CRC at 49 covers bytes 1..48. Selecting a source started
streaming without a settings write. Unused slots started zero.

| Effect | Bytes 0..3 within slot |
|---|---|
| Bars | Level, then zeros |
| Flash, slider | Four triggers in input order |
| Shift | Trigger, level for each of two inputs. Coldplate reuses Flash inputs 1 and 3 |

| Simulated OCTO, stereo tones | Packets from the Windows software |
|---|---|
| Peak volume | Fit `floor(255 × (1 + peak_dBFS / 45))`, clamped 0..255, silence zero. −5.20/−6.45/−11.22/−12.47 dBFS gave 225/218/191/184. Any span 44.8–45.4 dB also fits |
| Both channels | Peak of their mean. One-sided tone gave 191 combined, 225 on active side |
| Low and mid bands | About 214 in band, 236 louder, zero outside. Rise about four packets, fall two or three. Scale **open** |
| Triggers | Volume varied with gain. Band edges briefly gave 255. Reversing four inputs reversed bytes across 889 packets. Shift matched Flash on low and mid. Switching to Shift left hidden inputs active |
| Pace | Median 32.1 ms while active. Both runs sent 49 more zero packets 32 ms apart, then one every 620 ms |

Coldplate uses only active inputs and treats audio older than 250 ms
as silence. Its [trigger model](../../crates/coldplate-engine/src/session/sound.rs)
approximates gain and pulses for 160 ms on filter changes ≥20 counts.
The formula in the Windows software is **open**. On stopping, Coldplate sends zeros
if the last packet was nonzero. A Linux guest reproduced tone and stereo
routing captures.

### Screen selector `0x0B`

364 bytes per AMBIENTpx controller about every 32 ms in record order.
No checksum or reply observed.

| Bytes | Windows software with simulated OCTO |
|---|---|
| 0..3 | `0B`, record index 0..11 (seen 0,1,6), LED count 1..90 (seen 15,24), zero |
| `4 + 4n` | 90 slots of zero, green, red, blue. Start at controller's first LED. Unused slots and first packet's slots zero |
| Settled white | `00 D8 FE A0` at 100%, `00 36 3A 2E` at 50% panel brightness. Strip brightness made no difference |
| Sampling | Top/bottom left to right, sides top down, reversible. At 1920 × 1080 the grid was 240 × 135. Depth 15% took 20 rows or 36 columns. Black cells did not lower the mean |
| Stop | Closing the window left streaming active. Changing effect stopped that controller without a final packet |

Exact colour curves, averaging, bar detection and smoothing remain
**open**. [Coldplate's fit](../../crates/coldplate-engine/src/session/screen.rs)
matched 18 greys in a Linux guest. Selecting an effect by profile, restore
or import cannot start capture. Sharing requires explicit local action.
A rejected packet stopped sharing and left the device open. Physical LEDs,
real portals and Flatpak capture remain untested.

## Measured behaviour

Firmware 1021, changing one setting at a time with a controllable
software temperature. The [demo model](../../crates/coldplate-ui/src/firmware.rs)
implements these rules with the exceptions below.

### Power and curves

A preset bypasses minimum, maximum and hold. Presets of 1% and 100%
gave exactly those powers with limits of 20% and 60%.

Curve and target controllers map positive demand C to output as follows,
all in percent. At zero demand, hold gives minimum, otherwise zero.

```
output = minimum + C × (maximum − minimum) / 100
```

With limits 3..100%, 30.19% gave 32.28%. Curves interpolate linearly,
hold endpoint powers beyond the points and ignore hysteresis.
Zero stops a running curve. Restart requires reaching startup temperature
and positive demand. Once running it follows the curve even below startup.
A wholly positive curve keeps running.

| Previous second | Curve at 22 °C, startup 25 °C |
|---|---|
| Stopped at 15 °C, then 45% fallback | Returning source gave 6.67% demand, 22.66% output with limits 20..60% |
| Same with zero fallback | Stayed stopped |
| Preset 30% or 0% | Ran after 30%, stayed stopped after 0% |

A settings write alone leaves running state intact. Held minimum does
not count as demand. The demo assumes the same transition after target
mode. That case and initial state at power-on remain **open**.
The demo starts running. Restart, import and fan warnings conservatively
assume stopped.

### Target temperature

Every 25 ms, use error e = source minus target in 0.01 K. Memory m
and hysteresis use the same unit. In this integer model A accumulates
the integral and C counts hundredths of a percent.

```
A = clamp(wrap32(A + I × e), 0, 10000 × 131072)
N = max(1, reset in tenths of a second)
every N loops: m = e − m
if abs(e) >= hysteresis:
    pd = wrap32(16 × P × e + D × m)
    C  = clamp(floor(pd / 4096) + floor(A / 131072), 0, 10000)
otherwise keep C
```

| Term | Evidence |
|---|---|
| P | P × e / 256. P=1000 gave 3.9% per K |
| I | I × e / 131072 counts per loop, or I × (error in K) / 3276.8 percentage points/s. I=1000 gave 0.3 per K per second. Reset time has no effect |
| D | Add before flooring. Rounding P and D separately or to nearest failed |
| Dead band | Inside the band, hold the last result calculated outside it, even between reports. Equality is outside. Memory still steps on real error inside |
| Inactive target or missing source | Memory, integral and loop counter freeze and resume. Seen with preset, no source and expired sensor |

The memory steps every quarter reset time, every 25 ms for 0 or 0.1 s.
Two consecutive memories sum to the current error. At constant error
the D term averages `D × e / 8192`, equivalent to extra P of D/32.
For a ramp of r counts per step the centre is `e/2 + r/4`, adding
`D × r / 16384` counts from slope.

The swing alternates without decay. Each error change shifts its amplitude
by half the change, with sign depending on step parity. Noise can grow
the swing. Target changes act like sensor changes. P does not scale
memory. It steps even with D=0 and survives settings writes.

| Test | Result |
|---|---|
| Reset 4 s, P=0, D=1000, error 1 K | Alternating 0.64% and zero each second, inferred memory about 2.65 and −1.65 K |
| Reset 1 s | Four steps/s can look constant at one sample/s |
| Five runs with random values and timing, target changes, hysteresis, preset and source losses | Model matched about 99% of reports. Exceptions fell within milliseconds of steps |

**Overflow can stop a fan.** Signed 32-bit arithmetic wraps before
clamping. The positive P term alone overflows when P × e exceeds
134217727, roughly 1342177/P K. For P=30000/15000/4000 the thresholds
are about 44.7/89.5/335 K. Coldplate warns above 3650 but permits the
write given the possible span from −40 to 327.67 °C.

| Target 0 °C | Demand |
|---|---|
| P=30000, errors 44.70, 44.75, 90 K | 100%, 0%, 61.11%. At 90 K subtract 2³² before division |
| Same, 120/200/300 K | 100% by wraparound |
| Same, −44.75/−90 K | 100%/0% |
| I=30000, 270 K | Held 100% |
| Same, 279/280/290 K | Adding to A passed 2³¹−1. Successive loops cycled from 0% through 63.85/64.08/66.37% respectively to 100%, then 0% |

Overflow with large D terms remains **open**.

### Signed temperatures

The Windows software encoded −0.1 and −1 °C as `0xFFF6` and `0xFF9C`.
Firmware read target, startup and curve points signed.

| Setting | Source (°C) | Demand |
|---|---|---|
| −5..5 °C, 40..80% | −40, −30, −8 | 40% |
| Same | −4.99, −2, 0, 3, 4.99 | 40.04, 52, 60, 72, 79.96% |
| −5..5 °C, 0..80%, startup −2 °C | −8, −4, −3, −2.01 then −2.00 | Stopped until −2.00, then 24% |
| Same, startup 2 °C | 1.99 then 2.00 | Started at 2.00 |
| Same, startup −20 °C | −4.99 | Started at 0.08% |
| Target −5 °C, P=2560 | −8, −5.5, −5 | Zero |
| Same | −4.99, −4, −2, 0, 3 | 0.10, 10, 30, 50, 80% |
| Target 5 °C | −2 | Zero |
| I=4000 | Errors ±2 K | Rose or fell 2.44 percentage points/s, down to zero |

### Followers

A follower takes its leader's demand and output. Its own limits, hold and
override are ignored. Its own boost still applies. Chains worked.
Self-follow retained the last output. The demo extends that rule to
unresolved cycles.

The Windows software offers independent leaders. Setting fan 8 to follow 3 copied
flags, limits and manual chart speed to all its followers, leaving fallback
unchanged. Save followed 3.9 s later. Two unrelated curve powers on fan 3
dropped 0.01 percentage points, also seen on an earlier write.
Floating-point conversion of the whole report is **assumed**.

Coldplate's window and web page copy those fields to the chosen follower,
even a pump. Its copied maximum persists. Other followers receive them
only once names and marks are known, excluding pumps. Automatic scales
remain independent. `coldplatectl set` changes only mode for this request.

The Windows software also wrote a leader's start boost to its direct
followers, for fans 3 and 8. Fallback power stayed with the leader.
Coldplate's window and web page do the same, except for pumps.
`coldplatectl set` changes only the named fan.

### Fallback and expiry

Missing input gives the exact fallback in target and curve modes.
45% remained 45% with limits 20..60%. Zero stops even with hold.
Presets never fall back. Control resumes by the next report after return.

| Condition | Result |
|---|---|
| No source or disconnected probe | Immediate fallback |
| Software value | Normally visible next report. Expires independently 15.0–15.1 s after last valid update (demo 15 s) |
| Missing packet value `0x7FFF` | Neither clears nor renews (units 0 and 3 tested). `0x8000` and `0x7FFE` were real values. No immediate clear known |
| Same raw value, units 3/5/8 | Same curve output. General reading as 0.01 °C inferred. Existing percentage feeds continue, so 12.34% acts as 12.34 °C |
| Source 4 without meter | open-aqua expected software sensor 1 and got fallback. Flow mapping supported by RGBpx. Demo also falls back. Raw scaling would mean 1 °C represents 10 l/h, **unverified**. The window offers flow only when already used. Both window and CLI warn |

### Override arithmetic

```
curve or target = min(100%, controller(source + input offset) + output offset) × scale
preset          = min(100%, preset + input offset + output offset) × scale
```

Apply limits as for the underlying mode. Preset offsets both act as
percentage points. The cap at 100% before the scale was measured on a
preset with firmware 1021. For curves and targets it is **assumed**.

| Preset | Input, output, scale | Output |
|---|---|---|
| 30% | 0, 10, 2 | 80% |
| 0% | 20.8, 20.8, 2 | 83.2% |
| 0% | 20.8, 0, 2 | 41.6% |
| 0% | 0, 20, 1 or 0 | 20% or 0% |
| 0% | 80, 40, 1 or 0.3 | 100% or 30% |

Linked offsets use plain numbers or percentages directly. Input also
takes differences in K or °C, or °F × 5/9 (9 °F gives 5 K).
Scale uses a fraction for percentages (20.8% gives 0.208), otherwise
the number itself. Coldplate clamps linked values and substitutes neutral
immediately for missing parts. Generated inputs restart at startup values.
A normal stop sends one packet that raises linked output offsets below 0
to 0 and linked scales below 1 to 1 on fan channels. It is not confirmed.
Everything else, and all overrides after a crash, stay until replaced.
All restarts showed neutral values, but power loss during an active
override remains untested.

### Boost and alarms

With boost enabled, positive output without speed forces 100%, including
after a stall or enabling boost at rest. Demand stays visible. Changing
the request need not end boost. Speed can return before boost ends.
A header without feedback stayed at full power, also
[reported on QUADRO](https://github.com/TimSC/quadroctl) at `895107e`.

| Hardware | Measurement |
|---|---|
| One fan | Boost lasted 2–3 s |
| Spare on output 8, starts at 25% and 40% | Four reports at full boost, speed in third and fourth, requested output in fifth |
| Same without boost | Stopped at 5% and 8%, started at 10%. After dropping to 5%, speed persisted three reports. Current 0 mA at 5%, about 81 mA settled at full, 118 mA boosting |
| Fan 1 | Started at 10%, stopped at 5%, stationary at 8% without boost. Stalled 7 mA, boosting 72–90 mA |
| Fan 1 at 3%, including fallback | Boost, stall, about 3 s retained speed, repeat every 6 s |
| Empty header at 10%, 20.8%, 20% | No-speed flag after 5 s independently of alarm enable. Cleared first report at zero output |

| Enabled alarm | Observed onset |
|---|---|
| Above probe limit | About 2 s |
| Unplugged probe 2 | Within 3.5 s of enabling |
| Below flow limit | Zero without meter. Timing and actual flow untested |
| Powered without speed | About 5 s, none at zero output |

No alarm changed fan or pump output. The demo evaluates conditions
without these delays. The signal output was disconnected. Its electrical
response and alarm lighting remain **open**.

### Restart

Shutdown, reboot and suspend to memory each cut 12 V on this computer.
Software feeds must resume. Suspend retained saved settings and discarded
unsaved changes. Twice older settings returned, putting the pump on a
curve starting at 5% with 3% minimum. Cause **open**.

| Date in 2026 | Evidence |
|---|---|
| 11-14 | After ten minutes off, saved `0x32E3` returned exactly. Identical early settings make persistence inconclusive. Status had shown `0x19CF` |
| 11-26 18:12 | Reboot restored that early report byte for byte. Earlier shutdown had hung with about half an hour unpowered |
| 11-28 09:28 | After about a day off, same old pump curve and profile. No copy retained |

Coldplate watches start count, uptime and CRC per serial. It reopens
after restart, reads settings and names again and resumes pending saves
only if both still match. Check pump power before accepting a changed
profile. See [service recovery](../06_architecture.md).

## Settings kept on the computer

Device description, profile names and storing profiles caused no USB
traffic. Sensor assignments, scale and offset stay on the host.
The Windows software also writes the sensor name. Sound inputs and
screen areas stay local.

### Flow scale

Version X.96 of the Windows software read a simulated OCTO on 23 December 2026.
It decoded all three versions alike.

| Firmware | Raw 1200 | Raw 2400 | Alarm limit word 350 |
|---|---|---|---|
| 1021 | 120.0 l/h | 240 l/h | 35.0 l/h |
| 1020, 1019 | 120.0 l/h | 240 l/h | Not shown. Asked for a firmware update first |

This shows how the software reads the word, not what an OCTO sends.
On 1020 it contradicts aqdctl's recordings, so that scale stays **open**.

### Flow calibration

Only pulses per litre encode meter, coolant and fittings. All 16 choices
changed just `0x06..0x07` besides CRC, with save 3.83 s later.
Digmesa has no fittings choice. The Windows software reapplied its stored choice even
on correction edits (169 became 167). Coldplate keeps the pulse rate.

Sensors accepts corrections from −10% to +10%. With simulated OCTOs,
the service also kept −10.01% and +10.01% through CLI edits, backup
restores, profile switches and restarts. The hardware limits and the
effect on a fan using flow remain unverified.

For a low flow alarm, Coldplate estimates flow using both the ratio of
new to old correction factors and its inverse. It checks the lower result.
At 100 l/h with unchanged pulses per litre, changing from zero to −10.01%
gives 89.9 l/h for this check. Changing to +10.01% gives 90.9 l/h.

| Meter | Water >7 mm | Water ≤7 mm | DP Ultra >7 mm | DP Ultra ≤7 mm |
|---|---|---|---|---|
| high flow 2 (53292) | 144 | 148 | 147 | 151 |
| high flow LT (53291) | 164 | 173 | 167 | 177 |
| high flow (53068) | 153 | 159 | 157 | 163 |
| Digmesa 5.6 mm (53061) | 256 | 256 | 262 | 262 |
| Digmesa 3.3 mm (53024) | 509 | 509 | 522 | 522 |

### Automatic curves

[Coldplate](../../crates/coldplate-ipc/src/curve.rs) generates 16
points and startup together. Inputs are tenths of °C, whole percentages
(either order) and integer shape s from −30 to 30.

```
step = round((highest − lowest) / 15, 0.1 K)
T[i] = lowest + i × step                         i = 0..15
x = i / 15                       k = 1 + 0.07 × abs(s)
f = x^k for s >= 0, otherwise 1 − (1 − x)^k
power[i] = low power + (high power − low power) × f
startup = lowest + 1.5 × step
```

Truncate powers to 0.01%, replacing anything below 1% with zero.
With lowest = highest the step is 0.1 K: 40..40 °C gave endpoint 41.5 °C
and startup 40.15 °C. Coldplate shortens this step above 108.5 °C so that
no point passes 110 °C.
27..40 °C gave step 0.9 K and endpoint 40.5 °C. Shapes 0, ±10, 24
and ±30 matched throughout. Coldplate keeps exact hundredths and sorts
edited temperature/power pairs together, allowing equal temperatures.

### Profiles

| Windows software | Meaning |
|---|---|
| Four complete settings copies with profile byte | Manual §13.3 assigns changes to active profile. Initial copies from device **assumed**. Profiles 3/4 held early settings saved 0.33 ms apart, 1/2 overwritten |
| Switch | Query, read names, write selected settings including number, save. Selecting active number stops after reads even if stored settings differ |
| Background start 2026-12-03 | Wrote and saved default 1 over active 2 without reading first. Three later starts wrote nothing, including one on 2. Trigger **open** |

### Backup files

| XML or operation | Evidence from the Windows software |
|---|---|
| Export | No USB transfer. `DeviceBackup` with `DeviceSerial`, `DeviceType` octo, `Software` firmware, `DataVersion` 2, UTC `Time`, `Title`, `Comment`, creator, `Hash` and `Data` |
| `Data/DeviceDataItem` | `Name` selects base64 `Data`. `settings` contains 1631 bytes, first byte zero on 2026-11-14 or `03` on 11-27. `flash` contains names zero-padded to 1631 bytes |
| Hash | 64 bytes, base64. Neither export matched SHA-512, SHA3-512 or BLAKE2b on either report, both orders or base64 text. Other field combinations undocumented. Algorithm **open** |
| Validation | Different serial, changed title or time accepted. Damaged hash, truncation or changed settings under old hash refused without writing |
| Confirmed import | Names even unchanged, 0.9 s later settings with original profile number, save 3.85 s later |

Coldplate [exports an empty hash](../../crates/coldplate-proto/src/octo/backup.rs).
Import into the Windows software is untested. Coldplate restores report IDs, trims
padding and checks CRCs, so altered data with a new CRC can pass.
Settings are required, names optional. The service rechecks live reports
before applying changes, writes settings first and preserves slot 25
when merging names. Review lower powers and immediate signal actions.
After uncertain writes, reread both reports before saving.

### Beside the Linux driver

**Reported** by the kernel's `aquacomputer_d5next.c` (`aqc_raw_event`,
`aqc_read`) and its [own repository](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon).

| What | Effect |
|---|---|
| Reading `pwmN`, `tempN_offset` or `fanN_pulses` | Fetches the whole settings report. The external driver also does so for `pwmN_enable`, `pwmN_mode`, `pwmN_auto_channels_temp`, the curve files and an aquaero's `fanN_min` and `fanN_max`. It spaces these only from its own reports, 200 ms on aquaero, D5 NEXT, OCTO and QUADRO. Readings (`*_input`) and labels never fetch it. |
| Writing `pwmN` | Sets output N's power preset on OCTO, QUADRO and D5 NEXT, where `pwm1` is the pump. It acts only in power preset mode, and each write saves the whole settings. The external driver's `pwmN_enable` sets the mode. [aquaero](aquaero-protocol.md#controllers-and-presets) differs. |
| “Virtual sensor N” in `sensors` | A software sensor, shown as 0.01 °C whatever its unit |
| Every control report refused | An OCTO that a program read and wrote about 18 times a second needed its power off and on ([issue 82](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/82#issuecomment-5598747631)). Whether unplugging USB is enough is unknown. |

## Where other projects disagree

| Question | Comparison with firmware 1021 |
|---|---|
| Power | open-aqua reports clipping presets to limits, contrary to [measurements](#power-and-curves). aqdctl agrees on [followers](#followers) |
| Fan setup | [Issue 112](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/112) and the driver's QUADRO `quadro_contol.hexpat` agree with [our masks](#sensors-and-fans). [Out-of-tree PR 62](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/62) shifts both up one bit. `curveN_power_hold_min` sets boost and `curveN_start_boost` sets unknown `0x04` |
| Empty header | [streamdeck-aquacomputer](https://github.com/Avarios/streamdeck-aquacomputer) at `fd8cbae` reports about 148 rpm on QUADRO. The kernel driver README and [issue 7](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/7) suggest 0–12 V swings during PWM setup, unreproduced. Five isolated readings on empty OCTO output 8 at 11..100% gave 0 rpm and 12.15–12.16 V. They cannot exclude swings |

Flow control, signal output and RGBpx during alarms are open on
[#68](https://github.com/sknowledge1/Coldplate/issues/68).
