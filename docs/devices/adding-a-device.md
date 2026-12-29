# Adding a device

Start with the [recorded devices](https://github.com/sknowledge1/virtual_devices/tree/main/fixtures)
and older text reports on [#68](https://github.com/sknowledge1/Coldplate/issues/68).
Owners [send a new one](../../CONTRIBUTING.md#help-with-a-device).
Check whether Linux already supplies the readings. Serve virtual devices
to a VM only.

## Evidence

Keep one `<device>-protocol.md` per device: USB identity, interface, firmware,
report IDs and sizes, byte order, offset origin, units, ranges, missing values,
checksums and save behaviour. Name sources, keep conflicting results visible.

| Label | Basis |
|---|---|
| Seen | A device reading or recording. Name the hardware or simulation and what changed |
| Decoded | Values fit the layout, no isolated change confirms them |
| Reported | Another project's result. Link the source, name the tested version |
| Assumed | Inference. Give the supporting observation |
| Open | Still unknown |

Keep `coldplatectl probe` and `record --changes` output, backups and dumps
private: serial masking cannot cover every layout. Raw reports go public only
as a copy made by the collector or the recorder. Compare one change at a time
on a stand-in. Only real hardware can establish physical behaviour.

## Implementation

1. Add the device to the [definitions](../../crates/coldplate-proto/definitions)
   and run `python3 tools/regenerate.py`. `tested` lists firmware Coldplate
   itself was tried on, `reported` firmware known from others or not yet
   written to. Leave `full` unset, only the OCTO uses it. Compare with a capture.
2. Add new kinds to [devices.rs](../../crates/coldplate-proto/src/devices.rs).
   Decoding, validation and write limits stay in `coldplate-proto`, hidraw
   access in `coldplate-device`. Verify interface, serial, model, firmware and
   length before decoding. Reject ambiguous identities. Test recorded bytes
   with invented serial numbers.
3. Add status to [USB readings](../../crates/coldplate-engine/src/usb_readings.rs)
   and [boards.rs](../../crates/coldplate-engine/src/boards.rs).
4. Plan writes in an issue using the
   [service design](https://github.com/sknowledge1/Coldplate/issues/224).
   Stay read-only until limits are known or working code demonstrates the
   write. Test against a `Port` stand-in. List each new write function in
   `clippy.toml` and mark its call with `#[expect]`. Remove the mark once:
   Clippy must refuse the call.
5. Register [value IDs](../../crates/coldplate-ipc/src/values.rs), put
   [messages](../../crates/coldplate-ipc/src/messages) in the family's own file
   and agree the next protocol number before merging. Build the pages
   [like the Windows software's](../../CONTRIBUTING.md#looks-words-and-keys),
   with `--demo`. Update [README](../../README.md) and
   [tested coverage](../../TESTED.md).

Follow the [hardware rules](../../CONTRIBUTING.md#testing-on-a-real-device).
Change one setting at a time.

## Devices without support yet

[TESTED.md](../../TESTED.md) lists more that Coldplate does not recognise.

- **VISION** (`f00c`): [interface 0](https://github.com/sknowledge1/Coldplate/issues/68#issuecomment-7952510434)
  advertises input `0x01` (272 bytes). In a
  [recording](https://github.com/sknowledge1/virtual_devices/tree/main/fixtures/vision-1018)
  on firmware 1018, 20 slots of 10 bytes from `0x35`: unit byte, index byte,
  big-endian value, `0x7FFF` when missing. Words at `0x2B` and `0x2D` read about
  38 °C, `0x0F` always 0, meaning **open**. Features `0x03` (989 bytes), `0x05`
  (1028), `0x07` (12), `0x08` (3091), `0x09` (141), `0x0A` (71), output `0x04`
  (51). `0x03` and `0x08` end in the [OCTO checksum](octo-protocol.md#checksum),
  `0x08` starts with 24-byte names (**inferred**). For a simulated one the Windows
  software read signed slots and wrote daylight saving `0x69`, page visibility `0x6F`,
  standby `0x346`, flow limit `0x34D` in `0x03`.
- **aquaduct** mark II and III (`f0b8`), IV and V (`f002`):
  [family IDs](https://forums.aida64.com/topic/2458-new-lcd-device-support-aquaero/).
  Preserve the specific USB model name.
- **tubemeter** (`f0b1`): HID, product name `tubemeter 1.10`
  ([USB listing](https://forums.aida64.com/topic/3984-problem-with-lcd-smartie-aidadll-not-working-anymore-crystalfontz-cfa634/)).
- **multiswitch**: product ID unknown, matched by explicit name only. The
  demo's ID is made up.
