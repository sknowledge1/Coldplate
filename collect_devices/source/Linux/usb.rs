use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::Path;

use coldplate_device::hidraw::{self, CONTROL_SPACING, Found, Hidraw};
use coldplate_device::usbfs::{self, DeviceRead, Usb};
use coldplate_i18n::tr_later;
use coldplate_proto::devices;
use coldplate_proto::hid_descriptor::{ReportKind, report_len};

use super::{Linux, USB, chip};
use crate::Interface;
use crate::copy::{Source, why};
use crate::families::{self, Family};
use crate::record::{Fault, Kind, Missing, Recording};

const EVERY: &str = tr_later("every report");
const STRING: u16 = 3;
const BOS: u16 = 15;
const ENGLISH: u16 = 0x0409;
const MS_OS_STRING: u8 = 0xEE;
const MS_OS_20_SET: u16 = 7;
const MS_OS_20: [u8; 16] = [
    0xdf, 0x60, 0xdd, 0xd8, 0x89, 0x45, 0xc7, 0x4c, 0x9c, 0xd2, 0x65, 0x9d, 0x9e, 0x64, 0x8a, 0x9f,
];

pub(super) fn fault(error: &io::Error) -> Fault {
    match error.kind() {
        io::ErrorKind::BrokenPipe => Fault::Refused,
        io::ErrorKind::TimedOut => Fault::NoAnswer,
        io::ErrorKind::PermissionDenied => Fault::Other(tr_later("no access").into()),
        io::ErrorKind::NotFound => Fault::Gone,
        _ if error.raw_os_error() == Some(19) => Fault::Gone,
        _ => Fault::Other(error.to_string()),
    }
}

fn parts(configuration: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let size = usize::from(*configuration.get(at)?);
        let part = configuration.get(at..at + size).filter(|_| size > 1)?;
        at += size;
        Some(part)
    })
}

fn string(text: &str) -> Vec<u8> {
    let units: Vec<u8> = text
        .encode_utf16()
        .take(126)
        .flat_map(u16::to_le_bytes)
        .collect();
    [vec![units.len() as u8 + 2, 3], units].concat()
}

fn reports(descriptor: &[u8]) -> Vec<(Kind, u8, u16)> {
    let numbered = [&[0x85, 0][..], descriptor].concat();
    let mut found = Vec::new();
    for (kind, asked) in [
        (Kind::Input, ReportKind::Input),
        (Kind::Output, ReportKind::Output),
        (Kind::Feature, ReportKind::Feature),
    ] {
        for id in 0..=255 {
            let len = if id == 0 {
                report_len(&numbered, asked, 0).map(|len| len - 1)
            } else {
                report_len(descriptor, asked, id)
            };
            if let Some(len) = len.and_then(|len| u16::try_from(len).ok()) {
                found.push((kind, id, len));
            }
        }
    }
    found
}

fn ms_os_20(bos: &[u8]) -> Option<(u8, u16)> {
    parts(bos.get(5..)?).find_map(|part| {
        (part.len() >= 28 && part[2] == 5 && part[4..20] == MS_OS_20)
            .then(|| (part[26], u16::from_le_bytes([part[24], part[25]])))
    })
}

fn status_node<'a>(
    family: &Family,
    recording: &Recording,
    nodes: &'a [Found],
) -> Option<(u8, &'a Found)> {
    let vendor: Vec<_> = nodes
        .iter()
        .filter_map(|node| {
            let number = hidraw::interface_number(&node.usb_interface)?;
            let descriptor = recording
                .files
                .get(&format!("hid-report-descriptor-{number}.bin"))?;
            (Interface::describe(Some(number), descriptor).kind == "vendor")
                .then_some((number, node))
        })
        .collect();
    let carries = |number: u8| {
        family.status.is_some_and(|status| {
            recording
                .reports
                .get(&number)
                .is_some_and(|all| all.iter().any(|r| (r.0, r.1) == status))
        })
    };
    vendor
        .iter()
        .find(|(number, _)| carries(*number))
        .or_else(|| vendor.first())
        .copied()
}

struct Asked<'a> {
    recording: &'a mut Recording,
    usb: Usb,
    hidraw: Option<&'a Hidraw>,
}

impl Asked<'_> {
    fn read(&self, what: DeviceRead, len: u16) -> io::Result<Vec<u8>> {
        if let Some(hidraw) = self.hidraw {
            return hidraw.read_usb(&self.usb, what, len);
        }
        std::thread::sleep(CONTROL_SPACING);
        self.usb.read(what, len)
    }

    fn descriptor(&self, kind: u16, index: u8, language: u16, len: u16) -> io::Result<Vec<u8>> {
        self.read(
            DeviceRead::Descriptor {
                value: kind << 8 | u16::from(index),
                index: language,
            },
            len,
        )
    }

    fn keep(&mut self, name: &str, read: io::Result<Vec<u8>>, may_lack: bool) {
        match read {
            Ok(data) if !data.is_empty() => {
                self.recording.files.insert(name.into(), data);
            }
            Ok(_) => {}
            Err(error) => {
                let fault = fault(&error);
                if !(may_lack && fault == Fault::Refused) {
                    self.recording.missing.push(Missing {
                        what: name.into(),
                        why: why(&fault),
                    });
                }
            }
        }
    }

    fn strings(&mut self, used: BTreeSet<u8>) {
        for index in used {
            let language = if index == 0 || index == MS_OS_STRING {
                0
            } else {
                ENGLISH
            };
            let read = self.descriptor(STRING, index, language, 255);
            let name = format!("string{index}.bin");
            self.keep(&name, read, index == MS_OS_STRING);
        }
    }

    fn platform(&mut self, folder: &Path) {
        let known = fs::read(folder.join("bos_descriptors")).ok();
        let read = match known.filter(|bos| !bos.is_empty()) {
            Some(bos) => Ok(bos),
            None => self.descriptor(BOS, 0, 0, 5).and_then(|head| {
                let size = head
                    .get(2..4)
                    .map_or(5, |n| u16::from_le_bytes([n[0], n[1]]));
                self.descriptor(BOS, 0, 0, size)
            }),
        };
        let set = read.as_ref().ok().and_then(|bos| ms_os_20(bos));
        self.keep("bos.bin", read, true);
        if let Some((code, len)) = set {
            let index = MS_OS_20_SET;
            let read = self.read(DeviceRead::Vendor { code, index }, len);
            self.keep("msos20.bin", read, false);
        }
    }
}

pub(super) fn source(port: &str, product: u16, nodes: &[Found]) -> Source {
    let folder = Path::new(USB).join(port);
    let text = |name: &str| {
        fs::read_to_string(folder.join(name))
            .map(|text| text.trim().to_owned())
            .unwrap_or_default()
    };
    let mut recording = Recording {
        serial: text("serial"),
        product,
        product_name: text("product"),
        ..Recording::default()
    };
    if recording.product_name.is_empty() {
        recording.product_name =
            devices::lookup(product).map_or_else(|| "Unknown model".into(), |d| d.name.into());
    }
    let miss = |recording: &mut Recording, what: &str, why: &str| {
        recording.missing.push(Missing {
            what: what.into(),
            why: why.into(),
        });
    };
    let mut raw = fs::read(folder.join("descriptors")).unwrap_or_default();
    if let Some(total) = raw.get(20..22) {
        let end = 18 + usize::from(u16::from_le_bytes([total[0], total[1]]));
        raw.truncate(end);
    }
    if raw.len() < 18 {
        miss(
            &mut recording,
            "usb-descriptors.bin",
            tr_later("Linux does not show it"),
        );
        return Source {
            recording,
            reader: None,
        };
    }
    let mut strings = BTreeSet::from([0, MS_OS_STRING, raw[14], raw[15], raw[16]]);
    let mut hid = BTreeSet::new();
    for part in parts(&raw[18..]) {
        match (part[1], part.len()) {
            (2, 9..) => {
                strings.insert(part[6]);
            }
            (4, 9..) => {
                strings.insert(part[8]);
                if part[5] == 3 {
                    hid.insert(part[2]);
                }
            }
            _ => {}
        }
    }
    let newer = u16::from_le_bytes([raw[2], raw[3]]) > 0x0200;
    let shown = [
        (raw[14], "manufacturer"),
        (raw[15], "product"),
        (raw[16], "serial"),
    ];
    recording.files.insert("usb-descriptors.bin".into(), raw);
    let found: BTreeMap<u8, &Found> = nodes
        .iter()
        .filter_map(|node| Some((hidraw::interface_number(&node.usb_interface)?, node)))
        .collect();
    for number in hid {
        let name = format!("hid-report-descriptor-{number}.bin");
        match found
            .get(&number)
            .map(|node| hidraw::report_descriptor(node))
        {
            Some(Ok(descriptor)) => {
                recording.reports.insert(number, reports(&descriptor));
                recording.files.insert(name, descriptor);
            }
            _ => miss(
                &mut recording,
                &name,
                tr_later("no Linux driver holds this interface"),
            ),
        }
    }
    let family = families::lookup(product, &recording.product_name, None);
    let status = status_node(family, &recording, nodes);
    let mut opened = None;
    if let Some((number, found)) = status {
        recording.interface = number;
        match found.node.as_ref().map(Hidraw::open_read_only) {
            Some(Ok(raw)) => opened = Some((raw, chip(&found.hid))),
            Some(Err(error)) => miss(&mut recording, EVERY, &why(&fault(&error))),
            None => miss(
                &mut recording,
                EVERY,
                tr_later("Linux offers no way to read them"),
            ),
        }
    } else {
        miss(&mut recording, EVERY, tr_later("no interface offers them"));
    }
    match usbfs::node_of_port(port).and_then(|node| Usb::open(&node)) {
        Ok(usb) => {
            let mut asked = Asked {
                hidraw: opened.as_ref().map(|(raw, _)| raw),
                recording: &mut recording,
                usb,
            };
            asked.strings(strings);
            if newer {
                asked.platform(&folder);
            }
        }
        Err(error) => {
            for (index, name) in shown.into_iter().filter(|(index, _)| *index != 0) {
                let text = text(name);
                recording
                    .files
                    .insert(format!("string{index}.bin"), string(&text));
            }
            miss(
                &mut recording,
                tr_later("other USB strings"),
                &why(&fault(&error)),
            );
        }
    }
    Source {
        recording,
        reader: opened.map(|(raw, chip)| Box::new(Linux { raw, chip }) as _),
    }
}
