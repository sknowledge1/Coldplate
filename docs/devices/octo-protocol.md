# OCTO USB protocol

USB `0c70:f011`, firmware 1021. Unless qualified, fields were
[seen](adding-a-device.md#evidence) on this OCTO or recorded while changing
one setting in the Windows software. Sound and screen captures used a
simulated OCTO. See also [TESTED.md](../../TESTED.md).

- [aqdctl](https://github.com/detrophy/aqdctl): OCTO 1020 and high flow NEXT
- [open-aqua](https://github.com/lamba92/open-aqua): OCTO sources and transfers
- [aquacontrol](https://github.com/raffaele-90/aquacontrol): farbwerk 360 captures
- [aquacomputer_d5next-hwmon](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon): [1019 samples](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/re-docs/PROTOCOLS.md) fit both layouts, settings CRC matches `0xAB59`. [PR 95](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/95) compares flow on another OCTO, without numbers

Offsets include the report ID or selector at byte 0. Fields are big-endian
two-byte words unless a size is given. Indices start at zero.

## Interfaces

- **0, vendor:** bulk OUT `0x02`, IN `0x81`. Host values and device query. Claim through usbfs while Linux keeps interface 1.
- **1, HID:** interrupt IN `0x83` for status, control transfers for settings, names and saves. Linux uses `usbhid` and `aquacomputer_d5next`.

Open-aqua reports hidraw feature requests failing with `EPROTO` after
immediate release of interface 0. Not seen here when reading a reply or status
first. The service keeps it claimed.

**Device query:** send `C8 64` on bulk OUT, read exactly 12 bytes: `0x64`,
then words at 1, 3, 5, 7 for serial halves, apparent hardware revision and
firmware as in status, active profile byte at 9, zeros at 10..11.

## Checksum

CRC-16/USB: reflected polynomial `0xA001`, initial value and final XOR
`0xFFFF`, over everything except byte 0 and the final two bytes, which hold
it. Used by HID `0x02`, `0x03`, `0x08` and bulk `0x04`, `0x0A`, `0x0C`. Not by
status, screen `0x0B`, device query or reply.

## Status report `0x01`

Interrupt IN, 327 bytes, mean interval 1.010 s over 300 reports. [An owner's
report on
1020](https://github.com/sknowledge1/Coldplate/issues/68#issuecomment-7952510434)
confirms the length and working custom sensors and curves, settings unread.
Coldplate requires ≥327 bytes and firmware ≥1000.

- `0x03`, 4 bytes: serial, two words in decimal, `AAAAA-BBBBB`
- `0x07`: always 1000, **assumed** hardware revision from position
- `0x0D`: firmware. The USB descriptors of 1020 and 1021 are identical
- `0x0F`: settings CRC, sometimes stale ([Saving](#saving))
- `0x14`, 4 bytes: uptime, 0.1 s (185.9 s three minutes after cold boot)
- `0x18`, 4 bytes: start count, rose each computer start
- `0x1C`, 4 bytes: **assumed** lifetime seconds. About 52.6 million, up 7204 over 9267 s including half an hour unpowered, up 1200 at each 1200 s uptime boundary
- `0x3D + 2n`: four probes, 0.01 °C. Signed **assumed**, only nonnegative seen
- `0x45 + 2n`: sixteen signed software values as supplied. `0x7FFF` means missing in both banks
- `0x65 + n`, byte: software unit. Sensors 1 and 9 echoed 0 and 3..7, 16 (`0x74`) 3, 5 and 8. Cleared on expiry, others **assumed** by stride
- `0x75`: supply, 0.01 V, matched fans at 12.17 V
- `0x77`, `0x79`: total fan current (mA) and power (0.01 W). Matched sums in 87% and 86% of reports, otherwise off by 1..4 counts
- `0x7B`: flow, zero without a meter ([scale](#flow-scale))
- `0x7D + 13n`: eight fans. Words +0/2/4/6/8/10: output (0.01%), voltage (0.01 V), current (mA), power (0.01 W), rpm, torque (0.01 N·cm). Byte +12: `0x04` boosting, `0x08` powered without speed, seen together as `0x0C`
- `0xE5 + 8n`: eight controllers. Three words echo [overrides](#overrides-selector-0x0c), the fourth is demand including override, before power limits, 0.01%
- `0x125`, `0x12D`: strips, same layout **assumed** by position and labels. Only scale 1000 and brightness 10000 (100%) seen, response under scaling **open**
- `0x137`, `0x13B`: active alarms and alarms since start, bits as in `0x650`, flow bit **assumed**. Switching an alarm off clears its history

Torque in N·m matched `watts / (rpm × 2π / 60)` for 154,285 of 155,904
readings. The Windows software showed 0.330 N·cm for 33. Fields can disagree
within a report: 19 ms after a software value arrived, demand had changed,
sensor and fan output only in the next report.

[Firmware 1021 recordings](../../crates/coldplate-proto/testdata) with a
replacement serial: `status-firmware-1021.hex` (fans 1–6 around 30%, pump on 7
at 30% and 800 rpm, fan 8 off) and `status-after-restart.hex` (start 4192,
uptime 299.0 s, CRC `0x32E3`).

### Flow scale

- **1021 and 1019:** 0.1 l/h, as open-aqua and Linux read every firmware.
- **1020:** Coldplate uses 0.01 l/h, because [aqdctl's recordings](https://github.com/detrophy/aqdctl/commit/d94cba2c998696ce7662ca813efaf10358689a32) read 19117–19119 for 191 l/h. If so, Linux `fan9_input` shows ten times too much.

The Windows software X.96, reading simulated OCTOs on 23 December 2026,
contradicts aqdctl: it showed raw 1200 and 2400 as 120.0 and 240 l/h on 1019,
1020 and 1021. It showed alarm limit word 350 as 35.0 l/h on 1021 and asked
1019 and 1020 for a firmware update first. This shows how it reads the word,
not what an OCTO sends. No scale was measured with a meter. The scale on 1020,
and whether its alarm limit changed too, stay **open**.

## Settings report `0x03`

HID feature, 1631 bytes, read with GET_REPORT. A whole SET_REPORT takes effect
immediately. Check ID, exact length and CRC. Preserve unknown bytes and bits,
reseal and compare read-back.

Coldplate and the kernel driver space control transfers by ≥200 ms, Coldplate
programs among themselves only while each has write access to the device file.
A read-back after 150 ms worked once. The minimum is **open**.

The manufacturer specifies **25 W per output and 100 W total**. Follow
[testing on a real device](../../CONTRIBUTING.md#testing-on-a-real-device).
Stop if an alarm changes an output.

### Saving

Send the 11-byte HID output report `02 00 00 00 02 00 00 00 00 34 C6`. The
Windows software sent it on close and 3.73–3.99 s after the last settings
write (582 saves), and no other output report. The service waits 3.8 s, less
on sleep, stop or a names write. Both kernel driver variants send it as a
feature report right after each write, including PWM changes
(`aqc_send_ctrl_data`, **reported**).

**Status `0x0F` cannot prove a save or identify the live settings:**

- After 578 of 583 writes the new CRC appeared 0.02–1.04 s after the save. Exceptions: no save, unchanged settings, another write or a save within 2 s.
- Four Linux reads within 0.1 s of status differed from it, twice status `0x19CF` against settings `0x32E3` after first writes on 2026-11-14.
- In an unsaved series on 2026-12-03 each write exposed the preceding settings' CRC, saving the current one. Whether a write also persists its predecessor needs a power cut.
- A 1019 sample reads `0x0000`. Post-save values on 1019 and 1020 are **open**.

### Sensors and fans

Ranges include narrower Coldplate limits and do not establish firmware limits.

- `0x01`: `0x0002`, structure version **assumed** from constancy
- `0x03`, byte: `0x28`, unknown. [QUADRO](quadro-protocol.md) stores its aquabus address here
- `0x06`, `0x08`: pulses/litre (10..1000), signed flow correction (0.01%)
- `0x0A + 2n`: four signed probe offsets, 0.01 °C, ±15 °C. First two seen, others **assumed** by stride. Effect below zero unconfirmed. Pulse and offset bounds from Linux
- `0x12 + 9n`: eight fan setups. Byte +0: `0x01` holds minimum, `0x02` enables boost. Words +1/3/5: minimum, maximum, fallback, 0.01%, minimum ≤ maximum. Word +7: manual chart top, 100..20000 rpm. Seen on fans 1 and 8, others inferred
- `0x5B + 85n`: eight controllers, all words except the mode byte before each. Writes confirmed on 1 and 8, mode on 7, two points on 3. Channels 2, 4, 5 and 6 **decoded** as mode 5, matching their displayed leader

Controller offsets:

- −1, byte: 0 preset, 1 target, 2 curve, 3..10 follow fans 1..8. Seen 0..3, 5, 9, others inferred
- +0: preset, 0..100% in 0.01% like all fan powers
- +2: source 0..3 probes, 4 flow, 5..20 software sensors, `0xFFFF` none. Seen from the Windows software 0, 1, 3, 5, 6, sensor 16 tested from Coldplate, others inferred
- +4: signed target, 0.01 °C, −40..120 °C
- +6/8/10: P, I, D, integers 0..30000
- +12: D reset, 0.1 s, 0.1..60 s
- +14: hysteresis, 0.01 K, 0..10 K in 0.1 K steps
- +16: always `0x0001`, unknown
- +18, +20 + 2i: startup and 16 curve temperatures, signed 0.01 °C, −20..110 °C
- +52 + 2i: 16 curve powers

The Windows software's speed presets write only P/I/D, reset (s), hysteresis
(K):

- +2: 4000/3500/1000, 0.5, 0.10
- +1: 2500/2000/500, 1, 0.10
- Normal: 1400/1200/0, 4, 0.20
- −1: 1000/800/0, 8, 0.30
- −2: 500/300/0, 10, 0.30

### RGBpx

- `0x304`, byte: brightness, percent × 2.55 in binary floating point, rounded to nearest, ties even. 1/30/50/90% gave 3/76/127/229, only 76.5 was an exact tie
- `0x305`: flags, `0x0002` disables both strips. Word width **assumed**: only `0x306` changed, high byte zero in all 697 reports
- `0x307 + 70n`: twelve records, first six on strip 1, rest on strip 2

Record offsets:

- +0/1/2/3, bytes: strip (0/1, never changed), first LED (0..89), count (1..90 within strip), effect (0 empty). Runs may overlap. Occupied records initially held 15 LEDs
- +4: flags. Source drives first curve (`0x4000`), second (`0x8000`): speed, brightness. Single colour: brightness, saturation. Breathing: speed, intensity. First only: flame intensity, switch brightness, bar and gradient rotation. Seen for single colour, breathing, rainbow, flame, others on QUADRO. Curves **assumed** except single colour, breathing
- +6: source as for fans, plus speed and power of fan j (1..8) at `19 + 2j` and `20 + 2j`, sound `0x25`. Seen probes 1–2, flow, software 1–3, speed 1, power 1/8, sound, rest inferred. aqdctl reports `0x2B` for sound bars on 1020
- +8/9, bytes: rise/fall attenuation 1..100, normally 10/15, sound bars 1/1
- +10, +16: first and second curve. Two signed source words in whole units, ±10000 (25.5 became 26), then two output bytes. Brightness and saturation 0..255, Coldplate truncates percent × 2.55 here. Others 0..100%, dragging below zero wrote 1, zero only in defaults
- +22 + 2i: twelve signed parameters. Highest seen i=8 (slider rotation), last three **assumed**
- +46 + 4c: six colours. Hue word, saturation and value bytes. From RGB bytes: V=max, S=floor(255 × (max−min)/max), zero for black

The Windows software writes hue as `floor(degrees × 1535 / 360)` before RGB
rounding. With full red, 0.7% blue gave 1533 but `FF0002` 1532, and 0.1%
(359.94°) 1534. Cyan gave 767, default yellow 256, typed `FFFF00` 255. Seen
0..1534, 1535 **assumed** valid from six 256-step sectors.

Changing effect replaces the record except placement with its
[defaults](../../crates/coldplate-proto/src/octo/rgbpx.rs). Below: hexadecimal
code, parameters from index 0 (defaults in parentheses), then hexadecimal
flags. BG: colour 0 is the background.

- 01 Single colour: colour 0
- 02 Breathing: speed, intensity, high and low delays 1..100 (60,80,5,20)
- 03 Rotating rainbow: speed, range 0..100 (50,100). 02 reverse
- 04 Blinking: speed 1..100, colour count (40,1). 02/04 fade in/out, 08 random, 10 slide, BG
- 05 Colour change: speed 1..100, count (40,2). 04 fade, 08 random, 10 slide
- 07 Sequence: speed 1..100, smoothing 0..100, count, after/before delays 1..100 (25,30,2,10,5). 02 reverse, 04 fade, 08 random, BG
- 08 Scanner, 09 Laser: speed, smoothing 0..100, width 1..100 (25,40,20), timing below. 02 reverse, 08 random, 20 colour mode 2, 40 change colour, 80 circular, BG, fixed colours 1/2
- 0A Wave: as scanner, then count (1), timing below. 02 reverse, 08 random, 80 circular, BG
- 0B Colour sequence: speed 1..100, smoothing 0..100, constant 1, count, change speed 1..100 (30,40,1,2,80). 02 reverse, 08 random
- 0C Colour shift: speed, range 0..100, area 1..100 (30,50,25). 02 reverse
- 0D Bar graph: low, high, rotation (0..100 inferred from gradient), limit count, limits (0,100,0,1,50,…). 01 fade parts, 02 bar and 04 parts (inferred from sound bars), 20 peak, 80 blink. BG, peak colour 1 inferred, parts from 2
- 0E Flame: intensity 1..100 (50). BG
- 0F Rain, 10 Snowfall, 11 Stardust: speed, count 1..4, size, smoothing, others 1..100, timing below. 02 reverse, 08 random, 10 snow
- 12 Colour switch: limit count 1..5, low, limits at 2..6, high at 7 (1,0,25,…,100). 01 fade, 02 blink. Parts from 0
- 13 Swiping rainbow: point speed, smoothing, size, change speed, range 1..100 (35,10,5,90,25). 01 reverse
- 14 Sound flash: BG, effect colours 1..4. Effects 14..17 use the [sound stream](#sound-selector-0x0a)
- 15 Sound bars: bar layout inferred, ends fixed in captures (0,100,0,1,25,…). 02 bar, 04 parts, BG, parts from 2
- 16 Sound slider: four directions (0 outward, 1/2 inward A/B, 3/4 from left/right, 5 all), four speeds 1..10 (5), rotation 0..100 (10). Colours as flash, colour 5 unused
- 17 Sound shift: rotation 0..100, two lengths 1..10, idle/activity speeds 0..100 (10,2,2,10,50). 01 reverse, 02/04 random per effect, BG, effect colours 1/2
- 18 AMBIENTpx: [screen stream](#screen-selector-0x0b), BG
- 21 Colour gradient: fixed ends, rotation 0..100, count, limits (0,1000,0,3,250,500,750). 08 reverse, 10 reverse rotation
- 06, 19..20: unknown, preserved. aqdctl reports unchanged read-back with dark LEDs

Record changes:

- **Source:** with another unit than last, also across effects, both input ranges become 20..70 for temperature, 0..300 flow, 0..100 percentage, 0..2500 rpm, 0..1000 unfed. Removal uses the last, keeps outputs, clears both follow bits and sets `0xFFFF`.
- **Add/remove:** adds rotating rainbow on LEDs 1..15 in the strip's first free record. Removal keeps strip, sets first 0, count 1, effect 0, no source, attenuation 10/15, curves 0..100. Dragging an end **open**.
- **Timing, reported** on farbwerk 360 by aquacontrol, described by aqdctl: scanner/laser 3/4/5 start delay, shortest/longest interval. Rain/snowfall/stardust 4/5/6 duration, shortest/longest interval. Wave 5/7 start delay/longest interval (aquacontrol only, shortest also wrote 5, 4/6 unchanged). Range 0..100, units unknown. No local changes seen, zero in 40 aqdctl dumps.
- **Lists:** adding appends red. Six colours maximum, background included (inferred). A new bar or switch limit halves the first interval, rounded down, copying the first part colour.
- **Gradient, reported** by aqdctl from dumps and high flow NEXT captures: colours 0/1 always `000000`/`050505`, parts from 2, one more than limits. Fill unused slots with the last limit or colour. Insert halfway, rounded up (775→388→194), copying the first part colour. Remove the first limit with its colour (virtual OCTO).

### Alarms and profile

- `0x64F`, byte: signal output. 0 speed signal, interrupted on alarm, 1 power switch pulse for 1 s, 2 on during alarm, 3 off during alarm
- `0x650`: enable bits 0..7 fan speed, 8..11 probes (10/11 inferred, to avoid alarms on unplugged probes), 12 flow
- `0x652 + 2n`: four signed upper limits, 0.01 °C, −20..100 °C. Probe 2 at 62.5 °C wrote `0x186A`. Negative writes seen, interpretation **open**: unsigned, −1 °C would mean 654.36 °C
- `0x65A`: lower flow limit, 0.1 l/h, 0..300 l/h
- `0x65C`, byte: profile 1..3 seen, 4 inferred from profile count
- `0x65D`: CRC

## Names report `0x08`

HID feature, 1013 bytes, written whole. From `0x003`, 42 zero-padded 24-byte
slots, CRC at `0x3F3`. Coldplate writes up to 23 printable ASCII characters.
The hardware limit for controller names is **open**.

Slots: 0..7 fans, 8..19 LED controllers, 20..23 probes, 24 flow, 25 unknown
(emptied by the Windows software), 26..41 software sensors.

### Names and power loss

The Windows software saves names only with another settings change or on
close. **A power cut before that save kept settings but lost even earlier
saved names:** fans 5–8 regained trailing spaces, probe 1 became `Sensor 1`,
slot 25 held one space. **Assumed:** these are factory names, and a names
write invalidates the stored copy. The Windows software restored none and
stripped trailing spaces on its next edit. Names saved immediately survived a
second cut byte for byte. Coldplate saves them at its next control interval,
with pending settings. No known status field confirms names.

## Bulk packets

Interface 0, endpoint `0x02`. Offsets below are decimal.

### Software sensors selector `0x04`

51 bytes: signed words at `1 + 2n`, unit bytes at `33 + n`, n=0..15, CRC
at 49. Missing is `0x7FFF`, unit 0 in Coldplate. The Windows software sent
packets every 1.00–1.02 s (extremes 0.91–1.36 s) while any source was
assigned. See [expiry](#fallback-and-expiry).

Units, with the Windows software's result for input 12.34:

- 0: whole number, 12. Also calendar and clock (weekday 6)
- 1, 2: 0.1 and 0.01 unitless, 123 and 1234. Unit 2 sent 10 as 1000, 2.5 as 250
- 3: 0.01 °C, 1234, or −1092 from °F
- 4: rpm, 12
- 5: 0.01%, 1234. CPU load 13.85% gave 1385
- 6: 0.1 l/h, 123, or 7404 from l/min, 467 from US gal/h, 28027 from US gal/min
- 7: W, 12
- 8: 0.1 µS/cm, 123

The Windows software multiplies by scale, then adds offset (25 °C × 0.5 + 3
gave 1550). The order for converted units is **open**, tested only without
scale or offset. It truncates towards zero (25 °C with offset −50.006 gave
−2500) and saturates at ±32766 (`0x8002`..`0x7FFE`, Unix time 1795881469 gave
`0x7FFE`). It offered no units 1/2, K, voltages, clocks or memory sizes.
Removal sent missing, packets stopped after the last. A new source resets
scale and offset.

Coldplate converts after scale and offset and sends units 3..7, otherwise
whole numbers. **In a slot any fan controller selects, even an inactive one,
it sends missing unless the value is a temperature or percentage.**

### Overrides selector `0x0C`

63 bytes, CRC at 61. Three banks of ten words for channels n: 0..7 fans, 8..9
strips. Offsets are signed by assumption from permitted negative inputs, none
captured.

- `1 + 2n`: input offset, 0.01 K, ±100 K, neutral 0
- `21 + 2n`: output offset, 0.01%, ±100%, neutral 0
- `41 + 2n`: scale × 1000, factor 0..10, neutral 1000

Fan 8 at 1 K, 1%, ×2 gave 100/100/2000, strip 1 at ×1.2345 gave 1235 with zero
offsets. Other positions inferred.

The Windows software sends at startup and on change without a settings write.
aqdctl dump 22 with five overrides showed only an unrelated mode change across
settings and names. Neither report was checked locally under override.
Coldplate skips overrides below firmware 1017.

### Sound selector `0x0A`

51 bytes, CRC at 49. Controller n=0..11 has four bytes at `1 + 4n` (seen on
0..4 and 6), unused slots zero. Selecting a source started streaming without a
settings write.

- **Bars:** level, then zeros
- **Flash, slider:** four triggers in input order
- **Shift:** trigger, level for each of two inputs. Coldplate reuses flash inputs 1 and 3

Stereo tones in the Windows software, simulated OCTO:

- **Peak volume** fits `floor(255 × (1 + peak_dBFS / 45))`, clamped 0..255, silence zero. −5.20/−6.45/−11.22/−12.47 dBFS gave 225/218/191/184. Any span 44.8–45.4 dB also fits.
- **Both channels** use the peak of their mean. A one-sided tone gave 191 combined, 225 on its side.
- **Low and mid bands:** about 214 in band, 236 for louder input, zero outside. Rise about four packets, fall two or three. Scale **open**.
- **Triggers:** volume varied with gain, band edges briefly gave 255. Reversing four inputs reversed the bytes across 889 packets. Shift matched flash on low and mid. Switching to shift left hidden inputs active.
- **Pace:** median 32.1 ms while active, then 49 more zero packets 32 ms apart, then one every 620 ms.

The trigger formula is **open**,
[Coldplate's](../../crates/coldplate-engine/src/session/sound.rs) approximate.
A Linux guest reproduced the tone and stereo routing captures.

### Screen selector `0x0B`

364 bytes per AMBIENTpx controller, about every 32 ms in record order. No
checksum or reply observed. Windows software, simulated OCTO:

- 0..3: `0B`, record index 0..11 (seen 0, 1, 6), LED count 1..90 (seen 15, 24), zero
- `4 + 4n`: 90 slots of zero, green, red, blue from the controller's first LED. Unused slots and the first packet are zero.
- Settled white: `00 D8 FE A0` at 100%, `00 36 3A 2E` at 50% panel brightness. Strip brightness made no difference.
- Sampling: top/bottom left to right, sides top down, reversible. 1920 × 1080 gave a 240 × 135 grid, 15% depth 20 rows or 36 columns. Black cells did not lower the mean.
- Black bars are measured from the left and top edges, then cut from both sides. Bars of 33% (left) and 20% (top) were cut, 40% and 27% were not. For bars, levels up to `202020` count as black, `303030` does not.
- Closing the window left streaming active. Changing effect stopped it without a final packet.

Exact colour curves, averaging and smoothing, and the exact limits for bars, are **open**.
[Coldplate's fit](../../crates/coldplate-engine/src/session/screen.rs) matched
18 greys in a Linux guest. Physical LEDs, real portals and Flatpak capture are
untested.

## Measured behaviour

Firmware 1021, one setting changed at a time, with a controllable software
temperature. The [demo model](../../crates/coldplate-ui/src/firmware.rs)
implements these rules with the exceptions named.

### Power and curves

A preset bypasses minimum, maximum and hold: 1% and 100% gave exactly those
powers with limits of 20% and 60%.

Curve and target controllers map positive demand C, in percent, to `output =
minimum + C × (maximum − minimum) / 100`. With limits 3..100%, 30.19% gave
32.28%. **At zero demand, hold gives minimum, otherwise the output stops.**

Curves interpolate linearly, hold endpoint powers beyond the points and ignore
hysteresis. Zero stops a running curve. Restart requires reaching the startup
temperature and positive demand. Once running it follows the curve even below
startup, so a wholly positive curve keeps running.

What counts as running, with a curve at 22 °C and startup at 25 °C:

- Stopped at 15 °C, then 45% fallback: the returning source gave 6.67% demand, 22.66% output with limits 20..60%. With zero fallback it stayed stopped.
- Ran after a 30% preset, stayed stopped after 0%.
- A settings write alone changes nothing. Held minimum does not count as demand.

The transition from target mode (demo assumes the same) and the state at
power-on (demo runs) are **open**. Coldplate's warnings assume stopped.

### Target temperature

Every 25 ms, with error e = source − target, memory m and hysteresis in 0.01
K, integral A and demand C in hundredths of a percent:

```
A = clamp(wrap32(A + I × e), 0, 10000 × 131072)
N = max(1, reset in tenths of a second)
every N loops: m = e − m
if abs(e) >= hysteresis:
    pd = wrap32(16 × P × e + D × m)
    C  = clamp(floor(pd / 4096) + floor(A / 131072), 0, 10000)
otherwise keep C
```

- **P:** P × e / 256. P=1000 gave 3.9% per K.
- **I:** I × (error in K) / 3276.8 percentage points/s, 0.3 per K for I=1000. Reset time has no effect.
- **D:** add before flooring. Rounding P and D separately or to nearest failed.
- **Dead band:** inside, C holds the last result calculated outside, even between reports. Equality is outside. Memory still steps on the real error.
- **Inactive target or missing source** (preset, no source, expired sensor): memory, integral and loop counter freeze, then resume.

Memory steps every quarter reset time, every 25 ms for 0 or 0.1 s, even with
D=0. Consecutive memories sum to the current error, so **D alternates without
decay**. At constant error it averages `D × e / 8192`, like extra P of D/32.
On a ramp of r counts per step the centre is `e/2 + r/4`, adding `D × r /
16384` counts. Each error or target change shifts the swing by half of it,
sign by step parity, so noise can grow the swing. P does not scale memory, and
it survives settings writes.

- Reset 4 s, P=0, D=1000, error 1 K: demand alternated 0.64% and zero each second, inferred memory about 2.65 and −1.65 K.
- Reset 1 s: four steps/s can look constant at one sample/s.
- Five runs with random values and timing, target changes, hysteresis, preset and source losses: the model matched about 99% of reports, with exceptions within milliseconds of steps.

**Overflow can stop a fan.** Signed 32-bit arithmetic wraps before clamping.
The P term alone overflows when P × e exceeds 134217727, roughly 1342177/P K:
about 44.7/89.5/335 K for P=30000/15000/4000. Coldplate warns above P=3650,
given the possible span from −40 to 327.67 °C, but permits the write. With
target 0 °C:

- P=30000: errors 44.70, 44.75, 90 K gave 100%, 0%, 61.11% (at 90 K subtract 2³² before division). 120/200/300 K gave 100% by wraparound, −44.75/−90 K 100%/0%.
- I=30000: 270 K held 100%. At 279/280/290 K adding to A passed 2³¹−1, and successive loops cycled from 0% through 63.85/64.08/66.37% to 100%, then 0%.

Overflow with large D terms is **open**.

### Signed temperatures

The Windows software encoded −0.1 and −1 °C as `0xFFF6` and `0xFF9C`. Firmware
read target, startup and curve points signed:

- Curve −5..5 °C, 40..80%: −40, −30, −8 °C gave 40%. −4.99, −2, 0, 3, 4.99 °C gave 40.04, 52, 60, 72, 79.96%.
- Curve −5..5 °C, 0..80%: startup −2 °C stayed stopped at −8, −4, −3 and −2.01, then gave 24% at −2.00. Startup 2 °C started at 2.00, not 1.99. Startup −20 °C started at −4.99 with 0.08%.
- Target −5 °C, P=2560: −8, −5.5, −5 °C gave zero. −4.99, −4, −2, 0, 3 °C gave 0.10, 10, 30, 50, 80%. Target 5 °C at −2 °C gave zero.
- I=4000: errors of ±2 K rose or fell 2.44 percentage points/s, down to zero.

### Followers

A follower takes its leader's demand and output. **Its own limits, hold and
override are ignored**, its own boost still applies. Chains worked.
Self-follow retained the last output, as unresolved cycles do in the demo.

In the Windows software, setting fan 8 to follow 3 copied flags, limits and
manual chart speed, not fallback, to all of 3's followers. A leader's start
boost (fans 3 and 8), limits and chart top (fan 3) also went to its direct
followers.
Two unrelated curve powers dropped 0.01 points, twice, **assumed**
from floating-point conversion.

Coldplate's window and web page copy those fields to the chosen follower,
**even a pump, whose copied maximum persists**. Other followers get them, and
a changed boost or limit, only if surely no pumps. Chart tops reach pumps too.
`coldplatectl set` changes only the named fan, and only its mode when
following.

### Fallback and expiry

Missing input gives the exact fallback in target and curve modes: 45% stayed
45% with limits 20..60%. **Zero stops even with hold. Presets never fall
back.** Control resumes by the next report after return.

- **No source or disconnected probe:** immediate fallback.
- **Software value:** normally visible next report. Each expires 15.0–15.1 s after its last valid update (demo 15 s).
- **Missing value `0x7FFF`** neither clears nor renews (units 0 and 3 tested). `0x8000` and `0x7FFE` were real values. No immediate clear known.
- **Units 3/5/8** with the same raw value gave the same curve output. General reading as 0.01 °C inferred, so 12.34% acts as 12.34 °C.
- **Source 4 without meter:** fallback. open-aqua expected software sensor 1, RGBpx supports flow. Raw scaling would make 1 °C mean 10 l/h, **unverified**.

### Override arithmetic

```
curve or target = min(100%, controller(source + input offset) + output offset) × scale
preset          = min(100%, preset + input offset + output offset) × scale
```

Apply limits as for the underlying mode. Preset offsets act as percentage
points. The cap before the scale was measured on presets, **assumed** for
curves and targets. Input offsets −10..15 K fitted a water-probe curve.
Presets (input, output, scale):

- 30% with 0, 10, 2 gave 80%
- 0% with 20.8, 20.8, 2 gave 83.2%, with 20.8, 0, 2 gave 41.6%
- 0% with 0, 20, 1 or 0 gave 20% or 0%, with 80, 40, 1 or 0.3 gave 100% or 30%

Coldplate clamps linked values and replaces missing ones with neutral at once.
Linked scale 20.8% means 0.208.

**A normal stop sends one unconfirmed packet** that raises linked fan output
offsets below 0 to 0 and linked scales below 1 to 1. Everything else, and all
overrides after a crash, stay until replaced. All restarts showed neutral
values. Power loss during overrides is untested.

### Boost and alarms

With boost enabled, positive output without speed forces 100%, also after a
stall or when enabled at rest. Demand stays visible. Changing the request need
not end it, and speed can return before it ends. A header without feedback
stayed at full power, also [reported on
QUADRO](https://github.com/TimSC/quadroctl) at `895107e`.

- One fan: boost lasted 2–3 s.
- Spare on output 8, starts at 25% and 40%: four reports at full boost, speed in the third and fourth, requested output in the fifth.
- Spare without boost: stopped at 5% and 8%, started at 10%. After dropping to 5%, speed persisted three reports. Current 0 mA at 5%, about 81 mA settled at full, 118 mA boosting.
- Fan 1 without boost: started at 10%, stopped at 5%, stationary at 8%. Stalled 7 mA, boosting 72–90 mA.
- Fan 1 at 3%, including fallback: boost, stall, about 3 s retained speed, repeating every 6 s.
- Empty header at 10%, 20.8%, 20%: no-speed flag after 5 s whether or not its alarm is enabled, cleared in the first report at zero output.

Alarm onset: above probe limit about 2 s, unplugged probe 2 within 3.5 s of
enabling, powered without speed about 5 s and none at zero output. Zero flow
without a meter raised the flow alarm. Its timing and actual flow are
untested.

**No alarm changed fan or pump output.** The demo omits these delays. The
signal output was disconnected: its electrical response and alarm lighting are
**open**.

### Restart

Shutdown, reboot and suspend to memory each cut 12 V on this computer.
Software feeds must resume. Suspend retained saved settings and discarded
unsaved changes.

**Twice older settings returned**, putting the pump on a curve starting at 5%
with 3% minimum. Cause **open**. In 2026:

- 11-14: after ten minutes off, saved `0x32E3` returned exactly. Identical early settings make persistence inconclusive. Status had shown `0x19CF`.
- 11-26 18:12: a reboot restored that early report byte for byte. An earlier shutdown had hung, with about half an hour unpowered.
- 11-28 09:28: after about a day off, same old pump curve and profile. No copy retained.

Check pump power before accepting a changed profile. See [service
recovery](../06_architecture.md).

## Settings kept on the computer

In the Windows software, device description, profile names, storing profiles,
sound inputs and screen areas cause no USB traffic. Sensor assignments, scale
and offset stay on the host too, but the sensor name is written.

### Flow calibration

Only pulses per litre encode meter, coolant and fittings (`0x06..0x07` and
CRC, all 16 choices, save 3.83 s later). The Windows software reapplied its
stored choice even on correction edits (169 became 167). Coldplate keeps the
pulse rate.

Pulses/litre for water with fittings >7 mm, ≤7 mm, then DP Ultra >7 mm, ≤7 mm:

- high flow 2 (53292): 144, 148, 147, 151
- high flow LT (53291): 164, 173, 167, 177
- high flow (53068): 153, 159, 157, 163
- Digmesa 5.6 mm (53061), any fittings: 256, DP Ultra 262
- Digmesa 3.3 mm (53024), any fittings: 509, DP Ultra 522

The window accepts corrections of ±10%. Simulated OCTOs also kept ±10.01%.
Hardware limits and the effect on a fan using flow are unverified. For a low
flow alarm, Coldplate checks the lower estimate from the ratio of new to old
factor and its inverse.

### Automatic curves

[Coldplate](../../crates/coldplate-ipc/src/curve.rs) generates 16 points and
startup from tenths of °C, whole percentages (either order) and integer shape
s from −30 to 30:

```
step = round((highest − lowest) / 15, 0.1 K)
T[i] = lowest + i × step                         i = 0..15
x = i / 15                       k = 1 + 0.07 × abs(s)
f = x^k for s >= 0, otherwise 1 − (1 − x)^k
power[i] = low power + (high power − low power) × f
startup = (T[1] + T[2]) / 2
```

Cut °C and % calculated in floating point to 0.01: 33.3 becomes 33.29.
This matched ten recorded curves exactly (simulated, shapes 0, 15, 16, ±30).
**Anything below 1% becomes zero.** Equal temperatures use a 0.1 K step. Rounding can move the last point: 27..40 °C
ends at 40.5 °C. Coldplate shortens the step above 108.5 °C to stay within 110 °C.

### Profiles

The Windows software keeps four complete settings copies with a profile byte.
Only its save button changes one, unlike manual §13.3. Copies from the
device are **assumed**: 3/4 held early settings saved 0.33 ms apart, 1/2 were
overwritten.

A switch queries, reads names, writes the selected settings with their number
and saves. Selecting the active number stops after the reads even if stored
settings differ. **One background start (2026-12-03) wrote and saved default 1
over active 2 without reading first.** Three later starts wrote nothing, one
of them on 2. Trigger **open**.

### Backup files

The Windows software exports XML without USB transfer: `DeviceBackup` with
`DeviceSerial`, `DeviceType` octo, `Software` firmware, `DataVersion` 2, UTC
`Time`, `Title`, `Comment`, creator, `Hash` and `Data`.

- `Data/DeviceDataItem`: `Name` selects base64 `Data`. `settings` holds 1631 bytes, first byte zero on 2026-11-14, `03` on 11-27. `flash` holds names zero-padded to 1631 bytes.
- `Hash`: 64 bytes, base64. Two exports did not match SHA-512, SHA3-512 or BLAKE2b on either report, both orders or base64 text. Algorithm **open**.
- Import accepted a different serial, changed title or time. It refused a damaged hash, truncation or changed settings under the old hash without writing.
- Confirmed import wrote names even if unchanged, settings with their original profile number 0.9 s later, save 3.85 s later.

Coldplate exports an [empty
hash](../../crates/coldplate-proto/src/octo/backup.rs). Import of that into
the Windows software is untested. Coldplate checks report CRCs, not the hash,
so altered data with a new CRC can pass. Settings are required, names
optional, slot 25 is kept. Review lower powers and immediate signal actions.
After uncertain writes, reread both reports before saving.

### Beside the Linux driver

**Reported** by the kernel's `aquacomputer_d5next.c` (`aqc_raw_event`,
`aqc_read`) and its [own
repository](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon).

- **Reading `pwmN`, `tempN_offset` or `fanN_pulses`** fetches the whole settings report. In the external driver so do `pwmN_enable`, `pwmN_mode`, `pwmN_auto_channels_temp`, the curve files and an aquaero's `fanN_min` and `fanN_max`. It spaces these only from its own reports, 200 ms on aquaero, D5 NEXT, OCTO and QUADRO. Readings (`*_input`) and labels never fetch it.
- **Writing `pwmN`** sets output N's preset on OCTO, QUADRO and D5 NEXT, where `pwm1` is the pump. It acts only in power preset mode, and each write saves the whole settings. The external driver's `pwmN_enable` sets the mode. [aquaero](aquaero-protocol.md) differs.
- **“Virtual sensor N” in `sensors`** is a software sensor, shown as 0.01 °C whatever its unit.
- **Every control report refused:** an OCTO read and written about 18 times a second needed its power off and on ([issue 82](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/82#issuecomment-5598747631)). Whether unplugging USB is enough is unknown.

## Where other projects disagree

- **Power:** open-aqua reports presets clipped to limits, contrary to [measurements](#power-and-curves). aqdctl agrees on [followers](#followers).
- **Fan setup:** [issue 112](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/112) and the driver's QUADRO `quadro_contol.hexpat` agree with [our masks](#sensors-and-fans). [Out-of-tree PR 62](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/62) shifts both up one bit: `curveN_power_hold_min` sets boost and `curveN_start_boost` sets unknown `0x04`.
- **Empty header:** [streamdeck-aquacomputer](https://github.com/Avarios/streamdeck-aquacomputer) at `fd8cbae` reports about 148 rpm on QUADRO. The kernel driver README and [issue 7](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/7) suggest 0–12 V swings during PWM setup, unreproduced. Five isolated readings on empty OCTO output 8 at 11..100% gave 0 rpm and 12.15–12.16 V. They cannot exclude swings.

Flow control, signal output and RGBpx during alarms are open on
[#68](https://github.com/sknowledge1/Coldplate/issues/68).
