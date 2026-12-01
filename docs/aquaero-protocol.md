# aquaero USB protocol: PWM or DC

The one thing Coldplate changes on an aquaero (USB ID `0c70:f001`): whether
each of its four outputs drives its fan or pump with a PWM signal or with a
DC voltage. Coldplate has never been connected to an aquaero. Every fact
here comes from [aquacontrol](https://github.com/raffaele-90/aquacontrol)
(commit `2299824`: `engine.py`, `PROTOCOL.md`, `README.md`). Its author
tested it on an aquaero 6 LT with firmware 2104 and says other firmware may
differ. The kernel's `aquacomputer_d5next` driver cannot make this change;
aquacontrol reads the aquaero's sensors through that driver.

Evidence levels as in `docs/d5next-protocol.md`: **reported** means from
aquacontrol's code or notes, not yet seen on Coldplate's hardware.

## Report `0x0B`

aquacontrol reads HID feature report `0x0B` with a length of 1025 bytes,
the report ID included, changes one byte, and writes all 1025 bytes back as
the same feature report. **reported**

| Offset | Output |
|---|---|
| 539 (`0x21B`) | 1 |
| 559 (`0x22F`) | 2 |
| 579 (`0x243`) | 3 |
| 599 (`0x257`) | 4 |

Each holds `0x00` for DC ("power controlled") or `0x02` for PWM.
**reported**

It computes no checksum and sends no save command afterwards. Its README
says it never saves the aquaero's settings to the device's memory. Whether a
change made this way lasts after a power loss is **open**.

## The length disagreement

- aquacontrol: 1025 bytes, for reading and writing.
- open-aqua (commit `ac7ca99`): its device table gives report `0x0B` as
  2707 bytes (`0xA93`); its notes (section 9.1) give 1025 bytes, with the
  same four offsets and values as aquacontrol.

open-aqua's code, which has no PWM/DC switch, would read and write the
whole 2707 bytes, put the OCTO's CRC-16/USB in the last two, and send no
save command. It does not say this was tried on an aquaero.

If the report is really 2707 bytes, aquacontrol reads and writes only its
first 1025, and there is no checksum among them to check. Which is right is
**open**.

## What Coldplate does

`coldplatectl aquaero get` prints each output's mode. `coldplatectl aquaero
set output1=pwm` does what aquacontrol does, and no more:

1. Reads report `0x0B` with a length of 1025 bytes, from the first of the
   aquaero's HID interfaces that answers, as aquacontrol does.
2. Refuses unless the device sent exactly 1025 bytes, with `0x0B` first, and
   all four outputs hold `0x00` or `0x02`. Anything else suggests other
   firmware.
3. Changes only the bytes of the outputs asked for, and writes the 1025
   bytes back.
4. Reads the report again and checks that those bytes hold what was written.

It adds no checksum and sends no save command, because aquacontrol does
neither. Switching an output from PWM to DC needs `--force`: a pump or fan
that needs a PWM signal can stop in DC mode.

## Not known

- Flow sensor calibration in the same report (aquacontrol: 16-bit,
  little-endian, at 416 and 422). Not built.
- How the rest of the report is laid out, and whether it changes by itself
  between a read and a write. **open**
