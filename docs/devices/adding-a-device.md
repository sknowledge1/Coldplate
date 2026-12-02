# Adding a device

How to take a device from recognised to set up, with the OCTO as the model.
Read `docs/architecture.md` first.

## What every device already gets

- `crates/coldplate-proto/src/devices.rs` lists known devices by USB product
  ID, with their kind and support. An unlisted device is shown by the name it
  carries.
- The service checks the plugged-in devices every few seconds (`seen_devices`
  in `crates/coldplate-engine/src/server.rs`). The window lists each by name;
  one without pages gets a page saying so and how to help.
- `coldplatectl probe` prints each device's IDs, HID report descriptor and
  the input reports it sends by itself, with the serial number's bytes set to
  zero unless `--with-serial` is given.
- The udev rule (`packaging/udev/70-coldplate.rules`) lets the logged-in user
  reach every device of the vendor ID; nothing needs adding there.
- Devices the kernel's `aquacomputer_d5next` driver reads are already among
  the computer's sensors: they can be shown, logged and used in the
  automation.

## The steps

### 1. Learn the reports

A device sends a status report about once a second and holds its settings in
a feature report. Learn the layout from the device:

- Compare status reports while changing one measurable thing: a fan speed, a
  temperature held with a finger.
- Compare the settings report before and after changing one setting.
- Record your device's USB traffic while its own software changes one setting.

Note how well each fact is established, as `docs/devices/octo-protocol.md` does: seen
in a recording or read from the device, or only decoded from byte positions.

### 2. Layouts: `crates/coldplate-proto`

Pure functions, no input or output. For the OCTO: `octo/status.rs`,
`octo/settings.rs` and `octo/setting.rs` (each setting's place, range and
unit), `octo/names.rs`, `octo/bulk.rs` (values the host pushes),
`checksum.rs`. A new device gets a module beside `octo`. Tests hold report
bytes with a made-up serial number.

Every writable value needs its limits here: the layers above rely on this
crate to refuse what the device must not be given.

### 3. Transport: `crates/coldplate-device`

`octo.rs` opens the device through hidraw, reads and writes reports, and reads
back every write. Most devices of the family need little more than their
report IDs and lengths.

### 4. Service: `crates/coldplate-engine`

`session.rs`, behind the `Port` trait so it can run against a stand-in, is
written for one OCTO. The first second device will have to make it hold
several; plan that with the maintainers in an issue first.

### 5. Pages: `crates/coldplate-ui`

The pages under the device's name (`ui/fans-page.slint`,
`ui/sensors-page.slint` and so on) and the controller that fills them. Values
named in `crates/coldplate-ipc/src/values.rs` become available to overview
pages, logs and the automation. `src/firmware.rs` models the OCTO's firmware
for `--demo`; a new device needs the same.

### 6. Mark it supported

Once its pages work, set the device's entry in `devices.rs` to
`Support::Full`, and say in the README what was tested on which firmware.
Add what you built to `TESTED.md`: ✅ for what you tried on the device,
🧪 for the rest.

## Safety

A wrong write can stop a pump. Until a device's limits are known, build only
the reading side, unless another project's working code shows how it writes;
then build it and mark it 🧪 in `TESTED.md`. When you try writing on a device:
one setting at a time, on an output nothing depends on, read back after every
write, and restore the saved settings at the end.
