use std::error::Error;
use std::io::{BufRead, Write};
use std::thread;
use std::time::{Duration, Instant};

use coldplate_device::hidraw::{self, Found};
use coldplate_device::highflow::reset_unconfirmed;
use coldplate_i18n::{tr, trf};
use coldplate_ipc::highflow::backup::Target;
use coldplate_ipc::highflow::{
    self, AlarmReview, AlarmSample, Change, Edit, ResetVolume, Section, Snapshot, Volume, names,
};
use coldplate_ipc::{
    Event, HIGH_FLOW_AQUABUS_SINCE, HIGH_FLOW_STANDBY_SINCE, HIGH_FLOW_USB_CURRENT_SINCE,
    HIGH_FLOW_VOLUME_SINCE, Request, hex, write_message,
};
use coldplate_proto::highflow::{Difference, Names, Setting, Settings};
use coldplate_proto::versions;

use super::{CommandResult, DriverPwm, HighFlow, UNTESTED, before_write_notice, print};

const REVIEW: u32 = 1;
const WRITE: u32 = 2;
const ANSWER: Duration = Duration::from_secs(30);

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

type Socket = std::io::BufReader<std::os::unix::net::UnixStream>;

pub(super) struct Meter<R = Socket, W = std::os::unix::net::UnixStream> {
    service: crate::Service<R, W>,
    found: Found,
    pub review: Reviewed,
}

fn not_reached(error: &dyn std::fmt::Display) -> String {
    // i18n: coldplatectl highflow could not reach a compatible service; {0} is the reason, such as "the Coldplate service is not running. Start it with the window."
    trf("{0} Nothing written.", &[&error])
}

fn older(since: u32) -> String {
    // i18n: error printed by coldplatectl when the running service is too old for a high flow NEXT change; {0} is a protocol number
    trf(
        "Update and restart the Coldplate service. This high flow NEXT change needs service protocol {0} or later. Nothing written.",
        &[&since],
    )
}

impl Meter {
    pub fn reviewed(found: &Found) -> Result<Option<Self>, Box<dyn Error>> {
        if found.serial.is_empty() || found.node.is_none() {
            return Ok(None);
        }
        let Some(mut service) = crate::service()? else {
            return Ok(None);
        };
        service.reader.get_ref().set_read_timeout(Some(ANSWER))?;
        let Some(review) = reviewed(&mut service, &found.serial, HIGH_FLOW_STANDBY_SINCE)? else {
            return Ok(None);
        };
        Ok(Some(Self {
            service,
            found: found.clone(),
            review,
        }))
    }

    pub fn needed(found: &Found, since: u32) -> Result<Self, Box<dyn Error>> {
        let service = crate::through::needed().and_then(|service| {
            service.reader.get_ref().set_read_timeout(Some(ANSWER))?;
            Ok(service)
        });
        Self::over(service, found, since)
    }
}

impl<R: BufRead, W: Write> Meter<R, W> {
    fn over(
        service: Result<crate::Service<R, W>, Box<dyn Error>>,
        found: &Found,
        since: u32,
    ) -> Result<Self, Box<dyn Error>> {
        if found.node.is_none() {
            return Err(unreadable().into());
        }
        let mut service = service.map_err(|error| not_reached(&error))?;
        let review = reviewed(&mut service, &found.serial, since)?.ok_or_else(|| older(since))?;
        Ok(Self {
            service,
            found: found.clone(),
            review,
        })
    }

    pub fn target(&self) -> Target {
        Target {
            serial: self.found.serial.clone(),
            firmware: self.review.firmware,
            demo: false,
        }
    }

    pub fn write(self, wanted: Wanted) -> CommandResult {
        self.send(wanted, true)
    }

    fn send(self, wanted: Wanted, exact: bool) -> CommandResult {
        self.send_after(wanted, exact, ready_to_send)
    }

    fn send_after(
        mut self,
        wanted: Wanted,
        exact: bool,
        ready: impl FnOnce(&Found, &[u8], bool) -> CommandResult,
    ) -> CommandResult {
        let (change, expected) = prepare(&self.review, wanted, exact)?;
        let (kept, of_names) = match &change {
            Change::Settings(_) => (self.review.settings.as_report(), false),
            Change::Names(_) => (self.review.names.as_report(), true),
        };
        ready(&self.found, kept, of_names)?;
        thread::sleep(hidraw::CONTROL_SPACING);
        written_through(&mut self.service, &self.found.serial, change, &expected)
    }

    pub fn write_set(
        self,
        firmware: u16,
        before: &Settings,
        after: Settings,
        alarm_review: Option<AlarmReview>,
    ) -> CommandResult {
        unchanged(&self.review, firmware, before)?;
        self.send(
            Wanted::Settings {
                after,
                alarm_review,
            },
            false,
        )
    }

    pub fn write_names(self, firmware: u16, before: &Names, after: Names) -> CommandResult {
        if self.review.firmware != firmware || self.review.names != *before {
            return Err("the meter names changed. Read the meter again".into());
        }
        self.send(Wanted::Names(after), false)
    }
}

fn ready_to_send(found: &Found, kept: &[u8], of_names: bool) -> CommandResult {
    if HighFlow::selected(Some(&found.serial))? != *found {
        // i18n: another meter appeared between review and write in coldplatectl
        return Err(tr("The selected high flow NEXT has changed. Read it again.").into());
    }
    let node = found.node.as_deref().ok_or_else(unreadable)?;
    print(UNTESTED)?;
    before_write_notice(node, DriverPwm::Apart)?;
    crate::keep_copy(
        "highflow",
        &crate::serial_key(&found.serial),
        kept,
        of_names,
    )
}

fn unchanged(review: &Reviewed, firmware: u16, before: &Settings) -> Result<(), String> {
    if review.firmware != firmware || review.settings != *before {
        return Err("the meter settings changed. Read the meter again".into());
    }
    Ok(())
}

pub(super) fn refused_settings(before: &Settings, after: &Settings) -> Option<String> {
    highflow::apply(before, &highflow::changes(before, after)).err()
}

pub(super) fn refused_names(before: &Names, after: &Names) -> Option<String> {
    names::renamed(before, &names::changes(before, after)).err()
}

pub(super) fn pages(differences: &[Difference]) -> Vec<Vec<Setting>> {
    let mut pages: Vec<(Option<Section>, Vec<Setting>)> = Vec::new();
    for difference in differences {
        let page = highflow::section(difference.setting);
        match pages.iter_mut().find(|(seen, _)| *seen == page) {
            Some((_, settings)) => settings.push(difference.setting),
            None => pages.push((page, vec![difference.setting])),
        }
    }
    pages.into_iter().map(|(_, settings)| settings).collect()
}

pub(super) fn since(setting: Setting) -> u32 {
    match highflow::section(setting) {
        Some(Section::UsbCurrent) => HIGH_FLOW_USB_CURRENT_SINCE,
        Some(Section::Aquabus) => HIGH_FLOW_AQUABUS_SINCE,
        _ => HIGH_FLOW_STANDBY_SINCE,
    }
}

fn hello(
    service: &mut crate::Service<impl BufRead, impl Write>,
    since: u32,
) -> Result<bool, Box<dyn Error>> {
    write_message(&mut service.writer, &Request::Subscribe)?;
    let until = Instant::now() + crate::SERVICE_TIMEOUT;
    loop {
        match service.next(until)? {
            Event::Hello { protocol, .. } => return Ok(protocol >= since),
            Event::Failed { message } => return Err(crate::refusal(&message)),
            _ => {}
        }
    }
}

pub(super) struct Counter<R, W> {
    service: crate::Service<R, W>,
    serial: String,
}

impl Counter<std::io::BufReader<std::os::unix::net::UnixStream>, std::os::unix::net::UnixStream> {
    pub fn needed(found: &Found) -> Result<Self, Box<dyn Error>> {
        let service = crate::through::needed()?;
        service.reader.get_ref().set_read_timeout(Some(ANSWER))?;
        Self::over(service, &found.serial)
    }
}

impl<R: BufRead, W: Write> Counter<R, W> {
    fn over(mut service: crate::Service<R, W>, serial: &str) -> Result<Self, Box<dyn Error>> {
        if !hello(&mut service, HIGH_FLOW_VOLUME_SINCE)? {
            return Err(older(HIGH_FLOW_VOLUME_SINCE).into());
        }
        Ok(Self {
            service,
            serial: serial.to_owned(),
        })
    }

    pub fn read(&mut self) -> Result<Volume, Box<dyn Error>> {
        self.ask(REVIEW, None)
    }

    pub fn reset(&mut self, before: Volume) -> Result<Volume, Box<dyn Error>> {
        self.ask(
            WRITE,
            Some(ResetVolume {
                read: REVIEW,
                before,
            }),
        )
    }

    fn ask(&mut self, query: u32, reset: Option<ResetVolume>) -> Result<Volume, Box<dyn Error>> {
        let request = Request::HighFlowVolume {
            serial: self.serial.clone(),
            query,
            reset,
        };
        write_message(&mut self.service.writer, &request)?;
        let until = Instant::now() + ANSWER;
        loop {
            let event = match self.service.next(until) {
                Err(error) if query == WRITE => {
                    return Err(format!("{error}\n{}", reset_unconfirmed()).into());
                }
                result => result?,
            };
            match event {
                Event::HighFlowVolume {
                    serial,
                    query: answered,
                    result,
                } if serial == self.serial && answered == query => {
                    return result.map_err(|message| crate::refusal(&message));
                }
                Event::Failed { message } => return Err(crate::refusal(&message)),
                _ => {}
            }
        }
    }
}

fn decode(text: &str) -> Option<Settings> {
    Settings::from_report(&hex::decode(text)?).ok()
}

fn reviewed(
    service: &mut crate::Service<impl BufRead, impl Write>,
    serial: &str,
    since: u32,
) -> Result<Option<Reviewed>, Box<dyn Error>> {
    if !hello(service, since)? {
        return Ok(None);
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

fn prepare(review: &Reviewed, wanted: Wanted, exact: bool) -> Result<(Change, Snapshot), String> {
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
                aquabus_review: highflow::aquabus_review(&review.settings, &after),
                usb_review: highflow::usb_review(&review.settings, &after),
            };
            if edit.approved(&review.settings, Some(&review.alarms))? != after {
                return Err(differs());
            }
            let undo = highflow::changes(&after, &review.settings);
            let undoes = highflow::apply(&after, &undo).as_ref() == Ok(&review.settings);
            if exact && !undoes {
                return Err(differs());
            }
            let previous = undoes.then_some(&review.settings);
            let mut expected = Snapshot::new(review.firmware, &after, previous);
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
            let undoes = names::Snapshot::new(&after, Some(&review.names))
                .restore(&after)
                .as_ref()
                == Some(&review.names);
            if exact && !undoes {
                return Err(differs());
            }
            let expected_names = names::Snapshot::new(&after, undoes.then_some(&review.names));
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
    fn names_the_service_cannot_rebuild_exactly_are_refused() {
        let (_, before) = meter();
        let mut bytes = before.as_report().to_vec();
        bytes[3 + 18 * 24 + 22] = 0xfe;
        seal_report(&mut bytes);
        let before = Names::from_report(&bytes).unwrap();
        let mut after = before.clone();
        after.set(NameSlot::Internal, "Water").unwrap();
        assert_eq!(refused_names(&before, &after), None);
        after.set(NameSlot::Flow, "Return").unwrap();
        assert!(refused_names(&before, &after).is_some());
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
            let (change, expected) = prepare(&review, wanted, true).unwrap();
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
                reviewed(&mut service, SERIAL, HIGH_FLOW_STANDBY_SINCE).unwrap(),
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
        assert!(prepare(&review, unreviewed, true).is_err());
        let checked = Wanted::Settings {
            after: flow_alarm.clone(),
            alarm_review: highflow::alarm_review(&before, &flow_alarm),
        };
        assert!(prepare(&review, checked, true).is_ok());

        let stopped = answered(1, &before, &labels, samples);
        let mut updating = fake(HIGH_FLOW_STANDBY_SINCE, &[(SERIAL, REVIEW, Ok(stopped))]);
        assert!(reviewed(&mut updating, SERIAL, HIGH_FLOW_STANDBY_SINCE).is_err());
        assert_eq!(sent(updating), [Request::Subscribe, request(REVIEW, None)]);

        let mut older = fake(HIGH_FLOW_STANDBY_SINCE - 1, &[]);
        assert_eq!(
            reviewed(&mut older, SERIAL, HIGH_FLOW_STANDBY_SINCE).unwrap(),
            None
        );
        assert_eq!(sent(older), [Request::Subscribe]);
    }

    #[test]
    fn a_set_reaches_the_service_with_the_reviews_its_page_needs() {
        let (mut before, labels) = meter();
        before.set(Setting::AquabusAddress, 58).unwrap();
        before.set(Setting::UsbCurrent, 500).unwrap();
        let changed = |from: &Settings, wanted: &[(Setting, i32)]| {
            let mut after = from.clone();
            for &(setting, raw) in wanted {
                after.set(setting, raw).unwrap();
            }
            after
        };
        let first_page = Setting::Page(Page::new(0).unwrap());
        let mut blank = before.clone();
        blank.set(first_page, 0).unwrap();

        for wanted in [
            &[(Setting::Rotate, 1)][..],
            &[(Setting::FlowUnit, 2), (Setting::TemperatureUnit, 1)][..],
            &[(Setting::LedBrightness, 128)][..],
            &[(Setting::InternalOffset, 50)][..],
            &[(Setting::StandbyOnUsbSuspend, 1)][..],
            &[(Setting::AlarmBuzzer, 1)][..],
            &[(Setting::Alarm(Alarm::Flow), 1)][..],
            &[(Setting::AquabusAddress, 59)][..],
            &[(Setting::UsbOverLimit, 1), (Setting::UsbCurrent, 600)][..],
            &[(Setting::UsbCurrent, 500)][..],
        ] {
            let after = changed(&before, wanted);
            if after != before {
                assert_eq!(refused_settings(&before, &after), None, "{wanted:?}");
                assert_eq!(pages(&before.differences(&after)).len(), 1, "{wanted:?}");
            }
        }
        let mixed = changed(
            &before,
            &[(Setting::Rotate, 1), (Setting::InternalOffset, 50)],
        );
        assert_eq!(pages(&before.differences(&mixed)).len(), 2);
        assert!(refused_settings(&blank, &changed(&blank, &[(Setting::Rotate, 1)])).is_some());
        assert_eq!(since(Setting::UsbCurrent), HIGH_FLOW_USB_CURRENT_SINCE);
        assert_eq!(since(Setting::AquabusAddress), HIGH_FLOW_AQUABUS_SINCE);
        assert_eq!(since(Setting::Rotate), HIGH_FLOW_STANDBY_SINCE);

        let samples = [AlarmSample {
            value: Some(1000),
            reported: false,
            second_flow: None,
            second_flow_missing: false,
        }; 4];
        let review = |settings: &Settings| Reviewed {
            firmware: 1017,
            settings: settings.clone(),
            names: labels.clone(),
            alarms: samples,
            previous: None,
            previous_names: None,
        };
        let edit_of = |change: Change| match change {
            Change::Settings(edit) => edit,
            Change::Names(_) => panic!("a settings change"),
        };
        let wanted = |after: &Settings, alarm_review| Wanted::Settings {
            after: after.clone(),
            alarm_review,
        };

        let address = changed(&before, &[(Setting::AquabusAddress, 59)]);
        let (change, _) = prepare(&review(&before), wanted(&address, None), false).unwrap();
        let edit = edit_of(change);
        assert_eq!(
            edit.aquabus_review,
            highflow::aquabus_review(&before, &address)
        );
        assert!(edit.aquabus_review.is_some());
        let usb = changed(
            &before,
            &[(Setting::UsbOverLimit, 1), (Setting::UsbCurrent, 600)],
        );
        let (change, _) = prepare(&review(&before), wanted(&usb, None), false).unwrap();
        let edit = edit_of(change);
        assert_eq!(edit.usb_review, highflow::usb_review(&before, &usb));
        assert!(edit.usb_review.is_some());

        let alarm = changed(
            &before,
            &[
                (Setting::Alarm(Alarm::Flow), 1),
                (Setting::AlarmLimit(Alarm::Flow), 600),
            ],
        );
        let alarm_review = highflow::alarm_review(&before, &alarm);
        assert!(alarm_review.is_some());
        assert!(prepare(&review(&before), wanted(&alarm, None), false).is_err());
        let low = [AlarmSample {
            value: Some(0),
            ..samples[0]
        }; 4];
        let mut flowing = review(&before);
        flowing.alarms = low;
        assert!(prepare(&flowing, wanted(&alarm, alarm_review), false).is_err());
        let (change, expected) =
            prepare(&review(&before), wanted(&alarm, alarm_review), false).unwrap();
        assert_eq!(edit_of(change.clone()).alarm_review, alarm_review);
        assert_eq!(
            expected.previous.as_deref().and_then(decode),
            Some(before.clone())
        );

        let filled = changed(&blank, &[(first_page, 1)]);
        assert_eq!(refused_settings(&blank, &filled), None);
        assert!(prepare(&review(&blank), wanted(&filled, None), true).is_err());
        let (_, kept) = prepare(&review(&blank), wanted(&filled, None), false).unwrap();
        assert_eq!(kept.previous, None);

        let rotated = changed(&before, &[(Setting::Rotate, 1)]);
        assert!(unchanged(&review(&before), 1017, &before).is_ok());
        assert!(unchanged(&review(&before), 1018, &before).is_err());
        assert!(unchanged(&review(&before), 1017, &rotated).is_err());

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
        let seen = reviewed(&mut service, SERIAL, HIGH_FLOW_STANDBY_SINCE)
            .unwrap()
            .unwrap();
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
        let mut older = fake(HIGH_FLOW_USB_CURRENT_SINCE - 1, &[]);
        assert_eq!(
            reviewed(&mut older, SERIAL, HIGH_FLOW_USB_CURRENT_SINCE).unwrap(),
            None
        );
        assert_eq!(sent(older), [Request::Subscribe]);
    }

    #[test]
    fn a_volume_reset_reaches_the_service_only_for_the_count_it_showed() {
        let before = Volume {
            firmware: 1017,
            litres: 72,
            impulses: 48000,
            seconds: 1200,
        };
        let after = Volume {
            litres: 0,
            impulses: 3,
            seconds: 1,
            ..before
        };
        let counter = |protocol, answers: &[(u32, Result<Volume, String>)]| {
            let mut lines = Vec::new();
            let hello = Event::Hello {
                version: String::new(),
                protocol,
                newer_settings: None,
            };
            write_message(&mut lines, &hello).unwrap();
            for (query, result) in answers {
                let answer = Event::HighFlowVolume {
                    serial: SERIAL.into(),
                    query: *query,
                    result: result.clone(),
                };
                write_message(&mut lines, &answer).unwrap();
            }
            Counter::over(
                crate::Service {
                    reader: Cursor::new(lines),
                    writer: Vec::new(),
                },
                SERIAL,
            )
        };
        let volume = |query, reset| Request::HighFlowVolume {
            serial: SERIAL.into(),
            query,
            reset,
        };

        let mut reset = counter(
            HIGH_FLOW_VOLUME_SINCE,
            &[(REVIEW, Ok(before)), (WRITE, Ok(after))],
        )
        .unwrap();
        assert_eq!(reset.read().unwrap(), before);
        assert_eq!(reset.reset(before).unwrap(), after);
        assert_eq!(
            sent(reset.service),
            [
                Request::Subscribe,
                volume(REVIEW, None),
                volume(
                    WRITE,
                    Some(ResetVolume {
                        read: REVIEW,
                        before
                    })
                ),
            ]
        );

        assert!(counter(HIGH_FLOW_VOLUME_SINCE - 1, &[]).is_err());
        let mut refused = counter(
            HIGH_FLOW_VOLUME_SINCE,
            &[(REVIEW, Ok(before)), (WRITE, Err("changed".into()))],
        )
        .unwrap();
        refused.read().unwrap();
        assert!(refused.reset(before).is_err());
        let mut lost = counter(HIGH_FLOW_VOLUME_SINCE, &[(REVIEW, Ok(before))]).unwrap();
        lost.read().unwrap();
        let error = lost.reset(before).unwrap_err().to_string();
        assert!(error.contains(&reset_unconfirmed()), "{error}");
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
        let after = copy_changes(&before, led(2), led(7)).unwrap();
        assert!(before.unexplained_differences(&after).is_empty());
        assert_eq!(refused_settings(&before, &after), None);
        assert_eq!(pages(&before.differences(&after)).len(), 1);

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
        let (change, expected) = prepare(&review, copy, true).unwrap();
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

    #[test]
    fn a_set_reaches_the_service_only_with_its_confirmations_or_is_refused() {
        use super::super::{Refusal, Route, one_page, refused, route};
        use coldplate_proto::highflow::Status;

        let (before, _) = meter();
        let changed = |from: &Settings, wanted: &[(Setting, i32)]| {
            let mut after = from.clone();
            for &(setting, raw) in wanted {
                after.set(setting, raw).unwrap();
            }
            after
        };
        let flowing = Status {
            flow_decilitres_per_hour: Some(1000),
            second_flow_decilitres_per_hour: Some(1000),
            ..Status::default()
        };
        let still = Status {
            flow_decilitres_per_hour: Some(0),
            second_flow_decilitres_per_hour: Some(0),
            ..Status::default()
        };

        let rotated = changed(&before, &[(Setting::Rotate, 1)]);
        for force in [false, true] {
            assert_eq!(
                route(&before, &rotated, &flowing, force),
                Ok(Route {
                    since: HIGH_FLOW_STANDBY_SINCE,
                    alarm_review: None,
                    confirmed: false,
                })
            );
        }

        let mixed = changed(
            &before,
            &[(Setting::Rotate, 1), (Setting::InternalOffset, 50)],
        );
        assert_eq!(
            route(&before, &mixed, &flowing, true),
            Err(Refusal::Refused(one_page(&pages(
                &before.differences(&mixed)
            ))))
        );

        let first_page = Setting::Page(Page::new(0).unwrap());
        let mut blank = before.clone();
        blank.set(first_page, 0).unwrap();
        let blank_rotated = changed(&blank, &[(Setting::Rotate, 1)]);
        let reason = refused_settings(&blank, &blank_rotated).unwrap();
        assert_eq!(
            route(&blank, &blank_rotated, &flowing, true),
            Err(Refusal::Refused(refused(&reason)))
        );

        let alarm = changed(
            &before,
            &[
                (Setting::Alarm(Alarm::Flow), 1),
                (Setting::AlarmLimit(Alarm::Flow), 600),
            ],
        );
        assert_eq!(
            route(&before, &alarm, &flowing, false),
            Err(Refusal::Unconfirmed)
        );
        assert_eq!(
            route(&before, &alarm, &flowing, true),
            Ok(Route {
                since: HIGH_FLOW_STANDBY_SINCE,
                alarm_review: highflow::alarm_review(&before, &alarm),
                confirmed: true,
            })
        );
        assert!(matches!(
            route(&before, &alarm, &still, true),
            Err(Refusal::Refused(_))
        ));

        let buzzer = changed(&before, &[(Setting::AlarmBuzzer, 1)]);
        assert!(before.risks(&buzzer).is_empty());
        assert_eq!(
            route(&before, &buzzer, &flowing, false),
            Err(Refusal::Unconfirmed)
        );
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
        let read = answered(1017, &before, &labels, samples);
        let expected = answered(1017, &rotated, &labels, samples);
        let expected = Snapshot {
            previous: Snapshot::new(1017, &rotated, Some(&before)).previous,
            ..expected
        };
        fn over<'a>(
            out: &'a mut Vec<u8>,
            script: Vec<u8>,
            found: &Found,
        ) -> Meter<Cursor<Vec<u8>>, &'a mut Vec<u8>> {
            let service = crate::Service {
                reader: Cursor::new(script),
                writer: out,
            };
            Meter::over(Ok(service), found, HIGH_FLOW_STANDBY_SINCE).unwrap()
        }
        let script = |write: bool| {
            let mut answers = vec![(SERIAL, REVIEW, Ok(read.clone()))];
            if write {
                answers.push((SERIAL, WRITE, Ok(expected.clone())));
            }
            lines(HIGH_FLOW_STANDBY_SINCE, &answers)
        };
        let wanted = || Wanted::Settings {
            after: rotated.clone(),
            alarm_review: None,
        };

        let missing: Result<Fake, Box<dyn Error>> =
            Err("the Coldplate service is not running. Start it with the window.".into());
        let error = Meter::over(missing, &found, HIGH_FLOW_STANDBY_SINCE)
            .err()
            .unwrap()
            .to_string();
        assert!(error.starts_with("the Coldplate service is not running."));
        assert!(error.ends_with("Nothing written."), "{error}");

        let mut out = Vec::new();
        let error = over(&mut out, script(false), &found)
            .write_set(1018, &before, rotated.clone(), None)
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            unchanged(&review_of(&before, &labels, samples), 1018, &before).unwrap_err()
        );
        assert_eq!(requests(out), [Request::Subscribe, request(REVIEW, None)]);

        let mut out = Vec::new();
        let error = over(&mut out, script(false), &found)
            .send_after(wanted(), false, |_, _, _| Err("stopped".into()))
            .unwrap_err();
        assert_eq!(error.to_string(), "stopped");
        assert_eq!(requests(out), [Request::Subscribe, request(REVIEW, None)]);

        let mut out = Vec::new();
        let mut kept = None;
        over(&mut out, script(true), &found)
            .send_after(wanted(), false, |at, report, of_names| {
                kept = Some((at.clone(), report.to_vec(), of_names));
                Ok(())
            })
            .unwrap();
        assert_eq!(
            kept,
            Some((found.clone(), before.as_report().to_vec(), false))
        );
        assert_eq!(requests(out).len(), 3);

        let gone = Found {
            serial: "00000-00099".into(),
            ..found.clone()
        };
        assert!(ready_to_send(&gone, before.as_report(), false).is_err());
    }

    fn review_of(settings: &Settings, labels: &Names, alarms: [AlarmSample; 4]) -> Reviewed {
        Reviewed {
            firmware: 1017,
            settings: settings.clone(),
            names: labels.clone(),
            alarms,
            previous: None,
            previous_names: None,
        }
    }
}
