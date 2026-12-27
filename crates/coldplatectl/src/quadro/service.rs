use std::error::Error;
use std::io::{BufRead, Write};
use std::time::{Duration, Instant};

use coldplate_i18n::tr;
use coldplate_ipc::{Event, Request, write_message};

pub(super) struct Writer {
    socket: crate::through::Socket,
    pub(super) protocol: u32,
}

impl Writer {
    pub(super) fn since(self, since: u32) -> Option<crate::through::Socket> {
        (self.protocol >= since).then_some(self.socket)
    }
}

pub(super) fn writer() -> Result<Option<Writer>, Box<dyn Error>> {
    let Some(service) = crate::service()? else {
        return Ok(None);
    };
    monitoring(service)
}

pub(super) fn required(since: u32) -> Result<Writer, Box<dyn Error>> {
    let Some(service) = crate::service()? else {
        // i18n: error printed by coldplatectl quadro set, curve and name when no service runs
        return Err(tr(
            "Nothing written: QUADRO changes go through the Coldplate service, and it is not running. Start it with the window, or make the change in the window.",
        )
        .into());
    };
    let writer = monitoring(service)?.ok_or_else(|| {
        // i18n: error printed by coldplatectl quadro set, curve and name; QUADRO over USB is a switch on the window's Service page
        tr(
            "Nothing written: the Coldplate service does not read the QUADRO. Switch on QUADRO over USB on the Service page in the window, then try again.",
        )
    })?;
    if writer.protocol < since {
        // i18n: error printed by coldplatectl quadro set, curve and name when the running service is older than the command
        return Err(tr(
            "Nothing written: this Coldplate service is too old for this QUADRO change. Update and restart it, or make the change in the window.",
        )
        .into());
    }
    Ok(writer)
}

fn monitoring(mut service: crate::through::Socket) -> Result<Option<Writer>, Box<dyn Error>> {
    write_message(&mut service.writer, &Request::Subscribe)?;
    let until = Instant::now() + crate::SERVICE_TIMEOUT;
    let mut hello = None;
    loop {
        match service.next(until)? {
            Event::Hello { protocol, .. } => hello = Some(protocol),
            Event::Service { settings, .. } => {
                let protocol =
                    hello.ok_or("the Coldplate service did not report its protocol version")?;
                return Ok(settings.monitor.quadro.then_some(Writer {
                    socket: service,
                    protocol,
                }));
            }
            Event::Failed { message } => return Err(crate::refusal(&message)),
            _ => {}
        }
    }
}

pub(super) fn report(
    service: &mut crate::Service<impl BufRead, impl Write>,
    request: &Request,
) -> Result<Vec<u8>, Box<dyn Error>> {
    let (serial, query, names) = match request {
        Request::ReadQuadroSettings { serial, query }
        | Request::ApplyQuadroSettings { serial, query, .. } => (serial, *query, false),
        Request::ReadQuadroNames { serial, query }
        | Request::ApplyQuadroNames { serial, query, .. } => (serial, *query, true),
        _ => return Err("expected a QUADRO request".into()),
    };
    write_message(&mut service.writer, request)?;
    let until = Instant::now() + Duration::from_secs(25);
    loop {
        match (names, service.next(until)?) {
            (
                false,
                Event::QuadroSettings {
                    serial: id,
                    query: answer,
                    report,
                    ..
                },
            )
            | (
                true,
                Event::QuadroNames {
                    serial: id,
                    query: answer,
                    report,
                    ..
                },
            ) if id == *serial && query == answer => {
                let data = report.map_err(|message| crate::refusal(&message))?;
                return coldplate_ipc::hex::decode(&data)
                    .ok_or_else(|| "invalid QUADRO report".into());
            }
            (_, Event::Failed { message }) => return Err(crate::refusal(&message)),
            _ => {}
        }
    }
}
