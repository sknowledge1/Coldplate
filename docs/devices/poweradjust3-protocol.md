# poweradjust 3 USB protocol

Coldplate requests status through hidraw from a poweradjust 3
(`0c70:f0bd`). It reads no settings and writes nothing to the controller.
On aquabus alone, the [aquaero](aquaero-protocol.md#devices-on-aquabus)
reports the fan and flow as its own.

## Status feature report `0x03`

The [aquacomputer_d5next-hwmon driver](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/blob/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/aquacomputer_d5next.c#L1225-L1304)
and its [layout and sample](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/tree/9ae7fd514d635f2d8bc5cdfefbbeecd4198641e9/re-docs/poweradjust3)
are the sources for these **reported** fields.
Coldplate has yet to read a real poweradjust 3 over USB.

The sample contains 49 bytes, counting the report ID at byte zero.
The driver requests 50 bytes. Coldplate accepts 49 bytes and provisionally
accepts 50. It requests 51 to detect longer replies.
Each word is two bytes, little-endian.

| Offset | Field | Unit per step | Sample |
|---|---|---|---|
| `0x01` | Fan controller temperature | 0.01 °C | 39.78 °C |
| `0x03` | External temperature | 0.01 °C | 24.74 °C |
| `0x05` | Output current | 1 mA | 120 mA |
| `0x07` | Output voltage | 0.01 V | 11.93 V |
| `0x09` | Flow | 0.01 l/h | 638.74 l/h |
| `0x0B` | Speed | 1 rpm | 1300 rpm |
| `0x21` | Firmware version | 1 | 1010 |
| `0x27` | Serial number | One word | Omitted |
| `0x29`–`0x2E` | Device key | Six bytes discarded by the status reader | Omitted |

The driver treats `0x7FFF` as a missing temperature.
Coldplate **assumes** signed temperatures on USB and treats `0x8000` as missing too.
It keeps Linux temperatures as supplied.

The out-of-tree driver divides the unsigned flow word by ten and rounds
to the nearest dL/h. It labels `fan2_input` as `Flow speed [dL/h]`.
For the sample, the USB value 63874 gives 6387 dL/h in Linux, or 638.7 l/h.
Zero speed and zero flow count as readings.
The flow scale and what a disconnected sensor reports still need checking on hardware.

## How Coldplate checks a report

Sensors and `coldplatectl poweradjust3 [--serial NUMBER] status` use
the [aquastream XT serial checks](aquastream-xt-protocol.md#how-coldplate-checks-a-report).
Coldplate **assumes** one to five decimal digits with an optional `-00000` suffix.
The number must match the nonzero serial word.
Coldplate requires a unique serial, one matching interface and firmware
of at least 1000.

## Open questions

The layout calls byte `0x0D` fan PWM. Its meaning and scale remain **open**.
Coldplate cannot tell Standard from Ultra or identify a pump by its speed.
The settings layout and [output control](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/109)
remain **open**.
