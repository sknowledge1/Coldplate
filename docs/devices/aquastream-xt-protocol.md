# aquastream XT USB protocol

Pump `0c70:f0b6`. Coldplate requests status and settings and writes only the
manual fan power. No hardware check yet. The
[ULTIMATE](aquastream-protocol.md) streams input instead.
The [driver](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/aquacomputer_d5next.c) and [samples](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/tree/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/re-docs/aquastreamxt) report these fields.
[LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/920c78236589abfe7431eb077495ffc7603424bd/LibreHardwareMonitorLib/Hardware/Controller/AquaComputer/AquastreamXT.cs#L133-L141) (MPL-2.0) gives the maximum pump speed and fan output scale.

Words are little-endian, 16 bits. Offsets include the ID at zero.

## Status feature report `0x04`

Exactly 66 bytes.

| Offset | Field and conversion | Sample |
|---|---|---|
| `0x07` | Fan voltage, V = raw / 63 | 0 V |
| `0x09` | Pump voltage, V = raw / 61 | 12.066 V |
| `0x0B` | Estimated pump current, mA = (raw × 176 / 100) − 52, linear fit | 499 mA |
| `0x0D` | Fan controller temperature, 0.01 °C | 38.52 °C |
| `0x0F`, `0x11` | External, coolant temperature, 0.01 °C | 18.75, 23.00 °C |
| `0x13`, `0x15` | Pump speed, maximum, rpm = 45 000 000 / raw | 3846, 6000 rpm |
| `0x1B` | Fan speed, four bytes, rpm = 5 646 000 / raw, 0 from 300 000 (**assumed** limit) | 300 000 raw |
| `0x1F` | Fan output, % = byte × 100 / 255 ([layout](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/re-docs/aquastreamxt/aquastreamxt_sensors.hexpat) agrees) | 0 % |
| `0x32` | Firmware | 1017 |
| `0x3A` | Serial, one word | Omitted |
| `0x3C`–`0x41` | Device key, private | Omitted |

Maximum pump frequency is 750 000 Hz / period at `0x15`.
A zero fan count is no reading. The Windows software reads four bytes
(**decoded**): 21 rpm at 266 625, 0 at 300 000. Two, as in the driver, are wrong
below 86 rpm. [PR 49](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/49) saw over 100 000 rpm near a stop,
in the Windows software too, cause **open**.
Missing temperature: `0x7FFF` (driver). **Assumed**: signed, missing `0x8000`.
The manual, chapter 4, gives the fan output to Advanced and Ultra, its controller
to Ultra alone. No known byte tells the edition.

## How Coldplate checks a report

The driver's debugfs `serial_number` prints two five-digit decimal words
joined by a hyphen, the second zero. Coldplate **assumes** one to five decimal
USB digits with optional `-00000`, matching the nonzero serial word.
It needs a unique serial (other spellings count as duplicates), one matching
interface and firmware ≥1000.

## Settings feature report `0x06`

The driver requests 66 bytes, its [sample](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/re-docs/aquastreamxt/aquastreamxt_control.bin) has 52.
[openstreamcontrol](https://github.com/catpawsniffer/openstreamcontrol/blob/741688b76f/openstreamcontrol.py) reports 51, names no firmware and writes back the length it read.
Coldplate requests 67 and accepts only 51, 52 or 66. Other bytes are unknown.
From the driver's layout unless named:

| Offset | Field | Sample |
|---|---|---|
| `0x01` | aquabus address (openstreamcontrol) | 10 |
| `0x02` | Connector 0 flow sensor, 1 aquabus (openstreamcontrol), unverified | 0 |
| `0x03` | Pump mode, **open**. The driver writes `0x14` for manual. Layout and openstreamcontrol: bit 1 automatic, 5 hold minimum. Bit 4, set in `0x14`, is the flow sensor in the layout, aquabus in openstreamcontrol | `0x04` |
| `0x08` | Pump speed setting, rpm = 45 000 000 / raw (driver) | 4200 rpm |
| `0x0E` | Alarm bits: external, coolant, pump, fan speed, flow, output overload, amplifier at 80 and 100 °C | flow |
| `0x0F` | Speed signal bits: fan speed, flow sensor, pump speed, static speed, off on alarm | pump speed |
| `0x12` | Flow alarm limit, **open**. 16 bits in the layout. openstreamcontrol reads 32, l/h = 3 994 070 / raw, 30.0 l/h in its report. Coldplate shows the lower word | 0 |
| `0x16`, `0x18` | External, coolant alarm limit, 0.01 °C | 48.00 °C |
| `0x1A` | Fan mode bits: manual (driver writes 1), automatic, hold minimum | manual |
| `0x1B` | Fan power, written as round(% × 255 / 100) (driver) | 100 % |
| `0x1C` | Controller hysteresis, raw | 100 |
| `0x1E` | Controller source, unverified. 1 external, 2 coolant (openstreamcontrol) | 2 |
| `0x1F` | Controller target, 0.01 °C | 35.00 °C |
| `0x21`–`0x26` | Controller P, I, D, raw words | 100 each |
| `0x27`, `0x29` | Controller temperature range, 0.01 °C | 24.00, 41.00 °C |
| `0x2B`, `0x2C` | Fan minimum, maximum, % = byte × 100 / 255 | 30, 100 % |
| `0x2F`, `0x31` | Pump minimum, maximum, rpm = 45 000 000 / raw. [openstreamcontrol](https://github.com/catpawsniffer/openstreamcontrol) limits them to 3000–6000 | 3480, 6000 rpm |

### Fan power writes

Coldplate changes only `0x1B`, and only while `0x1A` has manual set, automatic
clear and no unnamed bit. There is no checksum.

1. A fresh status and `0x06` must equal the reviewed report byte for byte.
2. Send the report at the length it read, then `02 05 00 00` on feature report
   `0x02`. **Assumed**: the driver's comment says the Windows software sends it
   after every change.
3. Read `0x06`. A different report is unconfirmed.

Undo keeps the reports before and after the last write and works only while the
pump holds the later one. The original, from before Coldplate's first write,
goes back only while the pump differs from it at `0x1B` alone. After an
unconfirmed write that did arrive, nothing is sent until its undo pair is kept.
