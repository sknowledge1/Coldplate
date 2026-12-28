# AMPINEL power monitor

Reported by the Linux driver author, who compared passive USB input with the
device display under load and at idle. [Hardware checks and interface
number](https://lists.openwall.net/linux-kernel/2026/09/14/3113) cover
one unit, USB revision 0100, which does not identify the firmware.
The [revised layout](https://lists.openwall.net/linux-kernel/2026/09/27/932)
and [Linux sensor names](https://www.kernel.org/doc/html/next/hwmon/aquacomputer_d5next.html)
cover ten readings. The earlier current deviation field is unexplained.

USB `0c70:f015`, interface 1: one vendor application `ff00:0001`, 544 bytes of
input including report ID `01`, about two reports per second. Ignore the
keyboard. Nothing is sent.

Offsets include the ID. Values are unsigned big-endian words.

| Offset | Meaning |
|---|---|
| `03`, `05` | Serial, two five-digit decimal parts joined by a hyphen. Coldplate requires a match with the USB serial, unconfirmed on hardware |
| `6F` to `79`, step 2 | Six channel currents in report order, mA |
| `C7` | Total power, 0.1 W |
| `C9` | Total current, 0.01 A |
| `CF` | Input voltage, mV |
| `E1` | Hotspot, 0.01 °C. Linux treats `7FFF` as missing. Coldplate also reserves `8000` and **assumes** signed as on other models |

Use the totals independently of the six channels. Connector pin order,
differences between types A and B, alarm flags, limits, calibration and
settings are open.
