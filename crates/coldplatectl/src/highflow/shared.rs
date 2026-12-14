use std::error::Error;
use std::io::{BufRead, Write};
use std::thread;
use std::time::{Duration, Instant};

use coldplate_device::hidraw::{self, Found};
use coldplate_i18n::tr;
use coldplate_ipc::highflow::backup::Target;
use coldplate_ipc::highflow::{
    self, AlarmReview, AlarmSample, Change, Edit, Section, Snapshot, names,
};
use coldplate_ipc::{Event, HIGH_FLOW_STANDBY_SINCE, Request, hex, write_message};
use coldplate_proto::highflow::{Names, Setting, Settings, Status, alarms_firing_at_once};
use coldplate_proto::versions;

use super::{CommandResult, DriverPwm, HighFlow, Keep, UNTESTED, before_write_notice, print};

const REVIEW: u32 = 1;
const WRITE: u32 = 2;
const ANSWER: Duration = Duration::from_secs(30);
const ROUTED: [Section; 4] = [
    Section::Calibration,
    Section::Display,
    Section::Standby,
    Section::Lighting,
];

fn unreadable() -> String {
    // i18n: coldplatectl checking a meter before changing settings or names
    tr("Coldplate cannot read the high flow NEXT settings and names the service sent.")
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Reviewed {
    pub firmware: u16,
    pub settings: Settings,
    pub names: Names,
    pub alarms: [AlarmSample; 4],
    previous: Option<String>,
    previous_names: Option<Names>,
}

pub(super) enum Wanted {
    Settings {
        after: Settings,
        alarm_review: Option<AlarmReview>,
    },
    Names(Names),
}

pub(super) struct Meter {
    service: crate::through::Socket,
    found: Found,
    pub review: Reviewed,
}

impl Meter {
    pub fn reviewed(found: &Found) -> Result<Option<Self>, Box<dyn Error>> {
        if found.serial.is_empty() || found.node.is_none() {
            return Ok(None);
        }
        let Some(mut service) = crate::service()? else {
            return Ok(None);
        };
        let Some(review) = reviewed(&mut service, &found.serial)? else {
            return Ok(None);
        };
        Ok(Some(Self {
            service,
            found: found.clone(),
            review,
        }))
    }

    pub fn target(&self) -> Target {
        Target {
            serial: self.found.serial.clone(),
            firmware: self.review.firmware,
            demo: false,
        }
    }

    pub fn write(mut self, wanted: Wanted) -> CommandResult {
        let (change, expected) = prepare(&self.review, wanted)?;
        let node = self.found.node.as_deref().ok_or_else(unreadable)?;
        if HighFlow::selected(Some(&self.found.serial))? != self.found {
            // i18n: another meter appeared between review and write in coldplatectl
            return Err(tr("The selected high flow NEXT has changed. Read it again.").into());
        }
        print(UNTESTED)?;
        before_write_notice(node, DriverPwm::Apart)?;
        let (kept, of_names) = match &change {
            Change::Settings(_) => (self.review.settings.as_report(), false),
            Change::Names(_) => (self.review.names.as_report(), true),
        };
        let key = crate::serial_key(&self.found.serial);
        crate::keep_copy("highflow", &key, kept, of_names)?;
        self.service
            .reader
            .get_ref()
            .set_read_timeout(Some(ANSWER))?;
        thread::sleep(hidraw::CONTROL_SPACING);
        written_through(&mut self.service, &self.found.serial, change, &expected)
    }

    pub fn write_set(self, firmware: u16, before: &Settings, after: Settings) -> CommandResult {
        unchanged(&self.review, firmware, before)?;
        self.write(Wanted::Settings {
            after,
            alarm_review: None,
        })
    }
}

pub(super) fn can_restore_names(before: &Names, after: &Names) -> bool {
    names::Snapshot::new(after, Some(before))
        .restore(after)
        .is_some()
}

pub(super) fn routable(
    before: &Settings,
    after: &Settings,
    wanted: &[(Setting, i32)],
    save: bool,
    keep: Keep,
) -> bool {
    let named = |setting: Setting, value: i32| {
        wanted
            .iter()
            .rev()
            .find(|&&(asked, _)| asked == setting)
            .is_some_and(|&(_, raw)| raw == value)
    };
    let edit = |from: &Settings, to: &Settings| Edit {
        read: REVIEW,
        changes: highflow::changes(from, to),
        alarm_review: None,
        aquabus_review: None,
        usb_review: None,
    };
    let differences = before.differences(after);
    save && keep == Keep::Copy
        && !differences.is_empty()
        && differences.iter().all(|d| {
            named(d.setting, d.to)
                && highflow::section(d.setting).is_some_and(|page| ROUTED.contains(&page))
        })
        && before.risks(after).is_empty()
        && alarms_firing_at_once(before, after, &Status::default()).is_empty()
        && edit(before, after).approved(before, None).as_ref() == Ok(after)
        && edit(after, before).approved(after, None).as_ref() == Ok(before)
}

fn unchanged(review: &Reviewed, firmware: u16, before: &Settings) -> Result<(), String> {
    if review.firmware != firmware || review.settings != *before {
        return Err("the meter settings changed. Read the meter again".into());
    }
    Ok(())
}

fn decode(text: &str) -> Option<Settings> {
    Settings::from_report(&hex::decode(text)?).ok()
}

fn reviewed(
    service: &mut crate::Service<impl BufRead, impl Write>,
    serial: &str,
) -> Result<Option<Reviewed>, Box<dyn Error>> {
    write_message(&mut service.writer, &Request::Subscribe)?;
    let until = Instant::now() + crate::SERVICE_TIMEOUT;
    loop {
        match service.next(until)? {
            Event::Hello { protocol, .. } if protocol < HIGH_FLOW_STANDBY_SINCE => {
                return Ok(None);
            }
            Event::Hello { .. } => break,
            Event::Failed { message } => return Err(crate::refusal(&message)),
            _ => {}
        }
    }
    let snapshot = answer(service, serial, REVIEW, None)?;
    if !matches!(
        versions::of_firmware(snapshot.firmware),
        versions::Look::Running(_)
    ) {
        // i18n: coldplatectl refuses to write during a firmware update
        return Err(tr(
            "The service could not confirm that the high flow NEXT firmware is running.",
        )
        .into());
    }
    let settings = decode(&snapshot.settings).ok_or_else(unreadable)?;
    let copy = match snapshot.names {
        Some(Ok(copy)) => copy,
        Some(Err(message)) => return Err(crate::refusal(&message)),
        None => return Err(unreadable().into()),
    };
    let names = copy.decode().ok_or_else(unreadable)?;
    let alarms = *snapshot.alarms.ok_or_else(unreadable)?;
    Ok(Some(Reviewed {
        firmware: snapshot.firmware,
        settings,
        previous_names: copy.restore(&names),
        names,
        alarms,
        previous: snapshot.previous,
    }))
}

fn prepare(review: &Reviewed, wanted: Wanted) -> Result<(Change, Snapshot), String> {
    let differs = || {
        // i18n: a backup page cannot be restored and undone exactly
        tr("The service cannot restore this page and undo it exactly. Nothing was written.")
    };
    match wanted {
        Wanted::Settings {
            after,
            alarm_review,
        } => {
            let edit = Edit {
                read: REVIEW,
                changes: highflow::changes(&review.settings, &after),
                alarm_review,
                aquabus_review: None,
                usb_review: None,
            };
            if edit.approved(&review.settings, Some(&review.alarms))? != after {
                return Err(differs());
            }
            let undo = highflow::changes(&after, &review.settings);
            if highflow::apply(&after, &undo).as_ref() != Ok(&review.settings) {
                return Err(differs());
            }
            let mut expected = Snapshot::new(review.firmware, &after, Some(&review.settings));
            expected.names = Some(Ok(names::Snapshot::new(
                &review.names,
                review.previous_names.as_ref(),
            )));
            Ok((Change::Settings(edit), expected))
        }
        Wanted::Names(after) => {
            let edit = names::Edit {
                read: REVIEW,
                names: names::changes(&review.names, &after),
            };
            if names::renamed(&review.names, &edit.names)? != after {
                return Err(differs());
            }
            let expected_names = names::Snapshot::new(&after, Some(&review.names));
            if expected_names.restore(&after).as_ref() != Some(&review.names) {
                return Err(differs());
            }
            let expected = Snapshot {
                firmware: review.firmware,
                settings: hex::encode(review.settings.as_report()),
                previous: review.previous.clone(),
                alarms: None,
                names: Some(Ok(expected_names)),
            };
            Ok((Change::Names(edit), expected))
        }
    }
}

fn answer(
    service: &mut crate::Service<impl BufRead, impl Write>,
    serial: &str,
    query: u32,
    edit: Option<Change>,
) -> Result<Snapshot, Box<dyn Error>> {
    let writing_names = matches!(edit, Some(Change::Names(_)));
    let request = Request::HighFlowSettings {
        serial: serial.to_owned(),
        query,
        with_names: true,
        edit,
    };
    write_message(&mut service.writer, &request)?;
    let until = Instant::now() + ANSWER;
    loop {
        let event = match service.next(until) {
            Err(error) if query == WRITE => {
                // i18n: the connection failed after coldplatectl asked the service to write a page
                let warning = tr("The service may already have written the page.");
                return Err(recovery(&format!("{error}\n{warning}"), writing_names));
            }
            result => result?,
        };
        match event {
            Event::HighFlowSettings {
                serial: id,
                query: answered,
                result,
            } if id == serial && answered == query => {
                return result.map_err(|message| crate::refusal(&message));
            }
            Event::Failed { message } => return Err(crate::refusal(&message)),
            _ => {}
        }
    }
}

fn recovery(problem: &str, writing_names: bool) -> Box<dyn Error> {
    let check = if writing_names {
        // i18n: the service may have changed names on a high flow NEXT even though confirmation failed
        tr(
            "Read the high flow NEXT again before retrying. To undo the change, check Restore Previous on the Names page in the window.",
        )
    } else {
        // i18n: the service may have applied a high flow NEXT restore even though confirmation failed
        tr(
            "Read the high flow NEXT again before retrying. To undo the change, check Restore Previous on that page in the window.",
        )
    };
    format!("{problem}\n{check}").into()
}

fn written_through(
    service: &mut crate::Service<impl BufRead, impl Write>,
    serial: &str,
    change: Change,
    expected: &Snapshot,
) -> CommandResult {
    let writing_names = matches!(change, Change::Names(_));
    let written = answer(service, serial, WRITE, Some(change))?;
    if written.firmware != expected.firmware
        || written.settings != expected.settings
        || written.previous != expected.previous
        || written.names != expected.names
    {
        // i18n: the service saved a different result from the one the command reviewed
        let message = tr("The service reported a save, but its reply differs from the review.");
        return Err(recovery(&message, writing_names));
    }
    crate::written_by_service()
}

#[cfg(test)]
mod tests {
    use super::*;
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
        crate::Service {
            reader: Cursor::new(lines),
            writer: Vec::new(),
        }
    }

    fn sent(service: Fake) -> Vec<Request> {
        let mut sent = Cursor::new(service.writer);
        std::iter::from_fn(|| read_message::<Request>(&mut sent, MOST_REQUEST_LINE).unwrap())
            .collect()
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
    fn only_name_writes_that_can_restore_every_byte_go_through_the_service() {
        let (_, before) = meter();
        let mut bytes = before.as_report().to_vec();
        bytes[3 + 18 * 24 + 22] = 0xfe;
        seal_report(&mut bytes);
        let before = Names::from_report(&bytes).unwrap();
        let mut after = before.clone();
        after.set(NameSlot::Internal, "Water").unwrap();
        assert!(can_restore_names(&before, &after));
        after.set(NameSlot::Flow, "Return").unwrap();
        assert!(!can_restore_names(&before, &after));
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
            previous: None,
            previous_names: None,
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
            let (change, expected) = prepare(&review, wanted).unwrap();
            match &change {
                Change::Settings(edit) => {
                    assert_eq!(highflow::apply(&before, &edit.changes), Ok(display.clone()));
                    assert_eq!(
                        expected.previous.as_deref().and_then(decode),
                        Some(before.clone())
                    );
                }
                Change::Names(edit) => {
                    assert_eq!(names::renamed(&labels, &edit.names), Ok(renamed.clone()));
                    assert_eq!(
                        expected.names,
                        Some(Ok(names::Snapshot::new(&renamed, Some(&labels))))
                    );
                }
            }
            let mut service = fake(
                HIGH_FLOW_STANDBY_SINCE,
                &[
                    ("00000-00010", REVIEW, Err("another meter".into())),
                    (SERIAL, REVIEW, Ok(read.clone())),
                    (SERIAL, WRITE, Ok(expected.clone().with_alarms(samples))),
                ],
            );
            assert_eq!(
                reviewed(&mut service, SERIAL).unwrap(),
                Some(review.clone())
            );
            written_through(&mut service, SERIAL, change.clone(), &expected).unwrap();
            assert_eq!(
                sent(service),
                [
                    Request::Subscribe,
                    request(REVIEW, None),
                    request(WRITE, Some(change.clone()))
                ]
            );
            let mut replies = vec![
                Err("busy".to_string()),
                Ok(read.clone()),
                Ok(Snapshot {
                    names: None,
                    ..expected.clone()
                }),
                Ok(Snapshot {
                    firmware: 1018,
                    ..expected.clone()
                }),
            ];
            if matches!(change, Change::Settings(_)) {
                replies.push(Ok(Snapshot {
                    previous: None,
                    ..expected.clone()
                }));
            }
            for reply in replies {
                let mut failed = fake(HIGH_FLOW_STANDBY_SINCE, &[(SERIAL, WRITE, reply)]);
                assert!(written_through(&mut failed, SERIAL, change.clone(), &expected).is_err());
            }
        }

        let mut flow_alarm = before.clone();
        flow_alarm.set(Setting::Alarm(Alarm::Flow), 1).unwrap();
        let unreviewed = Wanted::Settings {
            after: flow_alarm.clone(),
            alarm_review: None,
        };
        assert!(prepare(&review, unreviewed).is_err());
        let checked = Wanted::Settings {
            after: flow_alarm.clone(),
            alarm_review: highflow::alarm_review(&before, &flow_alarm),
        };
        assert!(prepare(&review, checked).is_ok());

        let stopped = answered(1, &before, &labels, samples);
        let mut updating = fake(HIGH_FLOW_STANDBY_SINCE, &[(SERIAL, REVIEW, Ok(stopped))]);
        assert!(reviewed(&mut updating, SERIAL).is_err());
        assert_eq!(sent(updating), [Request::Subscribe, request(REVIEW, None)]);

        let mut older = fake(HIGH_FLOW_STANDBY_SINCE - 1, &[]);
        assert_eq!(reviewed(&mut older, SERIAL).unwrap(), None);
        assert_eq!(sent(older), [Request::Subscribe]);
    }

    #[test]
    fn a_set_reaches_the_service_only_when_it_needs_no_review_and_undoes_exactly() {
        use coldplate_ipc::SettingChange;

        let (before, labels) = meter();
        let changed = |from: &Settings, wanted: &[(Setting, i32)]| {
            let mut after = from.clone();
            for &(setting, raw) in wanted {
                after.set(setting, raw).unwrap();
            }
            after
        };
        let routes = |from: &Settings, wanted: &[(Setting, i32)]| {
            routable(from, &changed(from, wanted), wanted, true, Keep::Copy)
        };
        let on = |alarm: Alarm| {
            let mut settings = before.clone();
            settings.set(Setting::Alarm(alarm), 1).unwrap();
            settings
        };
        let first_page = Setting::Page(Page::new(0).unwrap());
        let mut blank = before.clone();
        blank.set(first_page, 0).unwrap();

        for wanted in [
            &[(Setting::Rotate, 1)][..],
            &[(Setting::FlowUnit, 2), (Setting::TemperatureUnit, 1)][..],
            &[(Setting::LedBrightness, 128)][..],
            &[(Setting::InternalOffset, 50)][..],
            &[(Setting::Connector, 1)][..],
            &[(Setting::StandbyLedsOff, 1)][..],
            &[(Setting::Rotate, 0), (Setting::Rotate, 1)][..],
            &[(Setting::Rotate, 1), (Setting::Alarm(Alarm::Flow), 0)][..],
        ] {
            assert!(routes(&before, wanted), "{wanted:?}");
        }
        for (from, wanted) in [
            (&before, &[(Setting::AlarmBuzzer, 1)][..]),
            (&before, &[(Setting::Alarm(Alarm::Flow), 1)][..]),
            (&before, &[(Setting::StandbyOnUsbSuspend, 1)][..]),
            (&before, &[(Setting::AquabusAddress, 59)][..]),
            (
                &before,
                &[(Setting::UsbOverLimit, 1), (Setting::UsbCurrent, 600)][..],
            ),
            (
                &before,
                &[(Setting::Rotate, 1), (Setting::InternalOffset, 50)][..],
            ),
            (&before, &[(Setting::PageChange, 10)][..]),
            (&before, &[(Setting::Rotate, 1), (Setting::Rotate, 0)][..]),
            (&on(Alarm::Internal), &[(Setting::InternalOffset, 50)][..]),
            (&on(Alarm::External), &[(Setting::ExternalOffset, 50)][..]),
            (
                &on(Alarm::WaterQuality),
                &[(Setting::WaterQualityFullAt, 100)][..],
            ),
            (&on(Alarm::Flow), &[(Setting::Connector, 1)][..]),
            (&blank, &[(Setting::Rotate, 1)][..]),
            (&blank, &[(first_page, 1)][..]),
        ] {
            assert!(!routes(from, wanted), "{wanted:?}");
        }
        let rotate = [(Setting::Rotate, 1)];
        let rotated = changed(&before, &rotate);
        assert!(!routable(&before, &rotated, &rotate, false, Keep::Copy));
        assert!(!routable(&before, &rotated, &rotate, true, Keep::Nothing));

        let samples = [AlarmSample {
            value: Some(1000),
            reported: false,
            second_flow: None,
            second_flow_missing: false,
        }; 4];
        let review = Reviewed {
            firmware: 1017,
            settings: before.clone(),
            names: labels.clone(),
            alarms: samples,
            previous: None,
            previous_names: None,
        };
        assert!(unchanged(&review, 1017, &before).is_ok());
        assert!(unchanged(&review, 1018, &before).is_err());
        assert!(unchanged(&review, 1017, &rotated).is_err());

        let wanted = Wanted::Settings {
            after: rotated,
            alarm_review: None,
        };
        let (change, expected) = prepare(&review, wanted).unwrap();
        assert_eq!(
            change,
            Change::Settings(Edit {
                read: REVIEW,
                changes: vec![SettingChange {
                    name: "display.rotate".into(),
                    value: 1,
                }],
                alarm_review: None,
                aquabus_review: None,
                usb_review: None,
            })
        );
        assert_eq!(
            expected.previous.as_deref().and_then(decode),
            Some(before.clone())
        );
        let mut service = fake(
            HIGH_FLOW_STANDBY_SINCE,
            &[
                (
                    SERIAL,
                    REVIEW,
                    Ok(answered(1017, &before, &labels, samples)),
                ),
                (SERIAL, WRITE, Ok(expected.clone().with_alarms(samples))),
            ],
        );
        let seen = reviewed(&mut service, SERIAL).unwrap().unwrap();
        assert!(unchanged(&seen, 1017, &before).is_ok());
        written_through(&mut service, SERIAL, change.clone(), &expected).unwrap();
        assert_eq!(
            sent(service),
            [
                Request::Subscribe,
                request(REVIEW, None),
                request(WRITE, Some(change))
            ]
        );
    }

    #[test]
    fn an_effect_copy_reaches_the_service_as_its_listed_changes_with_exact_undo() {
        use super::super::copy_changes;
        use coldplate_proto::highflow::LedController;
        use coldplate_proto::octo::Effect;

        let (mut before, labels) = meter();
        let led = |n| LedController::from_number(n).unwrap();
        for (n, effect, strip) in [(2, Effect::Breathing, 0), (7, Effect::SingleColour, 1)] {
            for (field, value) in effect.defaults(strip, 0, 10).fields() {
                before.set(Setting::Led(led(n), field), value).unwrap();
            }
        }
        assert!(copy_changes(&before, led(2), led(2)).is_none());
        assert!(copy_changes(&before, led(2), led(3)).is_none());
        let (after, wanted) = copy_changes(&before, led(2), led(7)).unwrap();
        assert!(before.unexplained_differences(&after).is_empty());
        assert!(routable(&before, &after, &wanted, true, Keep::Copy));

        let review = Reviewed {
            firmware: 1017,
            settings: before.clone(),
            names: labels,
            alarms: [AlarmSample {
                value: Some(1000),
                reported: false,
                second_flow: None,
                second_flow_missing: false,
            }; 4],
            previous: None,
            previous_names: None,
        };
        let copy = Wanted::Settings {
            after: after.clone(),
            alarm_review: None,
        };
        let (change, expected) = prepare(&review, copy).unwrap();
        assert_eq!(
            change,
            Change::Settings(Edit {
                read: REVIEW,
                changes: highflow::changes(&before, &after),
                alarm_review: None,
                aquabus_review: None,
                usb_review: None,
            })
        );
        assert_eq!(expected.settings, hex::encode(after.as_report()));
        assert_eq!(expected.previous.as_deref().and_then(decode), Some(before));
    }
}
