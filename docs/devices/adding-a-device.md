# Adding a device

How to take a device from recognised to set up, with the OCTO as the model.
Read `docs/architecture.md` first.

## What every device already gets

| What | Where |
|---|---|
| Known devices by USB product ID, with their kind and support. An unlisted device is shown by the name it carries | `crates/coldplate-proto/src/devices.rs` |
| The service checks the plugged-in devices every few seconds. The window lists each by name; one without pages gets a page saying so and how to help | `seen_devices` in `crates/coldplate-engine/src/server.rs` |
| [Owner reports on #68](https://github.com/sknowledge1/Coldplate/issues/68) include device models and USB report sizes where available. Recognised layouts can add readings and selected settings. | [Windows and Linux collector](../../collect_devices/README.md) |
| Private diagnostics. Lists USB IDs, HID descriptors and interface kinds, USB power before opening, Linux drivers, kernel sensors and other programs using the devices. Listens for status reports and requests one feature report from the older devices below. Masking known serial numbers cannot protect every layout. | `coldplatectl probe` |
| Private recording of a device’s input reports with UTC times. `--changes` shows the bytes that change. It can run alongside the service. | `coldplatectl record` |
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

Start with [owner reports](https://github.com/sknowledge1/Coldplate/issues/68).
Look for live readings in the repeating status report and settings in a
feature report. Keep readings, the owner’s observations and assumptions separate.
Compare one change at a time on a simulated device.
Keep USB recordings, dumps and backups private.
Mark the evidence as in [the OCTO notes](octo-protocol.md).
A simulation cannot prove what real hardware does.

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

The session runs against a stand-in through the `Port` trait. The service
writes to an OCTO, QUADROs and high flow NEXT meters. It reads one aquaero.
Plan another writable device in an issue first. See
[the service design](https://github.com/sknowledge1/Coldplate/issues/224).

### 5. Pages: `crates/coldplate-ui`

Values named in `crates/coldplate-ipc/src/values.rs` reach overview pages,
logs and the automation. A new device needs a firmware model for `--demo`
too.

### 6. Mark it supported

Once its pages work, set the device's entry in `devices.rs` to
`Support::Full`. Say in the README what Coldplate does with it. In
`TESTED.md`, set its feature parity, its testing and the firmware it was
tried on.

## Devices without support yet

| Device | Report | Layout | Source |
|---|---|---|---|
| the devices below | send no input reports: the computer asks for a feature report | values little-endian; sizes and offsets count the report ID byte | kernel driver |
| high flow USB, also sold as MPS (`f003`) | feature `0x02`, 118 bytes; the one capture holds 50 | firmware `0x03`; serial number `0x09`; pressure words, unit **open**: raw `0x11`, signed offset `0x19`, normalised `0x1B` = raw + offset; flow `0x23`, 0.1 l/h; temperatures external `0x2B`, internal `0x2D`, 0.01 °C | kernel driver; its own repository (pressure, capture); LibreHardwareMonitor `MPS.cs` (MPL-2.0) |
| aquastream XT (`f0b6`) | feature `0x04`, 66 bytes | fan voltage `0x07`, V = raw / 63; pump voltage `0x09`, V = raw / 61; pump current `0x0B`, mA = raw × 176 / 100 − 52, a fit; temperatures from `0x0D`: fan IC, external, coolant; pump speed `0x13`, rpm = 45 000 000 / raw; fan speed `0x1B`, rpm = 5 646 000 / raw, sometimes above 100 000 rpm when the fan barely turns or has just stopped; fan status `0x1D`, 4 = stopped; firmware `0x32`; serial number `0x3A`; device key `0x3C`–`0x41` | kernel driver; its own repository (PR 49: the slow fan; device key) |
| aquastream XT settings | feature `0x06`, 52 bytes, no checksum; then `02 05 00 00` | pump mode `0x03`: for manual the kernel driver writes `0x14`, bits the repository's layout file leaves unnamed; pump speed `0x08`, raw = 45 000 000 / rpm; fan mode `0x1A`, 1 = manual; fan PWM `0x1B`, one byte; the pump must stay between 3000 and 6000 rpm | openstreamcontrol (GPL-3.0); kernel driver; its own repository (layout file) |
| poweradjust 3 (`f0bd`) | feature `0x03`, 50 bytes | temperatures fan IC `0x01`, external `0x03`, 0.01 °C; fan current `0x05`, mA; fan voltage `0x07`, 0.01 V; flow `0x09`, 0.01 l/h; fan speed `0x0B`, rpm; fan PWM `0x0D`, one byte; firmware `0x21`; serial number `0x27`; device key `0x29`, six bytes. How to set the output is **open** (issue 109) | kernel driver (`0x03`); its own repository (the rest) |

| Device | What is known | Source |
|---|---|---|
| farbwerk (`f00a`) | status report `0x01`, big-endian: four temperatures from `0x2F`, 0.01 °C, `0x7FFF` = none, so at least 55 bytes. The settings report is **open**: PR 87 guesses it, untested | kernel driver; its own repository (PR 87) |
| VISION (`f00c`) | input report `0x01`; five temperatures from `0x34`, 0.01 °C; byte order unclear | visioncli (no licence, facts only) |
| aquaero 4 (`f0b0`) | one interface; 552-byte status on interrupt endpoint `0x81`; 376-byte output report, byte 0 selects RAM (103) or a profile (107) | aerotools (GPL-3.0), descriptors from a real device |
| aquastream ULTIMATE (`f00b`) | status report `0x01`, big-endian: temperatures from `0x2D`; flow `0x37`; pump voltage `0x3D`; fan block at `0x41` (current +0, voltage +2, power +4, speed +6, torque +8, percent +10); pump speed `0x51`, current `0x53`, power `0x55`; pressure `0x57`, mbar, **reported**: issue 50 reads raw 305 as 0.305 bar. The kernel driver shows pressure as `fan3_input` "Pressure [mbar]" and flow as `fan4_input` "Flow speed [dL/h]", both as sent. The sample status report holds 104 bytes. No settings report is known: write nothing | kernel driver; its own repository (issue 50, layout file) |
| LEAKSHIELD (`f014`) | `docs/devices/leakshield-protocol.md` | |

## Safety

A wrong write can stop a pump. Until a device's limits are known, build
only the reading side, unless another project's working code shows how it
writes. Then build it, and change its testing in `TESTED.md` once
someone tries it. When you try writing on a device:

- one setting at a time, on an output nothing depends on;
- read back after every write;
- restore the saved settings at the end.
