use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use coldplate_i18n::{tr, trf};
use coldplate_proto::checksum::seal_report;
use serde_json::json;

use crate::ask::Answers;
use crate::folder::{Publish, public};
use crate::record::{Kind, Package, Recording};

struct Model {
    product: u16,
    name: &'static str,
    serial: (u16, u16),
    firmware: u16,
    save: Kind,
    settings: usize,
    status: usize,
    structure: u8,
    names_structure: u8,
    speeds_at: usize,
    speeds: &'static [u16],
    unfed: Range<usize>,
    scales: Range<usize>,
    names: &'static [(usize, &'static str)],
}

const MODELS: [Model; 2] = [
    Model {
        product: 0xf00d,
        name: "QUADRO",
        serial: (4660, 22136),
        firmware: 1034,
        save: Kind::Feature,
        settings: 961,
        status: 220,
        structure: 3,
        names_structure: 3,
        speeds_at: 0x78,
        speeds: &[812, 0, 1205, 640],
        unfed: 0x3C..0x4C,
        scales: 0..0,
        names: &[(0, "Front fan"), (2, "Top fan"), (3, "Rear fan")],
    },
    Model {
        product: 0xf011,
        name: "OCTO",
        serial: (4660, 22137),
        firmware: 1021,
        save: Kind::Output,
        settings: 1631,
        status: 327,
        structure: 2,
        names_structure: 1,
        speeds_at: 0x85,
        speeds: &[701, 703, 0, 0, 910, 908, 0, 2810],
        unfed: 0x45..0x65,
        scales: 0xE9..0x139,
        names: &[(0, "Radiator left"), (1, "Radiator right"), (7, "Pump")],
    },
];

pub(crate) fn string(text: &str) -> Vec<u8> {
    let mut data = vec![0, 3];
    data.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    data[0] = data.len() as u8;
    data
}

pub(crate) fn descriptors(product: u16, hid: usize) -> Vec<u8> {
    let [low, high] = product.to_le_bytes();
    let [size, more] = (hid as u16).to_le_bytes();
    let mut found = vec![
        18, 1, 0, 2, 0, 0, 0, 64, 0x70, 0x0c, low, high, 0, 1, 1, 2, 3, 1, 9, 2, 48, 0, 2, 1, 4,
        0x80, 50,
    ];
    found.extend([9, 4, 0, 0, 2, 0xff, 0, 0, 5]);
    found.extend([7, 5, 0x81, 2, 64, 0, 0, 7, 5, 0x02, 2, 64, 0, 0]);
    found.extend([9, 4, 1, 0, 1, 3, 0, 0, 5]);
    found.extend([9, 0x21, 0x11, 1, 0, 1, 0x22, size, more]);
    found.extend([7, 5, 0x83, 3, 64, 0, 5]);
    let total = (found.len() - 18) as u16;
    found[20..22].copy_from_slice(&total.to_le_bytes());
    found
}

pub(crate) fn report_descriptor(reports: &[(Kind, u8, u16)]) -> Vec<u8> {
    let mut found = vec![0x06, 0x00, 0xff, 0x09, 0x01, 0xa1, 0x01];
    for &(kind, id, len) in reports {
        let [low, high] = (len - 1).to_le_bytes();
        found.extend([
            0x85, id, 0x15, 0, 0x26, 0xff, 0, 0x75, 8, 0x96, low, high, 0x09, id,
        ]);
        found.extend(match kind {
            Kind::Input => [0x81, 0x02],
            Kind::Output => [0x91, 0x02],
            Kind::Feature => [0xb1, 0x02],
        });
    }
    found.push(0xc0);
    found
}

fn sealed(id: u8, structure: u8, len: usize, fill: impl FnOnce(&mut [u8])) -> Vec<u8> {
    let mut report = vec![0; len];
    report[0] = id;
    report[2] = structure;
    fill(&mut report);
    seal_report(&mut report);
    report
}

fn recording(model: &Model, place: u8) -> Recording {
    let reports = vec![
        (Kind::Input, 1, model.status as u16),
        (model.save, 2, 11),
        (Kind::Feature, 3, model.settings as u16),
        (Kind::Feature, 8, 1013),
    ];
    let hid = report_descriptor(&reports);
    let serial = format!("{:05}-{:05}", model.serial.0, model.serial.1);
    let settings = sealed(3, model.structure, model.settings, |report| {
        report[3] = 28;
        report[7] = 167;
    });
    let names = sealed(8, model.names_structure, 1013, |report| {
        for &(slot, name) in model.names {
            let at = 3 + slot * 24;
            report[at..at + name.len()].copy_from_slice(name.as_bytes());
        }
    });
    let files = [
        ("usb-descriptors.bin", descriptors(model.product, hid.len())),
        ("hid-report-descriptor-1.bin", hid),
        ("string0.bin", vec![4, 3, 9, 4]),
        ("string1.bin", string("Aqua Computer GmbH & Co. KG")),
        ("string2.bin", string(model.name)),
        ("string3.bin", string(&serial)),
        ("string4.bin", string("Default")),
        ("string5.bin", string(model.name)),
        ("feature-03.bin", settings),
        ("feature-08.bin", names),
    ];
    let stream = (0..119u64)
        .map(|n| {
            let mut report = vec![0; model.status];
            report[0] = 1;
            report[2] = model.structure;
            report[3..5].copy_from_slice(&model.serial.0.to_be_bytes());
            report[5..7].copy_from_slice(&model.serial.1.to_be_bytes());
            report[13..15].copy_from_slice(&model.firmware.to_be_bytes());
            let uptime = 36_000 + n as u32 * 10;
            report[0x14..0x18].copy_from_slice(&uptime.to_be_bytes());
            for (output, &rpm) in model.speeds.iter().enumerate() {
                let at = model.speeds_at + output * 13;
                let rpm = if rpm > 0 { rpm + (n % 3) as u16 } else { 0 };
                report[at..at + 2].copy_from_slice(&rpm.to_be_bytes());
            }
            for at in model.unfed.clone().step_by(2) {
                report[at..at + 2].copy_from_slice(&0x7FFF_u16.to_be_bytes());
            }
            for at in model.scales.clone().step_by(8) {
                report[at..at + 2].copy_from_slice(&1000_u16.to_be_bytes());
            }
            (n * 1000 + n % 4, report)
        })
        .collect();
    Recording {
        key: format!("demo-{}", model.product),
        place,
        serial,
        product: model.product,
        product_name: model.name.into(),
        files: files.map(|(name, data)| (name.into(), data)).into(),
        interface: 1,
        reports: BTreeMap::from([(1, reports)]),
        stream,
        ..Recording::default()
    }
}

pub(crate) fn recordings() -> Vec<Recording> {
    MODELS
        .iter()
        .zip(1..)
        .map(|(model, place)| recording(model, place))
        .collect()
}

pub(crate) fn published() -> Package {
    let octo = recording(&MODELS[1], 1);
    let options = Publish {
        existing: Some(vec![]),
        ..Publish::default()
    };
    public(&[octo], &Answers::default(), &options).unwrap_or_default()
}

#[cfg_attr(
    not(feature = "desktop"),
    expect(dead_code, reason = "only the window reads pages")
)]
pub(crate) fn pages(
    recordings: &mut [Recording],
    stop: &AtomicBool,
    tell: &mut (dyn FnMut(String) + Send),
) -> Result<(), String> {
    for recording in recordings.iter_mut().filter(|r| r.pages.is_none()) {
        tell(trf(
            "Reading the page {0} of {1}…",
            &[&"Fans", &recording.product_name],
        ));
        std::thread::sleep(Duration::from_secs(2));
        if stop.load(Ordering::Relaxed) {
            return Err(tr("Reading the pages was stopped."));
        }
        recording.pages = Some(vec![
            json!({"page": "Fans"}),
            json!(["section", "Speed", 410, 90, 600, 40]),
            json!(["number", "Minimum power", 415, 140, 100, 25, {"value": "30"}]),
        ]);
    }
    Ok(())
}
