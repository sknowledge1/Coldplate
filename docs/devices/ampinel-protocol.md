# AMPINEL power monitor

Reported by the Linux driver author, who compared passive USB input with
the device display under load and at idle. [Hardware checks and interface
number](https://lists.openwall.net/linux-kernel/2026/09/14/3113) cover
one unit, USB revision 0100. This revision does not identify the firmware.
The [revised layout](https://lists.openwall.net/linux-kernel/2026/09/27/932)
and [Linux sensor names](https://www.kernel.org/doc/html/next/hwmon/aquacomputer_d5next.html)
cover ten readings. The earlier current deviation field is unexplained.

## Status

USB `0c70:f015`, interface 1. Check for one vendor application
`ff00:0001` and 544 bytes of input including report ID `01`. Ignore the
keyboard. The device sends about two reports per second. No feature
request, output, settings report or save is needed.

Offsets include the ID. Each value is one unsigned big-endian word unless
noted. Coldplate requires the two serial words to match the USB serial. This
match still needs confirmation on hardware.
The service drops readings after two seconds without a valid report.

| Offset | Meaning | Unit or encoding |
|---|---|---|
| `03`, `05` | Serial | Two five-digit decimal parts joined by a hyphen |
| `6F` to `79`, step 2 | Six channel currents in report order | mA |
| `C7` | Total power | 0.1 W |
| `C9` | Total current | 0.01 A |
| `CF` | Input voltage | mV |
| `E1` | Hotspot | 0.01 °C. Linux treats `7FFF` as missing. Coldplate also reserves `8000` and assumes signed temperatures as on other models. |

Use the reported totals independently of the six channels. The bars
compare currents in one sample. Connector pin order, differences between
types A and B, alarm flags, limits and calibration remain open. No settings
can be changed.
