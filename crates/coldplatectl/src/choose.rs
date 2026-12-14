use std::error::Error;
use std::fmt::Write as _;
use std::io::{self, BufRead};
use std::time::Instant;

use coldplate_i18n::{tr, trf, trn};
use coldplate_ipc::{DeviceInfo, Event, OCTO_MEMORY_SINCE, OctoChoice, Request, write_message};
use coldplate_proto::octo::USB_PRODUCT_ID;

use crate::{CommandResult, SERVICE_TIMEOUT, Service, print, refusal, through};

const NONE: &str = "none";
const CHOOSE: &str = "coldplatectl octo remember SERIAL";
const CLEAR: &str = "coldplatectl override --clear-all";

#[derive(Debug, clap::Subcommand)]
pub enum Action {
    #[command(
        about = "Preview making the service open only this OCTO, also after a restart. With --apply, choose it while no OCTO is open"
    )]
    Remember {
        #[arg(
            value_name = "SERIAL",
            value_parser = coldplate_device::octo::parse_serial,
            help = "The OCTO's USB serial number, for example 12345-00042"
        )]
        serial: String,
        #[arg(
            long,
            value_name = "CURRENT|none",
            help = "Choose it. Give the OCTO the service remembers now, as the preview names it, or none"
        )]
        apply: Option<String>,
        #[arg(
            long,
            requires = "apply",
            value_name = "CODE",
            help = "Use the settings code from the preview when it gives one"
        )]
        review: Option<String>,
    },
}

#[derive(Default)]
struct Seen {
    protocol: u32,
    choice: Option<OctoChoice>,
    present: Vec<String>,
    unnumbered: usize,
    open: Option<DeviceInfo>,
    connection: u64,
}

impl Seen {
    fn choice(&self) -> Option<&OctoChoice> {
        self.choice
            .as_ref()
            .filter(|_| self.protocol >= OCTO_MEMORY_SINCE)
    }

    fn connected(&self, serial: &str) -> bool {
        self.present.iter().any(|present| present == serial)
    }
}

pub fn run(action: Option<Action>) -> CommandResult {
    let mut service = through::needed()?;
    match action {
        None => show(&look(&mut service)?),
        Some(Action::Remember {
            serial,
            apply,
            review,
        }) => remember(&mut service, &serial, apply.as_deref(), review.as_deref()),
    }
}

fn look<R: BufRead, W: io::Write>(service: &mut Service<R, W>) -> Result<Seen, Box<dyn Error>> {
    write_message(&mut service.writer, &Request::Subscribe)?;
    let until = Instant::now() + SERVICE_TIMEOUT;
    let mut seen = Seen::default();
    loop {
        match service.next(until)? {
            Event::Hello { protocol, .. } => seen.protocol = protocol,
            Event::Service { octo, .. } => seen.choice = octo.map(|choice| *choice),
            Event::Devices { devices } => {
                seen.present.clear();
                seen.unnumbered = 0;
                for device in devices {
                    if device.product != USB_PRODUCT_ID {
                        continue;
                    }
                    if device.serial.is_empty() {
                        seen.unnumbered += 1;
                    } else if !seen.connected(&device.serial) {
                        seen.present.push(device.serial);
                    }
                }
            }
            Event::Device { device, connection } => {
                seen.open = device;
                seen.connection = connection;
                return Ok(seen);
            }
            Event::Failed { message } => return Err(refusal(&message)),
            _ => {}
        }
    }
}

fn update() -> String {
    // i18n: printed by coldplatectl octo when the service is too old to remember an OCTO
    tr("Update and restart the Coldplate service to choose an OCTO.")
}

fn remembers(serial: &str) -> String {
    // i18n: printed by coldplatectl octo; {0} is a USB serial number
    trf("The service remembers OCTO {0}.", &[&serial])
}

fn chosen(choice: &OctoChoice) -> String {
    match (&choice.selected, choice.fixed) {
        (Some(serial), true) => {
            // i18n: printed by coldplatectl octo; {0} is a USB serial number
            trf(
                "The start command chose OCTO {0} for this service run.",
                &[serial],
            )
        }
        (None, true) => {
            // i18n: printed by coldplatectl octo
            tr("The start command chose the OCTO for this service run.")
        }
        (Some(serial), false) => remembers(serial),
        (None, false) => {
            // i18n: printed by coldplatectl octo
            tr("The service remembers no OCTO.")
        }
    }
}

fn show(seen: &Seen) -> CommandResult {
    let mut text = String::new();
    match seen.choice() {
        None => writeln!(text, "{}", update())?,
        Some(choice) => {
            writeln!(text, "{}", chosen(choice))?;
            if choice.unsaved {
                writeln!(
                    text,
                    "{}",
                    tr(
                        "The service could not save the OCTO choice. It will keep trying. Check the event log."
                    )
                )?;
            }
            if !choice.reset_result.is_empty() {
                writeln!(text, "{}", choice.reset_result)?;
            }
            if choice.fixed && choice.needs_choice {
                writeln!(
                    text,
                    "{}",
                    tr(
                        "This OCTO has not been chosen for the computer's settings. Start without --octo and choose it on the Service page."
                    )
                )?;
            } else if choice.needs_choice {
                // i18n: printed by coldplatectl octo; {0} is a command
                let waiting = trf("It opens no OCTO until one is chosen with {0}.", &[&CHOOSE]);
                writeln!(text, "{waiting}")?;
            }
        }
    }
    let open = seen.open.as_ref().map(|device| device.serial.as_str());
    let line = match open {
        Some(serial) => {
            // i18n: printed by coldplatectl octo; {0} is a USB serial number
            trf("It has OCTO {0} open.", &[&serial])
        }
        None => {
            // i18n: printed by coldplatectl octo
            tr("It has no OCTO open.")
        }
    };
    writeln!(text, "{line}")?;
    for serial in seen
        .present
        .iter()
        .filter(|serial| Some(serial.as_str()) != open)
    {
        // i18n: printed by coldplatectl octo, one line for each OCTO; {0} is a USB serial number
        let line = trf("Connected, not open: OCTO {0}.", &[serial]);
        writeln!(text, "{line}")?;
    }
    if seen.unnumbered > 0 {
        // i18n: printed by coldplatectl octo; {n} is a number of OCTOs
        let line = trn(
            "{n} connected OCTO has no USB serial number. It cannot be chosen.",
            "{n} connected OCTOs have no USB serial number. They cannot be chosen.",
            seen.unnumbered,
            &[],
        );
        writeln!(text, "{line}")?;
    }
    print(&text)
}

fn remember<R: BufRead, W: io::Write>(
    service: &mut Service<R, W>,
    serial: &str,
    apply: Option<&str>,
    review: Option<&str>,
) -> CommandResult {
    let seen = look(service)?;
    let choice = seen.choice().ok_or_else(update)?;
    if choice.fixed {
        // i18n: printed by coldplatectl octo remember; {0} is an option of the service's start command
        let way = trf(
            "Remove {0} from the service's start command to choose here.",
            &[&"--octo"],
        );
        return Err(format!("{} {way}", chosen(choice)).into());
    }
    let current = choice.selected.as_deref();
    if current == Some(serial) && !choice.needs_choice {
        // i18n: printed by coldplatectl octo remember when the OCTO named is the one remembered already
        let unchanged = tr("Nothing changed.");
        return print(&format!("{} {unchanged}\n", remembers(serial)));
    }
    if let Some(device) = &seen.open {
        // i18n: printed by coldplatectl octo remember; {0} is a USB serial number
        let open = trf(
            "The service has OCTO {0} open. Choose the other OCTO on the window's Service page, which resets the overrides on OCTO {0} first, or here while OCTO {0} is disconnected.",
            &[&device.serial],
        );
        return Err(open.into());
    }
    if !seen.connected(serial) {
        return Err(tr("Connect the chosen OCTO and try again.").into());
    }
    let Some(reviewed) = apply else {
        return print(&preview(serial, choice));
    };
    let reviewed = (!reviewed.eq_ignore_ascii_case(NONE)).then_some(reviewed);
    if reviewed != current {
        // i18n: printed by coldplatectl octo remember; {0} and {1} are USB serial numbers or none, {2} an option
        let stale = trf(
            "The selection changed from {1} to {0}. Review the choice again without {2}.",
            &[
                &current.unwrap_or(NONE),
                &reviewed.unwrap_or(NONE),
                &"--apply",
            ],
        );
        return Err(stale.into());
    }
    if review != choice.review.as_deref() {
        return Err(
            tr("The computer settings need a new review. Check the OCTO choice again.").into(),
        );
    }
    service.ask(&Request::RememberOcto {
        review: choice.review.clone(),
        serial: serial.to_owned(),
        replacing: choice.selected.clone(),
        connection: seen.connection,
        reset: None,
    })?;
    let mut lines = vec![remembers(serial)];
    // i18n: printed by coldplatectl octo remember after the service accepted the choice
    lines.push(tr("It opens no other OCTO."));
    // i18n: printed by coldplatectl octo remember after the service accepted the choice
    lines.push(tr("Check the cooling once it is open."));
    print(&format!("{}\n", lines.join(" ")))
}

fn preview(serial: &str, choice: &OctoChoice) -> String {
    let current = choice.selected.as_deref();
    let previous = current.filter(|previous| *previous != serial);
    // i18n: printed by coldplatectl octo remember; {0} is a USB serial number
    let mut lines = vec![trf(
        "The service will open only OCTO {0}, even after it restarts.",
        &[&serial],
    )];
    if let Some(previous) = previous {
        // i18n: printed by coldplatectl octo remember; {0} is a USB serial number
        lines.push(trf("It replaces OCTO {0}.", &[&previous]));
    }
    // i18n: printed by coldplatectl octo remember, before the OCTO is chosen
    lines.push(tr(
        "Once it is open, the service sends it this computer's software sensor values and the overrides set up in Coldplate.",
    ));
    // i18n: printed by coldplatectl octo remember, before the OCTO is chosen
    lines.push(tr(
        "Global profile actions that name no OCTO load their device profile on it.",
    ));
    lines.push(match previous {
        Some(previous) => {
            // i18n: printed by coldplatectl octo remember; {0} is a USB serial number, {1} a command
            trf(
                "Overrides already sent to OCTO {0} stay until something replaces them or that OCTO restarts. Choosing it again puts back the overrides set up in Coldplate. As a last resort, stop the service, leave only that OCTO connected and run {1}.",
                &[&previous, &CLEAR],
            )
        }
        None => {
            // i18n: printed by coldplatectl octo remember; {0} is a command
            trf(
                "If the service used another OCTO before, that OCTO keeps the overrides it holds now until something replaces them or it restarts. As a last resort, stop the service, leave only that OCTO connected and run {0}.",
                &[&CLEAR],
            )
        }
    });
    // i18n: printed by coldplatectl octo remember, before the OCTO is chosen
    lines.push(tr(
        "Check which of its outputs have a pump connected before you choose it. Overrides and software sensor values reach it without a pump check.",
    ));
    if !choice.fan_overrides.is_empty() {
        lines.push(choice.overrides_note());
    }
    let mut command = format!(
        "coldplatectl octo remember {serial} --apply {}",
        current.unwrap_or(NONE)
    );
    if let Some(review) = &choice.review {
        command.push_str(&format!(" --review {review}"));
    }
    // i18n: printed by coldplatectl octo remember; {0} is a command
    lines.push(trf("Nothing changed. To choose it, run {0}", &[&command]));
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use coldplate_ipc::{MOST_REQUEST_LINE, ServiceSettings, read_message};

    use super::*;

    const BEFORE: &str = "12345-00041";
    const WANTED: &str = "12345-00042";

    fn service_with(
        protocol: u32,
        choice: &OctoChoice,
        open: Option<&str>,
    ) -> Service<Cursor<Vec<u8>>, Vec<u8>> {
        let device = open.map(|serial| DeviceInfo {
            name: "OCTO".into(),
            serial: serial.into(),
            firmware: 1021,
            hardware: 1000,
        });
        let mut answers = Vec::new();
        for event in [
            Event::Hello {
                version: String::new(),
                protocol,
                newer_settings: None,
            },
            Event::Service {
                settings: ServiceSettings::default(),
                shutdowns: Vec::new(),
                octo: Some(Box::new(choice.clone())),
            },
            Event::Devices {
                devices: vec![serde_json::from_value(serde_json::json!({
                    "product": USB_PRODUCT_ID, "name": "OCTO", "serial": WANTED, "supported": true
                })).unwrap()],
            },
            Event::Device {
                device,
                connection: 7,
            },
            Event::Done,
        ] {
            write_message(&mut answers, &event).unwrap();
        }
        Service {
            reader: Cursor::new(answers),
            writer: Vec::new(),
        }
    }

    fn sent(service: Service<Cursor<Vec<u8>>, Vec<u8>>) -> Vec<Request> {
        let mut sent = Cursor::new(service.writer);
        std::iter::from_fn(|| read_message::<Request>(&mut sent, MOST_REQUEST_LINE).unwrap())
            .collect()
    }

    #[test]
    fn an_octo_is_chosen_only_with_the_reviewed_choice_while_none_is_open_or_fixed() {
        let remembered = OctoChoice {
            selected: Some(BEFORE.into()),
            ..OctoChoice::default()
        };
        let waiting = OctoChoice {
            needs_choice: true,
            ..OctoChoice::default()
        };
        let fixed = OctoChoice {
            fixed: true,
            ..remembered.clone()
        };
        let asked = |choice: &OctoChoice, apply: Option<&str>| {
            let mut service = service_with(OCTO_MEMORY_SINCE, choice, None);
            remember(&mut service, WANTED, apply, None).unwrap();
            sent(service)
        };
        let request = |replacing: Option<&str>| Request::RememberOcto {
            serial: WANTED.into(),
            replacing: replacing.map(str::to_owned),
            connection: 7,
            review: None,
            reset: None,
        };
        assert_eq!(
            asked(&remembered, Some(BEFORE)),
            [Request::Subscribe, request(Some(BEFORE))]
        );
        assert_eq!(
            asked(&waiting, Some("none")),
            [Request::Subscribe, request(None)]
        );
        assert_eq!(asked(&remembered, None), [Request::Subscribe]);
        let kept = OctoChoice {
            selected: Some(WANTED.into()),
            ..OctoChoice::default()
        };
        assert_eq!(asked(&kept, Some(WANTED)), [Request::Subscribe]);

        for (protocol, choice, open, apply) in [
            (OCTO_MEMORY_SINCE, &remembered, None, "none"),
            (OCTO_MEMORY_SINCE, &remembered, None, WANTED),
            (OCTO_MEMORY_SINCE, &waiting, None, BEFORE),
            (OCTO_MEMORY_SINCE, &remembered, Some(BEFORE), BEFORE),
            (OCTO_MEMORY_SINCE, &fixed, None, BEFORE),
            (OCTO_MEMORY_SINCE - 1, &remembered, None, BEFORE),
        ] {
            let mut service = service_with(protocol, choice, open);
            assert!(remember(&mut service, WANTED, Some(apply), None).is_err());
            assert_eq!(sent(service), [Request::Subscribe]);
        }
    }
}
