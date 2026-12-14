use std::error::Error;
use std::io::{BufRead, Write};
use std::time::{Duration, Instant};

use coldplate_ipc::quadro::Target;
use coldplate_ipc::{Event, Request, SeenDevice, write_message};
use coldplate_proto::versions;

pub(super) struct Writer {
    socket: crate::through::Socket,
    pub(super) protocol: u32,
}

impl Writer {
    pub(super) fn since(self, since: u32) -> Option<crate::through::Socket> {
        (self.protocol >= since).then_some(self.socket)
    }
}

pub(super) fn writer(enabled: bool) -> Result<Option<Writer>, Box<dyn Error>> {
    if !enabled {
        return Ok(None);
    }
    let Some(mut service) = crate::service()? else {
        return Ok(None);
    };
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
    target: Option<&Target>,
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
                },
            )
            | (
                true,
                Event::QuadroNames {
                    serial: id,
                    query: answer,
                    report,
                },
            ) if id == *serial && query == answer => {
                let data = report.map_err(|message| crate::refusal(&message))?;
                return coldplate_ipc::hex::decode(&data)
                    .ok_or_else(|| "invalid QUADRO report".into());
            }
            (_, Event::Devices { devices }) => {
                if let Some(target) = target
                    && selected_target(devices, Some(serial))? != *target
                {
                    return Err("the QUADRO or its profile changed. Review the change again".into());
                }
            }
            (_, Event::Failed { message }) => return Err(crate::refusal(&message)),
            _ => {}
        }
    }
}

pub(super) fn selected_target(
    devices: Vec<SeenDevice>,
    serial: Option<&str>,
) -> Result<Target, Box<dyn Error>> {
    let mut matches = devices.into_iter().filter(|d| {
        d.product == coldplate_proto::quadro::USB_PRODUCT_ID
            && serial.is_none_or(|id| id == d.serial)
    });
    let device = matches
        .next()
        .ok_or("the service sees no matching QUADRO")?;
    if matches.next().is_some() {
        return Err("select a unique QUADRO with coldplatectl quadro --serial NUMBER".into());
    }
    device
        .quadro_target
        .filter(|t| {
            !t.demo
                && !t.serial.is_empty()
                && t.serial == device.serial
                && matches!(
                    versions::of_firmware(t.firmware),
                    versions::Look::Running(_)
                )
        })
        .ok_or_else(|| "wait for live readings from this QUADRO".into())
}
