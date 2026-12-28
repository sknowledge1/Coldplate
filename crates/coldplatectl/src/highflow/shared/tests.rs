use super::*;
use coldplate_ipc::highflow::Section;
use coldplate_ipc::{MOST_REQUEST_LINE, read_message};
use coldplate_proto::checksum::seal_report;
use coldplate_proto::highflow::{
    Alarm, NAMES_REPORT_ID, NAMES_REPORT_LEN, NameSlot, Page, SETTINGS_REPORT_ID,
    SETTINGS_REPORT_LEN, Setting,
};
use std::io::Cursor;

type Fake = crate::Service<Cursor<Vec<u8>>, Vec<u8>>;

const SERIAL: &str = "00000-00009";

fn meter() -> (Settings, Names) {
    let mut bytes = vec![0; SETTINGS_REPORT_LEN];
    bytes[0] = SETTINGS_REPORT_ID;
    bytes[2] = 1;
    for i in 0..10 {
        let rate = 0x45 + 2 * i;
        bytes[rate..rate + 2].copy_from_slice(&((i as u16 + 1) * 200).to_be_bytes());
    }
    bytes[0x290..0x296].copy_from_slice(&[0xff, 0xf1, 0, 128, 1, 244]);
    bytes[0x298] = 0xa5;
    seal_report(&mut bytes);
    let mut settings = Settings::from_report(&bytes).unwrap();
    settings
        .set(Setting::Page(Page::new(0).unwrap()), 1)
        .unwrap();
    let mut bytes = vec![0; NAMES_REPORT_LEN];
    bytes[0] = NAMES_REPORT_ID;
    bytes[3..8].copy_from_slice(b"Meter");
    seal_report(&mut bytes);
    (settings, Names::from_report(&bytes).unwrap())
}

fn fake(protocol: u32, answers: &[(&str, u32, Result<Snapshot, String>)]) -> Fake {
    crate::Service {
        reader: Cursor::new(lines(protocol, answers)),
        writer: Vec::new(),
    }
}

fn lines(protocol: u32, answers: &[(&str, u32, Result<Snapshot, String>)]) -> Vec<u8> {
    let mut lines = Vec::new();
    let hello = Event::Hello {
        version: String::new(),
        protocol,
        newer_settings: None,
    };
    write_message(&mut lines, &hello).unwrap();
    for (serial, query, result) in answers {
        write_message(&mut lines, &Event::Done).unwrap();
        let answer = Event::HighFlowSettings {
            serial: (*serial).into(),
            query: *query,
            result: result.clone(),
        };
        write_message(&mut lines, &answer).unwrap();
    }
    lines
}

fn sent(service: Fake) -> Vec<Request> {
    requests(service.writer)
}

fn requests(bytes: Vec<u8>) -> Vec<Request> {
    let mut sent = Cursor::new(bytes);
    std::iter::from_fn(|| read_message::<Request>(&mut sent, MOST_REQUEST_LINE).unwrap()).collect()
}

fn answered(
    firmware: u16,
    settings: &Settings,
    labels: &Names,
    samples: [AlarmSample; 4],
) -> Snapshot {
    Snapshot {
        names: Some(Ok(names::Snapshot::new(labels, None))),
        ..Snapshot::new(firmware, settings, None).with_alarms(samples)
    }
}

fn request(query: u32, edit: Option<Change>) -> Request {
    Request::HighFlowSettings {
        serial: SERIAL.into(),
        query,
        with_names: true,
        edit,
    }
}

#[test]
fn a_backup_page_reaches_the_service_as_the_reviewed_change_and_needs_its_reviews() {
    let (before, labels) = meter();
    let samples = [AlarmSample {
        value: Some(1000),
        reported: false,
        second_flow: None,
        second_flow_missing: false,
    }; 4];
    let read = answered(1017, &before, &labels, samples);
    let review = Reviewed {
        firmware: 1017,
        settings: before.clone(),
        names: labels.clone(),
        alarms: samples,
    };
    let mut saved = before.clone();
    saved.set(Setting::FlowUnit, 2).unwrap();
    let mut saved_names = labels.clone();
    saved_names.set(NameSlot::Flow, "Return").unwrap();
    let target = Target {
        serial: SERIAL.into(),
        firmware: 1017,
        demo: false,
    };
    let file = target
        .open(&target.backup(&saved, &saved_names).unwrap())
        .unwrap();
    let display = file.settings(&before, Section::Display).unwrap().unwrap();
    let renamed = file.names(&labels).unwrap().unwrap();

    for wanted in [
        Wanted::Settings {
            after: display.clone(),
            alarm_review: None,
        },
        Wanted::Names(renamed.clone()),
    ] {
        let change = prepare(&review, &wanted).unwrap();
        let stored = match &wanted {
            Wanted::Settings { after, .. } => answered(1017, after, &labels, samples),
            Wanted::Names(after) => answered(1017, &before, after, samples),
        };
        match &change {
            Change::Settings(edit) => {
                assert_eq!(highflow::apply(&before, &edit.changes), Ok(display.clone()));
            }
            Change::Names(edit) => {
                assert_eq!(names::renamed(&labels, &edit.names), Ok(renamed.clone()));
            }
        }
        let mut service = fake(
            HIGH_FLOW_STANDBY_SINCE,
            &[
                ("00000-00010", REVIEW, Err("another meter".into())),
                (SERIAL, REVIEW, Ok(read.clone())),
                (SERIAL, WRITE, Ok(stored)),
            ],
        );
        assert_eq!(reviewed(&mut service, SERIAL).unwrap(), review);
        written_through(&mut service, SERIAL, change.clone(), &wanted).unwrap();
        assert_eq!(
            sent(service),
            [
                Request::Subscribe,
                request(REVIEW, None),
                request(WRITE, Some(change.clone()))
            ]
        );
        for reply in [
            Err("busy".to_string()),
            Ok(read.clone()),
            Ok(Snapshot {
                names: None,
                ..read.clone()
            }),
        ] {
            let mut failed = fake(HIGH_FLOW_STANDBY_SINCE, &[(SERIAL, WRITE, reply)]);
            assert!(written_through(&mut failed, SERIAL, change.clone(), &wanted).is_err());
        }
    }

    let mut flow_alarm = before.clone();
    flow_alarm.set(Setting::Alarm(Alarm::Flow), 1).unwrap();
    let unreviewed = Wanted::Settings {
        after: flow_alarm.clone(),
        alarm_review: None,
    };
    assert!(prepare(&review, &unreviewed).is_err());
    let checked = Wanted::Settings {
        after: flow_alarm.clone(),
        alarm_review: highflow::alarm_review(&before, &flow_alarm),
    };
    assert!(prepare(&review, &checked).is_ok());

    let first_page = Setting::Page(Page::new(0).unwrap());
    let mut blank = review;
    blank.settings.set(first_page, 0).unwrap();
    let one_way = Wanted::Settings {
        after: before.clone(),
        alarm_review: None,
    };
    assert!(prepare(&blank, &one_way).is_err());

    let stopped = answered(1, &before, &labels, samples);
    let mut updating = fake(HIGH_FLOW_STANDBY_SINCE, &[(SERIAL, REVIEW, Ok(stopped))]);
    assert!(reviewed(&mut updating, SERIAL).is_err());
    assert_eq!(sent(updating), [Request::Subscribe, request(REVIEW, None)]);

    let mut older = fake(HIGH_FLOW_STANDBY_SINCE - 1, &[]);
    let error = reviewed(&mut older, SERIAL).unwrap_err().to_string();
    assert!(error.starts_with("Nothing written."), "{error}");
    assert_eq!(sent(older), [Request::Subscribe]);
}

#[test]
fn a_service_write_needs_the_reviewed_meter_and_the_step_before_sending() {
    let (before, labels) = meter();
    let samples = [AlarmSample {
        value: Some(1000),
        reported: false,
        second_flow: None,
        second_flow_missing: false,
    }; 4];
    let found = Found {
        product_id: 0xf003,
        name: "high flow NEXT".into(),
        serial: SERIAL.into(),
        driver: String::new(),
        node: Some("/dev/hidraw-test".into()),
        hid: "1-1:1.0".into(),
        usb_interface: "1-1:1.0".into(),
    };
    let mut rotated = before.clone();
    rotated.set(Setting::Rotate, 1).unwrap();
    let expected = answered(1017, &rotated, &labels, samples);
    let write = |answer: bool, ready: &mut dyn FnMut(&Found) -> CommandResult| {
        let answers = [(SERIAL, WRITE, Ok(expected.clone()))];
        let mut out = Vec::new();
        let meter = Meter {
            service: crate::Service {
                reader: Cursor::new(lines(
                    HIGH_FLOW_STANDBY_SINCE,
                    &answers[..usize::from(answer)],
                )),
                writer: &mut out,
            },
            found: found.clone(),
            review: Reviewed {
                firmware: 1017,
                settings: before.clone(),
                names: labels.clone(),
                alarms: samples,
            },
        };
        let wanted = Wanted::Settings {
            after: rotated.clone(),
            alarm_review: None,
        };
        let result = meter.write_after(&wanted, ready);
        (result, requests(out).len())
    };

    let (stopped, sent) = write(false, &mut |_| Err("stopped".into()));
    assert_eq!(stopped.unwrap_err().to_string(), "stopped");
    assert_eq!(sent, 0);

    let mut announced = None;
    let (written, sent) = write(true, &mut |at| {
        announced = Some(at.clone());
        Ok(())
    });
    written.unwrap();
    assert_eq!(sent, 1);
    assert_eq!(announced.as_ref(), Some(&found));

    let gone = Found {
        serial: "00000-00099".into(),
        ..found.clone()
    };
    assert!(ready_to_send(&gone).is_err());
}
