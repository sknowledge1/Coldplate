# aquaero USB protocol

How an aquaero 5 or 6 (USB ID `0c70:f001`) takes settings over USB.
Coldplate has never been connected to an aquaero. The facts come from
these projects, named in the "Source" columns below:

| Source | Project | What it covers |
|---|---|---|
| kernel | Linux driver `aquacomputer_d5next` | sensors, fan power, the write sequence |
| hwmon | its out-of-tree version, `aquacomputer_d5next-hwmon` | PWM/DC switch; settings and status reports of an aquaero 5 and 6, firmware 2104 |
| pyquaero | pyquaero (Richard Körber) | report layouts by structure version |
| aerotools | aerotools-ng | aquaero 5, firmware 1027 to 1030 |
| pyaquaero | pyaquaero (Eli Skeggs) | direct speed command, used on an aquaero 6 XT |
| aquacontrol | [aquacontrol](https://github.com/raffaele-90/aquacontrol), commit `2299824`, and its issue #3 | PWM/DC switch, used on an aquaero 6 LT and 5 LT, firmware 2104 |

Evidence levels as in `docs/devices/d5next-protocol.md`: **reported** means
from those projects, not yet seen on Coldplate's hardware. Everything here
is **reported**, except what
the aquaero 6 PRO (firmware 2009) in issue #13 showed: **seen**, read from
that device. Numbers are big-endian; offsets count from the report ID.

## Interfaces

The aquaero shows three HID interfaces under one product ID. Only USB
interface 2, "aquaero Device", carries the reports below. The other two
are a keyboard/mouse and a system control.

| Fact | Source |
|---|---|
| Reports go to interface 2 | pyquaero (`usb.py`), pyaquaero |
| The kernel tells it from the other two by its HID collections | kernel |

Coldplate takes the hidraw node whose USB interface number is 2. It
refuses when there is none.

## Status report `0x01`

An input report the aquaero sends by itself.

| Offset | Field | Source |
|---|---|---|
| `0x05` | structure version: 1200 on firmware 2007 to 2104 | pyquaero, hwmon captures |
| `0x0B` | firmware version | kernel, pyquaero |
| `0x0F` | hardware version: 5600 aquaero 5, 6000 aquaero 6 | hwmon, pyquaero |
| `0xBD` to `0xC3` | the four fan amplifiers' temperatures, 0.01 °C | issue #13 (**seen**) |
| `0xF9` | flow sensor 1, dL/h. The kernel driver shows it as `fan5_input` "Flow sensor 1 [dL/h]", as sent | kernel; issue #13 (**seen**) |
| `0xFB` | flow sensor 2, dL/h. 0 while its input is off, the default. It can count the pulses on fan 1's connector instead. A flow sensor on a poweradjust, over aquabus, is not here. The kernel driver shows it as `fan6_input` "Flow sensor 2 [dL/h]", as sent | kernel; issue #13 (**seen**) |

| Firmware | Length | Source |
|---|---|---|
| 2007 to 2099 | 871 bytes | pyquaero; 2009 in issue #13 (**seen**) |
| 2100 and later | 903 bytes | pyquaero, hwmon captures |

| Older firmware | Source |
|---|---|
| structure version 1013 (firmware 1027 to 1030): fan block one byte later, settings report 2428 bytes | pyquaero, aerotools |
| structure version 1013: status report 661 bytes on firmware 1028 to 1030, 709 bytes on later ones (1036 tested) | pyquaero |
| an aquaero 5 descriptor giving report `0x0B` as 2247 bytes after the ID | aerotools |

## Names

| Fact | Source |
|---|---|
| Names sit in the aquaero's flash memory, not in report `0x0B` | pyquaero |
| Read with output report `0x09`: `09 01`, a 32-bit start address, a 32-bit length, 1024 zero bytes, a 16-bit packet number and `00 00` | pyquaero |
| The answer comes on interface 2's input endpoint in packets of 1038 bytes: data from byte 10, then the 16-bit packet number and two more bytes | pyquaero |
| Structure 1200: two 4096-byte blocks from `0x94000` and `0x95000`, 24 bytes a name. Structure 1013: one block from `0x9C000`, 22 bytes a name | pyquaero |
| ISO-8859-15, filled with zero bytes | pyquaero |
| pyquaero does not write names | pyquaero |

Coldplate neither reads nor writes names.

## Settings report `0x0B`

A feature report of 2707 bytes, report ID included, with no checksum
(kernel, hwmon, pyquaero). The firmware 2009 report descriptor in issue #13
says the same. aquacontrol reads and writes only the first 1025 bytes.
That works on firmware 2104 per its author and issue #3. The rest of the
report is then never written.

Each of the four fans has a 20-byte block from `0x20C`. Its byte at `+0x0F`
is the output mode:

| Output | Offset |
|---|---|
| 1 | 539 (`0x21B`) |
| 2 | 559 (`0x22F`) |
| 3 | 579 (`0x243`) |
| 4 | 599 (`0x257`) |

| Bit | Meaning | Source |
|---|---|---|
| 1 (`0x02`) | PWM; clear for DC | aquacontrol, hwmon |
| 0 (`0x01`) | regulates speed (rpm) instead of power | pyquaero, aerotools |
| byte before (`0x21A`) | flags: hold minimum power `0x01`, fuse `0x02`, start boost `0x04` | pyquaero, aerotools |

The sources read the byte two ways. pyquaero and aerotools read bit 0
alone. hwmon reads a number: 0 power, 1 speed, 2 PWM. Both agree on 0, 1
and 2. aquacontrol writes the whole byte: `0x02` for PWM, `0x00` for DC.

| Model | Outputs that take PWM | Source |
|---|---|---|
| aquaero 5 | 4 only | hwmon (docs and code) |
| aquaero 6 | 1 to 4 | hwmon |

## Writing, and the likely save

| Step | Report | Source |
|---|---|---|
| 1 | feature report `0x0B`, all 2707 bytes | kernel |
| 2 | report `0x06`: `06 00 02 00 00 00 00` | kernel |

The kernel says the manufacturer's software sends step 2 after every
change, so it is most likely the save. Whether the change lasts after a
power loss is **open**.

| How report `0x06` is sent | Source |
|---|---|
| step 2 as a feature report; Coldplate does this | kernel, hwmon |
| `0x06` given as a 7-byte output report | report descriptor |
| other `0x06` commands as an output report, 7 bytes | report descriptor, pyquaero, pyaquaero |

## Report `0x06` commands

| Bytes | Does | Source |
|---|---|---|
| `06 00 (0x63 + n) 00 00 hi lo` | holds fan *n* (1 to 12) at percent × 100 | pyaquaero |
| the same with `FF FF` | gives fan *n* back to the aquaero's own control | pyaquaero |
| `06 90 88` + seconds since 2009-01-01 (32 bits) | sets the clock; Coldplate never sends it | pyquaero |

The speed command does not change the stored settings. Whether a held
speed lasts after a restart or power loss is **open**.

## What Coldplate does

| Command | What it does |
|---|---|
| `coldplatectl aquaero get` | prints model, firmware, structure version, and each output's mode, mode byte and flags. When the settings report holds structure 1200 at `0x01`, as in the hwmon captures and issue #13, it also prints each output's min and max power (fan block `+0x04` and `+0x06`, 0.01 %) and controller (`+0x10`). Controller `0x5C` to `0x7B` is preset 1 to 32, shown with its value from `0x55C`. `0x40`, `0x48` and `0x58` start the PID, two-point and curve controllers (hwmon); `FFFF` is none; any other ID is printed as it is. A line names outputs that follow the same controller. Only reads |
| `coldplatectl aquaero dump` | prints reports `0x01` and `0x0B` as hex, each line with its offset, the serial number set to zero. Only reads |
| `coldplatectl aquaero set output1=pwm` | writes report `0x0B` and then `0x06` |
| `coldplatectl aquaero set --no-save output1=pwm` | writes report `0x0B` only, then reads back and checks as `set` does |
| `coldplatectl aquaero speed --unrecorded 1 60` | sends the speed command for outputs 1 to 4; `auto` gives an output back. It says so when the output regulates speed |

| `set` and `speed` refuse when | Why |
|---|---|
| the descriptor does not give report `0x0B` as 2707 bytes and `0x06` as 7 | other firmware, such as the 2247-byte one above |
| the status report does not give structure 1200 and hardware 5600 or 6000 | other layout or model; the speed command is known only from structure 1200 |

| `set` also refuses when | Why |
|---|---|
| a mode byte is not `0x00`, `0x01` or `0x02`, such as `0x03` | unknown meaning |
| PWM is asked for on an output that regulates speed (`0x01`) | Coldplate knows no byte for PWM with speed regulation |
| PWM is asked for on outputs 1 to 3 of an aquaero 5 | it has PWM on output 4 only |
| an output goes from PWM to DC without `--force` | a pump or fan that needs PWM can stop |

It writes `0x02` for PWM and `0x00` for DC, and keeps every other byte.
DC leaves `0x01` as it is. Then it reads the report back and checks the
mode bytes, also when report `0x06` is refused. It says which step
failed, and the offsets of other bytes that read back differently.

| `speed` also refuses when | Why |
|---|---|
| `--unrecorded` is not given, for any value | Coldplate knows the command only from pyaquaero; no recording backs it |
| a value is below 100 % without `--force` | Coldplate cannot tell which output drives a pump; a lower value could slow or stop one |

## Seen with aquacontrol (issue #3)

An aquaero 5 LT on firmware 2104, changed from Linux:

| Seen | Status |
|---|---|
| The PWM/DC switch works | **reported** |
| The manufacturer's software then shows the controllers as "Preset Values" | **reported** |
| The aquaero does not fall back to its earlier settings when aquacontrol quits | **reported** |
| Virtual sensors are lost after standby power is cut | **reported** |

## Not known

| What | Status |
|---|---|
| Flow sensor calibration: pyquaero has it big-endian at `0x19F`, aerotools at `0x1A0` (structure 1013), aquacontrol little-endian at 416 and 422 | sources disagree; not built |
| aquaero 4 (`0c70:f0b0`): one interface, 552-byte status report | another device; not built here |
| Whether report `0x06` with `02` is a save | **open** |
| Whether mode byte `0x03` exists, and what it does | **open**: no source shows it |
| What the speed command does on an output that regulates speed (`0x01`) | **open** |
| Where a poweradjust's flow sensor shows in the status report | **open** |
| Where the settings report keeps flow sensor 2's input: off or fan 1's connector | **open** |
| Whether flow sensor 2 can count pulses from the aquabus's low pin; the manual says so, issue #13 saw nothing | **open** |
