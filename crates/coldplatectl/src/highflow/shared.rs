use std::error::Error;
use std::io::{BufRead, Write};
use std::thread;
use std::time::Instant;

use coldplate_device::hidraw::{self, Found};
use coldplate_i18n::tr;
use coldplate_ipc::highflow::backup::Target;
use coldplate_ipc::highflow::{self, AlarmReview, AlarmSample, Change, Edit, Snapshot, names};
use coldplate_ipc::{Event, HIGH_FLOW_STANDBY_SINCE, Request, hex, write_message};
use coldplate_proto::highflow::{Names, Settings};
use coldplate_proto::versions;

use super::{CommandResult, DriverPwm, HighFlow, UNTESTED, before_write_notice, print};
use crate::through::PAGE_ANSWER;

const REVIEW: u32 = 1;
const WRITE: u32 = 2;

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

impl<R: BufRead, W: Write> Meter<R, W> {
    pub fn reviewed(
        found: &Found,
        mut service: crate::Service<R, W>,
    ) -> Result<Self, Box<dyn Error>> {
        let review = reviewed(&mut service, &found.serial)?;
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
        self.write_after(&wanted, ready_to_send)
    }

    fn write_after(
        mut self,
        wanted: &Wanted,
        ready: impl FnOnce(&Found) -> CommandResult,
    ) -> CommandResult {
        let change = prepare(&self.review, wanted)?;
        ready(&self.found)?;
        thread::sleep(hidraw::CONTROL_SPACING);
        written_through(&mut self.service, &self.found.serial, change, wanted)?;
        let folder = format!(
            "before-write/highflow-{}-{}",
            self.found.serial, self.review.firmware
        );
        crate::through::restored_by_service(&folder)
    }
}

fn ready_to_send(found: &Found) -> CommandResult {
    if HighFlow::selected(Some(&found.serial))? != *found {
        // i18n: another meter appeared between review and write in coldplatectl
        return Err(tr("The selected high flow NEXT has changed. Read it again.").into());
    }
    let node = found.node.as_deref().ok_or_else(unreadable)?;
    print(UNTESTED)?;
    before_write_notice(node, DriverPwm::Apart)
}

fn decode(text: &str) -> Option<Settings> {
    Settings::from_report(&hex::decode(text)?).ok()
}

fn reviewed(
    service: &mut crate::Service<impl BufRead, impl Write>,
    serial: &str,
) -> Result<Reviewed, Box<dyn Error>> {
    service.subscribe_since(HIGH_FLOW_STANDBY_SINCE)?;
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
    Ok(Reviewed {
        firmware: snapshot.firmware,
        settings,
        names: copy.decode().ok_or_else(unreadable)?,
        alarms: *snapshot.alarms.ok_or_else(unreadable)?,
    })
}

fn prepare(review: &Reviewed, wanted: &Wanted) -> Result<Change, String> {
    let (change, exact) = match wanted {
        Wanted::Settings {
            after,
            alarm_review,
        } => {
            let edit = Edit {
                read: REVIEW,
                changes: highflow::changes(&review.settings, after),
                alarm_review: *alarm_review,
                aquabus_review: highflow::aquabus_review(&review.settings, after),
                usb_review: highflow::usb_review(&review.settings, after),
            };
            let exact = edit.approved(&review.settings, Some(&review.alarms))? == *after
                && highflow::apply(after, &highflow::changes(after, &review.settings)).as_ref()
                    == Ok(&review.settings);
            (Change::Settings(edit), exact)
        }
        Wanted::Names(after) => {
            let edit = names::Edit {
                read: REVIEW,
                names: names::changes(&review.names, after),
            };
            let exact = names::renamed(&review.names, &edit.names)? == *after
                && names::renamed(after, &names::changes(after, &review.names)).as_ref()
                    == Ok(&review.names);
            (Change::Names(edit), exact)
        }
    };
    if !exact {
        // i18n: a backup page cannot be restored and undone exactly
        return Err(tr(
            "The service cannot restore this page and undo it exactly. Nothing was written.",
        ));
    }
    Ok(change)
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
    let until = Instant::now() + PAGE_ANSWER;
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
    wanted: &Wanted,
) -> CommandResult {
    let written = answer(service, serial, WRITE, Some(change))?;
    let (stored, of_names) = match wanted {
        Wanted::Settings { after, .. } => {
            (decode(&written.settings).as_ref() == Some(after), false)
        }
        Wanted::Names(after) => {
            let names = written.names.and_then(Result::ok);
            (
                names.and_then(|copy| copy.decode()).as_ref() == Some(after),
                true,
            )
        }
    };
    if !stored {
        // i18n: the service saved a different result from the one the command reviewed
        let message = tr("The service reported a save, but its reply differs from the review.");
        return Err(recovery(&message, of_names));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
