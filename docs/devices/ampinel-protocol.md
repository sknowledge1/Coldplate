# AMPINEL power monitor

The Linux driver author compared USB input and display.
[Hardware checks and interface
number](https://lists.openwall.net/linux-kernel/2026/09/14/3113) cover one
unit, firmware unknown. The [revised layout](https://lists.openwall.net/linux-kernel/2026/09/27/932)
and [Linux sensor names](https://www.kernel.org/doc/html/next/hwmon/aquacomputer_d5next.html)
cover ten readings. **WS**: shown by the Windows software for a simulated device.

USB `0c70:f015`, interface 1: vendor application `ff00:0001`, 544 bytes of
input with report ID `01`, about two per second. Nothing is sent.

Big-endian words, offsets include the ID. WS signed, Coldplate reads only `E1`
so. Temperatures in 0.01 °C.

| Offset | Meaning |
|---|---|
| `03`, `05` | Serial, two five-digit parts joined by a hyphen, **assumed** to match USB |
| `6F` to `79` | Six channel currents, mA |
| `7B`, `93`, `AB` | Six words each: channel mV, 0.01 W, balance mΩ (WS) |
| `C7`, `C9` | Total 0.1 W, 0.01 A |
| `CB`, `CD` | Current deviation, mA, power loss, 0.01 W (WS) |
| `CF` | Input voltage, mV |
| `D1`, `D3`, `D5` | Maximum 0.1 W, 0.01 A, temperature (WS) |
| `D7`, `D9`, `DF` | Input, output, external temperature (WS). `DF` missing `7FFF` |
| `E1` | Hotspot. Linux treats `7FFF` as missing, WS shows 328 °C. Coldplate drops `8000` too |

Pin order, types A and B, alarms, limits, calibration and most settings are
open.
