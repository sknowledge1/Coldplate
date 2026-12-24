# poweradjust 3 USB protocol

Coldplate requests only status through hidraw (`0c70:f0bd`) and writes nothing.
On aquabus alone the [aquaero](aquaero-protocol.md#devices-on-aquabus) reports fan and flow as its own.
The [driver](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/aquacomputer_d5next.c#L1225-L1304) and [layout and sample](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/tree/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/re-docs/poweradjust3) report these fields.
Coldplate has no USB hardware check yet.

## Status feature report `0x03`

Coldplate accepts the sample’s 49 bytes and provisionally the driver’s
requested 50. It requests 51 to detect longer replies.
Words are little-endian, 16 bits. Byte zero holds the ID.

| Offset | Field | Unit per step | Sample |
|---|---|---|---|
| `0x01` | Fan controller temperature | 0.01 °C | 39.78 °C |
| `0x03` | External temperature | 0.01 °C | 24.74 °C |
| `0x05` | Output current | 1 mA | 120 mA |
| `0x07` | Output voltage | 0.01 V | 11.93 V |
| `0x09` | Flow | 0.01 l/h | 638.74 l/h |
| `0x0B` | Speed | 1 rpm | 1300 rpm |
| `0x0D` | Output, unverified | % = byte × 100 / 255, **assumed** | 255, or 100 % |
| `0x21` | Firmware version | 1 | 1010 |
| `0x27` | Serial number | One word | Omitted |
| `0x29`–`0x2E` | Device key | Six bytes discarded by the status reader | Omitted |

The driver marks temperature `0x7FFF` missing.
Coldplate **assumes** signed USB temperatures and missing `0x8000`.
It keeps Linux temperatures unchanged.

The out-of-tree driver divides unsigned flow by ten and rounds to
whole dL/h in `fan2_input` (`Flow speed [dL/h]`).
Here 63874 gives 6387 dL/h or 638.7 l/h.
Zero speed and flow count. The scale and disconnected readings need checking.

## Reported settings feature report `0x04`

An [owner's USB recording](https://github.com/medevil84/FanControl.AquacomputerDevices/issues/9#issuecomment-2585318411)
shows the Windows software writing 46 bytes with no visible checksum.
Byte `0x02` was `80`, `BF` and `FF` for 50, 75 and 100 %. About 4 s after
the last write it sent feature `0x01` with `01 02 00 00 00 00`.
Firmware, the other bytes and whether `0x04` can be read are unknown.
Coldplate neither reads nor writes it. Writing zeros would erase the rest.

## How Coldplate checks a report

Sensors and `coldplatectl poweradjust3 [--serial NUMBER] status`
require one matching interface, firmware ≥1000 and the
[XT serial checks](aquastream-xt-protocol.md#how-coldplate-checks-a-report). The unique USB number must match the nonzero reply word.

## Open questions

The layout calls byte `0x0D` fan PWM. The Sensors page shows it as output, unverified.
Its meaning and scale, most of the settings layout and [output control](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/109) remain unknown.
Before using this scale for new OCTO pump controls, compare the byte
with three known output levels on hardware. Record them in the
[device evidence](support/poweradjust3.json).

Coldplate cannot distinguish Standard from Ultra or identify pumps by speed.
