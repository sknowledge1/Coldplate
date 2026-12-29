# high flow USB and mps flow protocol

Both are reported to share USB ID `0c70:f003` and the status layout
([driver documentation](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/docs/aquacomputer_d5next.rst#L79-L82)). The [NEXT](highflow-protocol.md) differs.
Coldplate only reads. No hardware check yet.
The [driver](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/aquacomputer_d5next.c#L1225-L1291), [layout and sample](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/tree/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/re-docs/highflow) and
[LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/9e2d677cefff5c614ecc38da88fbc447eb478e2a/LibreHardwareMonitorLib/Hardware/Controller/AquaComputer/MPS.cs) report the fields below.

## Identifying a meter

An [mps flow 100 owner](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/89) reported the name `MPS` and [confirmed Linux readings](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/89#issuecomment-1718858567).
`MPS` alone cannot identify a meter: Coldplate then shows only Linux readings.
For USB it **assumes** `high flow USB` or `mps flow`, optionally followed by
`100`, `200` or `400`, ignoring case, extra spaces and the maker prefix.
Conflicting interface names block reads. It needs one interface, firmware ≥1000
and the [XT serial checks](aquastream-xt-protocol.md#how-coldplate-checks-a-report).

## Status feature report `0x02`

Coldplate requests 119 bytes, accepts the sample's 50, provisionally the
[driver's 118](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/aquacomputer_d5next.c#L409-L417).
Little-endian words, 16 bits, ID at zero.

| Offset | Field and unit | Sample |
|---|---|---|
| `0x03` | Firmware | 1012 |
| `0x09` | Serial, one word | Omitted |
| `0x23` | Flow, 0.1 l/h (Linux `fan1_input`, dL/h) | 580.3 l/h |
| `0x25`, `0x27`, `0x29` | Pressure (0.1 mbar), fill level (0.01 %), speed signal (rpm): Windows software, simulated | |
| `0x2B`, `0x2D` | External, internal temperature, 0.01 °C | 26.07, 29.42 °C |

Zero flow counts. Temperatures are signed (Windows software), missing `0x7FFF`.
**Assumed**: missing temperature `0x8000`, flow `0x7FFF`.

## Open questions

Names, USB serial format and lengths per model.
The layout gives raw pressure at `0x11`, signed offset at `0x19`, sum at
`0x1B`. Their unit, device type and calibration are unknown.
