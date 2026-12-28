# high flow NEXT USB protocol

Meter `0c70:f012`, no fans or selectable profiles.
Hardware readings are **reported**. Coldplate has no hardware write test.
Unless named otherwise, facts come from [aqdctl](https://github.com/detrophy/aqdctl) `7283d18`,
one meter on firmware 1017. aqdctl read the device and checked writes
against recordings and reports. It never wrote to the meter.

| Source | Evidence |
|---|---|
| aqdctl | **Recorded** USB writes from the Windows software. **Read** single-setting changes or Linux comparisons. **Decoded** plausible fields without observing a change. |
| [HighFlowNext](https://github.com/Bergmann89/HighFlowNext) `c50dc59` (MIT) | `doc/SPECIFICATION`, code and four device reports in `tests/assets` |
| [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) `9e2d677` (MPL-2.0) | `HighFlowNext.cs`, alarm byte |
| [aquapx](https://github.com/hirparak/aquapx) `5810f1e` | `re/PROTOCOL.md`, LED records |
| [hwmon](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon) | Field names [#8](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/8), readings [#33](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/33), [#35](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/35), [PR 34](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/34) and [PR 36](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/36). No example with flow corrections applied. |

## Find it here

| Question | Section |
|---|---|
| A reading | [Status report `0x01`](#status-report-0x01) |
| A setting | [Settings report `0x03`](#settings-report-0x03): [display](#display), [sensors and flow](#sensors-and-flow), [RGBpx](#rgbpx), [system](#system) |
| Alarm and signal modes that can cut power | [Alarms and signal output](#alarms-and-signal-output) |
| How a change is saved | [Saving](#saving) |
| Commands, some cannot be undone | [Output report `0x02`](#commands-output-report-0x02) |
| What still needs a real meter | [Open checks](#open-checks) |

## Reports

HID descriptor sizes include ID at byte zero. Words are big-endian,
two bytes. The only HID endpoint is interrupt IN.
Output uses SET_REPORT control transfers. Recordings show idle vendor
bulk IN `0x81` and OUT `0x02`.

| ID | Kind | Bytes | Contents |
|---|---|---|---|
| `0x01` | Input | 164 | Status about once per second |
| `0x02` | Output | 11 | Commands, CRC |
| `0x03` | Feature | 682 | Settings, CRC |
| `0x08` | Feature | 773 | Names, CRC |
| `0x0C` | Feature | 1025 | Display image |

Recorded [CRC-16/USB](octo-protocol.md#checksum) excludes ID and final two checksum bytes.
All settings and names reads passed.

## Status report `0x01`

`coldplatectl highflow --serial NUMBER status` prints the report it checks
against the USB serial number and running firmware.
Without `--serial`, a single meter can be read even if it lacks a USB serial number.

Coldplate accepts ≥117 bytes through alarms. Missing readings use `0x7FFF`.
Two Linux reports on firmware 1017 show [33 l/h](https://github.com/sknowledge1/Coldplate/issues/68#issuecomment-7933367564)
and [179 l/h](https://github.com/sknowledge1/Coldplate/issues/68#issuecomment-7952510434).
Flow and internal temperature matched Linux in all 24 samples.
Both meters lacked an external reading. Both flow words agreed.
aqdctl compared eleven consecutive reports with the kernel’s
`aquacomputer_d5next` driver. Temperatures use signed 0.01 °C,
flow 0.1 l/h and conductivity 0.1 µS/cm throughout.

| Offset | Field | Linux |
|---|---|---|
| `0x03/0D` | Serial halves `AAAAA-BBBBB`, firmware 1017 | |
| `0x51/53` | Flow before and after the owner's corrections (FlowWithoutUserCompensation and Flow per #8). In [aqdctl's later recording](https://github.com/detrophy/aqdctl/commit/028dda052a) on 1017, `0x53` matched `0x51` plus the correction interpolated from `0x031` within 0.1 l/h in all 42 reports after a calibration write. Outside the first and last point **open**. `coldplatectl highflow status` shows `0x53` only when different. | `fan1_input` first |
| `0x55/57` | Internal/external temperatures including offsets. Absent external sensor gives `0x7FFF`. | `temp1_input`, `temp2_input` (no data when absent) |
| `0x59` | Quality in 0.01%. Fraction = (zero point − conductivity)/(zero point − full point). Predicted 85.48%, reported 85.49%. | `fan2_input` 10000 at 100% (#33) |
| `0x5B` | Dissipated power, signed W. Decoded zero without external sensor, matching display. | `power1_input` unsigned. Negative values would appear huge. Missing sensor produced 4294967235 (−61, no data). |
| `0x5F` | Conductivity | `fan3_input` unchanged despite nS/cm label |
| `0x61/63` | Supply and USB 5 V, 0.01 V | `in0_input`, `in1_input` |
| `0x65/69/6D` | Four bytes each. Litres (+1 in 10 s), impulses (≈666/l, 38.2/s at 206 l/h), seconds since reset (+1/s). Matched the Windows software. | |
| `0x74` | Alarm byte per LibreHardwareMonitor. Masks `02/04/08/10` hex for flow/internal/external/quality. Untested against raised alarms. Current or latched since startup as on [OCTO](octo-protocol.md#status-report-0x01) remains open. | |

Power looks like a magnitude. All fitted-sensor examples were positive.
With external colder, #33 gave 152 W at 25.5/26.1 °C and #35 gave
108 W at 27.2/27.7 °C. With external warmer, PR 34 gave 4 W at
25.91/25.86 °C and 76–79 W near 25.38/25.07 °C.
In #35 a VM showed power approaching zero as temperatures converged.
Negative values remain unconfirmed.

### Unused status fields

Decoded at best. Names below come from #8, flow measurements from PR 34.

| Offset | Observations |
|---|---|
| `0x07/0B` | Unknown 1000 and 100 |
| `0x14` | Uptime in 0.1 s, four bytes. Rose 10 per second in a 1017 recording |
| `0x18` | Possible start count, four bytes (246) |
| `0x23..2E`, `0x2F..3E` | Fluctuating raw values perhaps, then eight `0x7FFF` (software sensors?) |
| `0x47` | FlowRaw, possibly four-byte period including fluctuating low half at `0x49`. About 44000 at 102 l/h, 20700 at 216 l/h. |
| `0x4B/4F` | FlowCalibration 1603–1610, signed SensorDiff −5 at 102 l/h and −31..−32 at 216 l/h |
| `0x5D` | ConductivityUncompensate 349–351 against 345–349 at `0x5F`. Possibly uncompensated. |
| `0x79`, `0x7E..83` | CurrentProfile byte 1, then unknown range |
| `0x94..9B` | Both temperatures with offsets and both 5 V readings repeated |

## Settings report `0x03`

Coldplate accepts only `00 01` at bytes 1–2, seen throughout.
Structure version **assumed** from OCTO’s `00 02`.
The Windows software changes cached settings without rereading.
Coldplate uses GET_REPORT, edits requested bytes and CRC, writes the
whole report with SET_REPORT and reads back.
A recorded +1.00 °C internal change appeared after 0.83 s,
3 s before save.

Restore lists both values for each unknown byte difference.
Applying needs `--unknown-bytes` unless [the dump matches](../10_command-line.md#before-any-change).
All force rules apply to changed restore values.

### Saving

Recordings of the Windows software show one save 3.62–3.84 s after
the last settings change, none after names. Coldplate waits 3.8 s for settings unless
told to skip saving. It always saves names because of
[OCTO power-loss evidence](octo-protocol.md#names-and-power-loss). No immediate effect was observed.
Persistence and the need to save names remain **assumptions**.

After the read-back the service sends `settings-written`, then waits and
saves. **Display**, **RGBpx** and **Names** then show the new values and
take the next change, with **Review Changes** grey until the final answer.
A failed save drops a prepared change. All other pages stay locked.

The service keeps the previous report until it verifies the save.
If the live report matches an unconfirmed alarm or monitoring change,
the service refuses unrelated writes, including names. A reviewed
correction must replace each unconfirmed value. The service keeps
both reports if the correction also loses its reply.

Coldplate compares every byte after writing and around the save. Alarm
limits are checked again on fresh readings. A monitoring change checks
all enabled alarms and both flows. A volume reset is sent once, without
a save. JSON restores skip the aquabus address and USB current.

The window and `coldplatectl` send the same service requests for JSON
page restores. The service answers them during its start delay. Only
raw restores write directly, under the device lock.

### Display

Read fields below are bytes except the page mask and chart words.

| Offset | Options |
|---|---|
| `0x003/004` | 0 °C, 1 °F. Flow and volume 0 litres, 2 US gallons. The Windows software offers and records only these volume codes. Coldplate skips 1. |
| `0x006` | Page interval 3..60 s, 61 stops rotation. Re-enabling writes 60. |
| `0x009` | Bit n−1 selects page n. Pages 1–8 logo, flow, internal, external, conductivity, quality, volume, power. 9–12 flow/internal, conductivity/quality, both temperatures, flow/volume. 13–16 charts 1–4. Read from single-page images, page 4 recorded. Coldplate refuses disabling the last page as a precaution. |
| `0x00F/010` | Active/idle brightness 0 high, 1 medium, 2 low. Idle also 3 off (recorded). |
| `0x015` | Hex flags 01 upside down, 02 unknown, 04 invert, 08 invert half-time against wear, 10 disable keys, 20 lock menu |
| `0x016 + 4n` | Chart n=0..3 source 0..6 respectively flow, internal, external, conductivity, quality, power, supply voltage |
| `0x018 + 4n` | Point interval 0.1 s units except 1 means 0.5 s. Only choices in the Windows software are writable (0.5/1/5/10/30/60/300/600 s). Other values unknown. |

### Sensors and flow

| Offset | Encoding and evidence |
|---|---|
| `0x02B/02D` | Internal/external offsets, aqdctl ±15 °C. Internal +1.00 recorded, −0.50 read `FF CE`. External −0.80 → −1.30 read. |
| `0x02F/030` | Coolant byte 0 DP Ultra, 1 distilled water. Connector byte 0 wider than 7 mm, 1 narrower. Read, others open. |
| `0x031 + 2i` | Ten signed corrections ±5000. Recorded both endpoints (±50) in the Windows software. aqdctl and HighFlowNext code suggest 0.01%, HighFlowNext specification alone says 0.1%. aqdctl's later recording fits 0.01%. |
| `0x045 + 2i` | Recorded factory points 20/30/50/70/100/125/150/200/250/300 l/h. The Windows software offers 0..750 l/h (range unrecorded). Require increasing points as seen, assuming interpolation. Other counts open. |
| `0x290` | Signed conductivity offset ±50.0 µS/cm, HighFlowNext reports 12.3 |
| `0x292/294` | Conductivity for 100% (12.8 → 13.3) and 0% (50.0 → 50.5), read. Full point must stay lower. |
| `0x297/298` | HighFlowNext standby automatic power offset compensation byte bit 0, damping word 0..10000 (comment says mW). Reports 0 and 616, aqdctl 150. |

`restore` names differences at `0x290`, `0x297` and `0x298`.
`get` omits them.

### RGBpx

| Offset | Meaning |
|---|---|
| `0x059/05A/05B` | Brightness byte 0..255, unknown zero, off mask `0x02`. The Windows software increments one byte step, recorded 45% → 115, consistent with HighFlowNext rounding. Coldplate uses raw brightness. |
| `0x05C + 70n` | Eight [OCTO records](octo-protocol.md#rgbpx), decoded by aqdctl. HighFlowNext notes suggest `0x05D`, but effects at +3 in its reports support aquapx’s `0x05C`. |
| Strip byte | Every read had controllers 1–6 on external strip 0 (≤90 LEDs), 7–8 on built-in strip 1 (10 LEDs). |
| Effects | HighFlowNext read back 24 codes (`0x01..0x18` excluding `0x06`, plus `0x21`). Gradient `0x21` speed, reverse flags and limits recorded. Other parameters assumed from OCTO. |
| HighFlowNext sources | Reports show 0 flow, 1 internal, 4 quality, `0x1C` sound (OCTO `0x25`). Code gives 2 external, 3 conductivity, 5 power, 6..13 software 1..8. |

Coldplate writes [sources](../01_user-guide.md) 0..5 or `0xFFFF` none.
The window preserves other sources and sound and screen effects.

### System

| Offset | Read settings and restrictions |
|---|---|
| `0x027/028` | Permission byte 1 allows over 500 mA. LED limit word in mA, factory 500, maximum 2000 in the Windows software, aqdctl steps 100. Check both on either change. Above 500 needs permission and CLI `--force`. **Risk of mainboard USB header damage.** |
| `0x02A` | aquabus byte 58..61, factory 58. Both addresses must fit. Window changes separately. Raw restore warns. |
| `0x28D` | Standby byte, factory `0xF3`. Hex triggers 01 disconnected USB, 02 USB suspend, 04 no aquabus. 08 unknown, preserve in window and JSON restore. |
| Mask `0x17` | Triggers and 10 (suspend alarms). Standby page and JSON restore require signal review, known mode and enabled limits, checks of all enabled alarms. CLI requires `--force`. |
| Mask `0xE0` | 20 display off, 40 LEDs off, 80 pause volume counting without reset. Monitoring unchanged. |

### Alarms and signal output

| Offset | Meaning |
|---|---|
| `0x29A` | Action byte, hex 80 buzzer, 40 internal red blink, 20 drop signal in modes 0..2 (mainboard can see fan stop). Bits 0..4 unknown. |
| `0x29B` | Enable byte, masks 1/2/4/8 flow/internal/external/quality. Upper nibble unknown. |
| `0x29D` | Startup suppression byte 5..100 s |
| `0x29E/2A0/2A2/2A4` | Alarm below flow (0..1000 l/h), above internal/external (5..100 °C), below quality (5..100%, 0.01% steps). Limits **decoded** from owner’s 45 l/h, 40 °C, 45 °C, 30% in bit order. Ranges from the Windows software. No limit changes recorded. |
| `0x2A6` | Signal byte, six read modes below |

An existing condition triggers immediately on enabling.
This happened without an external sensor. The [window](../01_user-guide.md#the-window) and JSON
restore refuse missing or unsafe readings. Only raw restore accepts them
with `--force`. Check both flow words because selection is unknown.

| Mode | Output |
|---|---|
| 0 `speed-signal` | Fan speed |
| 1 `flow-signal` | high flow sensor signal (factory) |
| 2 `speed-from-flow` | 1000 rpm per 100 l/h |
| 3 `power-switch` | 1 s power-button pulse on alarm. OS may suspend or shut down. |
| 4 `on-during-alarm` | On only during alarm, consequences depend on wiring |
| 5 `off-during-alarm` | Off during alarm, cutting power with a loss-of-signal switch |

**Modes 3–5 can shut down or cut power.** Leaving 5 for 3 or 4
can cut power immediately outside alarms. Response to pulses in 0–2
is unknown. The meter cannot detect wiring.
JSON restore requires `--force` for every alarm or mode change and
standby mask `0x17`. Raw restore requires it for every mode change, alarm
changes in 3–5 and standby mask `0x17`. USB current over 500 mA and
alarms that would be raised at once or lack a reading need it too. So do
two flow readings that disagree about the alarm, and a flow alarm
switched on while standby does not cover it. Other alarm changes in 0–2
need no flag.

Other unknown bytes are `0x005`, `0x007..008`, `0x00B..00E`,
`0x011..014` (`02 BC 02 58`, 700/600), `0x026`, `0x28C`, `0x28E..28F`,
`0x296` (zero), `0x29C` and `0x2A7` (1, OCTO profile position).
A language field is possible given the German alarm screen.

## Names report `0x08`

32 zero-padded slots at `0x003 + 24n`, checksum at `0x303`.
Whole report writes, rename recorded. Slots supply display titles.
Coldplate edits 8..22 and 24..31 as in the Windows software.

| Slots | Names |
|---|---|
| 0..2 | high flow NEXT, VCC5, VCC5 USB |
| 3..5, 23 | Empty, unknown |
| 6..7, 8..15 | External Strip, built-in Sensor, controllers 1..8 |
| 16..22 | Internal, external, flow, conductivity, power, volume, quality |
| 24..31 | Software sensors 1..8 |

## Commands: output report `0x02`

Recorded commands have CRC over bytes 1..8.

| Action | Report |
|---|---|
| Save | `02 00 00 00 02 00 00 00 00 34 C6` |
| Reset volume | `02 00 00 00 64 00 00 00 00 3C CE` |

Reset is irreversible. Confirm in Sensors.
After 0.26 s status showed 0 l, 10 impulses and 1 s.

## Display picture: report `0x0C`

Read as 128×64 monochrome pixels before rotation and inversion,
eight 128-column bands, low bit uppermost. Continually changes.
Writes unknown. Coldplate leaves it alone.

## Open checks

[#68](https://github.com/sknowledge1/Coldplate/issues/68) lists the gaps and has the collector to copy your device.
Keep your own dumps private. Leave wiring and drivers as they are, and
settings to the tests of the collector.

- Compare lengths and settings on other firmware, both temperature pairs
  against Linux with and without external sensors, and both flows against
  corrected displays.
- Check natural and cleared alarms, possible alarm history, negative power,
  alarm limits, LED sources and compensation including restore-only fields.
  Exercise decoding in simulation.
- Compare display and LEDs before opening with Linux `power/runtime_status`,
  `power/control`, driver and status activity. Factory standby suspends alarms.
  Read-only reports cannot prove persistence or the effect of `0x04` without aquabus.
