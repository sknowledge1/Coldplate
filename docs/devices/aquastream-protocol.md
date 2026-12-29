# aquastream ULTIMATE USB protocol

Pump `0c70:f00b`. Coldplate only listens. No hardware check yet.
The [XT](aquastream-xt-protocol.md) uses another report.
The [driver](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/aquacomputer_d5next.c) reports most of these fields.
Its [layout and sample](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/tree/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/re-docs/aquastream-ultimate) cover firmware 1011 only.
**WS**: Windows software with a simulated pump.

## Status report `0x01`

Exactly 104 bytes including the ID at zero, big-endian words, signed (WS).

| Offset | Field and unit | Sample |
|---|---|---|
| `0x03`, `0x05` | Serial, two words | Omitted |
| `0x0D` | Firmware | 1011 |
| `0x2D`, `0x2F` | Coolant, external temperature, signed 0.01 °C | 29.99 °C, missing (`0x7FFF`) |
| `0x31`, `0x33`, `0x35` | Software sensors 1 and 2, water temperature in use, 0.01 °C (WS) | |
| `0x37`, `0x39` | External, virtual flow (WS), 0.1 l/h, missing `0x7FFF` | 0.0 l/h |
| `0x3D` | Pump voltage, 0.01 V | 12.23 V |
| `0x41`, `0x43`, `0x45` | Fan current (mA), voltage (0.01 V), electrical power (0.01 W) | 0 mA, 11.27 V, 0 W |
| `0x47` | Fan speed, rpm | 0 |
| `0x49` | Fan torque, raw | 0 |
| `0x4B` | Fan output, 0.01 % (WS), Coldplate shows it raw | 10000 |
| `0x51` | Pump speed, rpm | 4795 |
| `0x53`, `0x55` | Pump current (mA), electrical power (0.01 W) | 683 mA, 8.35 W |
| `0x57` | Pressure, mbar | 306 |

The driver passes pressure and flow to `fan3_input` and
`fan4_input`. [Issue 50](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/50) reports 305 as 0.305 bar.

Coldplate rejects startup reports and needs one matching interface and a
unique USB serial in the driver's format, two five-digit decimal words joined
by a hyphen. Zero flow and fan speed count. Missing temperature:
`0x7FFF`, **assumed** also `0x8000`.

## Open questions

USB serial format, interval, settings, pressure (calculated or external?).
The [fan layout](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/re-docs/aquastream-ultimate/aquastream-ultimate-sensors.hexpat#L1-L15) gives no scale for torque.
Output does not prove a turning fan.
