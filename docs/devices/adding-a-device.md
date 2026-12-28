# Adding a device

Read [the architecture](../06_architecture.md). Start with the
[recorded devices](https://github.com/sknowledge1/virtual_devices/tree/main/fixtures).
Owners use the [collector without a Windows VM](../13_share-a-device.md#without-a-windows-vm)
or the [recorder with a Windows VM](../13_share-a-device.md#with-a-windows-vm). Older text reports are on
[#68](https://github.com/sknowledge1/Coldplate/issues/68).
The existing udev rule covers the vendor. Check whether Linux already
supplies the readings.

## Evidence

Keep one `<device>-protocol.md` per device. Record the USB identity,
interface, firmware, report IDs and sizes, byte order and offset origin.
Include units, ranges, missing values, checksums and save behaviour.
Name sources and keep conflicting results visible.

| Label | Basis |
|---|---|
| Seen | A device reading or recording. Identify the hardware or simulation and what changed. |
| Decoded | Values fit the layout without an isolated change to confirm them. |
| Reported | Another project's result. Link the source and identify the tested version. |
| Assumed | Inference. Give the supporting observation. |
| Open | Still unknown. |

Use `coldplatectl probe` privately for IDs, descriptors, readings, drivers
and competing programs. It can request feature reports. Serial masking
cannot cover every layout. Keep diagnostics, `record --changes` output,
backups and dumps private. Raw reports go public only as a copy made by the
collector or the recorder. Compare one change at a time on a stand-in.
Only real hardware can establish physical behaviour.

## Implementation

Add the USB identity, kind, report sizes and firmware to
[definitions](../../crates/coldplate-proto/definitions).
Run `python3 tools/regenerate.py` to update the registry and report
capabilities. Compare with a capture. [Recording coverage](https://github.com/sknowledge1/virtual_devices/blob/main/docs/coverage.md)
lists the firmware of each recorded model.

An OCTO or QUADRO field gives raw limits. Its `offset` starts at the
report ID. Its `stride` is the bytes per input or output. `editor` selects
a fan control in the window. `input` makes a number editor, which may have
a narrower range. `demo` is the starting value in the simulation.
Overlapping fields are refused.

In a definition, `tested` lists firmware Coldplate itself was tried on.
The `reported` list holds firmware known from others or not yet written to.
Both change what Coldplate says or reads.

1. Add new kinds to [devices.rs](../../crates/coldplate-proto/src/devices.rs).
   Use [OCTO](octo-protocol.md) as a layout example. Keep decoding,
   validation and write limits in `coldplate-proto`. Test recorded bytes
   with invented serial numbers.
2. Keep hidraw access in `coldplate-device`. Verify the interface, serial,
   model, firmware and length before decoding. Reject ambiguous identities.
3. For status, see [USB readings](../../crates/coldplate-engine/src/usb_readings.rs).
   [ULTIMATE](aquastream-protocol.md) and [farbwerk](farbwerk-usb-protocol.md)
   send input reports. [XT](aquastream-xt-protocol.md),
   [poweradjust 3](poweradjust3-protocol.md) and
   [USB flow meters](highflow-usb-protocol.md) require feature requests.
   Check the meter's product name too.
   Add the device to the list in
   [boards.rs](../../crates/coldplate-engine/src/boards.rs).
4. Plan writable support in an issue using the
   [service design](https://github.com/sknowledge1/Coldplate/issues/224).
   Test writes against a `Port` stand-in. List each new write function in
   `clippy.toml` and mark its call with `#[expect]`. Remove the mark once:
   Clippy must refuse the call. Stay read-only until limits are known or
   working code demonstrates the write.
5. Register [value IDs](../../crates/coldplate-ipc/src/values.rs) for
   pages, logs and automation. Build its pages
   [like the Windows software's](../../CONTRIBUTING.md#looks-words-and-keys).
   Cover `--demo` too. Check existing CLI behaviour.
   Leave `full` unset, since only the OCTO uses it. Update
   [README](../../README.md) and [tested coverage](../../TESTED.md) separately.

| Device files | Where changes go |
|---|---|
| Instructions | One file per family in [guide](guide). |
| Window | Re-export types from `state-FAMILY.slint` through `state.slint`. |
| [Messages](../../crates/coldplate-ipc/src/messages) | Keep each family's version constants and request and event variants together. Cargo joins the enums. |
| Message layout | One line per constant. Keep each closing enum brace at the left margin. Agree the next protocol number before merging. |

Follow the [hardware rules](../../CONTRIBUTING.md#testing-on-a-real-device).
Change one setting at a time.

## Devices without support yet

[TESTED.md](../../TESTED.md) lists more that Coldplate does not recognise.

| Device | What is known | Source |
|---|---|---|
| VISION (`f00c`) | [Interface 0](https://github.com/sknowledge1/Coldplate/issues/68#issuecomment-7952510434) advertises input `0x01` (272 bytes). On firmware 1018, 20 slots of 10 bytes from `0x35`: unit byte, index byte, then a big-endian value, `0x7FFF` when missing. Words at `0x2B` and `0x2D` read about 38 °C, meaning **open**. visioncli's five temperatures from `0x34` do not fit this recording | [Recording](https://github.com/sknowledge1/virtual_devices/tree/main/fixtures/vision-1018). visioncli (no licence, facts only) |
| aquaero 4 (`f0b0`) | [Readings, fan control settings and alarms](aquaero-protocol.md#aquaero-4), [clock, relay, switching times and key lock](aquaero-protocol.md#aquaero-4-timer) and [sensor names](aquaero-protocol.md#changing-an-aquaero-4), never tried on a real unit. Only sensor names can be changed. Changing any other setting is missing and needs the same checks before sending. Only the commands 103 (change) and 102 (save) are used, both reported and untested. Never send 100, 101 or 200 | aerotools (GPL-3.0), descriptors from a real device |
| aquaduct mark II and III (`f0b8`), IV and V (`f002`) | Preserve the specific USB model name when available. | [Family IDs](https://forums.aida64.com/topic/2458-new-lcd-device-support-aquaero/) and [identification](../../crates/coldplate-proto/src/devices.rs) |
| tubemeter (`f0b1`) | HID, product name `tubemeter 1.10` | [USB listing](https://forums.aida64.com/topic/3984-problem-with-lcd-smartie-aidadll-not-working-anymore-crystalfontz-cfa634/) |
| multiswitch | Match an explicit name only on an otherwise unknown product ID. The demo uses a made-up ID. | [Identification](../../crates/coldplate-proto/src/devices.rs) and [demo](../../crates/coldplate-ui/src/demo.rs) |

The [aquaero 4 aquabus list](aquaero-protocol.md#aquaero-4-aquabus)
comes from the controller. It gives no USB identity for an aquastream,
tubemeter or multiswitch.

Compare the [aquaero 4 heat measurements](aquaero-protocol.md#aquaero-4-heat-measurements)
with the display’s Power Measurement page while the loop is warm.
The sensor assignments and the missing code for flow 2 need confirmation.

The aquaero 4 reports its active profile at
[`0x082`](aquaero-protocol.md#aquaero-4). Coldplate never sends the
reported commands 107 (load a profile) or 108 (copy it).

The [aquaero 4 flow settings](aquaero-protocol.md#aquaero-4-flow-settings)
need comparison with the display and both pulse counts on a real unit.
Keep the second input’s reading hidden until its scale is known.
