use std::collections::BTreeSet;
use std::thread::sleep;
use std::time::Duration;

use coldplate_i18n::tr_later;

use crate::collect::{ReadPages, Reader, Target};
use crate::copy::Source;
use crate::families;
use crate::folder::EVERY;
use crate::rebuild::{configuration, descriptor_set, lengths, platform, report_descriptor};
use crate::record::{Fault, Kind, Missing, Recording};
use crate::{Device, Interface};

#[cfg_attr(
    not(feature = "desktop"),
    expect(dead_code, reason = "only the window reads pages")
)]
mod pages;
mod usb;

use usb::{Collection, Hid, Hub, Unit, connected};

pub(super) const COPIES: bool = true;
#[cfg_attr(
    not(feature = "desktop"),
    expect(dead_code, reason = "only the window reads pages")
)]
pub(super) const PAGES: Option<ReadPages> = Some(pages::read);
const APART: Duration = Duration::from_millis(500);
const LISTEN: Duration = Duration::from_millis(150);
const VENDOR_PAGE: u16 = 0xff00;
const ENGLISH: u16 = 0x0409;
const DEVICE: u8 = 1;
const CONFIGURATION: u8 = 2;
const STRING: u8 = 3;
const BOS: u8 = 15;
const OWN_STRING: u8 = 0xee;
const HIDDEN: &str = tr_later("Windows does not give it out");

pub(super) fn discover() -> Vec<Target> {
    connected()
        .into_iter()
        .map(|unit| {
            let mut device = Device::new(unit.product);
            device.key.clone_from(&unit.key);
            let mut candidate = None;
            for collection in unit.collections.iter().filter(|c| is_vendor(c)) {
                let mut interface = Interface {
                    number: Some(collection.interface),
                    kind: "vendor",
                    descriptor: reports(collection)
                        .into_iter()
                        .map(|(kind, id, length)| {
                            (format!("{}_{id:02x}", kind.text()), usize::from(length))
                        })
                        .collect(),
                    ..Default::default()
                };
                if interface.status_size(unit.product).is_some() {
                    if let Some(hid) = Hid::open(collection) {
                        candidate = Some(Vendor(hid));
                    } else {
                        interface.kind = "denied";
                    }
                }
                device.interfaces.push(interface);
            }
            Target {
                device,
                copy: Some(Box::new(move || source(&unit))),
                open: Box::new(move || {
                    candidate
                        .map(|reader| Box::new(reader) as Box<dyn Reader>)
                        .ok_or("access_denied")
                }),
            }
        })
        .collect()
}

fn source(unit: &Unit) -> Source {
    let mut recording = Recording {
        key: unit.key.clone(),
        product: unit.product,
        product_name: Device::new(unit.product).model.into(),
        interface: best(unit).map_or(0, |collection| collection.interface),
        ..Default::default()
    };
    for collection in unit.collections.iter().filter(|c| is_vendor(c)) {
        let own = recording.reports.entry(collection.interface).or_default();
        own.extend(reports(collection));
    }
    if Hub::of(unit).is_none_or(|hub| told(&hub, unit, &mut recording).is_none()) {
        left(&mut recording, "usb-descriptors.bin", HIDDEN);
    }
    let reader = best(unit).and_then(Hid::open);
    if reader.is_none() {
        let why = tr_later("Windows did not open the device");
        left(&mut recording, EVERY, why);
    }
    let reader = reader.map(|hid| Box::new(Vendor(hid)) as Box<dyn Reader>);
    Source { recording, reader }
}

fn told(hub: &Hub, unit: &Unit, recording: &mut Recording) -> Option<()> {
    let ask = |kind, index, language, length| {
        let answer = hub.descriptor(kind, index, language, length);
        sleep(APART);
        answer
    };
    let whole = |kind, first: u16| {
        let head = ask(kind, 0, 0, first)?;
        let length = u16::from_le_bytes([*head.get(2)?, *head.get(3)?]);
        if length <= first {
            Some(head)
        } else {
            ask(kind, 0, 0, length)
        }
    };
    let device = ask(DEVICE, 0, 0, 18).filter(|device| device.len() == 18)?;
    let all = whole(CONFIGURATION, 255)?;
    let configuration = configuration(&all);
    recording
        .files
        .insert("usb-descriptors.bin".into(), [&device[..], &all].concat());

    let mut language = ENGLISH;
    let mut strings = BTreeSet::from([0, OWN_STRING, device[14], device[15], device[16]]);
    strings.extend(configuration.strings);
    for index in strings {
        let answer = ask(STRING, index, if index == 0 { 0 } else { language }, 255);
        let name = format!("string{index}.bin");
        let Some(answer) = answer else {
            if index != OWN_STRING {
                left(recording, name, tr_later("the device did not give it out"));
            }
            continue;
        };
        let units = answer[2..].as_chunks().0.iter().copied();
        let units: Vec<_> = units.map(u16::from_le_bytes).collect();
        if index == 0 {
            language = units.first().copied().unwrap_or(ENGLISH);
        } else if index == device[15] {
            recording.product_name = String::from_utf16_lossy(&units);
        } else if index == device[16] {
            recording.serial = String::from_utf16_lossy(&units);
        }
        recording.files.insert(name, answer);
    }

    if u16::from_le_bytes([device[2], device[3]]) > 0x0200
        && let Some(bos) = whole(BOS, 5)
    {
        if let Some(platform) = platform(&bos) {
            let set = unit
                .guids()
                .into_iter()
                .find_map(|(interface, guid)| descriptor_set(&platform, interface, &guid));
            rebuilt(recording, "msos20.bin".into(), set);
        }
        recording.files.insert("bos.bin".into(), bos);
    }

    for hid in configuration.hid {
        let mut own = unit
            .collections
            .iter()
            .filter(|collection| collection.interface == hid.interface);
        let table = own
            .next()
            .filter(|collection| is_vendor(collection) && own.next().is_none())
            .and_then(|collection| collection.table.as_ref());
        let descriptor = table
            .and_then(|table| report_descriptor(table.page, table.usage, &table.items))
            .filter(|descriptor| descriptor.len() == hid.report_descriptor);
        let name = format!("hid-report-descriptor-{}.bin", hid.interface);
        rebuilt(recording, name, descriptor);
    }
    Some(())
}

fn rebuilt(recording: &mut Recording, name: String, data: Option<Vec<u8>>) {
    if let Some(data) = data {
        left(
            recording,
            format!("original {name}"),
            tr_later(
                "Windows hides it, so the file is rebuilt from what Windows shows, with the right length",
            ),
        );
        recording.files.insert(name, data);
    } else {
        left(recording, name, HIDDEN);
    }
}

fn left(recording: &mut Recording, what: impl Into<String>, why: &str) {
    recording.missing.push(Missing {
        what: what.into(),
        why: why.into(),
    });
}

fn is_vendor(collection: &Collection) -> bool {
    let table = collection.table.as_ref();
    table.is_some_and(|table| table.page >= VENDOR_PAGE)
}

fn best(unit: &Unit) -> Option<&Collection> {
    let vendor = unit.collections.iter().filter(|c| is_vendor(c));
    vendor.max_by_key(|collection| reports(collection).len())
}

fn reports(collection: &Collection) -> Vec<(Kind, u8, u16)> {
    let items = collection.table.as_ref().map(|table| lengths(&table.items));
    items
        .unwrap_or_default()
        .into_iter()
        .filter_map(|((kind, id), length)| Some((kind, id, u16::try_from(length).ok()?)))
        .collect()
}

fn vendor(key: &str) -> Option<Vendor> {
    let unit = connected().into_iter().find(|unit| unit.key == key)?;
    Hid::open(best(&unit)?).map(Vendor)
}

struct Vendor(Hid);

impl Vendor {
    fn report(&self, id: u8) -> Result<Vec<u8>, Fault> {
        let answer = self.0.feature(id);
        sleep(APART);
        answer
    }
}

impl Reader for Vendor {
    fn input(&mut self) -> Result<Option<Vec<u8>>, ()> {
        self.0.input(LISTEN).map_err(|_| ())
    }

    fn feature(&self, id: u8, _: usize) -> Result<Vec<u8>, Fault> {
        self.report(id)
    }
}

fn compared(recording: &Recording) -> Vec<u8> {
    let family = families::of(recording);
    let listed = recording.reports.get(&recording.interface);
    let reports = listed
        .into_iter()
        .flatten()
        .map(|report| (report.0, report.1));
    reports
        .filter(|&(kind, id)| {
            kind == Kind::Feature
                && family.reads(id)
                && family.status != Some((kind, id))
                && !family.withheld.iter().any(|w| (w.kind, w.id) == (kind, id))
        })
        .map(|(_, id)| id)
        .collect()
}
