# high flow USB and mps flow protocol

The [driver documentation](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/docs/aquacomputer_d5next.rst#L79-L82) reports a shared USB ID `0c70:f003`
and status layout. Coldplate requests only status through hidraw and
writes nothing. The [NEXT](highflow-protocol.md) differs.
The [driver](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/aquacomputer_d5next.c#L1225-L1291), [layout and sample](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/tree/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/re-docs/highflow) and
[LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/9e2d677cefff5c614ecc38da88fbc447eb478e2a/LibreHardwareMonitorLib/Hardware/Controller/AquaComputer/MPS.cs) report the fields below.
Coldplate has no hardware check yet.

## Identifying a meter

An [mps flow 100 owner](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/89) reported `MPS` and [confirmed Linux readings](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/89#issuecomment-1718858567).
Coldplate can show those without requesting USB status.
`MPS` alone cannot identify a meter.

For direct USB, Coldplate **assumes** these names identify meters.
It accepts `high flow USB` or `mps flow` optionally followed by
`100`, `200` or `400`. It ignores case, extra spaces and the maker prefix.
Conflicting interface names block reads.

Sensors and `coldplatectl highflow-usb [--serial NUMBER] status`
require one matching interface, firmware ≥1000 and the
[XT serial checks](aquastream-xt-protocol.md#how-coldplate-checks-a-report). The unique USB number must match the nonzero reply word.

## Status feature report `0x02`

Coldplate accepts the sample’s 50 bytes and provisionally the
[driver’s 118](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/aquacomputer_d5next.c#L409-L417). It requests 119 to detect longer replies.
Words are little-endian, 16 bits. Byte zero holds the ID.

| Offset | Field | Unit per step | Sample |
|---|---|---|---|
| `0x03` | Firmware version | 1 | 1012 |
| `0x09` | Serial number | One word | Omitted |
| `0x23` | Flow | 0.1 l/h | 580.3 l/h |
| `0x2B` | External temperature | 0.01 °C | 26.07 °C |
| `0x2D` | Internal temperature | 0.01 °C | 29.42 °C |

Linux gives dL/h in `fan1_input`. Zero flow counts.
The driver marks temperature `0x7FFF` missing.
Coldplate **assumes** signed USB temperatures, missing temperature
`0x8000` and missing flow `0x7FFF`.

## Open questions

Check names, USB serial format and lengths per model.
The layout gives raw pressure at `0x11`, signed offset at `0x19`
and sum at `0x1B`. Pressure units, device type field and calibration remain unknown.
