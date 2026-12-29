# high flow NEXT USB protocol

Meter `0c70:f012`, no fans or selectable profiles.
Hardware readings are **reported**. Coldplate has no hardware write test.
Unless named otherwise, facts come from aqdctl: one meter on firmware 1017,
read, with writes checked against recordings and reports, never sent.

| Source | Evidence |
|---|---|
| [aqdctl](https://github.com/detrophy/aqdctl) `7283d18` | **Recorded**: USB writes from the Windows software. **Read**: single-setting changes or Linux comparisons. **Decoded**: plausible, no change observed |
| [HighFlowNext](https://github.com/Bergmann89/HighFlowNext) `c50dc59` (MIT) | `doc/SPECIFICATION`, code, four device reports in `tests/assets` |
| [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) `9e2d677` (MPL-2.0) | `HighFlowNext.cs`, alarm byte |
| [aquapx](https://github.com/hirparak/aquapx) `5810f1e` | `re/PROTOCOL.md`, LED records |
| [hwmon](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon) | Field names [#8](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/8), readings [#33](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/33), [#35](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/35), [PR 34](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/34), [PR 36](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/36). None with flow corrections applied |

## Reports

Sizes and offsets include the ID at zero. Words are big-endian, two bytes.
The only HID endpoint is interrupt IN, output uses SET_REPORT control
transfers. Recordings show idle vendor bulk IN `0x81` and OUT `0x02`.

| ID | Kind | Bytes | Contents |
|---|---|---|---|
| `0x01` | Input | 164 | Status about once per second |
| `0x02` | Output | 11 | Commands, CRC over bytes 1..8 |
| `0x03` | Feature | 682 | Settings, CRC |
| `0x08` | Feature | 773 | Names, CRC |
| `0x0C` | Feature | 1025 | Display image: 128×64 monochrome pixels before rotation and inversion, eight 128-column bands, low bit uppermost. Changes continually, writes unknown |

Recorded [CRC-16/USB](octo-protocol.md#checksum) excludes the ID and the
final two checksum bytes. All settings and names reads passed.

| Recorded command | Report |
|---|---|
| Save | `02 00 00 00 02 00 00 00 00 34 C6` |
| Reset volume, **irreversible** | `02 00 00 00 64 00 00 00 00 3C CE`. After 0.26 s: 0 l, 10 impulses, 1 s |

## Status report `0x01`

Coldplate accepts ≥117 bytes, through alarms. Missing readings use `0x7FFF`.
Temperatures are signed 0.01 °C, flow 0.1 l/h, conductivity 0.1 µS/cm throughout.
aqdctl compared eleven consecutive reports with the kernel's
`aquacomputer_d5next`. Two reports on 1017 matched Linux flow and internal
temperature in all 24 samples, at
[33 l/h](https://github.com/sknowledge1/Coldplate/issues/68#issuecomment-7933367564) and
[179 l/h](https://github.com/sknowledge1/Coldplate/issues/68#issuecomment-7952510434),
with equal flow words and no external reading.

| Offset | Field (Linux name) |
|---|---|
| `0x03`, `0x0D` | Serial halves `AAAAA-BBBBB`, firmware |
| `0x51/53` | Flow before (`fan1_input`) and after the owner's corrections (FlowWithoutUserCompensation and Flow per #8). In [aqdctl's later recording](https://github.com/detrophy/aqdctl/commit/028dda052a) on 1017, `0x53` matched `0x51` plus the correction interpolated from `0x031` within 0.1 l/h in all 42 reports after a calibration write. Outside the first and last point **open** |
| `0x55/57` | Internal/external temperature including offsets (`temp1_input`, `temp2_input`) |
| `0x59` | Quality, 0.01%: (zero point − conductivity)/(zero point − full point). Predicted 85.48%, reported 85.49% (`fan2_input`, 10000 at 100%, #33) |
| `0x5B` | Dissipated power, signed W (`power1_input`, unsigned: a missing sensor gave 4294967235, −61). Decoded zero without external sensor, matching display |
| `0x5F` | Conductivity (`fan3_input`, unchanged despite nS/cm label) |
| `0x61/63` | Supply and USB 5 V, 0.01 V (`in0_input`, `in1_input`) |
| `0x65/69/6D` | Four bytes each: litres (+1 in 10 s), impulses (≈666/l, 38.2/s at 206 l/h), seconds since reset. Matched the Windows software |
| `0x74` | Alarm byte per LibreHardwareMonitor, hex masks 02/04/08/10 flow/internal/external/quality. Untested against raised alarms. Current or latched since startup as on [OCTO](octo-protocol.md#status-report-0x01): **open** |

Power looks like a magnitude, positive in every example with a sensor.
External colder: 152 W at 25.5/26.1 °C (#33), 108 W at 27.2/27.7 °C (#35).
External warmer (PR 34): 4 W at 25.91/25.86 °C, 76–79 W near 25.38/25.07 °C.
In #35 a VM showed power approaching zero as temperatures converged.
Negative values are unconfirmed.

### Unused status fields

Decoded at best. Names from #8, flow measurements from PR 34.

| Offset | Observations |
|---|---|
| `0x07/0B` | Unknown 1000 and 100 |
| `0x0F` | Always 0 in two recordings of 1017, no settings checksum as on OCTO |
| `0x14` | Uptime in 0.1 s, four bytes, seen on 1017 |
| `0x18` | Possible start count, four bytes (246) |
| `0x23..2E`, `0x2F..3E` | Fluctuating raw values perhaps, then eight `0x7FFF` (software sensors?) |
| `0x47` | FlowRaw, possibly four-byte period including fluctuating low half at `0x49`. About 44000 at 102 l/h, 20700 at 216 l/h |
| `0x4B/4F` | FlowCalibration 1603–1610, signed SensorDiff −5 at 102 l/h, −31..−32 at 216 l/h |
| `0x5D` | ConductivityUncompensate 349–351 against 345–349 at `0x5F`. Possibly uncompensated |
| `0x79`, `0x7E..83` | CurrentProfile byte 1, then unknown range |
| `0x94..9B` | Both temperatures with offsets and both 5 V readings repeated |

## Settings report `0x03`

Bytes 1–2 were always `00 01`, Coldplate accepts nothing else. Structure
version **assumed** from OCTO's `00 02`. SET_REPORT writes the whole report.
A recorded +1.00 °C internal change appeared after 0.83 s, 3 s before save.

### Saving

Recordings of the Windows software show one save 3.62–3.84 s after the last
settings change, none after names. Coldplate waits 3.8 s, and also saves
names because of [OCTO power-loss evidence](octo-protocol.md#names-and-power-loss).
Persistence and the need to save names remain **assumptions**.

Every byte is compared after writing and around the save. Alarm limits are
checked again on fresh readings, a monitoring change checks all enabled
alarms and both flows. While an alarm or monitoring change is unconfirmed,
unrelated writes are refused, including names, until a reviewed correction
replaces each value. A volume reset is sent once, without a save.

### Display

Read, bytes except the page mask and chart words.

| Offset | Options |
|---|---|
| `0x003/004` | 0 °C, 1 °F. Flow and volume 0 litres, 2 US gallons, the only codes the Windows software offers |
| `0x006` | Page interval 3..60 s, 61 stops rotation |
| `0x009` | Bit n−1 selects page n. 1–8 logo, flow, internal, external, conductivity, quality, volume, power. 9–12 flow/internal, conductivity/quality, both temperatures, flow/volume. 13–16 charts 1–4. Read from single-page images, page 4 recorded. Coldplate refuses disabling the last page as a precaution |
| `0x00F/010` | Active/idle brightness 0 high, 1 medium, 2 low. Idle also 3 off (recorded) |
| `0x015` | Hex flags 01 upside down, 02 unknown, 04 invert, 08 invert half-time against wear, 10 disable keys, 20 lock menu |
| `0x016 + 4n` | Chart n=0..3 source 0..6: flow, internal, external, conductivity, quality, power, supply voltage |
| `0x018 + 4n` | Point interval, 0.1 s units except 1 means 0.5 s. The Windows software offers 0.5/1/5/10/30/60/300/600 s, others unknown |

### Sensors and flow

| Offset | Encoding and evidence |
|---|---|
| `0x02B/02D` | Internal/external offsets, aqdctl ±15 °C. Internal +1.00 recorded, −0.50 read `FF CE`. External −0.80 → −1.30 read |
| `0x02F/030` | Coolant byte 0 DP Ultra, 1 distilled water. Connector byte 0 wider than 7 mm, 1 narrower, others open. At 17.9 l/h a [real meter](https://github.com/sknowledge1/virtual_devices/tree/main/fixtures/highflow-1017) on 1017 read about 4% more with coolant 1 and 8% less with connector 1, in both `0x51` and `0x53` |
| `0x031 + 2i` | Ten signed corrections ±5000, both endpoints (±50) recorded. 0.01% per aqdctl, its later recording and HighFlowNext code. HighFlowNext's specification alone says 0.1% |
| `0x045 + 2i` | Recorded factory points 20/30/50/70/100/125/150/200/250/300 l/h. The Windows software offers 0..750 l/h (range unrecorded). Coldplate requires increasing points as seen, **assuming** interpolation. Other counts open |
| `0x290` | Signed conductivity offset ±50.0 µS/cm, HighFlowNext reports 12.3 |
| `0x292/294` | Conductivity for 100% (12.8 → 13.3) and 0% (50.0 → 50.5), read. Full point must stay lower |
| `0x297/298` | HighFlowNext standby automatic power offset compensation: byte bit 0, damping word 0..10000 (comment says mW). Reports 0 and 616, aqdctl 150. The Windows software sets bit 0 (simulated) |

### RGBpx

| Offset | Meaning |
|---|---|
| `0x059/05A/05B` | Brightness byte 0..255 (recorded 45% → 115), unknown zero, off mask `0x02` |
| `0x05C + 70n` | Eight [OCTO records](octo-protocol.md#rgbpx), decoded by aqdctl. HighFlowNext notes suggest `0x05D`, but effects at +3 in its reports support aquapx's `0x05C` |
| Strip byte | Every read had controllers 1–6 on external strip 0 (≤90 LEDs), 7–8 on built-in strip 1 (10 LEDs) |
| Effects | HighFlowNext read back 24 codes (`0x01..0x18` excluding `0x06`, plus `0x21`). Gradient `0x21` speed, reverse flags and limits recorded. Other parameters **assumed** from OCTO |
| Sources | HighFlowNext reports 0 flow, 1 internal, 4 quality, `0x1C` sound (OCTO `0x25`). Its code gives 2 external, 3 conductivity, 5 power, 6..13 software 1..8. `0xFFFF` none |

### System

| Offset | Read settings and restrictions |
|---|---|
| `0x027/028` | Permission byte, 1 allows over 500 mA. LED limit word in mA, factory 500, maximum 2000 in the Windows software, aqdctl steps 100. Check both on either change. **Above 500 risks mainboard USB header damage** |
| `0x02A` | aquabus byte 58..61, factory 58 |
| `0x28D` | Standby byte, factory `0xF3`. Hex triggers 01 disconnected USB, 02 USB suspend, 04 no aquabus, 08 unknown (preserve). 10 suspend alarms, 20 display off, 40 LEDs off, 80 pause volume counting without reset |

### Alarms and signal output

| Offset | Meaning |
|---|---|
| `0x29A` | Action byte, hex 80 buzzer, 40 internal red blink, 20 drop signal in modes 0..2 (mainboard can see fan stop). Bits 0..4 unknown |
| `0x29B` | Enable byte, masks 1/2/4/8 flow/internal/external/quality. Upper nibble unknown |
| `0x29D` | Startup suppression byte 5..100 s |
| `0x29E/2A0/2A2/2A4` | Alarm below flow (0..1000 l/h), above internal/external (5..100 °C), below quality (5..100%, 0.01% steps). **Decoded** from the owner's 45 l/h, 40 °C, 45 °C, 30% in bit order. Ranges from the Windows software. It wrote 55.0 l/h as 550 (simulated) |
| `0x2A6` | Signal byte, six read modes below |

An existing condition triggers immediately on enabling, as happened without
an external sensor. Which flow word is compared is unknown, so check both.

| Mode | Output |
|---|---|
| 0 `speed-signal` | Fan speed |
| 1 `flow-signal` | high flow sensor signal (factory) |
| 2 `speed-from-flow` | 1000 rpm per 100 l/h |
| 3 `power-switch` | 1 s power-button pulse on alarm. OS may suspend or shut down |
| 4 `on-during-alarm` | On only during alarm, consequences depend on wiring |
| 5 `off-during-alarm` | Off during alarm, cutting power with a loss-of-signal switch |

**Modes 3–5 can shut down or cut power.** Leaving 5 for 3 or 4 can cut power
immediately outside alarms. Response to pulses in 0–2 is unknown. The meter
cannot detect wiring.

`coldplatectl` needs `--force` for:

- every mode change and standby mask `0x17` (triggers and suspended alarms)
- alarm changes, in a raw restore only from modes 3–5
- USB current over 500 mA
- alarms that would be raised at once or lack a reading, or where the two
  flows disagree. The window and JSON restore refuse missing or unsafe
  readings, only a raw restore accepts them
- a flow alarm switched on while standby does not cover it

Other unknown bytes: `0x005`, `0x007..008`, `0x00B..00E`,
`0x011..014` (`02 BC 02 58`, 700/600), `0x026`, `0x28C`, `0x28E..28F`,
`0x296` (zero), `0x29C` and `0x2A7` (1, OCTO profile position).
A language field is possible given the German alarm screen.

To a virtual meter the Windows software sent command `020B`, value 0, about every
15 s, meaning **open**. Coldplate does not.

## Names report `0x08`

32 zero-padded slots at `0x003 + 24n`, checksum at `0x303`.
Rename recorded as a whole report write. The Windows software edits 8..22
and 24..31.

| Slots | Names |
|---|---|
| 0..2 | high flow NEXT, VCC5, VCC5 USB |
| 3..5, 23 | Empty, unknown |
| 6..7, 8..15 | External Strip, built-in Sensor, controllers 1..8 |
| 16..22 | Internal, external, flow, conductivity, power, volume, quality |
| 24..31 | Software sensors 1..8 |

## Open checks

On [#68](https://github.com/sknowledge1/Coldplate/issues/68), with the
collector. Leave wiring, drivers and settings as they are.

- Other firmware. Temperatures with an external sensor, flows against
  corrected displays, both against Linux.
- Natural and cleared alarms, alarm limits, LED sources, power compensation.
- Display and LEDs against Linux `power/runtime_status` and `power/control`
  before opening the device: factory standby suspends alarms. Reading cannot
  prove persistence or the effect of trigger 04 without aquabus.
