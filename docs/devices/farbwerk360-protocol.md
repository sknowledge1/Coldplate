# farbwerk 360 USB protocol

USB `0c70:f010`. Coldplate has no hardware test.

- [aquacontrol](https://github.com/raffaele-90/aquacontrol) `2299824`: tests on
  firmware 1025 and USB traffic from the Windows software
- [open-aqua](https://github.com/lamba92/open-aqua) `ac7ca99`: untested status offsets
- [Driver notes](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon)
  `9ae7fd5`, `re-docs/PROTOCOLS.md`: a 182-byte sample from 1022, collection
  method unspecified

Coldplate and aquacontrol use only HID interface 1. open-aqua assigns
software sensors to vendor interface 0.
Offsets include the ID at zero. Words are big-endian, two bytes.

## Status report `0x01`

Interrupt IN, 182 bytes per open-aqua. ID and roughly 1 s interval
**assumed** from OCTO and offsets. Coldplate and kernel accept ≥90 bytes,
through the last software sensor.

| Offset | Field and conflicting evidence |
|---|---|
| `0x03` | Serial, two words |
| `0x0D` | Firmware per kernel. [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) `9e2d677`, `Farbwerk360.cs`, reads bytes 21–22, giving 9 where `0x0D` gives 1022 |
| `0x32 + 2n`, `0x3A + 2n` | Four physical and sixteen software temperatures, 0.01 °C. The Windows software (simulated) shows all signed, software ones plain. Missing `0x7FFF`, Coldplate also drops `0x8000` |
| 73 decimal onward | LibreHardwareMonitor reads colours here, the Windows software, kernel and Coldplate software sensors 8–16. Hardware **open** |

## Settings report `0x03`

1666-byte HID feature. SET_REPORT takes the whole block and acts immediately.
**Assumed**: GET_REPORT works as on OCTO and in open-aqua.

| Offset | Contents |
|---|---|
| `0x01` | Only `0x0001` accepted. Structure version **assumed** from OCTO's `0x0002` |
| `0x03` | `02 00 A9`, unknown |
| `0x08 + 2n` | Four signed offsets, 0.01 °C (kernel and open-aqua). Coldplate and kernel limit them to ±15 °C, the kernel without 200 ms spacing between transfers |
| `0x10` | Brightness byte 0..255 of all four strips. Individual brightness unknown. For 50% Coldplate writes 127, aquacontrol 128, the Windows software **open** (128 at 50.05%) |
| `0x11` | Strip flags word, `0x0002` off (Windows software, simulated device) |
| `0x13 + 70n` | Twenty LED controllers |
| `0x58B + 3m` | Placement records |
| `0x5C7` | 185 unknown bytes. aquacontrol has zeros up to `0x641`, then ten `FF FF 00 00 00 00` groups (last ends in `78`), then `00 01` |
| `0x680` | [CRC-16/USB](octo-protocol.md#checksum) over bytes 1..1663 |

Wait 3.8 s as on OCTO, then save by HID output
`02 00 00 00 02 00 00 00 00 34 C6`. Unsaved changes vanish on power loss.
aquacontrol instead writes a fixed block without read-back, saves at once and
runs `usbreset` on failure.

### Placement table

Up to twenty triples, one per active controller: controller 1..20, strip
0..3, first LED 0..75. Sorted by strip, then descending controller number.
The tail is zero. aquacontrol assigns 15 of 90 LEDs per controller, Coldplate's
overlap warnings **assume** that.
The [manual §§10.3–10.5](https://aquacomputer.de/tl_files/aquacomputer/downloads/manuals/farbwerk_360_english.pdf)
gives higher rows priority where ranges overlap. Where the report keeps that
order is unknown. Coldplate blocks lighting edits for a malformed table.

Duplicating copies a placed controller's 70 bytes into the next empty record
and adds a triple with the same strip and first LED. Removing clears +0, +1 and
the last controller's triple. Putting back writes record k+1 and its triple from
a backup of the same unit. None renumbers controllers, aquacontrol does after a
removal. Each needs controllers 1..k placed, +0 and +1 zero in later records,
`0x5C7..0x641` zero, a known effect, valid parameters, +4 zero and source `FFFF`.

### LED controllers

| Offset | aquacontrol bytes and interpretation |
|---|---|
| +0/+1 | `0x0F` and effect when used, both zero otherwise. Its empty records 1–9 keep `F0`, source `FFFF`, curves and red colours; 10–20 are zero. "On" byte open: the manual switches each controller per profile, so it may be a mask of four. OCTO has strip and first LED here |
| +2..4, +5 | `F0 00 00` unexplained, then effect flags. OCTO has length, effect and flags word here |
| +6..21 | Matches OCTO per effect. **Assumed** source `0xFFFF`, attenuation 10 and 15, speed and brightness curves. Preserved |
| +22+2i, +40..45 | Nine parameter words, then six zeros |
| +46+4c | Six colours, bytes intensity/green/red/blue (OCTO HSV). aquacontrol uses intensity `0xFF`, unused red `FF 00 FF 00` |

Parameter byte order is **open**: aquacontrol reads little-endian at +23+2i,
Coldplate OCTO big-endian at +22+2i. Both agree for values ≤255 with zero
surrounding high bytes. Coldplate writes stop at 100.

### Effects

Hex codes and flag masks. Parameters in order from zero, aquacontrol defaults
in parentheses. B is background colour 0, a list starts at the given colour.

| Effect | Parameters | Flags | Colours |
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

aquacontrol sets colour counts from list lengths, except wave (fixed 1).
Wave and colour sequence flags borrow untested scanner and sequence masks.
The Windows software reportedly writes wave's shortest and start delays to
parameter 5. Parameters 4 and 6 are unexplained.
Coldplate rejects unseen codes 06, 0D, 12, 14–17 (sound), 18 and 21.

## Review and undo

Coldplate reads first, changes only named bytes and the checksum, and checks
the report before writing and around the save. Undo needs the saved result.
Unknown bytes and unused controllers stay, a restore that would change them
needs a [matching dump or `--unknown-bytes`](../01_user-guide.md).
Only an exact reversal of one duplicate, removal or put-back needs no flag.
For a put-back the file must equal what removing that controller gives.
