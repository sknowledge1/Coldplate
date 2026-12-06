# Adding a device

How to take a device from recognised to set up, with the OCTO as the model.
Read `docs/architecture.md` first.

## What every device already gets

| What | Where |
|---|---|
| Known devices by USB product ID, with their kind and support. An unlisted device is shown by the name it carries | `crates/coldplate-proto/src/devices.rs` |
| The service checks the plugged-in devices every few seconds. The window lists each by name; one without pages gets a page saying so and how to help | `seen_devices` in `crates/coldplate-engine/src/server.rs` |
| Each device's IDs, HID report descriptor and the input reports it sends by itself, with the serial number's bytes set to zero unless `--with-serial` is given. Also: what kind each HID interface is; the USB power state (`power/control`, `power/runtime_status`), read before `probe` opens anything; the one feature report of each device below that only answers when asked, with its serial number and the 6 bytes after it set to zero; the kernel release; the kernel driver, in-tree or out-of-tree, and its hwmon chips with each reading's label and raw value; fan control programs running and programs holding a device node; a line on presets when a fan program runs next to an aquaero chip; a warning when a QUADRO, OCTO or D5 NEXT and an aquaero are both present | `coldplatectl probe` |
| Each device's IDs, HID report descriptor and the input reports it sends by itself, with the serial number's bytes set to zero unless `--with-serial` is given. Also: what kind each HID interface is; the USB power state (`power/control`, `power/runtime_status`), read before `probe` opens anything; the one feature report of each device below that only answers when asked; the kernel release; the kernel driver, in-tree or out-of-tree, the Linux release that added each device to it, and its hwmon chips with each reading's label and raw value; fan control programs running and programs holding a device node; a line on presets when a fan program runs next to an aquaero chip; a warning when a QUADRO, OCTO or D5 NEXT and an aquaero are both present | `coldplatectl probe` |
| Every input report one device sends by itself, one line each with the time in UTC, into a new file, serial bytes set to zero. `--changes` prints which bytes change from one report to the next. It only reads, beside the service too | `coldplatectl record` |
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
stand-in. It writes to one OCTO and reads an aquaero beside it. A second
device to write to needs it to hold several: plan that in an issue first.

### 5. Pages: `crates/coldplate-ui`

Values named in `crates/coldplate-ipc/src/values.rs` reach overview pages,
logs and the automation. A new device needs a firmware model for `--demo`
too.

### 6. Mark it supported

Once its pages work, set the device's entry in `devices.rs` to
`Support::Full`. Say in the README what was tested on which firmware. Add
what you built to `TESTED.md`: ✅ if tried on the device, 🧪 if not.

## Devices without support yet

| Device | Report | Layout | Source |
|---|---|---|---|
| the devices below | send no input reports: the computer asks for a feature report | values little-endian; sizes and offsets count the report ID byte | kernel driver |
| high flow USB, also sold as MPS (`f003`) | feature `0x02`, 118 bytes | firmware `0x03`; serial number `0x09`; flow `0x23`, 0.1 l/h; temperatures `0x2B`, `0x2D`, 0.01 °C | kernel driver; LibreHardwareMonitor `MPS.cs` (MPL-2.0) |
| aquastream XT (`f0b6`) | feature `0x04`, 66 bytes | fan voltage `0x07`; pump voltage `0x09`, current `0x0B`; temperatures from `0x0D`; pump speed `0x13`, rpm = 45 000 000 / raw; fan speed `0x1B`, rpm = 5 646 000 / raw; fan status `0x1D`; firmware `0x32`; serial number `0x3A`; device key `0x3C`–`0x41` | kernel driver; its own repository (device key) |
| aquastream XT settings | feature `0x06`, 52 bytes, no checksum; then `02 05 00 00` | the pump must stay between 3000 and 6000 rpm | openstreamcontrol (GPL-3.0) |
| poweradjust 3 (`f0bd`) | feature `0x03`, 50 bytes | temperatures `0x01`, `0x03`, 0.01 °C; fan current `0x05`; fan voltage `0x07`; flow `0x09`; fan speed `0x0B`, rpm; firmware `0x21`; serial number `0x27`; device key `0x29`–`0x2E` | kernel driver (`0x03`); its own repository (the rest) |

| Device | What is known | Source |
|---|---|---|
| VISION (`f00c`) | input report `0x01`; five temperatures from `0x34`, 0.01 °C; byte order unclear | visioncli (no licence, facts only) |
| aquaero 4 (`f0b0`) | one interface; 552-byte status on interrupt endpoint `0x81`; 376-byte output report, byte 0 selects RAM (103) or a profile (107) | aerotools (GPL-3.0), descriptors from a real device |
| aquastream ULTIMATE (`f00b`) | status report `0x01`, big-endian: temperatures from `0x2D`; flow `0x37`; pump voltage `0x3D`; fan block at `0x41` (current +0, voltage +2, power +4, speed +6); pump speed `0x51`, current `0x53`, power `0x55`; pressure `0x57`. The kernel driver shows pressure as `fan3_input` "Pressure [mbar]" and flow as `fan4_input` "Flow speed [dL/h]", both as sent; whether the pressure is in mbar is **open** | kernel driver |
| LEAKSHIELD (`f014`) | `docs/devices/leakshield-protocol.md` | |

## Safety

A wrong write can stop a pump. Until a device's limits are known, build
only the reading side, unless another project's working code shows how it
writes. Then build it and mark it 🧪 in `TESTED.md`. When you try writing
on a device:

- one setting at a time, on an output nothing depends on;
- read back after every write;
- restore the saved settings at the end.
