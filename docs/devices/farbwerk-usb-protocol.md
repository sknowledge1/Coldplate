# farbwerk USB protocol

The original farbwerk uses USB ID `0c70:f00a`.
The [farbwerk 360](farbwerk360-protocol.md) has a different layout.
The service and `coldplatectl farbwerk [--serial NUMBER] status` listen
for input reports on a read-only hidraw handle. They request no settings
and send nothing to the controller.

## Status report `0x01`

Coldplate has yet to read a physical farbwerk.
The [AIDA64 forum sample](https://forums.aida64.com/topic/7294-fixed-aquacomputer-farbwerk-360/#comment-31372)
includes an original farbwerk alongside several 360s.
The figures below are **decoded** from the original controller’s
`FW Input Report`. The first printed word is the structure version.
Offsets here count from the report ID at byte zero. Words are big-endian.

| Offset | Field | Sample |
|---|---|---|
| `0x01` | Structure version | 4 |
| `0x03`, `0x05` | Serial number | Matches the USB serial |
| `0x15` | Firmware version | 1009 |
| `0x2F`, `0x31`, `0x33`, `0x35` | Inputs 1 to 4, 0.01 °C per step | Missing, 17.36 °C, 18.86 °C, 17.39 °C |
| `0x43`, `0x49`, `0x4F`, `0x55` | First of three colour words per output | All four read 8190, 5346, 0 |

## Identifying a report

[LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/9e2d677cefff5c614ecc38da88fbc447eb478e2a/LibreHardwareMonitorLib/Hardware/Controller/AquaComputer/Farbwerk.cs#L88-L117)
checks for ID `0x01` and [140 bytes](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/9e2d677cefff5c614ecc38da88fbc447eb478e2a/LibreHardwareMonitorLib/Hardware/Controller/AquaComputer/Farbwerk.cs#L17-L26).
The sample lists that input size but prints 138 bytes without the ID.
Coldplate accepts 140 bytes and provisionally accepts 139, counting the ID.
It requires structure 4 and one matching interface.
Each serial word gives five decimal digits with leading zeros.
Coldplate joins the two groups with a hyphen and checks the result against
the unique USB serial. It rejects an all-zero serial.

The [Linux driver](https://github.com/torvalds/linux/blob/v6.16/drivers/hwmon/aquacomputer_d5next.c#L103-L104)
[defaults](https://github.com/torvalds/linux/blob/v6.16/drivers/hwmon/aquacomputer_d5next.c#L1843-L1845)
to firmware at `0x0D`. That word holds `0xFF00` in this sample.
LibreHardwareMonitor’s offset gives the reported version.
Coldplate **assumes** firmware numbers below 1000 indicate startup.

## Interpreting the readings

The [driver notes](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/re-docs/PROTOCOLS.md#L430-L445)
and LibreHardwareMonitor agree on the four input offsets.
`0x7FFF` means no reading. Coldplate **assumes** signed temperatures
and also treats `0x8000` as missing.
[Section 9.1 of the manual](https://aquacomputer.de/handbuecher.html?file=tl_files/aquacomputer/downloads/manuals/farbwerk_english.pdf#page=14)
also allows resistance and voltage. Coldplate cannot detect those modes.
Only use the temperatures for inputs set to temperature mode.

[LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/9e2d677cefff5c614ecc38da88fbc447eb478e2a/LibreHardwareMonitorLib/Hardware/Controller/AquaComputer/Farbwerk.cs#L41-L52)
**reports** red, green and blue in that order.
Coldplate follows its conversion, dividing each word by 81.90
and rounding to 0.1%. The sample gives 100.0%, 65.3% and 0.0%.
Coldplate **assumes** the [13-bit channel resolution](https://shop.aquacomputer.de/Monitoring-and-Controlling/farbwerk/farbwerk-USB-aquabus-version%3A%3A3232.html?language=en)
also applies to these words. It keeps zero and treats values above 8191
as missing. The order and scale need checking against known colours.

## Open questions

Other structures, the Bluetooth variant’s USB ID and the source driving
each output remain **open**. The sample lists 53 output bytes and
237 feature bytes. These sizes do not establish the settings layout.
[Driver PR 87](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/87)
leaves the control report size unverified.
