# aquaero USB protocol: PWM or DC

Coldplate changes one thing on an aquaero (USB ID `0c70:f001`): whether
each of its four outputs drives its fan or pump with PWM or DC. Coldplate
has never been connected to an aquaero. Every fact here comes from
[aquacontrol](https://github.com/raffaele-90/aquacontrol) (commit
`2299824`: `engine.py`, `PROTOCOL.md`, `README.md`). Its author tested it on
an aquaero 6 LT with firmware 2104 and says other firmware may differ. The
kernel's `aquacomputer_d5next` driver, which aquacontrol reads the sensors
through, cannot make this change.

Evidence levels as in `docs/devices/d5next-protocol.md`: **reported** means
from aquacontrol's code or notes, not yet seen on Coldplate's hardware.

## Report `0x0B`

aquacontrol reads HID feature report `0x0B` as 1025 bytes, the report ID
included. It changes one byte and writes all 1025 bytes back as the same
feature report. **reported**

| Offset | Output |
|---|---|
| 539 (`0x21B`) | 1 |
| 559 (`0x22F`) | 2 |
| 579 (`0x243`) | 3 |
| 599 (`0x257`) | 4 |

Each holds `0x00` for DC ("power controlled") or `0x02` for PWM.
**reported**

It computes no checksum and sends no save command. Its README says it
never saves the settings to the device's memory. Whether such a change
lasts after a power loss is **open**.

## The length disagreement

| Source | Report `0x0B` | Notes |
|---|---|---|
| aquacontrol | 1025 bytes | for reading and writing |
| open-aqua (commit `ac7ca99`), device table | 2707 bytes (`0xA93`) | its code has no PWM/DC switch; it would read and write all 2707 bytes, put the OCTO's CRC-16/USB in the last two, and send no save command; not said to be tried on an aquaero |
| open-aqua's notes, section 9.1 | 1025 bytes | the same four offsets and values as aquacontrol |
| aquaero 6 PRO, firmware 2009 (issue #13) | 2707 bytes, report ID included | a feature report in its HID report descriptor; **read from the device** |

At 2707 bytes, aquacontrol handles only the first 1025, with no checksum
among them. That 2009 descriptor gives these reports:

| Report | Kind | Bytes |
|---|---|---|
| `0x01` | input | 871 |
| `0x03` | input | 8 |
| `0x04` | output | 2114 |
| `0x06` | output | 7 |
| `0x07` | output | 17 |
| `0x08` | feature | 2113 |
| `0x09` | output | 1038 |
| `0x0A` | output | 28 |
| `0x0B` | feature | 2707 |
| `0x0C` | input | 1038 |

Asked for 1025 bytes, such a device would most likely send the first 1025.
A write of 1025 bytes would be shorter than the report it expects. What the
aquaero does with a short write is **open**. Whether firmware 2104
describes the report as 1025 bytes is **open**.

## What Coldplate does

`coldplatectl aquaero get` prints each output's mode. `coldplatectl aquaero
set output1=pwm` does what aquacontrol does, and no more:

1. Reads report `0x0B` as 1025 bytes, from the first of the aquaero's HID
   interfaces that answers.
2. Refuses unless the report descriptor gives report `0x0B` as 1025 bytes,
   so firmware like 2009 is never sent a short write. Refuses too when the
   descriptor cannot be read or holds items Coldplate does not follow.
   `get` says when the descriptor gives another length.
3. Refuses unless the device sent exactly 1025 bytes, `0x0B` first, and all
   four outputs hold `0x00` or `0x02`. Anything else suggests other
   firmware.
4. Changes only the bytes of the outputs asked for, and writes the 1025
   bytes back.
5. Reads the report again and checks those bytes hold what was written.

It adds no checksum and sends no save command, because aquacontrol does
neither. Switching an output from PWM to DC needs `--force`: a pump or fan
that needs a PWM signal can stop in DC mode.

## Not known

| What | Status |
|---|---|
| Flow sensor calibration in the same report (aquacontrol: 16-bit, little-endian, at 416 and 422) | not built |
| How the rest of the report is laid out, and whether it changes by itself between a read and a write | **open** |
