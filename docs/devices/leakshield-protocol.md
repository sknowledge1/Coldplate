# LEAKSHIELD USB protocol

How the LEAKSHIELD (USB ID `0c70:f014`) talks over USB. Coldplate has never
been connected to one. The facts come from other projects:

| Source | Licence | What |
|---|---|---|
| the kernel's `aquacomputer_d5next` driver | GPL-2.0-or-later | status report layout, the choice of interface, the values it shows |
| [aquacomputer_d5next-hwmon](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon), the out-of-tree driver | GPL-2.0-or-later | the feed packet and its flow unit byte, the target pressure, the feeders |
| [lnleakshield](https://github.com/looncraz/lnleakshield) | none, so facts only | report length, the two pressure sensors and the correction, pressure and volume change; read from its author's device |
| [aquacomputer_leakshield-update](https://github.com/alexth4ef9/aquacomputer_leakshield-update) | MIT | how often a feed is sent |

Evidence levels as in `docs/devices/d5next-protocol.md`. Everything here
is **reported**. Numbers are big-endian; offsets count from the report ID
byte.

## What Coldplate does with it

| Command | What it does |
|---|---|
| `coldplatectl leakshield status` | reads the status report and calculates the fill percentage |
| `coldplatectl record --node N --changes` | prints which bytes of the status reports change, serial number set to zero; `N` is the node `probe` names |
| Sensors or `coldplatectl leakshield --serial NUMBER live` | the service sends selected live readings every 10 s after confirmation. It needs matching status within 3 s and a reported firmware of at least 1000 |
| `coldplatectl leakshield feed --rpm N --flow L` | checks the device before each feed packet, once or every 10 s |
| `feed` refuses when | the USB serial is missing or ambiguous, the report names another device, `--rpm` is below 1000 without `--force`, or a report is missing, short or shows firmware version 1 |
| `feed` only warns when | the firmware version is another number below 1000: offset 13 is not confirmed on a LEAKSHIELD |
| `feed` warns after a packet when | the status report 1.5 s later does not show the pump speed or flow sent. It keeps sending |

With several devices, put `--serial NUMBER` before `status` or `feed`.
The service stops a live feed if the next reports fail to confirm the
values within 3 s. A match confirms the numbers alone. The unit byte
for pump speed still needs a recording.

The service keeps USB and Linux readings separate. A volume above capacity or a
capacity of zero leaves the fill percentage blank.
[#67](https://github.com/sknowledge1/Coldplate/issues/67) tracks status fields and Windows communication.

## Interfaces

The device shows two HID interfaces. One acts as a keyboard. The kernel
driver takes the other, whose interface protocol is 0; Coldplate does the
same.

## Status report `0x01`

Interrupt IN, 820 bytes (lnleakshield). The kernel needs at least 315.

| Offset | Size | Meaning | Source | Kernel driver |
|---|---|---|---|---|
| 3 | 4 | serial number | kernel | |
| 13 | 2 | firmware version | kernel | |
| 101 | 2 | pump speed the computer sent, rpm; `0x7FFF` = none | kernel | `fan2_input` "User-Provided Pump Speed", as sent; no data for `0x7FFF` |
| 111 | 2 | flow the computer sent, 0.1 l/h; `0x7FFF` = none | kernel | `fan3_input` "User-Provided Flow [dL/h]", as sent; no data for `0x7FFF` |
| 265 | 2 | temperature 1, measured on the electronics, 0.01 °C | kernel; the electronics: the maker's product page | `temp1_input`, × 10 (m°C) |
| 275 | 2 | raw pressure 1, 0.01 mbar, unsigned | lnleakshield | |
| 279 | 2 | raw pressure 2, 0.01 mbar, unsigned | lnleakshield | |
| 281 | 2 | reported average pressure, 0.1 mbar, signed | lnleakshield | |
| 283 | 2 | correction for air pressure, 0.1 mbar, signed | lnleakshield | |
| 285 | 2 | pressure, corrected for air pressure, 0.1 mbar, signed | both | `fan1_input` "Pressure [ubar]", × 100: µbar, as the label says; signed |
| 287 | 2 | temperature 2, measured on the electronics, 0.01 °C | both; the electronics: the maker's product page | `temp2_input`, × 10 (m°C) |
| 291, 293, 295 | 2 each | pressure minimum, target, maximum, 0.1 mbar | kernel | `fan1_min`, `fan1_target`, `fan1_max`, × 100 (µbar) |
| 305 | 2 | pressure change, 0.1 mbar/min, signed | lnleakshield | |
| 307 | 2 | volume change, ml/h, signed | lnleakshield | |
| 311 | 2 | reservoir filled, ml | both | `fan5_input` "Reservoir Filled [ml]", as sent |
| 313 | 2 | reservoir volume, ml | both | `fan4_input` "Reservoir Volume [ml]", as sent |

The [decoder](https://github.com/looncraz/lnleakshield/blob/5494a12773f3488adc130b0beea90f9ec8f13ee8/LeakshieldData.h)
skips bytes 277 and 278. Its [author reported](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/41#issuecomment-1270451746)
380.20 and 380.15 mbar, average 380.1 mbar, correction −19.8 mbar.
Both raw readings exceed the signed range. No missing code is known.
Raw `0x7FFF` reads 327.67 mbar. Coldplate takes all four diagnostics
directly from USB. The gauge uses offset 285.

The kernel reads minimum, target and maximum unsigned. Coldplate reads them
signed: the two agree below 3276.7 mbar.

## Feed packet

The computer can tell the LEAKSHIELD the pump speed and flow. It sends
them as USB bulk OUT to endpoint 2, not through hidraw. 51 bytes:

| Offset | Size | Meaning |
|---|---|---|
| 0 | 1 | `0x04` |
| 1 | 2 | pump speed, rpm |
| 3 | 2 | flow, 0.1 l/h |
| 5 to 32 | 2 each | further values, always `0x7FFF` |
| 33 | 1 | unit of the pump speed: `0x03` rpm, `0x00` when none is sent |
| 34 | 1 | unit of the flow: `0x0C` dl/h, `0x00` when none is sent |
| 35 to 48 | 1 each | `0x00` |
| 49 | 2 | CRC-16/USB over bytes 0 to 48 |

| Behaviour | Source |
|---|---|
| A value sent as `0x7FFF` means none; the device keeps the last real one for 5 minutes | out-of-tree driver |
| aquacomputer_leakshield-update sends pump speed and flow alternately every 10 s | its script |
| Byte 34 is `0x0C` whenever a flow is sent, else `0x00`: seen in a recording of the Windows software, then confirmed on a LEAKSHIELD. Fed a flow without it, that device showed the number without a unit, and its target pressure did not move. With the byte set, its owner said this fixed it | out-of-tree driver, [pull request 41](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/41) and [44](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/44) |
| Byte 33 `0x03` for a pump speed is in the out-of-tree driver and in the example packet of pull request 41. That packet sends a flow with byte 34 `0x00`, so it is not a clean recording. No device has confirmed byte 33. Whether the LEAKSHIELD reads it is **open** | out-of-tree driver, [pull request 41](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/41) |
| The OCTO's unit codes for a packet of the same shape, 4 for rpm and 6 for 0.1 l/h (**seen**, [octo-protocol.md](octo-protocol.md)), do not carry over | the two rows above |
| The target pressure seems to be for information only: unlike the minimum and maximum, it triggered nothing for the driver's author | [pull request 41](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/41) |
| A Python feeder wrote to endpoint 2 without detaching the kernel driver. That hints, weakly, that no kernel driver holds the interface of endpoint 2 | [pull request 41](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/pull/41) |
| Each write to the out-of-tree driver's `fan2_input` or `fan3_input` sends one packet. It also resends the other value as last written, however old. Use only one of the driver, the service or `feed` at a time | out-of-tree driver |

The checksum includes byte 0, unlike the OCTO's reports. Neither source
names the USB interface that holds endpoint 2. Coldplate looks it up in the
device's descriptors and sends nothing if no bulk OUT endpoint 2 is listed.
