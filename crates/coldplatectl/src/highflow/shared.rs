use std::error::Error;
use std::io::{BufRead, Write};
use std::thread;
use std::time::{Duration, Instant};

use coldplate_device::hidraw::{self, Found};
use coldplate_i18n::tr;
use coldplate_ipc::highflow::backup::Target;
use coldplate_ipc::highflow::{self, AlarmReview, AlarmSample, Change, Edit, Snapshot, names};
use coldplate_ipc::{Event, HIGH_FLOW_STANDBY_SINCE, Request, hex, write_message};
use coldplate_proto::highflow::{Names, Settings};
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
}

impl<R: BufRead, W: Write> Meter<R, W> {
    pub fn target(&self) -> Target {
        Target {
            serial: self.found.serial.clone(),
            firmware: self.review.firmware,
            demo: false,
        }
    }

    pub fn write(self, wanted: Wanted) -> CommandResult {
        self.write_after(wanted, ready_to_send)
    }

    fn write_after(
        mut self,
        wanted: Wanted,
        ready: impl FnOnce(&Found, &[u8], bool) -> CommandResult,
    ) -> CommandResult {
        let (change, expected) = prepare(&self.review, wanted)?;
        let (kept, of_names) = match &change {
            Change::Settings(_) => (self.review.settings.as_report(), false),
            Change::Names(_) => (self.review.names.as_report(), true),
        };
        ready(&self.found, kept, of_names)?;
        thread::sleep(hidraw::CONTROL_SPACING);
        written_through(&mut self.service, &self.found.serial, change, &expected)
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
                aquabus_review: highflow::aquabus_review(&review.settings, &after),
                usb_review: highflow::usb_review(&review.settings, &after),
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
mod tests;
