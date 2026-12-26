use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use coldplate_device::hidraw::{self, Found};
use coldplate_proto::aquaero4::{self, USB_PRODUCT_ID as AQUAERO_4};
use coldplate_proto::octo::{STATUS_REPORT_ID, USB_PRODUCT_ID};

use crate::programs::other_programs;
use crate::reports::{hex_lines, serial_bytes, without_serial};
use crate::{AQUAERO, CommandResult, print};

type Heard = Vec<(Vec<u8>, usize)>;

struct Legacy {
    product_id: u16,
    report_id: u8,
    len: usize,
    serial_at: usize,
}

const LEGACY: [Legacy; 3] = [
    Legacy {
        product_id: coldplate_proto::highflow_usb::USB_PRODUCT_ID,
        report_id: coldplate_proto::highflow_usb::STATUS_REPORT_ID,
        len: coldplate_proto::highflow_usb::STATUS_REPORT_LEN + 1,
        serial_at: coldplate_proto::highflow_usb::SERIAL_OFFSET,
    },
    Legacy {
        product_id: coldplate_proto::aquastream_xt::USB_PRODUCT_ID,
        report_id: coldplate_proto::aquastream_xt::STATUS_REPORT_ID,
        len: coldplate_proto::aquastream_xt::STATUS_REPORT_LEN + 1,
        serial_at: coldplate_proto::aquastream_xt::SERIAL_OFFSET,
    },
    Legacy {
        product_id: coldplate_proto::poweradjust3::USB_PRODUCT_ID,
        report_id: coldplate_proto::poweradjust3::STATUS_REPORT_ID,
        len: coldplate_proto::poweradjust3::STATUS_REPORT_LEN + 1,
        serial_at: coldplate_proto::poweradjust3::SERIAL_OFFSET,
    },
];

const LEGACY_SERIAL_AND_KEY: usize = 8;

const QUADRO: u16 = 0xf00d;

struct AddedToLinux {
    product_id: u16,
    release: (u32, u32),
    later: &'static str,
}

const fn added(product_id: u16, release: (u32, u32), later: &'static str) -> AddedToLinux {
    AddedToLinux {
        product_id,
        release,
        later,
    }
}

const ADDED_TO_LINUX: [AddedToLinux; 12] = [
    added(
        coldplate_proto::d5next::USB_PRODUCT_ID,
        (5, 15),
        "; its pwm files in 6.0",
    ),
    added(coldplate_proto::farbwerk360::USB_PRODUCT_ID, (5, 18), ""),
    added(coldplate_proto::farbwerk_usb::USB_PRODUCT_ID, (5, 19), ""),
    added(USB_PRODUCT_ID, (5, 19), "; its flow sensor in 6.10"),
    added(
        QUADRO,
        (6, 0),
        "; on 6.0 itself a write to its pwm files changes the fan's mode byte, fixed in 6.0.1",
    ),
    added(coldplate_proto::highflow::USB_PRODUCT_ID, (6, 1), ""),
    added(AQUAERO, (6, 3), "; its pwm files in 6.4"),
    added(coldplate_proto::aquastream::USB_PRODUCT_ID, (6, 3), ""),
    added(coldplate_proto::poweradjust3::USB_PRODUCT_ID, (6, 3), ""),
    added(coldplate_proto::aquastream_xt::USB_PRODUCT_ID, (6, 4), ""),
    added(coldplate_proto::leakshield::USB_PRODUCT_ID, (6, 5), ""),
    added(coldplate_proto::highflow_usb::USB_PRODUCT_ID, (6, 7), ""),
];

fn linux_release(text: &str) -> Option<(u32, u32)> {
    let mut parts = text.trim().split('.').map(|part| {
        let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    });
    Some((parts.next()??, parts.next()??))
}

fn added_to_linux(product_id: u16, running: Option<(u32, u32)>) -> String {
    if product_id == coldplate_proto::ampinel::USB_PRODUCT_ID {
        return "Linux readings depend on the installed aquacomputer_d5next driver".to_string();
    }
    let Some(added) = ADDED_TO_LINUX
        .iter()
        .find(|added| added.product_id == product_id)
    else {
        return "not in the kernel's aquacomputer_d5next".to_string();
    };
    let (major, minor) = added.release;
    let older = match running {
        Some(running) if running < added.release => {
            "; this kernel is older, so the device needs the out-of-tree driver or a distribution that added it"
        }
        _ => "",
    };
    format!(
        "in Linux {major}.{minor} (aquacomputer_d5next){}{older}",
        added.later
    )
}

struct Asked {
    report_id: u8,
    answer: io::Result<Vec<u8>>,
}

struct Probed {
    descriptor: io::Result<Vec<u8>>,
    heard: io::Result<Heard>,
    asked: Option<Asked>,
    power: Option<String>,
}

fn status_serial_offset(product_id: u16) -> Option<usize> {
    use coldplate_proto::{aquaero, aquastream, d5next, farbwerk360, highflow, leakshield, quadro};

    match product_id {
        aquaero::USB_PRODUCT_ID => Some(0x07),
        coldplate_proto::ampinel::USB_PRODUCT_ID
        | coldplate_proto::farbwerk_usb::USB_PRODUCT_ID
        | aquastream::USB_PRODUCT_ID
        | USB_PRODUCT_ID
        | quadro::USB_PRODUCT_ID
        | d5next::USB_PRODUCT_ID
        | farbwerk360::USB_PRODUCT_ID
        | highflow::USB_PRODUCT_ID
        | leakshield::USB_PRODUCT_ID => Some(0x03),
        _ => None,
    }
}

pub(crate) fn serial_is_blanked(product_id: u16, serial: Option<[u8; 4]>) -> bool {
    product_id == AQUAERO_4 || serial.is_some() || status_serial_offset(product_id).is_some()
}

pub(crate) fn blank_status_serial(report: &mut [u8], product_id: u16, serial: Option<[u8; 4]>) {
    if product_id == AQUAERO_4 {
        aquaero4::blank_private(report);
        return;
    }
    without_serial(report, false, serial);
    let legacy = LEGACY.iter().find(|legacy| legacy.product_id == product_id);
    if let (Some(_), Some([a, b, c, d])) = (legacy, serial) {
        without_serial(report, false, Some([b, a, d, c]));
    }
    let (at, width) = match legacy {
        Some(legacy) if report.first() == Some(&legacy.report_id) => {
            (legacy.serial_at, LEGACY_SERIAL_AND_KEY)
        }
        Some(_) => return,
        None => match status_serial_offset(product_id) {
            Some(at) if report.first() == Some(&STATUS_REPORT_ID) => (at, 4),
            _ => return,
        },
    };
    let end = report.len().min(at + width);
    if let Some(bytes) = report.get_mut(at..end) {
        bytes.fill(0);
    }
}

fn usb_power(usb_device: &str) -> Option<String> {
    if usb_device.is_empty() {
        return None;
    }
    let folder = Path::new("/sys/bus/usb/devices")
        .join(usb_device)
        .join("power");
    let read = |file: &str| {
        fs::read_to_string(folder.join(file)).map_or_else(
            |error| format!("cannot be read ({error})"),
            |text| text.trim().to_string(),
        )
    };
    Some(format!(
        "control {}, runtime status {}; read before probe opened anything",
        read("control"),
        read("runtime_status")
    ))
}

fn interface_kinds(descriptor: &[u8]) -> String {
    use coldplate_proto::hid_descriptor::applications;

    let (found, stopped) = applications(descriptor);
    let partial = stopped.map_or_else(String::new, |at| {
        format!("; the report descriptor was read only up to byte {at}")
    });
    if found.is_empty() {
        return match stopped {
            Some(_) => format!("Interface kinds: not known{partial}\n"),
            None => "Interface kinds: none found in the report descriptor\n".to_string(),
        };
    }
    let kinds: Vec<String> = found
        .iter()
        .map(|&(page, usage)| match (page, usage) {
            (0x01, 0x06) => "keyboard".to_string(),
            (0x01, 0x02) => "mouse".to_string(),
            (0x01, 0x80) => "system control".to_string(),
            (0x0c, 0x01) => "consumer control".to_string(),
            (0xff00.., _) => "vendor-defined".to_string(),
            (page, usage) => format!("usage page 0x{page:04x} usage 0x{usage:04x}"),
        })
        .collect();
    let keyboard = if found.contains(&(0x01, 0x06)) {
        "; can send keys"
    } else {
        ""
    };
    let power = if found.contains(&(0x01, 0x80)) {
        "; system control can send the power key"
    } else {
        ""
    };
    format!(
        "Interface kinds: {}{keyboard}{power}{partial}\n",
        kinds.join(", ")
    )
}

fn describe_descriptor(report: &mut String, descriptor: io::Result<Vec<u8>>) {
    match descriptor {
        Ok(descriptor) => {
            let _ = writeln!(report, "Report descriptor, {} bytes:", descriptor.len());
            report.push_str(&hex_lines(&descriptor));
            described_lengths(report, &descriptor);
            report.push_str(&interface_kinds(&descriptor));
        }
        Err(error) => {
            let _ = writeln!(report, "Report descriptor: cannot be read ({error})");
        }
    }
}

fn describe_device(
    report: &mut String,
    node: &Found,
    probed: Probed,
    seconds: u64,
    with_serial: bool,
    linux: Option<(u32, u32)>,
) {
    use coldplate_proto::{aquaero::USB_INTERFACE, devices};

    const UNUSED: &str = "carries the reports\n";
    if node.product_id == AQUAERO
        && node.node.is_none()
        && let Some(number) = coldplate_device::aquaero::interface_number(&node.usb_interface)
        && number != USB_INTERFACE
    {
        if !report.ends_with(UNUSED) {
            report.push('\n');
        }
        let _ = write!(
            report,
            "{} USB interface {number} ({}): Coldplate does not use it; interface \
             {USB_INTERFACE} {UNUSED}",
            devices::display_name(node.product_id, &node.name),
            node.usb_interface,
        );
        return;
    }
    let Probed {
        descriptor,
        heard,
        asked,
        power,
    } = probed;

    let known = devices::lookup(node.product_id)
        .copied()
        .or_else(|| devices::legacy(node.product_id, &node.name));
    let bytes = serial_bytes(&node.serial);
    let mut serial = match (node.serial.is_empty(), with_serial) {
        (true, _) => "not given".to_string(),
        (false, true) => node.serial.clone(),
        (false, false) => "#####-#####".to_string(),
    };
    if !with_serial && !serial_is_blanked(node.product_id, bytes) {
        serial.push_str(" (if the reports below hold it, it is still in them)");
    }
    let _ = write!(
        report,
        "\n== {} ==\nUSB ID:        {:04x}:{:04x}\nCarried name:  {}\nSerial number: {serial}\n\
         Known as:      {}\nUSB interface: {}\nUSB power:     {}\nKernel driver: {}\n\
         Driver added:  {}\nNode:          {}\n",
        devices::display_name(node.product_id, &node.name),
        devices::USB_VENDOR_ID,
        node.product_id,
        node.name,
        known.map_or_else(
            || "not in Coldplate's list".to_string(),
            |known| format!(
                "{} ({}), {}",
                known.name,
                known.kind,
                match known.support {
                    devices::Support::Full => "supported",
                    devices::Support::Recognised
                        if node.product_id == coldplate_proto::ampinel::USB_PRODUCT_ID =>
                        "USB readings only",
                    devices::Support::Recognised if node.product_id == AQUAERO_4 =>
                        "read-only, not tested with a real device",
                    devices::Support::Recognised if devices::lookup(node.product_id).is_none() =>
                        "recognised by name only",
                    devices::Support::Recognised => "recognised, not supported yet",
                }
            )
        ),
        if node.usb_interface.is_empty() {
            "not known"
        } else {
            &node.usb_interface
        },
        power.as_deref().unwrap_or("not known"),
        if node.driver.is_empty() {
            "none"
        } else {
            &node.driver
        },
        added_to_linux(node.product_id, linux),
        node.node.as_ref().map_or_else(
            || "none (Linux made no hidraw node for this interface)".to_string(),
            |node| node.display().to_string()
        ),
    );
    for (chip, readings) in hwmon_lines(&node.hid) {
        let _ = writeln!(report, "Kernel sensors: {chip}");
        for reading in readings {
            let _ = writeln!(report, "    {reading}");
        }
    }
    describe_descriptor(report, descriptor);
    if node.node.is_none() {
        return;
    }
    if let Some(Asked { report_id, answer }) = asked {
        match answer {
            Ok(mut answer) => {
                if !with_serial {
                    blank_status_serial(&mut answer, node.product_id, bytes);
                }
                let _ = writeln!(
                    report,
                    "Feature report 0x{report_id:02x}, asked for once, {} bytes:",
                    answer.len()
                );
                report.push_str(&hex_lines(&answer));
            }
            Err(error) => {
                let _ = writeln!(
                    report,
                    "Feature report 0x{report_id:02x}: cannot be read ({error})"
                );
            }
        }
    }
    match heard {
        Ok(kinds) if kinds.is_empty() => {
            let _ = writeln!(report, "Input reports in {seconds} s: none");
        }
        Ok(kinds) => {
            for (mut first, count) in kinds {
                if !with_serial {
                    blank_status_serial(&mut first, node.product_id, bytes);
                }
                let _ = writeln!(
                    report,
                    "Input report 0x{:02x}, {} bytes, {count} in {seconds} s; the first:",
                    first.first().copied().unwrap_or(0),
                    first.len()
                );
                report.push_str(&hex_lines(&first));
            }
        }
        Err(error) => {
            let hint = if error.kind() == io::ErrorKind::PermissionDenied {
                " Is the udev rule installed?"
            } else if (node.node.as_deref())
                .is_some_and(|path| hidraw::hidden_from_dev(path, &error))
            {
                " The kernel has the node, but this environment's /dev does not show it: \
                 run coldplatectl probe from a normal terminal."
            } else {
                ""
            };
            let _ = writeln!(
                report,
                "Input reports: the node cannot be opened ({error}).{hint}"
            );
        }
    }
}

fn described_lengths(report: &mut String, descriptor: &[u8]) {
    use coldplate_proto::hid_descriptor::{ReportKind, report_len};

    for (kind, word) in [
        (ReportKind::Input, "Input"),
        (ReportKind::Output, "Output"),
        (ReportKind::Feature, "Feature"),
    ] {
        for id in 0..=u8::MAX {
            if let Some(len) = report_len(descriptor, kind, id) {
                let _ = writeln!(report, "{word} report 0x{id:02x}: {len} bytes as described");
            }
        }
    }
}

fn usb_devices(report: &mut String, found: &io::Result<Vec<coldplate_device::usbfs::UsbSeen>>) {
    use coldplate_proto::devices;

    report.push_str("\n== USB devices of the vendor ==\n");
    let found = match found {
        Ok(found) => found,
        Err(error) => {
            let _ = writeln!(report, "/sys/bus/usb/devices cannot be read ({error})");
            return;
        }
    };
    if found.is_empty() {
        report.push_str("none\n");
    }
    for device in found {
        let classes: Vec<String> = device
            .interface_classes
            .iter()
            .map(|class| format!("{class:02x}"))
            .collect();
        let _ = writeln!(
            report,
            "USB ID {:04x}:{:04x} at port {}: product \"{}\", bcdDevice {}, {} interfaces, classes {}",
            devices::USB_VENDOR_ID,
            device.product_id,
            device.port,
            device.product,
            device
                .bcd_device
                .map_or_else(|| "not known".to_string(), |bcd| format!("{bcd:04x}")),
            device
                .interface_count
                .map_or_else(|| "?".to_string(), |count| count.to_string()),
            if classes.is_empty() {
                "none".to_string()
            } else {
                classes.join(" ")
            },
        );
        if let Some(model) = devices::legacy(device.product_id, &device.product) {
            let _ = writeln!(
                report,
                "  Device family: {} ({}), {}",
                model.name,
                model.kind,
                if device.product_id == AQUAERO_4 {
                    "read-only, not tested with a real device"
                } else if devices::lookup(device.product_id).is_some() {
                    "identification only"
                } else {
                    "recognised by name only"
                }
            );
        }
        let usb_id = format!("{:04x}:{:04x}", devices::USB_VENDOR_ID, device.product_id);
        match device.has_hid() {
            Some(true) => {}
            Some(false) => {
                let _ = writeln!(report, "  {usb_id} shows no HID interface");
            }
            None => {
                let _ = writeln!(report, "  the interfaces of {usb_id} cannot be read");
            }
        }
    }
}

fn explain_unreachable(report: &mut String, found: &[Found]) {
    use coldplate_proto::devices;

    let mut seen: Vec<&str> = Vec::new();
    for device in found {
        let usb = device.usb_device();
        if seen.contains(&usb) {
            continue;
        }
        seen.push(usb);
        let functions: Vec<&Found> = found
            .iter()
            .filter(|other| other.usb_device() == usb && other.product_id == device.product_id)
            .collect();
        if functions.iter().any(|function| function.node.is_some()) {
            continue;
        }
        let _ = write!(
            report,
            "\n== Why {} at USB port {usb} has no node ==\n",
            devices::display_name(device.product_id, &device.name),
        );
        if device.product_id == AQUAERO
            && functions.iter().all(|function| function.driver.is_empty())
        {
            report.push_str(
                "The aquaero shows Linux three HID interfaces. The kernel's aquacomputer_d5next \
                 driver takes the one that carries the sensors and leaves the other two alone, \
                 so that one gets a hidraw node. Here the driver took none of them: since Linux \
                 7.3.5, 6.18.64, 6.12.118 and 6.6.163 it turns down the sensor interface of \
                 some aquaero units as well. The fix, commit 0fa2474dd3d0, is in Linux 7.4 \
                 from rc5 on; a stable release has it once its changelog names that commit. \
                 Until your kernel has it, three ways bring the node back. Each is set up \
                 on the host, not in the Flatpak.\n\
                 - An earlier kernel.\n\
                 - The driver from https://github.com/aleksamagicka/aquacomputer_d5next-hwmon, \
                 which brings back the aquaero's sensors too. Under Secure Boot, Linux loads \
                 it only once its signing key is enrolled; until then loading it fails with \
                 \"Key was rejected by service\".\n\
                 - No aquacomputer_d5next driver: sudo modprobe -r aquacomputer_d5next. To \
                 keep it out after a replug or a restart, put the line \"blacklist \
                 aquacomputer_d5next\" in a file in /etc/modprobe.d. Linux's generic HID \
                 driver then takes all three interfaces, and Coldplate finds the sensor \
                 interface by its USB interface number. This follows from the kernel's source \
                 and has not been tried on an aquaero. While the driver is out, no Aqua \
                 Computer device has pwm files, and their readings are gone from sensors and \
                 from this computer's sensors in Coldplate, and so from the pages, logs and \
                 automation that use them. Do not use this where a fan program drives the pwm \
                 files. Removing the line and sudo modprobe aquacomputer_d5next bring the \
                 driver back.\n",
            );
        } else {
            report.push_str(
                "No HID driver took this device, so Linux made no hidraw node for it and nothing \
                 can listen to it. The kernel log (journalctl -k) may say why.\n",
            );
        }
    }
}

pub(crate) fn probe(seconds: u64, with_serial: bool) -> CommandResult {
    use coldplate_device::hidraw::Hidraw;
    use coldplate_proto::devices;

    let nodes = hidraw::nodes(devices::USB_VENDOR_ID)?;
    let kernel = fs::read_to_string("/proc/sys/kernel/osrelease")
        .map_or_else(|_| "not known".to_string(), |text| text.trim().to_string());
    let linux = linux_release(&kernel);
    let mut report = format!(
        "Coldplate {} device report\nLinux {kernel}\nNothing was written to any device.\n{}\n",
        env!("CARGO_PKG_VERSION"),
        if with_serial {
            "The reports below include serial numbers. Keep this output private."
        } else {
            "Keep these diagnostics private. Serial numbers are masked where recognised, but \
             raw reports may still contain identifiers. To share a copy of your devices, use the \
             collector at https://github.com/sknowledge1/Coldplate/issues/68"
        }
    );
    report.push_str(&kernel_driver());
    let usb = coldplate_device::usbfs::usb_devices(devices::USB_VENDOR_ID);
    if nodes.is_empty() {
        report.push_str(match &usb {
            Ok(usb) if !usb.is_empty() => {
                "\nA device from Aqua Computer is plugged in, but Linux shows no HID device for \
                 it. The USB devices of the vendor are listed below.\n"
            }
            _ => "\nNo Aqua Computer device was found.\n",
        });
    }
    let power: Vec<Option<String>> = nodes
        .iter()
        .map(|node| usb_power(node.usb_device()))
        .collect();
    for (node, power) in nodes.iter().zip(power) {
        if node.product_id == coldplate_proto::ampinel::USB_PRODUCT_ID
            && !coldplate_device::ampinel::Ampinel::status_interface(node)
        {
            let _ = writeln!(
                report,
                "AMPINEL USB interface {} skipped (no matching sensor report).",
                node.usb_interface
            );
            describe_descriptor(&mut report, hidraw::report_descriptor(node));
            continue;
        }
        let Some(path) = &node.node else {
            let probed = Probed {
                descriptor: hidraw::report_descriptor(node),
                heard: Ok(Vec::new()),
                asked: None,
                power,
            };
            describe_device(&mut report, node, probed, seconds, with_serial, linux);
            continue;
        };
        let heard = Hidraw::open_read_only(path).and_then(|device| {
            let until = Instant::now() + Duration::from_secs(seconds);
            let mut kinds: Heard = Vec::new();
            while let Some(left) = until.checked_duration_since(Instant::now()) {
                let Some(input) = device.read_input_report(left)? else {
                    break;
                };
                match kinds
                    .iter_mut()
                    .find(|(first, _)| first.first() == input.first() && first.len() == input.len())
                {
                    Some((_, count)) => *count += 1,
                    None => kinds.push((input, 1)),
                }
            }
            Ok(kinds)
        });
        let asked = LEGACY
            .iter()
            .find(|legacy| legacy.product_id == node.product_id)
            .map(|legacy| Asked {
                report_id: legacy.report_id,
                answer: Hidraw::open_read_only(path).and_then(|device| {
                    device.get_feature_report_if_idle(legacy.report_id, legacy.len)
                }),
            });
        let probed = Probed {
            descriptor: hidraw::report_descriptor(node),
            heard,
            asked,
            power,
        };
        describe_device(&mut report, node, probed, seconds, with_serial, linux);
    }
    usb_devices(&mut report, &usb);
    explain_unreachable(&mut report, &nodes);
    warn_aquabus(&mut report, &nodes);
    report.push_str(&other_programs(&nodes));
    print(&report)
}

fn kernel_driver() -> String {
    let module = Path::new("/sys/module/aquacomputer_d5next");
    if !module.exists() {
        if Path::new("/sys/bus/hid/drivers/aquacomputer_d5next").exists() {
            return "Kernel driver aquacomputer_d5next: loaded; whether in-tree or out-of-tree \
                    cannot be seen without /sys/module, which the Flatpak hides\n"
                .to_string();
        }
        return "Kernel driver aquacomputer_d5next: not loaded\n".to_string();
    }
    let taint = fs::read_to_string(module.join("taint")).unwrap_or_default();
    let version = fs::read_to_string(module.join("version"))
        .map(|version| format!(", version {}", version.trim()))
        .unwrap_or_default();
    format!(
        "Kernel driver aquacomputer_d5next: loaded, {}{version}\n",
        if taint.contains('O') {
            "out-of-tree"
        } else {
            "in-tree"
        }
    )
}

const READING_KINDS: [&str; 5] = ["temp", "fan", "power", "in", "curr"];

fn hwmon_readings(chip: &Path, files: &[String]) -> Vec<String> {
    let mut found: Vec<(usize, u32, &str)> = files
        .iter()
        .filter_map(|file| {
            let name = file.strip_suffix("_input")?;
            READING_KINDS.iter().enumerate().find_map(|(order, kind)| {
                let number = name.strip_prefix(kind)?;
                if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                Some((order, number.parse().ok()?, name))
            })
        })
        .collect();
    found.sort_unstable();
    found
        .into_iter()
        .map(|(_, _, name)| {
            let label = fs::read_to_string(chip.join(format!("{name}_label")))
                .map_or_else(|_| String::new(), |label| format!(" \"{}\"", label.trim()));
            let value = fs::read_to_string(chip.join(format!("{name}_input"))).map_or_else(
                |error| format!("cannot be read ({error})"),
                |value| value.trim().to_string(),
            );
            format!("{name}{label} = {value}")
        })
        .collect()
}

fn kernel_pwm_note(chip: &str) -> &'static str {
    match chip {
        "aquaero" => " (pwmN is preset N, not output N)",
        "octo" | "quadro" => {
            " (pwmN sets output N's power preset, which acts only in power-preset mode; each \
             write saves the whole settings)"
        }
        "d5next" => {
            " (pwmN sets output N's power preset, which acts only in power-preset mode; each \
             write saves the whole settings; pwm1 is the pump, pwm2 the fan)"
        }
        _ => "",
    }
}

fn hwmon_lines(hid: &Path) -> Vec<(String, Vec<String>)> {
    let Ok(hid) = fs::canonicalize(hid) else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir("/sys/class/hwmon") else {
        return Vec::new();
    };
    let mut lines = Vec::new();
    for entry in entries.filter_map(Result::ok) {
        let chip = entry.path();
        if fs::canonicalize(chip.join("device")).ok().as_ref() != Some(&hid) {
            continue;
        }
        let name = fs::read_to_string(chip.join("name")).unwrap_or_default();
        let files: Vec<String> = fs::read_dir(&chip)
            .map(|files| {
                files
                    .filter_map(Result::ok)
                    .map(|file| file.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        let is_pwm = |file: &&String| {
            file.strip_prefix("pwm")
                .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
        };
        let pwm = files.iter().filter(is_pwm).count();
        let has = |suffix: &str| {
            files
                .iter()
                .any(|file| file.starts_with("pwm") && file.ends_with(suffix))
        };
        let name = name.trim();
        let mut line = format!(
            "{}, name \"{name}\", {pwm} pwm files{}, pwmN_enable {}",
            entry.file_name().to_string_lossy(),
            kernel_pwm_note(name),
            match (has("_enable"), name) {
                (false, _) => "absent",
                (true, "octo" | "quadro" | "d5next") => {
                    "present (the out-of-tree driver; it sets output N's mode)"
                }
                (true, "aquaero") => {
                    "present (the out-of-tree driver; it picks output N's controller)"
                }
                (true, _) => "present (the out-of-tree driver)",
            }
        );
        if name == "aquaero" && has("_mode") {
            line.push_str(
                ", pwmN_mode present (it sets output N's DC or PWM; it reads DC with speed \
                 regulation, mode byte 0x01, as 1, which hwmon calls PWM; any write clears speed \
                 regulation)",
            );
        }
        lines.push((line, hwmon_readings(&chip, &files)));
    }
    lines.sort();
    lines
}

fn warn_aquabus(report: &mut String, found: &[Found]) {
    let present = |id: u16| found.iter().any(|device| device.product_id == id);
    if present(QUADRO) && (present(AQUAERO) || present(AQUAERO_4)) {
        report.push_str(
            "\n== A QUADRO and an aquaero ==\nIf the QUADRO is connected to the aquaero by \
             aquabus, the aquaero controls it. The QUADRO then keeps settings written over USB \
             but does not act on them (issue 113 of the out-of-tree kernel driver).\n",
        );
    }
    let d5_next = coldplate_proto::d5next::USB_PRODUCT_ID;
    for (product, article, name) in [(USB_PRODUCT_ID, "An", "OCTO"), (d5_next, "A", "D5 NEXT")] {
        if present(product) && present(AQUAERO) {
            let _ = write!(
                report,
                "\n== {article} {name} and an aquaero ==\nIf the {name} is connected to the aquaero by \
                 aquabus, the aquaero controls its outputs. Settings written over USB then have \
                 no effect on them (the maker's product page).\n",
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use coldplate_proto::octo::STATUS_REPORT_LEN;

    use super::*;

    #[test]
    fn a_probe_report_holds_no_serial_number() {
        let serial = [0x30, 0x39, 0x00, 0x2A];
        let mut status = vec![0u8; STATUS_REPORT_LEN];
        status[0] = STATUS_REPORT_ID;
        status[3..7].copy_from_slice(&serial);
        let mut elsewhere = vec![0x02, 0xFF];
        elsewhere.extend(serial);
        let device = |product_id, serial: &str| Found {
            product_id,
            name: "Device".into(),
            serial: serial.into(),
            driver: String::new(),
            node: Some("/dev/hidraw0".into()),
            hid: "/sys/bus/hid/devices/0003:0C70:F011.0001".into(),
            usb_interface: "1-1:1.1".into(),
        };

        let mut report = String::new();
        for (node, heard) in [
            (device(USB_PRODUCT_ID, ""), status),
            (device(0xF00D, "12345-00042"), elsewhere),
        ] {
            let probed = Probed {
                descriptor: Ok(Vec::new()),
                heard: Ok(vec![(heard, 1)]),
                asked: None,
                power: None,
            };
            describe_device(&mut report, &node, probed, 3, false, None);
        }
        let mut names = aquaero4::made_up(12345 << 16 | 42).to_vec();
        names.truncate(0x20A);
        let whole = aquaero4::made_up(12345 << 16 | 42).to_vec();
        for heard in [names, whole] {
            let probed = Probed {
                descriptor: Ok(Vec::new()),
                heard: Ok(vec![(heard, 1)]),
                asked: None,
                power: None,
            };
            let mut own = String::new();
            describe_device(&mut own, &device(AQUAERO_4, ""), probed, 3, false, None);
            assert!(own.contains("Input report 0x00"), "{own}");
            assert!(
                !own.contains("3039002a") && !own.contains("526164"),
                "{own}"
            );
            report.push_str(&own);
        }
        let mut legacy = vec![0u8; 118];
        legacy[0] = 0x02;
        legacy[0x09..0x0D].copy_from_slice(&[0x39, 0x30, 0x2A, 0x00]);
        let asked = Asked {
            report_id: 0x02,
            answer: Ok(legacy),
        };
        let probed = Probed {
            descriptor: Ok(Vec::new()),
            heard: Ok(Vec::new()),
            asked: Some(asked),
            power: None,
        };
        describe_device(&mut report, &device(0xF003, ""), probed, 3, false, None);

        assert!(!report.contains("12345-00042"), "{report}");
        assert!(!report.contains("3039002a"), "{report}");
        assert!(!report.contains("39302a00"), "{report}");
        assert!(report.contains("Feature report 0x02"), "{report}");
        assert!(report.contains("Serial number: #####-#####"), "{report}");
    }
}
