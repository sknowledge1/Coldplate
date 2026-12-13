# Adding a device

How to take a device from recognised to set up, with the OCTO as the model.
Read `docs/architecture.md` first.

## What every device already gets

| What | Where |
|---|---|
| Known devices by USB product ID, with their kind and support. An unlisted device is shown by the name it carries | `crates/coldplate-proto/src/devices.rs` |
| The service checks the plugged-in devices every few seconds. The window lists each by name; one without pages gets a page saying so and how to help | `seen_devices` in `crates/coldplate-engine/src/server.rs` |
| [Owner reports on #68](https://github.com/sknowledge1/Coldplate/issues/68) include device models and USB report sizes where available. Recognised layouts can add readings and selected settings. | [Windows and Linux collector](../../collect_devices/README.md) |
| Private diagnostics. Lists USB IDs, HID descriptors and interface kinds, USB power before opening, Linux drivers, kernel sensors and other programs using the devices. Listens for status reports and requests one feature report from each aquastream XT, poweradjust 3 and high flow USB or MPS. Masking known serial numbers cannot protect every layout. | `coldplatectl probe` |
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

Use the `Port` trait to test writes against a stand-in.
List new write functions in `clippy.toml` and `refused_writes.rs`.
For read-only USB status, see `usb_readings::Watch`.
The [aquastream ULTIMATE](aquastream-protocol.md) and original
[farbwerk](farbwerk-usb-protocol.md) send input reports.
The [aquastream XT](aquastream-xt-protocol.md),
[poweradjust 3](poweradjust3-protocol.md) and
[high flow USB and mps flow](highflow-usb-protocol.md) need a feature request.
Check each serial and the meter’s USB name.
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

| Device | What is known | Source |
|---|---|---|
| VISION (`f00c`) | input report `0x01`; five temperatures from `0x34`, 0.01 °C; byte order unclear | visioncli (no licence, facts only) |
| aquaero 4 (`f0b0`) | one interface; 552-byte status on interrupt endpoint `0x81`; 376-byte output report, byte 0 selects RAM (103) or a profile (107) | aerotools (GPL-3.0), descriptors from a real device |
| aquaduct mark II and III (`f0b8`), IV and V (`f002`) | Keep any specific model name from USB. The original 360 XT can present an aquaero 4 controller. | [Family IDs](https://forums.aida64.com/topic/2458-new-lcd-device-support-aquaero/) and [360 XT listing](https://forum.aquacomputer.de/berwachung-und-steuerung/p1262127-aquaduct-360xt-unter-ubuntu-linux/) |
| tubemeter (`f0b1`) | HID, product name `tubemeter 1.10` | [USB listing](https://forums.aida64.com/topic/3984-problem-with-lcd-smartie-aidadll-not-working-anymore-crystalfontz-cfa634/) |
| multiswitch | Match an explicit name only on an otherwise unknown product ID. The demo uses a made-up ID. | [Manufacturer support, post 4](https://forum.aquacomputer.de/berwachung-und-steuerung/p1253438-multiswitch-macht-nix/) |
| LEAKSHIELD (`f014`) | `docs/devices/leakshield-protocol.md` | |

## Safety

A wrong write can stop a pump. Until a device's limits are known, build
only the reading side, unless another project's working code shows how it
writes. Then build it, and change its testing in `TESTED.md` once
someone tries it. When you try writing on a device:

- one setting at a time, on an output nothing depends on;
- read back after every write;
- restore the saved settings at the end.
