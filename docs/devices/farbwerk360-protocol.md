# farbwerk 360 USB protocol

USB `0c70:f010`. Coldplate has no hardware test.

[aquacontrol](https://github.com/raffaele-90/aquacontrol) `2299824` reports tests on firmware 1025
and USB traffic from the Windows software. [open-aqua](https://github.com/lamba92/open-aqua) `ac7ca99` gives untested status offsets.
[Driver notes](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon) `9ae7fd5`, `re-docs/PROTOCOLS.md`, include a 182-byte
sample from 1022, collection method unspecified.

## Interfaces and checksum

Coldplate and aquacontrol use only HID interface 1 through hidraw.
open-aqua assigns software sensors to vendor interface 0.
Offsets include ID at zero. Words are big-endian, two bytes.
Settings CRC-16/USB covers bytes 1..1663 (polynomial `0x8005`,
reflected input/output, initial and final XOR values `0xFFFF`).
This matches [OCTO](octo-protocol.md) reflected `0xA001`.

## Status report `0x01`

Interrupt IN, 182 bytes per open-aqua. ID and roughly 1 s interval
**assumed** from OCTO and offsets. Coldplate and kernel accept ≥90 bytes
through the last software sensor.

| Offset | Field and conflicting evidence |
|---|---|
| `0x03` | Serial, two words |
| `0x0D` | Firmware per kernel. [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) `9e2d677`, `Farbwerk360.cs`, reads bytes 21–22, giving 9 where `0x0D` gives 1022. |
| `0x32 + 2n`, `0x3A + 2n` | Four physical and sixteen software temperatures at 0.01 °C. Signed assumed per open-aqua and OCTO. Disconnected `0x7FFF`. Coldplate also drops `0x8000` as for [Linux](../06_architecture.md#what-the-computer-measures). |
| 73 decimal onward | LibreHardwareMonitor colours overlap software sensors 8–16. Coldplate follows kernel and open-aqua pending hardware evidence. |

## Settings report `0x03`

1666-byte HID feature. SET_REPORT takes the whole block and acts immediately.
Coldplate assumes GET_REPORT works as on OCTO and in open-aqua.
See [write checks](#where-coldplate-differs-from-aquacontrol).

| Offset | Contents |
|---|---|
| `0x01` | Only `0x0001` accepted. Structure version assumed from OCTO’s `0x0002`. |
| `0x03` | `02 00 A9`, unknown |
| `0x08 + 2n` | Four signed `sensor<n+1>.offset` words at 0.01 °C (kernel and open-aqua). Old and new must fit ±15 °C including restores. Kernel writes within ±15 K without 200 ms spacing. |
| `0x10` | All four strips’ brightness byte 0..255. Individual brightness unknown. |
| `0x11` | Zero word. Possibly strip flags by OCTO position alone. |
| `0x13 + 70n` | Twenty LED controllers |
| `0x58B + 3m` | Placement records |
| `0x5C7` | 185 unknown bytes. aquacontrol has zeros up to `0x641`, then ten `FF FF 00 00 00 00` groups (last ends in `78`), then `00 01`. |
| `0x680` | Checksum word |

### Placement table

Up to twenty triples from byte 1419, one per active controller.
Each holds controller 1..20, strip 0..3, first LED 0..75.
aquacontrol assigns 15 of 90 LEDs per controller.
Sort by strip then descending controller number. Zero-fill the tail.

Coldplate blocks controller edits for malformed tables.
The window also requires each placed record to start with `0x0F`
and checks first LED limits. Any layout failure blocks all window lighting
edits. CLI brightness and temperature offsets remain independent.

A move changes the output and first LED together. The window and
`move-controller` require a known effect and valid colour count.
Check that named edits reproduce the move and its inverse exactly.
Only the sorted triples and checksum may change. The overlap warnings
assume 15 LEDs per controller. The [manual §§10.3–10.5](https://aquacomputer.de/tl_files/aquacomputer/downloads/manuals/farbwerk_360_english.pdf)
gives higher rows priority where ranges overlap. Where the report keeps
that order is unknown.

A duplicate copies all 70 bytes of a placed controller into the next
empty record. Its triple takes the same strip and first LED. A removal
clears +0, +1 and the last controller’s triple. A put-back writes record
k+1 and its triple from a backup of the same unit. No change renumbers
controllers. Each needs controllers 1..k placed, +0 and +1 zero in later
records and `0x5C7..0x641` zero. The controller needs a known effect,
valid parameters, +4 zero and source `FFFF`.

| Change | Protocol |
|---|---|
| Duplicate, or remove while another placed controller keeps the same 70 bytes | 53 |
| Remove without such a copy, or put back from a backup | 55 |

### LED controllers

| Offset | aquacontrol bytes and interpretation |
|---|---|
| +0/+1 | `0x0F` and effect when used, both zero otherwise. aquacontrol’s empty records 1–9 keep `F0`, source `FFFF`, curves and red colours; 10–20 are zero. Meaning of “on” byte open. The manual switches each controller per profile, so it may be a mask of four. OCTO stores strip and first LED here. |
| +2..4/+5 | `F0 00 00` unexplained, then effect flags byte. OCTO stores length, effect and flags word here. |
| +6..21 | Matches OCTO per effect. Assumed source `0xFFFF`, attenuation 10 and 15, speed and brightness curves. Preserved. |
| +22+2i, +40..45 | Nine [parameter words](#byte-order-of-the-parameters), then six zeros |
| +46+4c | Six colours, bytes intensity/green/red/blue (OCTO HSV). aquacontrol uses intensity `0xFF`, unused red `FF 00 FF 00`. Coldplate edits intensity separately. |

#### Byte order of the parameters

aquacontrol reads little-endian at +23+2i.
Coldplate uses OCTO big-endian at +22+2i.
For values ≤255 with zero surrounding high bytes both agree.
Sliders and Coldplate writes stop at 100. Actual order remains open.

### Effects

Hex codes and flag masks below. Parameters start at zero (`p1` in CLI).
Numbers in parentheses are aquacontrol defaults. Colour lists start
at the indicated index. B means background colour 0.

| Effect | Ordered parameters | Flags | Colours |
|---|---|---|---|
| 01 Single colour | None | | 0 |
| 02 Breathing | Speed (60), intensity (80), delays at full (5) and minimum (20) | | 0 |
| 03 Rotating rainbow | Speed (50), range (100) | 02 reverse | None |
| 04 Blinking | Speed (40), count (1) | 02/04 fade in/out, 08 random, 10 slide | B, list 1 |
| 05 Colour change | Speed (40), count (2) | 04 fade, 08 random, 10 slide | List 0 |
| 07 Sequence | Speed (25), smoothness (30), count, delays after (10) and before (5) | 02 reverse, 04 fade, 08 random | B, list 1 |
| 08 Scanner, 09 Laser | Speed (25), smoothness (40), width (20), start/shortest/longest delays (laser 10/10/40) | 02 reverse, 08 random, 20 colour mode 2, 40 change colour, 80 circular | B, 1, 2 |
| 0A Wave | Speed (25), smoothness (40), width (20), count (1), unknown (80), start delay, unknown, longest delay | 02 reverse, 08 random, 80 circular | B, list 1 |
| 0B Colour sequence | Speed (30), smoothness (40), 1, count, colour change speed (80) | 02 reverse, 08 random | List 0 |
| 0C Colour shift | Speed (30), range (50), total area (25) | 02 reverse | 0 |
| 0E Flame | Intensity (50) | | B, 1, 2 |
| 0F Rain, 10 Snowfall, 11 Stardust | Drop speed, count of drops, size, smoothness, run time, shortest and longest delays | 02 reverse, 08 random, 10 snow | B, 1 |
| 13 Swiping rainbow | Point speed (35), smoothness (10), size (5), colour change speed (90), range (25) | 01 reverse | Point 0, strip 1 |

aquacontrol sets colour counts from list lengths except wave (fixed 1).
Wave and colour sequence flags borrow untested scanner and sequence masks
respectively. The Windows software reportedly writes wave’s shortest and start delays
to parameter 5. Parameters 4 and 6 remain unexplained.
The CLI rejects unseen codes 06, 0D, 12, 14–17 (sound), 18 and 21.

## Review and undo

Lighting and offsets are reviewed separately. Coldplate checks the report
before writing and around the save. Undo needs the saved result.

The window and `coldplatectl` send the same service requests for one-page
settings, controller edits and JSON page restores. The service answers
them during its start delay. Only restores write directly. They hold the
device lock and recheck the full report first.

## Where Coldplate differs from aquacontrol

| Operation | Coldplate | aquacontrol |
|---|---|---|
| Write | Read first, change named bytes and checksum, compare read-back | Fixed device block, replaces unrelated values, skips read-back and uses `usbreset` on failure |
| Save | Wait 3.8 s as on OCTO, send HID output `02 00 00 00 02 00 00 00 00 34 C6`. Unsaved changes vanish on power loss. | Immediate save |
| Answer | After the read-back the service sends `settings-written`, then waits and saves. The window shows the new values and takes the next change, but keeps **Review Changes** grey until the final answer. The service takes no other request for this farbwerk 360 meanwhile. A failed save drops a prepared change. | |
| Brightness | OCTO rounding, 50% → 127. Rounding by the Windows software unknown. | Round percent ×255/100, 50% → 128 |
| Choose effect | `coldplatectl farbwerk360 set` edits placed records only. Specify parameters and colours too. | Replaces record with defaults. Controllers follow creation order and renumber after removal. |
| Copy | Require both placed. Copy effect, visible switches and parameters, used colours and intensities onto destination. Preserve placement, sources, curves, remaining flags and colours. Skip wave parameter 4 and colour sequence parameter 2 (menu selection can set defaults). Verify named edits reproduce report and reverse byte-for-byte. | |
| Restore | JSON preserves unknown bytes and unused controllers. Raw preview lists each changed offset once in °C and unknown byte pairs in hex. An exact reversal of one duplicate, removal or put-back from this unit’s kept CLI copy needs no flag. Other unknown changes require a [matching dump or `--unknown-bytes`](../10_command-line.md#before-any-change). | |
