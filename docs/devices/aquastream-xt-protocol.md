# aquastream XT USB protocol

Coldplate requests status and settings on hidraw (`0c70:f0b6`) and writes nothing.
The [ULTIMATE](aquastream-protocol.md) streams input instead.
The [driver](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/aquacomputer_d5next.c) and [samples](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/tree/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/re-docs/aquastreamxt) report these fields.
[LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/920c78236589abfe7431eb077495ffc7603424bd/LibreHardwareMonitorLib/Hardware/Controller/AquaComputer/AquastreamXT.cs#L133-L141) (MPL-2.0) gives maximum pump frequency and fan
output scale. The [layout](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/re-docs/aquastreamxt/aquastreamxt_sensors.hexpat) agrees on `0x1F`.
Coldplate has no hardware check yet.

## Status feature report `0x04`

Exactly 66 bytes including ID at zero, with little-endian 16-bit words.

| Offset | Field | Conversion | Sample |
|---|---|---|---|
| `0x07` | Fan voltage | V = raw / 63 | 0 V |
| `0x09` | Pump voltage | V = raw / 61 | 12.066 V |
| `0x0B` | Estimated pump current | mA = (raw × 176 / 100) − 52 | 499 mA |
| `0x0D` | Fan controller temperature | 0.01 °C per step | 38.52 °C |
| `0x0F` | External temperature | 0.01 °C per step | 18.75 °C |
| `0x11` | Coolant temperature | 0.01 °C per step | 23.00 °C |
| `0x13` | Pump speed | rpm = 45 000 000 / raw | 3846 rpm |
| `0x15` | Maximum pump speed | rpm = 45 000 000 / raw | 6000 rpm |
| `0x1B` | Fan speed | rpm = 5 646 000 / raw when running | 0 rpm |
| `0x1D` | Fan status | 4 means stopped | 4 |
| `0x1F` | Fan output | % = byte × 100 / 255 | 0 % |
| `0x32` | Firmware version | As sent | 1017 |
| `0x3A` | Serial number | One word | Omitted |
| `0x3C`–`0x41` | Device key | Six bytes discarded by the status reader | Omitted |

Current maximum frequency is 750 000 Hz divided by the period at `0x15`.
Settings have separate limits. Fan status 4 overrides even a nonzero
period with 0 rpm. Fan output is independent. Otherwise zero periods
give no reading. [PR 49](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/49) reports over 100 000 rpm near a stop.

Coldplate rounds to whole rpm, mV and mA, dropping negative estimates
from the driver’s linear fit. Both clients show volts to two decimals.
The driver marks temperature `0x7FFF` missing.
Coldplate **assumes** signed temperatures and missing `0x8000`.
Available readings by edition remain open. Coldplate omits edition and flow.

## How Coldplate checks a report

The driver’s debugfs `serial_number` prints two five-digit decimal words
joined by a hyphen. The second stays zero.
Coldplate **assumes** one to five decimal USB digits with optional
`-00000`. They must match the nonzero serial word.
Alternate spellings count as duplicates.
Sensors and `coldplatectl aquastream-xt --serial NUMBER status`
require a unique serial, one matching interface and firmware ≥1000.

## Settings feature report `0x06`

The driver requests 66 bytes. The [sample](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/re-docs/aquastreamxt/aquastreamxt_control.bin) has 52.
Coldplate requests 67 bytes and accepts only 52 or 66.
It reads them on the status handle, after a status read that matched the serial.
Pump, Fan, Alarms and System show them, and so does
`coldplatectl aquastream-xt --serial NUMBER settings`.
Words are little-endian. Other bytes are unknown and appear only in the raw report.

| Offset | Field | Coldplate shows | Sample | Source |
|---|---|---|---|---|
| `0x01` | aquabus address | As sent | 10 | Reported by openstreamcontrol |
| `0x02` | Connector use | 0 flow sensor, 1 aquabus, unverified | 0 | Reported by openstreamcontrol |
| `0x03` | Pump mode | Raw byte only, unverified | `0x04` | **Open**: the driver writes `0x14` for manual. The layout names bit 1 automatic and bit 5 hold minimum. |
| `0x08` | Pump speed setting | rpm = 45 000 000 / raw | 4200 rpm | Driver |
| `0x0E` | Alarm sources | Bits: external, coolant, pump, fan speed, flow, output overload, amplifier at 80 and 100 °C | flow | Layout |
| `0x0F` | Speed signal output | Bits: fan speed, flow sensor, pump speed, static speed, off on alarm | pump speed | Layout |
| `0x12` | Flow alarm limit | Raw word, unverified | 0 | **Open**: 16 bits in the layout, 32 in openstreamcontrol |
| `0x16`, `0x18` | External and coolant alarm limits | 0.01 °C | 48.00 °C | Layout |
| `0x1A` | Fan mode | Bits: manual, automatic, hold minimum | manual | Layout. The driver writes 1 for manual. |
| `0x1B` | Fan power | % = byte × 100 / 255 | 100 % | Driver |
| `0x1C` | Controller hysteresis | Raw word | 100 | Layout |
| `0x1E` | Controller temperature source | Raw byte, unverified | 2 | Layout |
| `0x1F` | Controller target | 0.01 °C | 35.00 °C | Layout |
| `0x21`–`0x26` | Controller P, I and D | Raw words | 100 each | Layout |
| `0x27`, `0x29` | Controller temperature range | 0.01 °C | 24.00 to 41.00 °C | Layout |
| `0x2B`, `0x2C` | Fan minimum and maximum power | % = byte × 100 / 255 | 30 % and 100 % | Layout |
| `0x2F`, `0x31` | Pump minimum and maximum speed | rpm = 45 000 000 / raw | 3480 and 6000 rpm | Layout. [openstreamcontrol](https://github.com/catpawsniffer/openstreamcontrol) limits them to 3000–6000 rpm. |
| Save | No checksum. The driver follows a write with `02 05 00 00`. | Nothing: Coldplate never writes | | Driver |
