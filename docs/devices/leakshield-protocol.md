# LEAKSHIELD USB protocol

USB `0c70:f014`. All hardware evidence **reported**, untested by Coldplate.
[Issue #67](https://github.com/sknowledge1/Coldplate/issues/67) tracks status and communication with the Windows software.

| Source | Evidence |
|---|---|
| Kernel `aquacomputer_d5next`, [out-of-tree driver](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon) (GPL-2.0-or-later) | Kernel status and interface. External driver feed, units and pressure target. |
| [lnleakshield](https://github.com/looncraz/lnleakshield) (unlicensed, facts only) | Author’s device, report length, raw pressures, correction and changes |
| [aquacomputer_leakshield-update](https://github.com/alexth4ef9/aquacomputer_leakshield-update) (MIT) | Alternates pump and flow every 10 s |

## Interfaces

Of two HID interfaces, Coldplate and the kernel use protocol 0.
The other acts as a keyboard. Feed uses USB bulk OUT endpoint 2.
[One unit](https://github.com/sknowledge1/Coldplate/issues/68#issuecomment-7933367564) reported bulk IN and OUT
on interface 0. The collector recorded no endpoint numbers.
Coldplate sends nothing without bulk OUT endpoint 2 in the descriptors.

## Status report `0x01`

Interrupt IN, 820 bytes per lnleakshield (kernel minimum 315).
The same unit advertised 837 bytes on interface 1. Its firmware remains open.
Offsets include ID at zero. Words are two bytes, big-endian.

| Offset | Field | Linux |
|---|---|---|
| 3, 13 | Serial (4 bytes), firmware (unconfirmed offset) | Kernel layout |
| 101, 111 | Supplied pump rpm, flow 0.1 l/h. Missing `0x7FFF` | `fan2_input`, `fan3_input` unchanged |
| 265, 287 | Electronics temperatures 1, 2 (maker’s product page), 0.01 °C | `temp1_input`, `temp2_input` ×10 m°C |
| 275, 279 | Unsigned raw pressures 1, 2 in 0.01 mbar | USB only |
| 281, 283, 285 | Signed average, air pressure correction and corrected gauge pressure in 0.1 mbar | Corrected `fan1_input` ×100 µbar |
| 291, 293, 295 | Minimum, target, maximum in 0.1 mbar. Coldplate reads signed, kernel unsigned. They agree from 0 to 3276.7 mbar. | `fan1_min`, `fan1_target`, `fan1_max` ×100 µbar |
| 305, 307 | Signed changes, 0.1 mbar/min and ml/h | USB only |
| 311, 313 | Filled volume and capacity, ml | `fan5_input`, `fan4_input` unchanged |

The [decoder](https://github.com/looncraz/lnleakshield/blob/5494a12773f3488adc130b0beea90f9ec8f13ee8/LeakshieldData.h) skips 277–278. The [author](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/41#issuecomment-1270451746) reports raw
380.20 and 380.15 mbar, average 380.1 and correction −19.8 mbar.
Both raw readings exceed signed range. No missing code is known.
Raw `0x7FFF` gives 327.67 mbar. All four diagnostics come directly from USB.

The service separates USB and Linux readings.
Sensors and `status` compare corrected USB pressure with both limits, inclusive.
This needs a nonnegative minimum below the maximum. As a precaution, Coldplate
skips a maximum of `0x7FFF` or pressure of `0x7FFF` or `0x8000`.
The gauge marks an in-range target. Coldplate cannot read LEAKSHIELD alarms.
`coldplatectl leakshield status` calculates fill percentage.
Zero capacity or overfill leaves it blank.
`coldplatectl record --node N --changes` shows changing bytes with
serial zeroed. Get N from `probe`.

## Feed packet

Use **one sender**. Each external driver write to `fan2_input` or
`fan3_input` resends the other value regardless of age.
The driver reports five minutes’ retention after sending missing `0x7FFF`.

| Offset in 51 bytes | Value |
|---|---|
| 0, 1, 3 | ID `0x04`, pump rpm word, flow word in 0.1 l/h |
| 5..32 | Words `0x7FFF` |
| 33, 34 | Unit bytes `0x03` rpm, `0x0C` dL/h. Use zero for each absent value’s unit. |
| 35..48 | Zero |
| 49..50 | CRC-16/USB over 0..48 including ID |

| Evidence | Limits |
|---|---|
| [PR 41](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/41) and [PR 44](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/44) | A recording of the Windows software and the owner confirm byte 34. Without it flow lacked units and target pressure stayed fixed. The owner reported success with it. |
| PR 41 and driver | Byte 33 unverified. The example sends flow with byte 34 zero. Whether the device reads byte 33 remains open. [OCTO](octo-protocol.md) codes 4 and 6 do not apply. |
| PR 41 | Target appeared informational. Only minimum and maximum triggered action. A Python feeder needed no kernel detach, weak evidence the interface was free. |

## Checks

Put `--serial NUMBER` before the command with multiple devices.

| Sender | Requirements |
|---|---|
| **Sensors → Review Changes** | Confirm selected readings. Service sends every 10 s with matching status within 3 s and firmware ≥1000. Stops unless subsequent reports confirm values within 3 s. |
| `coldplatectl leakshield feed --rpm N --flow L`, [bench build](adding-a-device.md#implementation) only | Once or every 10 s. Before each packet reject missing or ambiguous USB serial, mismatched device, missing or short report, firmware 1 or rpm below 1000 without `--force`. Other firmware below 1000 only warns. |
| `feed` after sending | A mismatch at 1.5 s warns but continues. Matching numbers alone cannot confirm units. |
