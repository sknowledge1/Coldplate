# farbwerk USB protocol

The original farbwerk (`0c70:f00a`) differs from the [360](farbwerk360-protocol.md).
The service and `coldplatectl farbwerk [--serial NUMBER] status`
only listen on read-only hidraw. They send nothing.
Coldplate has no hardware check yet.
The [AIDA64 sample](https://forums.aida64.com/topic/7294-fixed-aquacomputer-farbwerk-360/#comment-31372) includes both models.
These values come from the original’s `FW Input Report`, starting
with the structure word.

## Status report `0x01`

Big-endian words, with offsets counting the ID at zero.

| Offset | Field | Sample |
|---|---|---|
| `0x01` | Structure version | 4 |
| `0x03`, `0x05` | Serial number | Matches the USB serial |
| `0x15` | Firmware version | 1009 |
| `0x2F`, `0x31`, `0x33`, `0x35` | Inputs 1 to 4, 0.01 °C per step | Missing, 17.36 °C, 18.86 °C, 17.39 °C |
| `0x43`, `0x49`, `0x4F`, `0x55` | First of three colour words per output | All four read 8190, 5346, 0 |

## Identifying a report

[LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/9e2d677cefff5c614ecc38da88fbc447eb478e2a/LibreHardwareMonitorLib/Hardware/Controller/AquaComputer/Farbwerk.cs#L88-L117) checks ID `0x01` and [140 bytes](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/9e2d677cefff5c614ecc38da88fbc447eb478e2a/LibreHardwareMonitorLib/Hardware/Controller/AquaComputer/Farbwerk.cs#L17-L26).
The sample lists 140 but prints 138 without ID.
Coldplate accepts 140 and provisionally 139 including ID.
It requires structure 4, one matching interface and a unique, nonzero
USB serial matching two zero-padded five-digit decimal words joined by a hyphen.

The [Linux driver](https://github.com/torvalds/linux/blob/v6.16/drivers/hwmon/aquacomputer_d5next.c#L103-L104) [defaults](https://github.com/torvalds/linux/blob/v6.16/drivers/hwmon/aquacomputer_d5next.c#L1843-L1845) to firmware at `0x0D`
(`0xFF00` here). LibreHardwareMonitor’s offset matches 1009.
Coldplate **assumes** firmware below 1000 indicates startup.

## Interpreting the readings

[Driver notes](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/re-docs/PROTOCOLS.md#L430-L445) and LibreHardwareMonitor agree on input offsets.
`0x7FFF` means missing. Coldplate **assumes** signed temperatures and
missing `0x8000`. Use readings only in temperature mode.
Coldplate cannot detect the [manual’s resistance and voltage modes](https://aquacomputer.de/handbuecher.html?file=tl_files/aquacomputer/downloads/manuals/farbwerk_english.pdf#page=14).

[LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/9e2d677cefff5c614ecc38da88fbc447eb478e2a/LibreHardwareMonitorLib/Hardware/Controller/AquaComputer/Farbwerk.cs#L41-L52) reports RGB order.
Coldplate divides each word by 81.90 and rounds to 0.1%
(here 100.0%, 65.3%, 0.0%). Assuming [13-bit resolution](https://shop.aquacomputer.de/Monitoring-and-Controlling/farbwerk/farbwerk-USB-aquabus-version%3A%3A3232.html?language=en),
it keeps zero and drops values above 8191.
Order and scale need checking against known colours.

## Open questions

Other structures, Bluetooth USB ID and output sources remain unknown.
The sample lists 53 output and 237 feature bytes.
Settings layout and [control report size](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/87) remain unverified.
