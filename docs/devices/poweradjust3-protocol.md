# poweradjust 3 USB protocol

USB `0c70:f0bd`. Coldplate requests only status and writes nothing. No USB
hardware check yet. On aquabus alone the
[aquaero](aquaero-protocol.md#devices-on-aquabus) reports fan and flow as its own.
The [driver](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/aquacomputer_d5next.c#L1225-L1304) and [layout and sample](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/tree/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/re-docs/poweradjust3) report these fields.

## Status feature report `0x03`

Coldplate requests 51 bytes and accepts the sample's 49 and provisionally the
driver's 50. Words are little-endian, 16 bits. Byte zero holds the ID.

| Offset | Field and unit | Sample |
|---|---|---|
| `0x01`, `0x03` | Fan controller, external temperature, 0.01 °C | 39.78, 24.74 °C |
| `0x05`, `0x07` | Output current, mA, and voltage, 0.01 V | 120 mA, 11.93 V |
| `0x09` | Flow, 0.01 l/h | 638.74 l/h |
| `0x0B` | Speed, rpm | 1300 rpm |
| `0x0D` | Fan PWM per layout, unverified. % = byte × 100 / 255 **assumed** | 255 |
| `0x21` | Firmware | 1010 |
| `0x27` | Serial, one word | Omitted |
| `0x29`–`0x2E` | Device key, private | Omitted |

The driver marks temperature `0x7FFF` missing. **Assumed**: signed
temperatures, missing `0x8000`. Zero speed and flow count.
The driver divides flow by ten in `fan2_input` (dL/h): 63874 gives 6387.
The scale and disconnected readings need checking.

Coldplate needs one matching interface, firmware ≥1000 and the
[XT serial checks](aquastream-xt-protocol.md#how-coldplate-checks-a-report).

## Reported settings feature report `0x04`

An [owner's USB recording](https://github.com/medevil84/FanControl.AquacomputerDevices/issues/9#issuecomment-2585318411)
shows the Windows software writing 46 bytes with no visible checksum.
Byte `0x02` was `80`, `BF` and `FF` for 50, 75 and 100 %. About 4 s after
the last write it sent feature `0x01` with `01 02 00 00 00 00`.
Firmware, the other bytes and whether `0x04` can be read are unknown.
Writing zeros would erase the rest.

## Open questions

Most of the settings layout, [output control](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/109) and byte `0x0D`.
Before using its scale for new OCTO pump controls, compare it with three known
output levels on hardware. Nothing tells Standard from Ultra, or a pump by its
speed.
