# What has been tested

Every device the Windows software supports, how much of that Coldplate
does, and whether it was tried on real hardware.

| Answer | Feature parity | Tested on real hardware |
|---|---|---|
| **Yes** | Coldplate does with the device what the Windows software does. | Everything Coldplate does with it worked on a real device. |
| **In progress** | Coldplate reads or sets part of it. | Part of it was tried on a real device. |
| **No** | Coldplate shows at most what the Linux kernel reads. | Nothing was tried on a real device yet. |

Parity leaves out what Coldplate skips on purpose. What it skips, and
what is not built yet: [the user guide](docs/user-guide.md#not-there-yet).

| Device | Feature parity | Tested on real hardware |
|---|---|---|
| OCTO | In progress | In progress |
| QUADRO | In progress | In progress |
| aquaero 5 and 6 (LT, XT, PRO) | In progress | In progress |
| D5 NEXT, also in the ULTITUBE D5 PRO | In progress | No |
| high flow NEXT | In progress | No |
| farbwerk 360 | In progress | No |
| LEAKSHIELD | In progress | No |
| aquaero 4.00 | No | No |
| aquastream ULTIMATE | No | No |
| aquastream XT | No | No |
| high flow USB and mps | No | No |
| poweradjust 2 and 3 | No | No |
| farbwerk | No | No |
| farbwerk nano | No | No |
| VISION | No | No |
| VISION RGBpx | No | No |
| AMPINEL | No | No |

Tests ran on an OCTO with firmware 1021, a QUADRO with 1034, and two
aquaero 6 PRO with 2009 and 2104. The aquaero 4.00 works only with an
older version of the Windows software. Devices that connect only to an
aquaero, such as the Calitemp, count as part of the aquaero.

| Part | Tested |
|---|---|
| Home Assistant's API | With `coldplate --demo` only; not on real hardware with Home Assistant |

## Updating this file

- **Coldplate does more with a device:** change its feature parity.
- **You tried it on a real device:** change its testing, and name the
  firmware above. The pull request says what you tried.
- **Yes means all of it.** A device stays In progress while any part is
  missing or untested.
