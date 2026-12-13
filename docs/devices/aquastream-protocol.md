# aquastream ULTIMATE USB protocol

Coldplate listens to the aquastream ULTIMATE (`0c70:f00b`) through
hidraw. It sends nothing to the pump. The [aquastream XT](adding-a-device.md#devices-without-support-yet)
uses a different report.

## Status report `0x01`

The offsets and units are **reported** by
[aquacomputer_d5next-hwmon](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/aquacomputer_d5next.c).
The [layout and sample](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/tree/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/re-docs/aquastream-ultimate)
cover one firmware version. Coldplate has yet to read a real aquastream ULTIMATE.

Only the sample length of 104 bytes is accepted. Offsets count from the
report ID at byte zero. Each word is two bytes, big-endian.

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
| `0x51` | Pump speed | 1 rpm | 4795 rpm |
| `0x53` | Pump current | 1 mA | 683 mA |
| `0x55` | Pump electrical power | 0.01 W | 8.35 W |
| `0x57` | Pressure | 1 mbar | 306 mbar |

The driver exposes pressure as `fan3_input` and flow as `fan4_input`,
both as sent. [Issue 50](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/50)
reports 0.305 bar for a raw pressure of 305.

## How Coldplate checks a report

Sensors and `coldplatectl aquastream-ultimate --serial NUMBER status`
need one matching status interface and a unique, non-empty USB serial number.
Coldplate formats each serial word as five decimal digits and joins them
with a hyphen, as the driver does. The result must match the USB serial.
Coldplate rejects startup reports.

Zero flow and zero fan speed are readings. The driver treats `0x7FFF`
as a missing temperature. Coldplate also treats `0x8000` as a missing
temperature and `0x7FFF` as missing flow. These two codes are **assumed**
from other devices.

## Open questions

The USB serial format, report interval, flow and pressure need checking
on a pump. The flow could come from an external sensor or a calculation.
The layout names fan torque at `0x49` and fan output at `0x4B`.
Their scales and the settings layout remain **open**.
