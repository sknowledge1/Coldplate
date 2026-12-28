# LEAKSHIELD USB protocol

USB `0c70:f014`. All hardware evidence **reported**, untested by Coldplate.
Status and communication with the Windows software are open on [#68](https://github.com/sknowledge1/Coldplate/issues/68).

| Source | Evidence |
|---|---|
| Kernel `aquacomputer_d5next`, [out-of-tree driver](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon) (GPL-2.0-or-later) | Kernel: status, interface. Out-of-tree: feed, units, pressure target |
| [lnleakshield](https://github.com/looncraz/lnleakshield) (unlicensed, facts only) | Author's device: report length, raw pressures, correction, changes |
| [aquacomputer_leakshield-update](https://github.com/alexth4ef9/aquacomputer_leakshield-update) (MIT) | Alternates pump and flow every 10 s |

Coldplate and the kernel use the HID interface with protocol 0, the other is a
keyboard. The feed uses USB bulk OUT endpoint 2, without it Coldplate sends nothing.
[One unit](https://github.com/sknowledge1/Coldplate/issues/68#issuecomment-7933367564) reported bulk IN and OUT
on interface 0, endpoint numbers not recorded.
Offsets include the ID at zero. Words are two bytes, big-endian.

## Status report `0x01`

Interrupt IN, 820 bytes per lnleakshield (kernel minimum 315). The unit from #68
advertised 837 on interface 1, as did firmware 1022
([recording](https://github.com/sknowledge1/virtual_devices/tree/main/fixtures/leakshield-1022-2)). There the word at `0x0F` is
always 0, and features `0x03` (750 bytes) and `0x08` (3091) end in the
[OCTO checksum](octo-protocol.md#checksum). Feature `0x05` (1028) does not, meaning **open**.

| Offset | Field (Linux name) |
|---|---|
| 3, 13 | Serial (4 bytes), firmware (unconfirmed offset), kernel layout |
| 101, 111 | Supplied pump rpm, flow 0.1 l/h (`fan2_input`, `fan3_input`). Missing `0x7FFF` |
| 265, 287 | Electronics temperatures 1, 2 (maker's product page), 0.01 °C (`temp1_input`, `temp2_input`) |
| 275, 279 | Unsigned raw pressures 1, 2, 0.01 mbar. The [decoder](https://github.com/looncraz/lnleakshield/blob/5494a12773f3488adc130b0beea90f9ec8f13ee8/LeakshieldData.h) skips 277–278 |
| 281, 283, 285 | Signed average, air pressure correction, corrected gauge pressure (`fan1_input`, µbar), 0.1 mbar |
| 291, 293, 295 | Minimum, target, maximum, 0.1 mbar (`fan1_min`, `fan1_target`, `fan1_max`, µbar). Coldplate reads signed, kernel unsigned |
| 305, 307 | Signed changes, 0.1 mbar/min and ml/h |
| 311, 313 | Filled volume, capacity, ml (`fan5_input`, `fan4_input`) |

The [author](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/41#issuecomment-1270451746) reports raw
380.20 and 380.15 mbar, average 380.1, correction −19.8 mbar.
Raw pressures have no known missing code: `0x7FFF` is 327.67 mbar.
As a precaution, Coldplate compares no maximum of `0x7FFF` and no pressure of
`0x7FFF` or `0x8000` with the limits.
**Coldplate cannot read LEAKSHIELD alarms.**

To a virtual LEAKSHIELD the Windows software sent output `0x02`, command 9088, with
the seconds since 1 January 2009 UTC. Coldplate does not.

## Feed packet

Use **one sender**. Each external driver write to `fan2_input` or
`fan3_input` resends the other value regardless of age.
The driver reports five minutes' retention after sending missing `0x7FFF`.

| Offset in 51 bytes | Value |
|---|---|
| 0, 1, 3 | ID `0x04`, pump rpm word, flow word in 0.1 l/h |
| 5..32 | Words `0x7FFF` |
| 33, 34 | Unit bytes `0x03` rpm, `0x0C` dL/h, zero for an absent value |
| 35..48 | Zero |
| 49..50 | CRC-16/USB over 0..48 including ID |

- Byte 34: a recording of the Windows software and the owner confirm it
  ([PR 41](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/41), [PR 44](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/44)). Without it flow lacked units and target
  pressure stayed fixed.
- Byte 33: unverified, whether the device reads it is open. PR 41's example
  sends flow with byte 34 zero. [OCTO](octo-protocol.md) codes 4 and 6 do not
  apply.
- PR 41: the target appeared informational, only minimum and maximum triggered
  action. A Python feeder needed no kernel detach, weak evidence the interface
  was free.

Coldplate sends every 10 s with matching status within 3 s and firmware ≥1000.
It stops unless later reports confirm the values within 3 s.
