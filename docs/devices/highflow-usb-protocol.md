# high flow USB and mps flow protocol

The [driver documentation](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/docs/aquacomputer_d5next.rst#L79-L82)
reports that both meters use USB ID `0c70:f003` and share a status layout.
Coldplate requests status through hidraw. It reads no settings and writes
nothing to either meter. The [high flow NEXT](highflow-protocol.md) uses
a separate protocol.

## Identifying a meter

An [mps flow 100 owner](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/89)
reported the USB name `MPS` and
[confirmed readings through Linux](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/89#issuecomment-1718858567).
That name alone leaves the device type **open**.
Coldplate can show the matching Linux readings without requesting USB status.

For direct USB readings, Coldplate **assumes** an explicit product name
identifies a meter. It accepts `high flow USB`, `mps flow`, `mps flow 100`,
`mps flow 200` or `mps flow 400`.
It ignores case, extra spaces and the maker prefix.
If the interfaces disagree on the product name, Coldplate refuses the read.

Sensors and `coldplatectl highflow-usb [--serial NUMBER] status` use
the [aquastream XT serial checks](aquastream-xt-protocol.md#how-coldplate-checks-a-report).
Coldplate requires one matching interface and firmware of at least 1000.
It **assumes** a unique USB serial of one to five decimal digits,
optionally followed by `-00000`. The number must match the nonzero
serial word in the reply.

## Status feature report `0x02`

The [driver](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/aquacomputer_d5next.c#L1225-L1291),
its [layout and sample](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/tree/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/re-docs/highflow)
and [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/9e2d677cefff5c614ecc38da88fbc447eb478e2a/LibreHardwareMonitorLib/Hardware/Controller/AquaComputer/MPS.cs)
are the sources for these **reported** fields.
Coldplate has yet to read either meter on hardware.

The sample contains 50 bytes, counting the report ID at byte zero.
The driver [requests 118 bytes](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/aquacomputer_d5next.c#L409-L417).
Coldplate accepts 50 bytes and provisionally accepts 118.
It requests 119 to detect longer replies. Each word is two bytes,
little-endian.

| Offset | Field | Unit per step | Sample |
|---|---|---|---|
| `0x03` | Firmware version | 1 | 1012 |
| `0x09` | Serial number | One word | Omitted |
| `0x23` | Flow | 0.1 l/h | 580.3 l/h |
| `0x2B` | External temperature | 0.01 °C | 26.07 °C |
| `0x2D` | Internal temperature | 0.01 °C | 29.42 °C |

Linux reports flow in dL/h through `fan1_input`.
The driver treats `0x7FFF` as a missing temperature.
Coldplate **assumes** signed USB temperatures and treats `0x8000` as missing too.
It keeps zero flow and **assumes** `0x7FFF` means no flow reading.

## Open questions

The product names, USB serial format and reply lengths need checking
on each model. The layout gives raw pressure at `0x11`, a signed offset
at `0x19` and their sum at `0x1B`.
The pressure unit, device type field and calibration remain **open**.
