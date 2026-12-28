# QUADRO USB protocol

USB `0c70:f00d`. Coldplate **read** firmware 1034 (#142, #144), never wrote.
Other hardware evidence is **reported**. Assumptions follow the [OCTO](octo-protocol.md).

| Source | Firmware and evidence |
|---|---|
| [open-aqua](https://github.com/lamba92/open-aqua) `ac7ca99` (Apache-2.0) | 1033 #8 confirmed fans, temperatures and flow against the Windows software. Fan 1 mode 4 crashed settings reads (`1925e8b`). On 1034 fixed 100% failed (#2 Windows), verification failed (#11, #17 Linux). #17 involved 962 bytes and misplaced checksum (`183316a`). |
| [aquacontrol](https://github.com/stefanriegel/aquacontrol), [acm-quadro](https://github.com/roadhero/acm-quadro) (MIT) | 1033 and 1034 respectively, writes, saves, power cuts and names |
| [quadroctl](https://github.com/TimSC/quadroctl) (BSD-3-Clause), [quadro-ctl](https://github.com/DanielRamosAcosta/quadro-ctl) `4b5cd91` (unlicensed, facts only) | 1033 layout and software sensor tests respectively |
| [leoratte](https://github.com/leoratte/aquacomputer-quadro-control) (GPL-3.0) | 1028 layout and factory capture |
| Kernel `aquacomputer_d5next` and [external repository](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon) (GPL-2.0-or-later) | 1028/1032 limits, annotated captures. External driver skips status length check. |

## Find it here

| Question | Section |
|---|---|
| A reading | [Status report `0x01`](#status-report-0x01) |
| A setting | [Settings report `0x03`](#settings-report-0x03), [per fan](#per-fan-setup), [per controller](#per-channel-controller) |
| LED effects | [RGBpx](#rgbpx), [animated effects](#animated-effects), [templates](#templates) |
| Address and aquaero | [aquabus](#aquabus) |
| Names | [Names report `0x08`](#names-report-0x08) |
| How a change is saved | [Saving](#saving) |
| Sending software sensors | [Software sensor packet `0x04`](#software-sensor-packet-0x04) |
| Backups from the Windows software | [Comparing them](#comparing-backups-from-the-windows-software) |

## Interfaces and checksum

As on [OCTO](octo-protocol.md#interfaces), vendor interface 0 carries software sensors on
bulk OUT `0x02`. HID interface 1 carries other reports.
Offsets include ID at zero. Words are big-endian, two bytes.
CRC-16/USB excludes ID and final two checksum bytes.
Temperatures use signed 0.01 °C and power uses 0.01% unless specified.

## Status report `0x01`

Interrupt IN about once per second. Coldplate and kernel accept ≥161
bytes through fan 4 speed. Omit absent fields.

| Bytes | Evidence and length-specific offsets |
|---|---|
| 165 | open-aqua expects this length, firmware unknown |
| 188 | Kernel repository, 1028. `0xA4 + 2n` labelled `pwm[4]` held 2580, 5500, 2580, 2580. Only fan 2 matched power. Byte `0xB8` labelled brightness held `0xFF`. Both meanings open. |
| 220 | Kernel notes 1032, aquacontrol, quadroctl, acm-quadro, [liquidctl](https://github.com/liquidctl/liquidctl) (GPL-3.0-or-later, firmware unspecified). #142 saw active profile byte 1 at `0xDB`. At `0xA4 + 8n` four words give input offset (0.01 K), output offset, scale ×1000 and requested output. Device maps request linearly to minimum..maximum (aquacontrol). |

| Offset | Field |
|---|---|
| `0x03/0D/14/18` | Serial (4 bytes), firmware, uptime and starts (4 bytes each). Assumed 0.1 s ticks, 33068 → 3306.8 s in 1028 capture. |
| `0x34 + 2n`, `0x3C + 2n` | Four physical and sixteen software temperatures, disconnected `0x7FFF`. Software unit bytes at `0x5C + n`. |
| `0x6C/6E` | 12 V supply (0.01 V), flow (0.1 l/h, kernel `fan5_input` unchanged in dL/h) |
| `0x70 + 13n`, n=0..3 | Five words give output power, voltage (0.01 V), current (mA), electrical power (0.01 W), rpm. Flags byte +12. One #144 probe matched the [aquaero](aquaero-protocol.md#devices-on-aquabus). |

## Settings report `0x03`

Whole 961-byte HID feature via GET_REPORT and SET_REPORT.
Factory values below come from leoratte.

| Offset | Field |
|---|---|
| `0x01/03` | Only structure `00 03` accepted (kernel notes, acm-quadro, leoratte). Address byte 28 seen in #142/#144. The Windows software offered 28/29 in #144. Mapping to aquaero slots open. |
| `0x06/08` | 10..1000 pulses/litre (kernel, factory 169), correction ±10% at 0.01%, signed assumed (kernel notes, leoratte, [manual §9.2](https://aquacomputer.de/tl_files/aquacomputer/downloads/manuals/QUADRO_english.pdf)) |
| `0x0A + 2n` | Four signed offsets ±15 K at 0.01 K (kernel) |
| `0x18A/18B` | Brightness byte 0..255 (factory 255), flags word `0x0002` off (aquacontrol visual check) |
| `0x3BD/3BF` | Profile byte, checksum word |

The [OCTO table](octo-protocol.md#flow-calibration) of flow sensors is unverified on QUADRO. Coldplate writes any rate within limits.
Aquabus slots, and whether stored pulses match the sensor selected in the Windows software, are open on [#68](https://github.com/sknowledge1/Coldplate/issues/68).

### Per-fan setup

Four records at `0x12 + 9n`, n=0..3. All matched factory in #142.

| Offset | Field | Factory |
|---|---|---|
| +0 | Flags byte. Bit 0 holds minimum, 1 starts boost. External driver reads one bit higher ([OCTO conflict](octo-protocol.md#where-other-projects-disagree)). `get` shows other bits in hex. | `0x02` |
| +1/+3/+5/+7 | Minimum, maximum, fallback and chart maximum rpm | 5%, 100%, 100%, 2000 |

Without speed feedback, boost can hold 100% regardless of request (quadroctl).

### Per-channel controller

Four 85-byte records including mode, bases `0x37/8C/E1/136` immediately after mode
(aquacontrol, kernel notes, leoratte).

| Offset | Field | Factory |
|---|---|---|
| −1 | Mode byte 0 preset, 1 target, 2 curve, 3..6 follow fans 1..4 (leoratte, fan 2 mode 5 in aquacontrol backup) | 0 |
| +0/+2/+4 | Preset, source (0..3 physical, 4 flow, 5..20 software, `0xFFFF` none), target | 100%, none, 35 °C |
| +6/+8/+10/+12/+14/+16 decimal | P, I, D, reset (0.1 s, leoratte D2), hysteresis (0.01 K), unknown | 1400, 1200, 0, 4 s, 0.20 K, 1 |
| +0x12, +0x14+2i, +0x34+2i | Startup temperature, point temperature and output i=0..15 | |

In #142 presets 0.00/20.00/50.20/20.00% matched earlier status.
Startup was 28 °C. Mode, source, target, PID, reset and hysteresis matched factory.

### RGBpx

Eight controllers at `0x18D + 70n`.
[aquacontrol captures](https://github.com/stefanriegel/aquacontrol/blob/428bcd7388c4c95f73bbfee78aaa73ea74a47eba/docs/led-layout.md) show individual changes.
Ranges can overlap within [90 LEDs, manual §§5.8 and 11](https://aquacomputer.de/tl_files/aquacomputer/downloads/manuals/QUADRO_english.pdf).

| Offset | Field |
|---|---|
| +0/+1/+2 | Strip 0, zero-based first LED, count (bytes, assumed from displayed ranges and OCTO) |
| +3/+4 | Effect byte 0 seen unused, 1 single colour, `0x12` switch. Switch flags 1 fade, 2 blink, `0x4000` source brightness. |
| +6 | Source 0 input 1, 1..3 inputs 2..4 (assumed), 4 flow, `0xFFFF` none. Changes only between temperature inputs. |
| +10/+12 | Signed limits, whole °C or l/h. Limits and source filter preserved. |
| +22/+26 | Count then signed threshold array (first two reported, rest assumed). Switch requires 1..5 increasing within limits. |
| +46+4i | Six colours. Hue word 0..1535, saturation and value bytes 0..255. Single uses first, switch uses threshold count plus one. |

[A 1028 report](https://github.com/leoratte/aquacomputer-quadro-control/blob/1bfbe3d4400b329264bd6e1b6ca4ce6ddef4f41f/data/data-fan1-100.bin)
and [a 1033 report](https://github.com/stefanriegel/aquacontrol/blob/428bcd7388c4c95f73bbfee78aaa73ea74a47eba/tests/fixtures/settings_live.bin)
show the same two layouts.

| Bytes | Empty slot | Single colour |
|---|---|---|
| +1/+2/+3 | 0, 1, 0 | Start, count, 1 |
| +14/+15/+21 | 1, 100, 100 | 0, 255, 255 |
| +46…49 | All zero | First colour |

Both have source `0xFFFF`, filter bytes 10 and 15 at +8/+9,
and words 100 at +12 and +18. All remaining bytes must be zero.
Some unused slots retain old colours and flags. Leave them alone.
Ranges include other effects. Slot priority remains unknown.
The samples show no slot number.
Factory slot 8 keeps slot 4's blinking record, unused.
[Manual §11.4](https://aquacomputer.de/tl_files/aquacomputer/downloads/manuals/QUADRO_english.pdf)
allows up to eight controllers with identical settings.

#### Animated effects

[Factory settings](https://github.com/leoratte/aquacomputer-quadro-control/blob/1bfbe3d4400b329264bd6e1b6ca4ce6ddef4f41f/data/default.bin)
and the 1028 report show four more layouts. Names, controls and limits
are inferred from [OCTO](octo-protocol.md#rgbpx), untested on QUADRO.

| Effect | Flags at +4, byte at +15 | Signed words from +22, in order | Editable colours |
|---|---|---|---|
| `03` Rotating rainbow | 0, 255 | Speed and colour range 0..100 | None |
| `04` Blinking | 6, 100 or 255 | Speed 1..100, fixed count 2 or 5 | Background then that many colours |
| `08` Scanner | 0, 100 or 255 | Speed and smoothing 0..100, width 1..100 | Background then two colours |
| `0B` Colour sequence | 0 with 255, or 8 with 100 | Speed 1..100, smoothing 0..100, fixed 1 and 6, change speed 1..100 | Six |

| Required match | Values preserved |
|---|---|
| Source and filters | `0xFFFF`, 15 and 25 |
| Curves at +10 and +16 | 0..1000 maps to 1..255, except +15 as above |
| Unused parameter words and colours | Zero words and red (0, 255, 255). Invalid hues leave the whole slot read-only, including factory controller 5 with hue 2000. |

#### Templates

| Record | Source and use |
|---|---|
| Change | Seen: from the factory to the 1028 report, slot 1 went from rotating rainbow to single colour on the same LEDs. Its +3..69 then matched the single-colour layout; 46 of its 70 bytes were equal in both. Slot 7 went from a dormant record to the empty slot. No single step was observed. |
| Writes | Assumed: an added or changed effect is a whole template below, keeping +0..2 on a change. Removal writes the empty slot. |
| Single colour | 1028 report slot 1 |
| Empty slot | 1028 report slot 7, and 1033 slots 3–6 |
| Colour switch | 1033 report slot 1: input 1, 20..70 °C, thresholds 35 and 45 |
| Rotating rainbow | Factory slot 1 |
| Blinking | 1028 report slot 4, five colours |
| Scanner | 1028 report slot 2 |
| Colour sequence | 1028 report slot 3 |
| Open | Animation templates on firmware other than 1028, and the switch on firmware other than 1033 |

### aquabus

When connected by aquabus, the aquaero controls the outputs.
Whether an aquaero 4 can control a QUADRO this way is unconfirmed.
The QUADRO stores USB writes without acting on them (driver #113, CoolerControl #607, #142 output mismatch).
With aquaero 4/5/6 on USB, the window's settings reviews, `restore --apply` and
`quadro status` warn. Change `aquabus.address` alone between 28 and 29.

| Fan readings | Comparison |
|---|---|
| Seen | One unit at address 28, in #144 and #68: QUADRO fans 1–4 read the same as [aquaero fans 5–8](aquaero-protocol.md#devices-on-aquabus). |
| Window | Compares QUADRO fans 1–4 with aquaero 5 or 6 fans 5–8 and 9–12 in order over five readings. |
| Match | At least one fan turning. Speeds within 10 rpm or 1 %, voltages within 0.1 V where both report one. Only unique matches on both sides appear. |
| Shown | The QUADRO **Fans** and **System** pages, its settings reviews and the aquaero's fan rows. Matching readings cannot confirm a connection. |
| Open | Fans 9–12 remain unverified on hardware. No confirmed mapping for address 29, a second QUADRO or an aquaero 4. |

## Names report `0x08`

1013-byte feature, structure `00 03`, 42 slots at `3 + 24n`,
23 ASCII characters maximum, checksum at 1011 (aquacontrol,
acm-quadro, quadroctl). quadroctl counts from 1.

| Slots from zero | Names |
|---|---|
| 0..3, 8..15, 16, 17..20, 23, 24..39 | Fans, LED controllers, flow, temperatures, strip, software sensors |
| 4..7, 21..22, 40..41 | Slots 4..7 empty. The window preserves all eight and can change the other 34. |

## Comparing backups from the Windows software

The [acm-quadro reader](https://github.com/roadhero/acm-quadro/blob/ffa946fe8f62a37fbb24977c728dbb78687136b0/Sources/QuadroKit/Backups.swift#L347-L395)
describes a UTF-8 XML `DeviceBackup`. Accept up to 8 KiB, with or without a BOM.
Match `DeviceType` (`quadro`), `DeviceSerial` and `Software` (firmware).
Read exactly two base64 items under `Data`. Check both IDs, structures and checksums.

| Item | Expected bytes |
|---|---|
| `settings` | 961-byte `0x03` report followed by 52 zero bytes |
| `flash` | 1013-byte `0x08` names report |
| First byte 0 | Read as the report ID before the checks. A guard: [OCTO exports](octo-protocol.md#backup-files) began with 0 or the ID. No QUADRO export seen |
| Byte `0x3BD` | Compared with the current settings for equality only. A difference warns of another profile. Meaning unverified |

Show the numeric `DataVersion` if present. Its meaning and the outer `Hash`
are unverified. Only compare shared settings and the address. Count other
differing settings bytes. Never apply XML or use it for undo.

## Saving

See [selection and service use](../10_command-line.md#before-any-change).

| Stage | Checks |
|---|---|
| Review | Warn writes untested. [Service](../06_architecture.md) checks both serials, firmware, power-up count, available profile and unchanged reviewed report. |
| Names and settings | Tracked separately. Writing either one clears both reviews for every client. |
| Undo pair | Staged before writing, per serial, firmware, profile and report. The previous report is offered only while the QUADRO shows the staged or last confirmed after-state. |
| Window, `restore --apply` | Reject loops, reversed limits, targets or curves without sources and non-increasing curve temperatures on affected outputs. Edited LED ranges must fit. |
| Pump risk | Any output could drive a pump. Minimum, maximum, fallback, preset or curve below 20%, or disabling hold minimum, needs `--force`. Check activated settings on mode changes and active users of calibrated inputs. Window asks for every affected output including followers. Apply to changed restore values too. |
| Add, change, duplicate or remove | Change one slot alone. A duplicate adds the original range and raw HSV to an empty slot. The service adds a [template](#templates), changes a recognised effect on the same LEDs and removes a unique one. Check the [70-byte layouts](#rgbpx) on both sides. Retain names and slot order. Undo uses the exact inverse, or the service's kept report when it differs only in that slot. Both need the same device, firmware and profile. |
| Automatic curve | The Windows software generates curves from start and end points ([manual §10.3](https://aquacomputer.de/tl_files/aquacomputer/downloads/manuals/QUADRO_english.pdf)). **Automatic Setup** writes all 16 points and startup with the [OCTO generator](octo-protocol.md#automatic-curves). Round the step down to 0.01 K where the last point would pass 110 °C. Matching values and restart behaviour on QUADRO are unverified. |
| Copy an effect | Copy a recognised switch or animation into an empty slot. Only the first LED and count may differ from the source. Hardware copies remain untested. |
| JSON restore | Check device, firmware, profile, demo flag and checksum. Only known fields. Leave names and the address alone. RGBpx needs matching layouts. Check source units, limits and threshold count on switches. Match flags, curves and colour count on animated effects. |
| Raw restore | Preserve address unless `--file-address`. Same move limits, all other non-checksum bytes identical for moves. List both values for each unknown difference. Apply requires `--unknown-bytes` unless [dump matches](../10_command-line.md#before-any-change). |
| Either restore | Reject out-of-range pulses, corrections and offsets unless already present. |
| Write | The window preserves unedited bytes except checksum. Compare every byte on read-back. |
| Save | After 3.8 s send feature `02 00 00 00 02 00 00 00 00 34 C6`, the form open-aqua and aquacontrol send, unless `restore --no-save`. Always save names. The service and `restore` compare the device, profile and written report before and after. Persistence remains unproven. |
| Answer | After the read-back of a settings write the service sends `quadro-written`, then waits and saves. **Fans** shows the new values, a disk marks the QUADRO, and the next change can be prepared. The service takes no other request for this QUADRO, and the window keeps **Review Changes** grey, until the final answer and the names have arrived. A failed save drops a prepared change. |

| Firmware | Persistence evidence |
|---|---|
| 1028 | leoratte output save, power loss untested |
| 1033 | aquacontrol feature save survived power cut (starts 220 → 221). LEDs waited for save despite correct read-back. |
| 1034 | acm-quadro output save persisted. #144 descriptor lists `0x02` only as 11-byte output alongside input `0x01` (220), features `0x03` (961) and `0x08` (1013). |
| Unspecified | Kernel `aqc_send_ctrl_data` sends immediate feature save, persistence unknown |

## Software sensor packet `0x04`

Service claims interface 0 without detaching. Each 67-byte packet replaces
all 16 readings. Temperatures only, no save.

The service sends only with a status at most three seconds old, after
checking the firmware and an available profile. It truncates to
hundredths of °C. Remote sources and the QUADRO's own software sensors
are excluded. Losing all inputs clears the slots. Removing the last
assignment lets them expire.

| Bytes | Value |
|---|---|
| 0, 1..32 | ID, sixteen temperatures (`0x7FFF` off) |
| 33..48 | Unit bytes 0 off, 3 temperature, 5 percent, 7 power (kernel notes) |
| 49..64, 65..66 | Sixteen `0x64`, CRC over 1..64 |

quadro-ctl reports hidraw EPIPE and one detach requiring re-enumeration.
Claiming directly worked. After 5–10 s without renewal, status cleared
and fans used fallback (OCTO 15 s). A sweep confirmed curve sources
5..12. Failure for 13..20 is unproven. Coldplate accepts 5..20.
