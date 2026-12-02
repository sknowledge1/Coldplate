# Adding a device

How to take a device from recognised to set up, with the OCTO as the model.
Read `docs/architecture.md` first.

## What every device already gets

| What | Where |
|---|---|
| Known devices by USB product ID, with their kind and support. An unlisted device is shown by the name it carries | `crates/coldplate-proto/src/devices.rs` |
| The service checks the plugged-in devices every few seconds. The window lists each by name; one without pages gets a page saying so and how to help | `seen_devices` in `crates/coldplate-engine/src/server.rs` |
| Each device's IDs, HID report descriptor and the input reports it sends by itself, with the serial number's bytes set to zero unless `--with-serial` is given | `coldplatectl probe` |
| The logged-in user can reach every device of the vendor ID; nothing needs adding there | the udev rule, `packaging/udev/70-coldplate.rules` |
| Devices the kernel's `aquacomputer_d5next` driver reads are already among the computer's sensors: they can be shown, logged and used in the automation | |

## The steps

| Step | Crate | OCTO files |
|---|---|---|
| 2. Layouts | `crates/coldplate-proto` | `octo/status.rs`, `octo/settings.rs` and `octo/setting.rs` (each setting's place, range and unit), `octo/names.rs`, `octo/bulk.rs` (values the host pushes), `checksum.rs` |
| 3. Transport | `crates/coldplate-device` | `octo.rs` |
| 4. Service | `crates/coldplate-engine` | `session.rs` |
| 5. Pages | `crates/coldplate-ui` | the pages under the device's name (`ui/fans-page.slint`, `ui/sensors-page.slint` and so on) and the controller that fills them; `src/firmware.rs`, the firmware model for `--demo` |

### 1. Learn the reports

A device sends a status report about once a second and holds its settings
in a feature report. Learn the layout from the device:

- Compare status reports while changing one measurable thing: a fan speed,
  a temperature held with a finger.
- Compare the settings report before and after changing one setting.
- Record your device's USB traffic while its own software changes one
  setting.

Note how well each fact is established, as `docs/devices/octo-protocol.md`
does: seen in a recording or read from the device, or only decoded from byte
positions.

### 2. Layouts: `crates/coldplate-proto`

Pure functions, no input or output. A new device gets a module beside
`octo`. Tests hold report bytes with a made-up serial number.

Every writable value needs its limits here: the layers above rely on them
to refuse what the device must not be given.

### 3. Transport: `crates/coldplate-device`

`octo.rs` opens the device through hidraw, reads and writes reports, and
reads back every write. Most devices of the family need little more than their report
IDs and lengths.

### 4. Service: `crates/coldplate-engine`

The session runs behind the `Port` trait, so it can run against a
stand-in. It is written for one OCTO: the first second device must make it
hold several. Plan that with the maintainers in an issue first.

### 5. Pages: `crates/coldplate-ui`

Values named in `crates/coldplate-ipc/src/values.rs` reach overview pages,
logs and the automation. A new device needs a firmware model for `--demo`
too.

### 6. Mark it supported

Once its pages work, set the device's entry in `devices.rs` to
`Support::Full`. Say in the README what was tested on which firmware. Add
what you built to `TESTED.md`: ✅ if tried on the device, 🧪 if not.

## Safety

A wrong write can stop a pump. Until a device's limits are known, build
only the reading side, unless another project's working code shows how it
writes. Then build it and mark it 🧪 in `TESTED.md`. When you try writing
on a device:

- one setting at a time, on an output nothing depends on;
- read back after every write;
- restore the saved settings at the end.
