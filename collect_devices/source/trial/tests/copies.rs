use super::super::{MISSING, save_by_feature, seal};
use super::*;
use crate::ask::Answers;
use crate::demo::{descriptors, report_descriptor, string};
use crate::families::NAME;
use crate::folder::{Publish, holds, public, save};
use crate::mask::Words;
use crate::record::{Kind, Package, Recording};

const MODELS: [(u16, u16, &str); 9] = [
    (OCTO, 1020, "OCTO"),
    (QUADRO, 1033, "QUADRO"),
    (D5_NEXT, 1019, "D5 NEXT"),
    (HIGH_FLOW, 1017, "high flow NEXT"),
    (AQUAERO, 2104, "aquaero 6 PRO"),
    (LEAKSHIELD, 1000, "LEAKSHIELD"),
    (AQUASTREAM_XT, 1008, "aquastream XT"),
    (FARBWERK_360, 1022, "farbwerk 360"),
    (VISION, 1018, "VISION"),
];

fn kept() -> Option<PathBuf> {
    std::env::var_os("COLDPLATE_COPIES").map(PathBuf::from)
}

fn device(n: usize) -> Device {
    let (product, firmware, _) = MODELS[n];
    let mut device = Device::new(product, firmware);
    device.serial = (23_456 + n as u16, 54_321 + n as u16);
    device.flow = 1_200;
    for slot in (0..device.names.len() / NAME).filter(|&slot| slot != 26) {
        let text = format!("Kim’s radiator {slot}");
        device.names[3 + NAME * slot..][..text.len()].copy_from_slice(text.as_bytes());
    }
    if !device.names.is_empty() {
        seal(product, &mut device.names);
    }
    device.saved.1.clone_from(&device.names);
    device
}

fn listed(device: &Device, status: usize) -> Vec<(Kind, u8, u16)> {
    let mut all = match device.product {
        AQUASTREAM_XT => vec![(Kind::Feature, 2, 4), (Kind::Feature, 4, status)],
        QUADRO | D5_NEXT => vec![(Kind::Input, 1, status), (Kind::Feature, 2, 11)],
        AQUAERO => vec![(Kind::Input, 1, status), (Kind::Output, 7, 17)],
        _ => vec![(Kind::Input, 1, status), (Kind::Output, 2, 11)],
    };
    for report in [&device.settings, &device.names] {
        all.extend(report.first().map(|&id| (Kind::Feature, id, report.len())));
    }
    all.into_iter()
        .map(|(kind, id, len)| (kind, id, len as u16))
        .collect()
}

fn recorded(world: &World, n: usize, name: &str) -> Recording {
    let device = world.device(n);
    let mut link = world.link(n);
    let mut stream = Vec::new();
    for second in 0..12 {
        world.wait(Duration::from_secs(1));
        if device.product == AQUASTREAM_XT {
            stream.push((second * 1_000, link.feature(4, 66).unwrap()));
        }
        while let Some(report) = link.input(Duration::ZERO).unwrap() {
            stream.push((stream.len() as u64 * 1_010, report));
        }
    }
    let reports = listed(&device, stream[0].1.len());
    let hid = report_descriptor(&reports);
    let serial = match device.product {
        AQUASTREAM_XT => device.serial.1.to_string(),
        _ => device.serial(),
    };
    let mut files = Files::from([
        (
            "usb-descriptors.bin".into(),
            descriptors(device.product, hid.len()),
        ),
        ("hid-report-descriptor-1.bin".into(), hid),
        ("string0.bin".into(), vec![4, 3, 9, 4]),
        ("string1.bin".into(), string("Aqua Computer GmbH & Co. KG")),
        ("string2.bin".into(), string(name)),
        ("string3.bin".into(), string(&serial)),
        ("string4.bin".into(), string("Default")),
        ("string5.bin".into(), string(name)),
    ]);
    for report in [&device.settings, &device.names] {
        if let Some(id) = report.first() {
            files.insert(format!("feature-{id:02x}.bin"), report.clone());
        }
    }
    Recording {
        place: n as u8 + 1,
        serial,
        product: device.product,
        product_name: name.into(),
        files,
        interface: 1,
        reports: BTreeMap::from([(1, reports)]),
        stream,
        ..Recording::default()
    }
}

fn run_all(world: &World, names: &[&str]) -> Vec<Recording> {
    let mut recordings: Vec<_> = (0..names.len())
        .map(|n| recorded(world, n, names[n]))
        .collect();
    let folder = Folder::new();
    let (keep, login) = (folder.keep(), folder.login());
    let quick = kept().is_none().then_some(Duration::from_secs(3));
    let pump = PumpTest {
        unit: 0,
        output: 6,
        found: Turn {
            power: FULL,
            current: 0,
            rpm: 4_800,
        },
    };
    for zero in [Vec::new(), vec![pump]] {
        let mut units = units(world);
        for (unit, recording) in units.iter_mut().zip(&recordings) {
            unit.save_by_feature = save_by_feature(unit.product, &recording.reports[&1]);
        }
        units.truncate(if zero.is_empty() { names.len() } else { 1 });
        let task = Task { zero, quick };
        let report = run(units, &task, &keep, &login, &Table::default(), world);
        assert_eq!(report.stopped, None);
        for (unit, recording) in report.units.into_iter().zip(&mut recordings) {
            assert_eq!((&unit.ended, &unit.restored), (&None, &Ok(())));
            assert!(!unit.steps.is_empty(), "{}", recording.product_name);
            unit.add_to(recording);
        }
    }
    recordings
}

fn options() -> Publish {
    Publish {
        recorded: "2026-12-23".into(),
        words: Words::default(),
        existing: Some(vec![]),
        ..Publish::default()
    }
}

fn nothing_private(package: &Package) {
    let hex = |bytes: &[u8]| -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() };
    let mut words = vec!["Kim".to_owned(), hex(b"Kim"), hex(b"radiator")];
    for n in 0..MODELS.len() {
        let device = device(n);
        let (first, second) = device.serial;
        let whole = u32::from(first) << 16 | u32::from(second);
        let digits = format!("{first:05}{second:05}");
        words.extend([
            device.serial(),
            digits,
            whole.to_string(),
            hex(&string(&device.serial())[2..]),
            hex(&whole.to_be_bytes()),
            hex(&whole.to_le_bytes()),
            hex(&whole.rotate_left(16).to_be_bytes()),
            hex(&whole.rotate_left(16).to_le_bytes()),
        ]);
        if device.product == AQUASTREAM_XT {
            words.push(hex(&string(&second.to_string())[2..]));
        }
    }
    for (path, data) in &package.files {
        let text = String::from_utf8_lossy(data).into_owned() + " " + &hex(data);
        for word in &words {
            assert!(!text.contains(word), "{path} holds {word}");
        }
    }
}

fn check_every_model(unexplained: bool) {
    let devices: Vec<_> = (0..MODELS.len()).map(device).collect();
    let recordings = run_all(&World::new(devices), &MODELS.map(|m| m.2));
    let options = Publish {
        unexplained,
        ..options()
    };
    let package = public(&recordings, &Answers::default(), &options).unwrap();
    nothing_private(&package);
    let mut holds = holds(&package);
    assert_eq!(holds.pop().unwrap(), "Your answers to the questions");
    assert_eq!(holds.len(), MODELS.len());
    assert!(holds.iter().any(|line| line.contains("in 12 tests")));
    for line in &holds {
        let blank = line.starts_with("vision") && !unexplained;
        assert_eq!(line.contains("what it did in"), !blank, "{line}");
    }
    let left_out = package.changes.iter().filter(|c| c.contains("the tests"));
    assert_eq!(left_out.count(), usize::from(!unexplained));
    if let Some(parent) = kept() {
        save(&package, &parent).unwrap();
    }
}

#[test]
fn a_run_of_every_model_becomes_a_copy_without_private_words() {
    check_every_model(false);
}

#[test]
fn a_copy_with_unexplained_bytes_holds_no_private_words_either() {
    check_every_model(true);
}

#[test]
fn a_folder_of_the_same_unit_gets_only_its_reactions() {
    let before = World::new(vec![device(0)]);
    let first = [recorded(&before, 0, "OCTO")];
    let old = public(&first, &Answers::default(), &options()).unwrap();
    let mut changed = device(0);
    let out = board(OCTO).unwrap().outs[2];
    changed.change(|s| put(s, out.control + PRESET, 5_500));
    changed.names[3 + NAME * 5..][..NAME].fill(0);
    seal(OCTO, &mut changed.names);
    let mut recordings = run_all(&World::new(vec![changed]), &["OCTO"]);
    recordings[0].place = 2;
    let mut options = Publish {
        existing: Some(old.files.iter().map(|(path, _)| path.clone()).collect()),
        same_unit: [(2, "octo-1020".to_owned())].into(),
        published: old.files.into_iter().collect(),
        ..options()
    };
    let package = public(&recordings, &Answers::default(), &options).unwrap();
    let paths: Vec<_> = package.files.iter().map(|(path, _)| &path[..]).collect();
    assert_eq!(
        paths,
        [
            "fixtures/octo-1020/reactions.jsonl",
            "setups/octo-1020-2.json"
        ]
    );
    nothing_private(&package);
    let text = String::from_utf8_lossy(&package.files[0].1);
    let change = format!("\"runs\":[[{},\"0fa0\",\"157c\"]]", out.control + PRESET);
    let back = text.lines().find(|line| line.contains("\"restore\""));
    assert!(back.unwrap().contains(&change));
    assert!(text.contains("\"01000027100001") && !text.contains("27100002"));
    if let Some(parent) = kept() {
        let mut whole = package.clone();
        whole.files.extend(options.published.clone());
        save(&whole, &parent).unwrap();
    }
    options.published.clear();
    let package = public(&recordings, &Answers::default(), &options).unwrap();
    assert!(package.files.is_empty());
    assert!(package.changes.concat().contains("the tests"));
}

#[test]
fn a_sensor_that_is_no_longer_fed_shows_how_long_the_device_keeps_it() {
    for (product, expires) in [(OCTO, 15_000), (QUADRO, 7_000)] {
        let (_, report) = moments(&Device::new(product, 1020));
        let sensors = board(product).unwrap().sensors.unwrap();
        let fed = |status: &[u8]| sensors.read(status).unwrap().iter().any(|s| s.0 != MISSING);
        let mut seen = 0;
        for step in &report.units[0].steps {
            let gone = step.status.iter().position(|(_, report)| !fed(report));
            if let (Write::Bulk(packet), Some(gone @ 1..)) = (&step.write, gone) {
                assert_eq!(packet[0], 4);
                let after = step.status[gone].0;
                assert!((expires..expires + 1_100).contains(&after), "{after}");
                seen += 1;
            }
        }
        assert!(seen > 0);
    }
}
