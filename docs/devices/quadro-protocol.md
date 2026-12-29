# QUADRO USB protocol

USB `0c70:f00d`. Coldplate **read** firmware 1034 (#142, #144), never wrote.
Other hardware evidence is **reported**. Assumptions follow the
[OCTO](octo-protocol.md).

- [open-aqua](https://github.com/lamba92/open-aqua) `ac7ca99` (Apache-2.0): 1033 #8 confirmed fans, temperatures and flow against the Windows software. Fan 1 mode 4 crashed settings reads (`1925e8b`). On 1034 fixed 100% failed (#2 Windows), verification failed (#11, #17 Linux). #17 involved 962 bytes and misplaced checksum (`183316a`).
- [aquacontrol](https://github.com/stefanriegel/aquacontrol) 1033, [acm-quadro](https://github.com/roadhero/acm-quadro) 1034 (MIT): writes, saves, power cuts, names
- [quadroctl](https://github.com/TimSC/quadroctl) (BSD-3-Clause): 1033 layout. [quadro-ctl](https://github.com/DanielRamosAcosta/quadro-ctl) `4b5cd91` (unlicensed, facts only): 1033 software sensor tests
- [leoratte](https://github.com/leoratte/aquacomputer-quadro-control) (GPL-3.0): 1028 layout and factory capture, source of the factory values below
- Kernel `aquacomputer_d5next` and [external repository](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon) (GPL-2.0-or-later): 1028/1032 limits, annotated captures. The external driver skips the status length check.

Interfaces, byte order and CRC-16/USB as on
[OCTO](octo-protocol.md#interfaces). Offsets include the ID at zero. Fields
are two-byte words unless noted, temperatures signed 0.01 °C, power 0.01%.

## Status report `0x01`

Interrupt IN about once per second. Coldplate and kernel accept ≥161 bytes,
through fan 4 speed. Later fields may be absent. Lengths:

- **165:** expected by open-aqua, firmware unknown
- **188:** kernel repository, 1028. `0xA4 + 2n`, labelled `pwm[4]`, held 2580, 5500, 2580, 2580, only fan 2 matching power. Byte `0xB8`, labelled brightness, held `0xFF`. Both meanings open.
- **220:** kernel notes 1032, aquacontrol, quadroctl, acm-quadro, [liquidctl](https://github.com/liquidctl/liquidctl) (GPL-3.0-or-later, firmware unspecified). #142 saw active profile byte 1 at `0xDB`. `0xA4 + 8n`: input offset (0.01 K), output offset, scale ×1000, requested output, mapped linearly to minimum..maximum (aquacontrol).

Fields:

- `0x03/0D/14/18`: serial (4 bytes), firmware, uptime and starts (4 bytes each). Ticks of 0.1 s assumed, 33068 → 3306.8 s in the 1028 capture
- `0x0F`: equals the settings checksum in a [1034 recording](https://github.com/sknowledge1/virtual_devices/tree/main/fixtures/quadro-1034)
- `0x34 + 2n`, `0x3C + 2n`: four physical and sixteen software temperatures, disconnected `0x7FFF`. Software unit bytes at `0x5C + n`
- `0x6C/6E`: 12 V supply (0.01 V), flow (0.1 l/h, kernel `fan5_input` unchanged in dL/h)
- `0x70 + 13n`, n=0..3: output, voltage (0.01 V), current (mA), power (0.01 W), rpm, flags byte at +12. One #144 probe matched the [aquaero](aquaero-protocol.md)

## Settings report `0x03`

Whole 961-byte HID feature via GET_REPORT and SET_REPORT.

- `0x01`: only structure `00 03` accepted (kernel notes, acm-quadro, leoratte)
- `0x03`, byte: [aquabus](#aquabus) address, 28 seen in #142/#144, 28/29 offered by the Windows software in #144. Mapping to aquaero slots open
- `0x06/08`: 10..1000 pulses/litre (kernel, factory 169), correction ±10% at 0.01%, signed (Windows software, simulated device; kernel notes, leoratte, [manual §9.2](https://aquacomputer.de/tl_files/aquacomputer/downloads/manuals/QUADRO_english.pdf))
- `0x0A + 2n`: four signed offsets ±15 K at 0.01 K (kernel)
- `0x18A/18B`: brightness byte 0..255 (factory 255), flags `0x0002` off (aquacontrol visual check)
- `0x3BD/3BF`: profile byte, checksum

The [OCTO flow sensor table](octo-protocol.md#flow-calibration) is unverified
on QUADRO. Aquabus slots, and whether stored pulses match the sensor selected
in the Windows software, are open on
[#68](https://github.com/sknowledge1/Coldplate/issues/68).

**Fans**, four records at `0x12 + 9n`, factory values also seen in #142:

- +0, byte: bit 0 holds minimum, 1 starts boost, factory `0x02`. The external driver reads one bit higher ([OCTO conflict](octo-protocol.md#where-other-projects-disagree))
- +1/+3/+5/+7: minimum 5%, maximum 100%, fallback 100%, chart maximum 2000 rpm

Without speed feedback, boost can hold 100% regardless of request (quadroctl).

**Controllers**, bases `0x37/8C/E1/136`, 85 bytes each including the mode byte
before (aquacontrol, kernel notes, leoratte), factory values in parentheses:

- −1, byte: 0 preset, 1 target, 2 curve, 3..6 follow fans 1..4 (0). From leoratte, fan 2 mode 5 in aquacontrol backup
- +0/+2/+4: preset (100%), source 0..3 physical, 4 flow, 5..20 software, `0xFFFF` none (none), target (35 °C)
- +6/+8/+10/+12/+14/+16 decimal: P (1400), I (1200), D (0), reset 0.1 s (4 s, leoratte D2), hysteresis 0.01 K (0.20 K), unknown (1)
- +0x12, +0x14+2i, +0x34+2i: startup temperature, temperature and output of points i=0..15

In #142, presets 0.00/20.00/50.20/20.00% matched earlier status and startup
was 28 °C. Mode, source, target, PID, reset and hysteresis matched factory.

### RGBpx

Eight records at `0x18D + 70n`, from [aquacontrol
captures](https://github.com/stefanriegel/aquacontrol/blob/428bcd7388c4c95f73bbfee78aaa73ea74a47eba/docs/led-layout.md)
of individual changes. Ranges can overlap within [90 LEDs, manual §§5.8 and
11](https://aquacomputer.de/tl_files/aquacomputer/downloads/manuals/QUADRO_english.pdf).
Priority is unknown. Manual §11.4 allows up to eight controllers with
identical settings.

- +0/+1/+2, bytes: strip 0, zero-based first LED, count (assumed from displayed ranges and OCTO)
- +3, byte: effect. 0 seen unused, 1 single colour, `0x12` switch
- +4: switch flags 1 fade, 2 blink, `0x4000` source brightness
- +6: source 0 input 1, 1..3 inputs 2..4 (assumed), 4 flow, `0xFFFF` none
- +10/+12: signed limits, whole °C or l/h
- +22/+26: count, signed thresholds (first two reported, rest assumed). A switch needs 1..5, increasing within limits
- +46+4i: six colours. Hue word 0..1535, saturation and value bytes 0..255. Single uses the first, switch one more than thresholds

[A 1028
report](https://github.com/leoratte/aquacomputer-quadro-control/blob/1bfbe3d4400b329264bd6e1b6ca4ce6ddef4f41f/data/data-fan1-100.bin)
and [a 1033
report](https://github.com/stefanriegel/aquacontrol/blob/428bcd7388c4c95f73bbfee78aaa73ea74a47eba/tests/fixtures/settings_live.bin)
show the same two layouts, both with source `0xFFFF`, bytes 10 and 15 at
+8/+9, words 100 at +12 and +18 and zero elsewhere:

- **Empty slot:** +1/+2/+3 are 0, 1, 0. +14/+15/+21 are 1, 100, 100. +46..49 zero
- **Single colour:** +1/+2/+3 are start, count, 1. +14/+15/+21 are 0, 255, 255. +46..49 first colour

Some unused slots retain old colours and flags, such as slot 4's blinking
record in factory slot 8. Leave them alone.

[Factory
settings](https://github.com/leoratte/aquacomputer-quadro-control/blob/1bfbe3d4400b329264bd6e1b6ca4ce6ddef4f41f/data/default.bin)
and the 1028 report show four animations. Names, controls and limits are
inferred from [OCTO](octo-protocol.md#rgbpx), untested on QUADRO. Flags at +4,
byte at +15, signed words from +22, colours:

- `03` Rotating rainbow: 0, 255. Speed and range 0..100. No colours
- `04` Blinking: 6, 100 or 255. Speed 1..100, fixed count 2 or 5. Background, then that many
- `08` Scanner: 0, 100 or 255. Speed and smoothing 0..100, width 1..100. Background, then two
- `0B` Colour sequence: 0 with 255, or 8 with 100. Speed 1..100, smoothing 0..100, fixed 1 and 6, change speed 1..100. Six

All have source `0xFFFF`, filters 15 and 25, and curves at +10 and +16 mapping
0..1000 to 1..255, except +15 as above. Unused words are zero, unused colours
red (0, 255, 255). Coldplate edits only exact matches: factory controller 5,
with invalid hue 2000, stays read-only.

#### Templates

**Assumed:** an added or changed effect is a whole template, keeping +0..2 on
a change. Removal writes the empty slot. Only seen: from the factory to the
1028 report, slot 1 went from rotating rainbow to single colour on the same
LEDs, +3..69 then matching that layout and 46 of 70 bytes equal in both. Slot
7 went from a dormant record to the empty slot. No single step was observed.

- 1028 report: single colour slot 1, scanner 2, colour sequence 3, blinking 4 (five colours), empty 7
- 1033 report: colour switch slot 1 (input 1, 20..70 °C, thresholds 35 and 45), empty 3–6
- Factory: rotating rainbow slot 1

Open: animation templates on firmware other than 1028, the switch on other
than 1033.

### aquabus

**When connected by aquabus, the aquaero controls the outputs.** The QUADRO
stores USB writes without acting on them (driver #113, CoolerControl #607,
#142 output mismatch). Whether an aquaero 4 can control a QUADRO is unconfirmed.
Change the address alone, between 28 and 29.

At address 28, one unit's fans 1–4 read the same as [aquaero fans
5–8](aquaero-protocol.md) (#144, #68). The window compares them with aquaero 5
or 6 fans 5–8 and 9–12 over five readings: at least one turning, speeds within
10 rpm or 1 %, voltages within 0.1 V. **Matching readings cannot confirm a
connection.** Open: fans 9–12 on hardware, address 29, a second QUADRO, an
aquaero 4.

## Names report `0x08`

1013-byte feature, structure `00 03`, 42 slots at `3 + 24n`, 23 ASCII
characters maximum, checksum at 1011 (aquacontrol, acm-quadro, quadroctl,
which counts from 1).

Slots from zero: 0..3 fans, 8..15 LED controllers, 16 flow, 17..20
temperatures, 23 strip, 24..39 software sensors. Preserve 4..7 (empty), 21..22
and 40..41.

## Comparing backups from the Windows software

The [acm-quadro
reader](https://github.com/roadhero/acm-quadro/blob/ffa946fe8f62a37fbb24977c728dbb78687136b0/Sources/QuadroKit/Backups.swift#L347-L395)
describes a UTF-8 XML `DeviceBackup` with `DeviceType` (`quadro`),
`DeviceSerial`, `Software` (firmware) and two base64 items under `Data`.
Coldplate accepts up to 8 KiB, with or without a BOM. No QUADRO export seen.

- `settings`: 961-byte `0x03` report, then 52 zero bytes
- `flash`: 1013-byte `0x08` names report
- First byte 0 is read as the report ID, as in [OCTO exports](octo-protocol.md#backup-files)
- Byte `0x3BD`: a difference warns of another profile, meaning unverified

The meaning of `DataVersion` and the outer `Hash` are unverified. **Never
apply XML or use it for undo.**

## Saving

Coldplate's writes are untested on hardware. It sends the whole report with
unedited bytes preserved, compares every byte on read-back, then after 3.8 s
sends feature `02 00 00 00 02 00 00 00 00 34 C6`, the form open-aqua and
aquacontrol send. **Persistence remains unproven:**

- **1028:** leoratte output save, power loss untested
- **1033:** aquacontrol feature save survived a power cut (starts 220 → 221). LEDs waited for the save despite correct read-back.
- **1034:** acm-quadro output save persisted. #144 descriptor lists `0x02` only as 11-byte output alongside input `0x01` (220), features `0x03` (961) and `0x08` (1013).
- **Unspecified:** kernel `aqc_send_ctrl_data` sends an immediate feature save, persistence unknown

**Any output could drive a pump.** Minimum, maximum, fallback, preset or curve
below 20%, or disabling hold minimum, needs confirmation of every affected
output, followers included (`--force` in `coldplatectl`). Check the settings a
mode change activates and the users of calibrated inputs, also on restore.

The [service](../06_architecture.md) writes only what was reviewed, for the
same serial, firmware, profile and start. Settings and names are reviewed and
undone separately, and writing either clears every client's reviews. Undo is
offered only while the QUADRO still shows the state last written. RGBpx
changes one slot at a time.

- **JSON restore** needs the same device, firmware and profile. It leaves names and address alone, and RGBpx needs matching layouts.
- **Raw restore** keeps the address unless `--file-address`, which allows no other change. Unknown differences need `--unknown-bytes` or a [matching dump](../01_user-guide.md).
- **Automatic curves** use the [OCTO generator](octo-protocol.md#automatic-curves), step rounded down to 0.01 K where the last point would pass 110 °C. Match with the Windows software ([manual §10.3](https://aquacomputer.de/tl_files/aquacomputer/downloads/manuals/QUADRO_english.pdf)) and restart behaviour on QUADRO are unverified.

## Software sensor packet `0x04`

67 bytes on interface 0, bulk OUT `0x02`. Each packet replaces all 16
readings, without a save. Coldplate sends temperatures only.

- 0, 1..32: ID, sixteen temperatures (`0x7FFF` off)
- 33..48: unit bytes 0 off, 3 temperature, 5 percent, 7 power (kernel notes)
- 49..64, 65..66: sixteen `0x64`, CRC over 1..64

quadro-ctl reports hidraw EPIPE and one detach requiring re-enumeration.
Claiming without detaching worked. **After 5–10 s without renewal, status
cleared and fans used fallback** (OCTO 15 s). A sweep confirmed curve sources
5..12. Failure for 13..20 is unproven, Coldplate accepts them.

The service sends only with a status at most 3 s old and an available profile.
It truncates to 0.01 °C and excludes remote sources and the QUADRO's own
software sensors. Losing all inputs clears the slots. Removing the last
assignment lets them expire.
