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
mod tests;
