# aquastream ULTIMATE USB protocol

Coldplate listens on hidraw (`0c70:f00b`) and sends nothing.
The [XT](aquastream-xt-protocol.md) uses another report.
The [driver](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/aquacomputer_d5next.c) reports most of these fields.
Its [layout and sample](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/tree/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/re-docs/aquastream-ultimate) cover firmware 1011 only.
Coldplate has no hardware check yet.

## Status report `0x01`

Exactly 104 bytes including ID at zero, with big-endian 16-bit words.

| Offset | Field | Unit per step | Sample |
|---|---|---|---|
| `0x03`, `0x05` | Serial number | Two words | Omitted |
| `0x0D` | Firmware version | 1 | 1011 |
| `0x2D` | Coolant temperature | 0.01 °C, signed | 29.99 °C |
| `0x2F` | External temperature | 0.01 °C, signed | Missing (`0x7FFF`) |
| `0x37` | Flow | 0.1 l/h | 0.0 l/h |
| `0x3D` | Pump voltage | 0.01 V | 12.23 V |
| `0x41` | Fan current | 1 mA | 0 mA |
| `0x43` | Fan voltage | 0.01 V | 11.27 V |
| `0x45` | Fan electrical power | 0.01 W | 0 W |
| `0x47` | Fan speed | 1 rpm | 0 rpm |
| `0x49` | Fan torque | Raw | 0 |
| `0x4B` | Fan output | Raw | 10000 |
| `0x51` | Pump speed | 1 rpm | 4795 rpm |
| `0x53` | Pump current | 1 mA | 683 mA |
| `0x55` | Pump electrical power | 0.01 W | 8.35 W |
| `0x57` | Pressure | 1 mbar | 306 mbar |

The driver passes pressure and flow unchanged to `fan3_input` and
`fan4_input` respectively. [Issue 50](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/50) reports 305 as 0.305 bar.

## How Coldplate checks a report

Sensors and `coldplatectl aquastream-ultimate --serial NUMBER status`
reject startup reports and require one matching interface.
The unique, non-empty USB serial must match the driver's format of
two five-digit decimal words joined by a hyphen.

Zero flow and fan speed count. The driver marks temperature `0x7FFF`
missing. From other devices, Coldplate **assumes** missing temperature
at `0x8000` and missing flow at `0x7FFF`.

## Open questions

Check the USB serial format, interval, pressure and flow on hardware.
Flow could be calculated or external. Settings remain unknown.
The [fan layout](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/re-docs/aquastream-ultimate/aquastream-ultimate-sensors.hexpat#L1-L15) gives no scales or missing codes for torque or output.
Coldplate shows both words as unsigned integers. An output of 10000
does not establish a percentage or show that the fan is turning.
