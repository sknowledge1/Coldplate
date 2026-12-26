use std::fmt::Write as _;
use std::fs;

use coldplate_proto::checksum::{report_checksum_is_valid, seal_report};
use serde_json::{Value, json};

use super::check::rebuild;
use super::write::read_status;
use super::*;
use crate::ask::{Form, Reply, Said, questions};
use crate::demo;

fn options() -> Publish {
    Publish {
        recorded: "2026-12-23".into(),
        words: Words {
            user: "ben".into(),
            computer: "workbench".into(),
            home: "/home/ben".into(),
        },
        existing: Some(vec![]),
        ..Publish::default()
    }
}

fn file<'a>(package: &'a Package, path: &str) -> &'a [u8] {
    &package
        .files
        .iter()
        .find(|(name, _)| name == path)
        .unwrap_or_else(|| panic!("{path}"))
        .1
}

fn about(package: &Package, folder: &str) -> Value {
    serde_json::from_slice(file(package, &format!("fixtures/{folder}/device.json"))).unwrap()
}

fn polled() -> Recording {
    let stream = (0..5u8)
        .map(|n| {
            let mut report = vec![0; 66];
            report[0] = 4;
            report[7] = 20 + n;
            report[0x32..0x34].copy_from_slice(&1008u16.to_le_bytes());
            report[0x3A..0x3C].copy_from_slice(&28436u16.to_le_bytes());
            report[0x3C..0x42].copy_from_slice(&[9, 8, 7, 6, 5, 4]);
            (u64::from(n) * 1000, report)
        })
        .collect();
    let mut settings = vec![0; 51];
    settings[0] = 6;
    settings[1..4].copy_from_slice(&[1, 2, 3]);
    settings[5] = 0x77;
    Recording {
        place: 3,
        serial: "28436".into(),
        product: 0xf0b6,
        product_name: "aquastream XT".into(),
        files: [
            ("usb-descriptors.bin".into(), vec![0; 34]),
            ("feature-06.bin".into(), settings),
        ]
        .into(),
        stream,
        ..Recording::default()
    }
}

#[test]
fn a_copy_holds_neither_serial_numbers_nor_names() {
    let recordings = demo::recordings();
    let mut answers = Answers::default();
    let asked = questions(&recordings);
    answers.expect(&asked);
    let light = asked.iter().find(|q| q.help.contains("pulsing")).unwrap();
    answers.give(light, &Reply::Text("blue, serial 04660-22136".into()));
    let package = public(&recordings, &answers, &options()).unwrap();
    for (path, data) in &package.files {
        let text = String::from_utf8_lossy(data);
        for word in ["04660", "4660-", "22136", "Front", "Radiator", "12345678"] {
            assert!(!text.contains(word), "{path} holds {word}");
        }
    }
    let quadro = about(&package, "quadro-1034");
    assert_eq!(quadro["format"], 2);
    assert_eq!(quadro["model"], "quadro");
    assert_eq!(
        quadro["status"],
        json!({"kind": "input", "id": 1, "period_ms": 1001})
    );
    assert_eq!(quadro["save"]["kind"], "feature");
    assert_eq!(quadro["checksum"], "crc16_usb");
    assert_eq!(
        quadro["counters"],
        json!([{"offset": 0x14, "size": 4, "step_ms": 100}])
    );
    assert_eq!(quadro["statuses"], 119);
    assert_eq!(about(&package, "octo-1021")["save"]["kind"], "output");
    let names = file(&package, "fixtures/octo-1021/feature-08.bin");
    assert_eq!(names[3..9], *b"Name1\0");
    assert_eq!(names[27..33], *b"Name2\0");
    assert_eq!(names[51..75], [0; 24]);
    assert!(report_checksum_is_valid(names));
    let setup: Value =
        serde_json::from_slice(file(&package, "setups/quadro-1034+octo-1021.json")).unwrap();
    assert_eq!(setup["devices"][1]["outputs"].as_array().unwrap().len(), 8);
    assert_eq!(
        setup["devices"][0]["said"]["light"],
        "blue, serial 10000-00001"
    );
    assert!(setup.get("aquabus").is_none());
    assert_eq!(
        holds(&package),
        [
            "OCTO: USB description, settings, neutral names, readings",
            "QUADRO: USB description, settings, neutral names, readings",
            "Your answers to the questions",
        ]
    );
    assert_eq!(typed(&package), ["QUADRO: blue, serial 10000-00001"]);
}

#[test]
fn every_typed_answer_is_shown_as_it_goes_out() {
    let mut recordings = demo::recordings();
    let mut meter = recordings[1].clone();
    (meter.place, meter.product) = (3, 0xf012);
    meter.product_name = "high flow NEXT".into();
    recordings.push(meter);
    let mut answers = Answers::default();
    let mut said = Vec::new();
    for (n, question) in questions(&recordings).iter().enumerate() {
        if question.form == Form::Text {
            let device = ["QUADRO", "OCTO", "high flow NEXT"];
            let text = format!("text {n} in Kim’s flat");
            answers.give(question, &Reply::Text(text.clone()));
            said.push(format!(
                "{}: {text}",
                device[usize::from(question.place) - 1]
            ));
        } else {
            answers.give(question, &Reply::Choice(1));
        }
    }
    let package = public(&recordings, &answers, &options()).unwrap();
    let mut shown = typed(&package);
    shown.sort();
    said.sort();
    assert_eq!(shown, said);
    assert_eq!(said.len(), 13);
}

#[test]
fn a_change_that_nothing_explains_stops_the_packing() {
    let recording = &demo::recordings()[0];
    let package = public(
        std::slice::from_ref(recording),
        &Answers::default(),
        &options(),
    )
    .unwrap();
    let files: BTreeMap<String, Vec<u8>> = package
        .files
        .iter()
        .filter_map(|(path, data)| {
            Some((
                path.strip_prefix("fixtures/quadro-1034/")?.into(),
                data.clone(),
            ))
        })
        .collect();
    assert_eq!(rebuild(&files, &files, recording), Ok(()));
    let mut other = files.clone();
    let settings = other.get_mut("feature-03.bin").unwrap();
    settings[7] ^= 1;
    seal_report(settings);
    assert!(rebuild(&other, &other, recording).is_err());
    let mut short = files.clone();
    let text = String::from_utf8(short["status.jsonl"].clone()).unwrap();
    let mut kept = String::new();
    for line in text.lines().take(118) {
        writeln!(kept, "{line}").unwrap();
    }
    short.insert("status.jsonl".into(), kept.into());
    assert!(rebuild(&short, &short, recording).is_err());
    let mut gone = files;
    gone.remove("feature-08.bin");
    assert!(rebuild(&gone, &gone, recording).is_err());
}

#[test]
fn bytes_nobody_can_explain_are_zero_unless_the_person_agrees() {
    let mut recordings = demo::recordings();
    for (_, report) in &mut recordings[0].stream {
        report[0x20] = 0x55;
    }
    let quiet = public(&recordings, &Answers::default(), &options()).unwrap();
    let status = |package: &Package| {
        let text = String::from_utf8(file(package, "fixtures/quadro-1034/status.jsonl").to_vec());
        read_status(&text.unwrap()).unwrap()
    };
    assert_eq!(status(&quiet)[0].2[0x20], 0);
    let listed = about(&quiet, "quadro-1034")["changed"]
        .as_array()
        .unwrap()
        .clone();
    assert!(
        listed
            .iter()
            .any(|c| c["why"] == "unexplained" && c["report"] == json!([1, 1]))
    );
    let open = Publish {
        unexplained: true,
        ..options()
    };
    let open = public(&recordings, &Answers::default(), &open).unwrap();
    assert_eq!(status(&open)[0].2[0x20], 0x55);
    assert_ne!(quiet.changes, open.changes);
}

#[test]
fn a_status_that_must_be_requested_loses_its_serial_and_key() {
    let mut recordings = demo::recordings();
    recordings.push(polled());
    let open = Publish {
        unexplained: true,
        ..options()
    };
    let package = public(&recordings, &Answers::default(), &open).unwrap();
    let pump = about(&package, "aquastream_xt-1008");
    assert_eq!(
        pump["status"],
        json!({"kind": "feature", "id": 4, "period_ms": 1000})
    );
    assert_eq!(
        (&pump["byteorder"], &pump["serial_size"]),
        (&json!("little"), &json!(2))
    );
    assert_eq!(
        (&pump["settings"], &pump["names"]),
        (&json!(6), &Value::Null)
    );
    assert_eq!(pump["checksum"], "none");
    let text = file(&package, "fixtures/aquastream_xt-1008/status.jsonl").to_vec();
    let lines = read_status(&String::from_utf8(text).unwrap()).unwrap();
    assert_eq!(lines[4].2[7], 24);
    assert_eq!(lines[4].2[0x3A..0x42], [0x12, 0x27, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn pictures_and_reports_nobody_can_explain_are_left_out() {
    let mut meter = demo::recordings().remove(1);
    meter.product = 0xf012;
    meter.product_name = "high flow NEXT".into();
    meter
        .files
        .insert("feature-0c.bin".into(), vec![0x0c; 1025]);
    meter.files.insert("feature-07.bin".into(), vec![7; 12]);
    let package = public(&[meter], &Answers::default(), &options()).unwrap();
    let missing = about(&package, "highflow-1021")["missing"].clone();
    let why = |what: &str| {
        let all = missing.as_array().unwrap();
        all.iter().find(|m| m["what"] == what).unwrap()["why"].clone()
    };
    assert_eq!(why("feature 0x0c"), "picture");
    assert_eq!(why("feature 0x07"), "unexplained");
    assert!(
        !package
            .files
            .iter()
            .any(|(path, _)| path.contains("feature-0")
                && !path.ends_with("03.bin")
                && !path.ends_with("08.bin"))
    );
}

#[test]
fn what_is_left_out_is_named_in_plain_words() {
    let mut octo = demo::recordings().remove(1);
    let missing = [
        "feature 0x03",
        "feature 0x08",
        "feature 0x05",
        "input 0x03",
        "status",
        "status after 20 seconds",
        "a steady feature 0x03",
        "usb-descriptors.bin",
        "string4.bin",
        EVERY,
        "pages.jsonl",
        "pages.jsonl: dialogs, menus and choices",
    ];
    octo.missing = missing
        .map(|what| Missing {
            what: what.into(),
            why: "Linux does not show it".into(),
        })
        .into();
    let package = public(&[octo], &Answers::default(), &options()).unwrap();
    let left_out: Vec<_> = package
        .changes
        .iter()
        .filter_map(|line| {
            line.strip_prefix("OCTO: left out ")?
                .strip_suffix(", Linux does not show it.")
        })
        .collect();
    assert_eq!(
        left_out,
        [
            "settings",
            "names",
            "report 0x05",
            "report 0x03",
            "readings",
            "a steady reading of settings",
            "part of the USB description",
            "readings and settings",
            "pages of the Windows software",
            "some pages of the Windows software",
        ]
    );
}

#[test]
fn a_status_whose_end_looks_like_a_checksum_is_copied_like_any_other() {
    let mut octo = crate::send::tests::tested().remove(1);
    octo.stream.truncate(3);
    let after = octo.stream[2].1.clone();
    octo.reactions[0].status.push((1320, after));
    let mut recordings = [octo, polled()];
    let copied = |recordings: &[Recording]| {
        let package = public(recordings, &Answers::default(), &options()).unwrap();
        ["octo-1021", "aquastream_xt-1008"].map(|folder| {
            let text = file(&package, &format!("fixtures/{folder}/status.jsonl")).to_vec();
            read_status(&String::from_utf8(text).unwrap()).unwrap()
        })
    };
    let reading = [0x3D..0x3F, 7..9];
    let before = copied(&recordings);
    for ((recording, copy), reading) in recordings.iter_mut().zip(before).zip(&reading) {
        let mut public = copy[0].2.clone();
        let met = (0..=u16::MAX).any(|value| {
            public[reading.clone()].copy_from_slice(&value.to_be_bytes());
            report_checksum_is_valid(&public)
        });
        assert!(met);
        let first = &mut recording.stream[0].1;
        first[reading.clone()].copy_from_slice(&public[reading.clone()]);
        assert!(!report_checksum_is_valid(first));
        seal_report(&mut recording.stream[1].1);
    }
    for n in 0..2 {
        recordings[0].reactions[0].status[n].1 = recordings[0].stream[n].1.clone();
    }
    for copy in copied(&recordings) {
        assert!(copy.iter().all(|line| line.2.ends_with(&[0, 0])));
        assert!(report_checksum_is_valid(&copy[0].2));
    }
    let added = Publish {
        existing: Some(vec!["fixtures/octo-1021/device.json".into()]),
        same_unit: [(2, "octo-1021".to_owned())].into(),
        published: demo::published().files.into_iter().collect(),
        ..options()
    };
    let package = public(&recordings[..1], &Answers::default(), &added).unwrap();
    let text = String::from_utf8_lossy(file(&package, "fixtures/octo-1021/reactions.jsonl"));
    let step: Value = serde_json::from_str(text.lines().nth(1).unwrap()).unwrap();
    let after = step["status"][0][1].as_str().unwrap();
    assert!(after.starts_with("01000227100001") && after.ends_with("0000"));
}

fn pairs(report: &[u8], explained: &[bool], known: bool) -> Vec<usize> {
    (3..report.len() - 3)
        .filter(|&at| [at, at + 1].map(|n| explained[n]) == [known; 2])
        .collect()
}

#[test]
fn only_a_half_among_unexplained_bytes_keeps_a_report_back() {
    let mut octo = crate::send::tests::tested().remove(1);
    octo.stream.truncate(2);
    let family = families::of(&octo);
    let mut state = 1_u32;
    let mut random = |below: usize| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as usize % below
    };
    let name = "feature-03.bin";
    let explained = family.explained(Kind::Feature, 3, &octo.files[name]);
    let status = octo.stream[0].1.clone();
    let shown = family.explained(Kind::Input, 1, &status);
    let settings = octo.files.get_mut(name).unwrap();
    let len = settings.len();
    for at in (3..len - 2).filter(|&at| explained[at]) {
        settings[at] = random(256) as u8;
    }
    let settings = settings.clone();
    let [used, free] = [true, false].map(|known| pairs(&settings, &explained, known));
    let quiet = pairs(&status, &shown, false);

    for _ in 0..150 {
        let serial =
            [0; 2].map(|_: u16| u16::from_be_bytes([0; 2].map(|_: u8| 1 + random(255) as u8)));
        octo.serial = format!("{:05}-{:05}", serial[0], serial[1]);
        for (_, report) in &mut octo.stream {
            report[3..5].copy_from_slice(&serial[0].to_be_bytes());
            report[5..7].copy_from_slice(&serial[1].to_be_bytes());
        }
        let mask = Mask::new([(octo.place, Serial::parse(&octo.serial).unwrap())]);
        let half = serial[random(2)];
        let half = [half.to_be_bytes(), half.to_le_bytes()][random(2)];
        let put = |octo: &mut Recording, at: usize| {
            let mut report = settings.clone();
            report[at..at + 2].copy_from_slice(&half);
            seal_report(&mut report);
            octo.files.insert(name.into(), report);
        };

        let at = used[random(used.len())];
        put(&mut octo, at);
        for unexplained in [false, true] {
            let packed = pack(&octo, &mask, unexplained, None);
            assert_eq!(packed.files[name][at..at + 2], half, "{} {at}", octo.serial);
            assert_eq!((packed.reactions.len(), packed.lines.len()), (1, 2));
            assert!(packed.missing.is_empty());
        }

        let at = free[random(free.len())];
        put(&mut octo, at);
        let packed = pack(&octo, &mask, false, None);
        assert_eq!(packed.files[name][at..at + 2], [0; 2]);
        assert_eq!(packed.reactions.len(), 1);
        let packed = pack(&octo, &mask, true, None);
        assert!(!packed.files.contains_key(name), "{} {at}", octo.serial);
        assert_eq!(packed.missing[0].why, crate::mask::HALF);

        let at = quiet[random(quiet.len())];
        let mut steady = octo.clone();
        let raw = steady.stream.iter_mut().map(|(_, report)| report);
        let after = steady
            .reactions
            .iter_mut()
            .flat_map(|step| &mut step.status);
        for report in raw.chain(after.map(|(_, report)| report)) {
            report[at..at + 2].copy_from_slice(&half);
        }
        assert!(pack(&steady, &mask, true, None).lines.is_empty());
        let packed = pack(&steady, &mask, false, None);
        assert!(packed.lines.iter().all(|line| line.2[at..at + 2] == [0; 2]));
    }
}

#[test]
fn a_second_unit_gets_the_next_number_and_a_left_out_device_stays_masked() {
    let taken = ["octo-1021".to_owned(), "octo-1021-2".to_owned()].into();
    assert_eq!(unit("octo", 1021, &taken, 1), (3, "octo-1021-3".into()));
    assert_eq!(unit("octo", 1020, &taken, 1), (1, "octo-1020".into()));
    let mut recordings = demo::recordings();
    let quadro = recordings[0].stream[0].1[3..7].to_vec();
    for (_, report) in &mut recordings[1].stream {
        report[0x45..0x49].copy_from_slice(&quadro);
    }
    let options = Publish {
        leave_out: [1].into(),
        existing: Some(vec![
            "fixtures/octo-1021/device.json".into(),
            "setups/octo-1021-2.json".into(),
        ]),
        ..options()
    };
    let mut answers = Answers::default();
    answers.aquabus.insert((1, 2), Said::Yes);
    let package = public(&recordings, &answers, &options).unwrap();
    assert_eq!(about(&package, "octo-1021-2")["unit"], 2);
    let text = file(&package, "fixtures/octo-1021-2/status.jsonl").to_vec();
    let lines = read_status(&String::from_utf8(text).unwrap()).unwrap();
    assert_eq!(lines[0].2[0x45..0x49], [0x27, 0x10, 0, 1]);
    let setup: Value = serde_json::from_slice(file(&package, "setups/octo-1021-2-2.json")).unwrap();
    assert!(setup.get("aquabus").is_none());
}

#[test]
fn a_unit_with_a_folder_gets_no_second_copy() {
    let mut options = Publish {
        existing: Some(vec!["fixtures/octo-1021/device.json".into()]),
        same_unit: [(2, "octo-1021".to_owned())].into(),
        ..options()
    };
    let mut recordings = demo::recordings();
    let package = public(&recordings, &Answers::default(), &options).unwrap();
    assert!(
        !package
            .files
            .iter()
            .any(|(path, _)| path.contains("fixtures/octo"))
    );
    let setup: Value =
        serde_json::from_slice(file(&package, "setups/quadro-1034+octo-1021.json")).unwrap();
    assert_eq!(setup["devices"][1]["folder"], "octo-1021");

    recordings[1].pages = Some(vec![json!({"page": "Fans"})]);
    options.unexplained = true;
    let package = public(&recordings, &Answers::default(), &options).unwrap();
    let octo = package.changes.iter().filter(|c| c.starts_with("OCTO: "));
    let octo = octo.cloned().collect::<Vec<_>>().join("\n");
    assert!(octo.contains("Name1 stand in for: ") && !octo.contains("bytes"));
}

#[test]
fn only_recordings_of_the_same_model_and_firmware_are_asked_about() {
    let mut recordings = demo::recordings();
    recordings.remove(0);
    let mut options = Publish {
        existing: Some(
            [
                "fixtures/octo-1021/feature-03.bin",
                "fixtures/octo-1021-2/device.json",
                "fixtures/octo-1021-10/device.json",
                "fixtures/octo-1021-20261223/device.json",
                "fixtures/octo-10210/device.json",
                "fixtures/octo-1020/device.json",
                "fixtures/quadro-1021/device.json",
            ]
            .map(Into::into)
            .into(),
        ),
        ..options()
    };
    let asked = known(&recordings, &options);
    assert_eq!(asked.len(), 1);
    assert_eq!(
        asked[0].folders,
        ["octo-1021-2", "octo-1021-10", "octo-1021-20261223"]
    );
    assert_eq!([0, 1].map(|n| asked[0].folder(n)), [None, None]);
    assert_eq!(asked[0].folder(2).unwrap(), "octo-1021-2");
    options.leave_out.insert(2);
    assert!(known(&recordings, &options).is_empty());
}

#[test]
fn pages_are_asked_for_only_while_no_recording_of_the_model_has_them() {
    let mut recordings = demo::recordings();
    let mut options = options();
    options.existing = None;
    assert!(without_pages(&recordings, &options).is_empty());
    let there = [
        "fixtures/octo-1020/pages.jsonl",
        "fixtures/quadro-1034/device.json",
    ];
    options.existing = Some(there.map(Into::into).into());
    assert_eq!(without_pages(&recordings, &options), ["QUADRO"]);
    options.leave_out.insert(1);
    assert!(without_pages(&recordings, &options).is_empty());
    options.leave_out.clear();
    recordings[0].pages = Some(vec![json!({"page": "Fans"})]);
    assert!(without_pages(&recordings, &options).is_empty());
}

#[test]
fn a_private_word_in_an_answer_or_report_stops_the_packing() {
    let recordings = demo::recordings();
    let asked = questions(&recordings);
    let light = asked.iter().find(|q| q.help.contains("pulsing")).unwrap();
    let mut answers = Answers::default();
    answers.give(light, &Reply::Text("ask ben@example.org".into()));
    assert!(
        public(&recordings, &answers, &options())
            .unwrap_err()
            .contains("ben")
    );
    let mut recordings = recordings;
    recordings[0]
        .files
        .insert("feature-07.bin".into(), b"\x07\0\0\0ben\0\0\0".to_vec());
    assert!(public(&recordings, &Answers::default(), &options()).is_ok());
    let open = Publish {
        unexplained: true,
        ..options()
    };
    let refused = public(&recordings, &Answers::default(), &open).unwrap_err();
    assert!(refused.contains("feature-07.bin"), "{refused}");
}

#[test]
fn only_typed_answers_are_searched_for_private_words() {
    let recordings = demo::recordings();
    let asked = questions(&recordings);
    let mut answers = Answers::default();
    answers.expect(&asked);
    let mut options = options();
    options.words.user = std::env::consts::OS.into();
    options.words.computer = "octo".into();
    assert!(public(&recordings, &answers, &options).is_ok());
    let light = asked.iter().find(|q| q.help.contains("pulsing")).unwrap();
    answers.give(light, &Reply::Text("as on my Octo".into()));
    let refused = public(&recordings, &answers, &options).unwrap_err();
    assert!(refused.contains("Octo"), "{refused}");
}

#[test]
fn pages_hold_no_names_serials_or_private_words() {
    let mut recordings = demo::recordings();
    let pages = vec![
        json!({"page": "Fans", "of": "Radiator right"}),
        json!(["item", "Radiator left", 329, 84, 190, 79, {"value": false}]),
        json!(["item", "Radiator right", 519, 84, 190, 79, {"value": true}]),
        json!(["text", "539 rpm", 456, 118, 43, 15]),
        json!(["text", "Name", 415, 659, 250, 25, {"value": "Radiator right"}]),
        json!(["number", "Minimum power", 415, 695, 100, 25, {"value": "30"}]),
        json!([
            "text",
            "Inputs/OCTO.Radiator right.Output scale",
            1,
            2,
            3,
            4
        ]),
        json!(["text", "Service/Computer/Radiator left", 1, 2, 3, 4]),
        json!(["text", "Runs on WORKBENCH", 1, 2, 3, 4]),
        json!({"page": "System"}),
        json!(["text", "04660-22137", 1, 2, 3, 4]),
        json!(["text", "Device description", 1, 2, 3, 4, {"value": "Kim’s desk"}]),
    ];
    let octo = recordings.iter_mut().find(|r| r.product == 0xf011).unwrap();
    octo.pages = Some(pages);
    octo.software = "1.2".into();
    let package = public(&recordings, &Answers::default(), &options()).unwrap();
    let text = String::from_utf8_lossy(file(&package, "fixtures/octo-1021/pages.jsonl"));
    let lines: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let expected = vec![
        json!({"page": "Fans", "of": "Name2"}),
        json!(["item", "Name1", 329, 84, 190, 79, {"value": false}]),
        json!(["item", "Name2", 519, 84, 190, 79, {"value": true}]),
        json!(["text", "539 rpm", 456, 118, 43, 15]),
        json!(["text", "Name", 415, 659, 250, 25, {"value": "Name2"}]),
        json!(["number", "Minimum power", 415, 695, 100, 25, {"value": "30"}]),
        json!(["text", "Inputs/OCTO.Name2.Output scale", 1, 2, 3, 4]),
        json!(["text", "Service/…", 1, 2, 3, 4]),
        json!(["text", "…", 1, 2, 3, 4]),
        json!({"page": "System"}),
        json!(["text", "10000-00002", 1, 2, 3, 4]),
        json!(["text", "Device description", 1, 2, 3, 4, {"value": "Text1"}]),
    ];
    assert_eq!(lines, expected);
    assert!(holds(&package).concat().contains("pages"));
}

#[test]
fn pages_hold_no_name_of_a_data_source_or_another_device() {
    let mut recordings = demo::recordings();
    let long = format!("Inputs/Kim’s {}", "m".repeat(67));
    recordings[0].pages = Some(vec![
        json!({"page": "System"}),
        json!(["text", "Device description", 1, 2, 3, 4, {"value": "Kim’s desk"}]),
    ]);
    recordings[1].pages = Some(vec![
        json!({"page": "Sensors", "of": "Radiator left"}),
        json!(["text", "Inputs/Kim’s mix.Output", 1, 2, 3, 4]),
        json!(["icon", "Inputs/Kim’s mix.Output", 1, 2, 3, 4]),
        json!(["text", format!("{long}… (94 characters)"), 1, 2, 3, 4]),
        json!(["icon", long, 1, 2, 3, 4]),
        json!(["text", "Kim’s desk/Sensors/Sensor 1", 1, 2, 3, 4]),
        json!(["text", "Kim’s desk", 1, 2, 3, 4]),
        json!(["text", "Scale/Multiplier", 1, 2, 3, 4]),
        json!(["icon", "120.0 l/h", 1, 2, 3, 4]),
    ]);
    let package = public(&recordings, &Answers::default(), &options()).unwrap();
    let text = String::from_utf8_lossy(file(&package, "fixtures/octo-1021/pages.jsonl"));
    let labels: Vec<Value> = text
        .lines()
        .skip(1)
        .map(|line| serde_json::from_str::<Value>(line).unwrap()[1].take())
        .collect();
    let expected = [
        "Inputs/…",
        "Inputs/…",
        "Inputs/…",
        "Inputs/…",
        "Text1/…",
        "Text1",
        "Scale/Multiplier",
        "120.0 l/h",
    ];
    assert_eq!(labels, expected);
}

#[test]
fn saving_never_touches_an_existing_folder() {
    let parent = std::env::temp_dir().join(format!("coldplate-copy-test-{}", std::process::id()));
    let package = Package {
        files: vec![("setups/x.json".into(), b"{}".to_vec())],
        ..Package::default()
    };
    let first = save(&package, &parent).unwrap();
    fs::write(first.join("setups/x.json"), "mine").unwrap();
    let second = save(&package, &parent).unwrap();
    assert_ne!(first, second);
    assert_eq!(fs::read(first.join("setups/x.json")).unwrap(), b"mine");
    assert_eq!(fs::read(second.join("setups/x.json")).unwrap(), b"{}");
    fs::remove_dir_all(parent).unwrap();
}

#[test]
fn the_serial_and_names_an_aquaero_4_reports_never_reach_the_copy() {
    let reports = [12345 << 16 | 42, 12345 << 16 | 42].map(aquaero4::made_up);
    let recording = Recording {
        place: 1,
        product: AQUAERO_4,
        product_name: "aquaero 4".into(),
        stream: (0..).zip(reports.map(|r| r.to_vec())).collect(),
        ..Recording::default()
    };
    for unexplained in [false, true] {
        let options = Publish {
            unexplained,
            ..options()
        };
        let package = public(
            std::slice::from_ref(&recording),
            &Answers::default(),
            &options,
        )
        .unwrap();
        assert!(package.changes.iter().any(|line| line.contains("names")));
        for (name, data) in &package.files {
            let text = String::from_utf8_lossy(data);
            for private in [
                "3039002a",
                "526164",
                "Radiator",
                "Water",
                "12345-00042",
                ",82]",
            ] {
                assert!(!text.contains(private), "{name}: {text}");
            }
        }
        let mut files = package.files.iter();
        let (_, status) = files
            .find(|(name, _)| name.ends_with("/status.jsonl"))
            .unwrap();
        assert_eq!(!status.is_empty(), unexplained);
    }
}

#[test]
fn every_private_byte_of_an_aquaero_4_is_zero_with_and_without_a_leading_report_id() {
    let private: Vec<usize> = (0x000..0x082).chain(0x208..0x20C).collect();
    for leading in [0, 1] {
        let mut report = vec![0; leading];
        report.extend([0xAA; aquaero4::STATUS_REPORT_LEN]);
        let recording = Recording {
            place: 1,
            product: AQUAERO_4,
            stream: vec![(0, report.clone())],
            ..Recording::default()
        };
        let blanked = &without_stored_names(&recording).stream[0].1;
        for (at, byte) in blanked.iter().enumerate().skip(leading) {
            let hidden = private.contains(&(at - leading));
            assert_eq!(*byte == 0, hidden, "{at:#x} with {leading} before");
        }
    }
}
