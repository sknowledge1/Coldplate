# aquastream XT USB protocol

Coldplate requests status from the aquastream XT (`0c70:f0b6`) through
hidraw. The [aquastream ULTIMATE](aquastream-protocol.md) sends its own
input reports. Coldplate reads no XT settings and writes nothing to the XT.

## Status feature report `0x04`

The [aquacomputer_d5next-hwmon driver](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/aquacomputer_d5next.c)
and its [layouts and samples](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/tree/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/re-docs/aquastreamxt)
give the **reported** fields below. The maximum pump frequency and fan
output scale come from [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/920c78236589abfe7431eb077495ffc7603424bd/LibreHardwareMonitorLib/Hardware/Controller/AquaComputer/AquastreamXT.cs#L133-L141)
(MPL-2.0). The [driver’s layout](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/re-docs/aquastreamxt/aquastreamxt_sensors.hexpat)
also places fan output at `0x1F`. Coldplate has yet to read a real XT.

Coldplate accepts exactly 66 bytes, counting the report ID at byte zero.
Each word is two bytes, little-endian.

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

The pump reports its current maximum as a period. The frequency in Hz
is 750 000 divided by that period. A zero period gives no reading.
The maximum is separate from the speed limits in the settings.

Fan output is independent of the speed reading.
Fan status 4 gives 0 rpm even with a nonzero period, as in the sample.
Otherwise a zero period gives no speed reading for either the pump or the fan.
[Pull request 49](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/49)
reports speeds above 100 000 rpm when a fan barely turns or has just stopped.

Coldplate rounds speeds to whole rpm and voltages to millivolts.
The window and command line show volts to two decimal places.
The driver estimates current from a linear fit. Coldplate rounds to
milliamps and drops negative estimates.

The driver treats `0x7FFF` as a missing temperature.
Coldplate **assumes** signed temperatures and treats `0x8000` as missing too.
Which readings are available on each edition remains **open**.
Coldplate leaves out the edition and flow.

## How Coldplate checks a report

The driver stores the serial word in the first of two slots.
The second stays zero. The driver’s `serial_number` file in debugfs
prints both as five decimal digits each, separated by a hyphen.
The USB serial format remains **open**.

Coldplate **assumes** one to five decimal digits, optionally followed by
`-00000`. The number must match the nonzero word in the report.
Different spellings of the same number count as duplicates.
Sensors and `coldplatectl aquastream-xt --serial NUMBER status` require a
unique serial, one matching interface and firmware of at least 1000.

## Settings remain unverified

The sample for feature `0x06` is a 52-byte write.
The driver uses a 66-byte buffer to request settings.
The length of a successful reply remains **open**.

| Field | Evidence from the driver, its layout and [openstreamcontrol](https://github.com/catpawsniffer/openstreamcontrol) |
|---|---|
| Pump mode at `0x03` | The sample has `0x04`. The driver writes `0x14` for manual control. The layout leaves those bits unnamed. |
| Pump speed at `0x08` | raw = 45 000 000 / rpm. The limits are 3000 to 6000 rpm. |
| Fan mode at `0x1A` | 1 for manual control |
| Fan PWM at `0x1B` | One byte |
| Save | No checksum. The driver follows the write with `02 05 00 00`. |
