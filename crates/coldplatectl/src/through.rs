use std::error::Error;
use std::fmt::Write as _;
use std::io::{self, BufRead, BufReader};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use coldplate_i18n::{tr, trf};
use coldplate_ipc::octo::Review;
use coldplate_ipc::values::{self, Source, ValueInfo};
use coldplate_ipc::{
    APP_ID, DeviceInfo, Event, GlobalProfileStatus, GlobalProfiles, HostSensorInfo, InputValue,
    MOST_EVENT_LINE, Request, Sample, hex, read_message, write_message,
};
use coldplate_proto::octo::{Names, Settings, Status};

use crate::{CommandResult, Keep, SERVICE_TIMEOUT, print};

pub(crate) const PAGE_ANSWER: Duration = Duration::from_secs(30);

pub(crate) struct Service<R, W> {
    pub(crate) reader: R,
    pub(crate) writer: W,
}

pub(crate) fn service() -> io::Result<Option<Service<BufReader<UnixStream>, UnixStream>>> {
    let Some(stream) = coldplate_ipc::connect() else {
        return Ok(None);
    };
    stream.set_read_timeout(Some(SERVICE_TIMEOUT))?;
    let writer = stream.try_clone()?;
    Ok(Some(Service {
        reader: BufReader::new(stream),
        writer,
    }))
}

pub(crate) fn octo_service() -> Result<(Socket, u32), Box<dyn Error>> {
    let service = service()?.ok_or_else(|| {
        // i18n: error printed by coldplatectl set and name when no service runs
        tr(
            "Nothing written: OCTO changes go through the Coldplate service, and it is not running. Start it with the window, or make the change in the window.",
        )
    })?;
    recent_octo(service)
}

pub(crate) fn recent_octo<R: BufRead, W: io::Write>(
    mut service: Service<R, W>,
) -> Result<(Service<R, W>, u32), Box<dyn Error>> {
    let protocol = service.protocol()?;
    if protocol < coldplate_ipc::OCTO_WRITE_PROTECTIONS_SINCE {
        // i18n: error printed by coldplatectl set and name when the running service is older than the command
        return Err(tr(
            "Nothing written: this Coldplate service is too old to keep a copy and check the OCTO before it saves. Update and restart it, or make the change in the window.",
        )
        .into());
    }
    Ok((service, protocol))
}

pub(crate) fn saved_by_service(save: bool) -> CommandResult {
    if save {
        return Ok(());
    }
    Err(
        "--no-save is not possible while the Coldplate service runs: the service saves what \
         it writes. Stop the service to try changes without saving them"
            .into(),
    )
}

pub(crate) fn refusal(message: &str) -> Box<dyn Error> {
    format!("the Coldplate service answered: {message}").into()
}

pub(crate) fn written_by_service() -> CommandResult {
    // i18n: printed by coldplatectl after the service wrote changed settings or names to the device
    let text = tr("Written and read back by the Coldplate service, which also saves it.");
    print(&format!("{text}\n"))
}

pub(crate) fn for_pages(save: bool, keep: Keep) -> Result<Socket, Box<dyn Error>> {
    if !save || keep == Keep::Nothing {
        // i18n: coldplatectl highflow or farbwerk360 restore of a JSON backup. --no-save and --no-keep stay as they are
        return Err(tr("Nothing written. The Coldplate service writes this page, keeps a copy first and saves it. Remove --no-save and --no-keep. Only a raw settings file takes them.").into());
    }
    let Some(service) = service()? else {
        // i18n: coldplatectl highflow or farbwerk360 restore of a JSON backup without the service; before-write is a folder and stays as it is
        return Err(tr("Nothing written. A Coldplate backup is restored by the Coldplate service, and it is not running. Start it with the window. Without the service, restore a raw settings file: feature-03.bin from a dump, or a copy the service kept under before-write in Coldplate's folder.").into());
    };
    service
        .reader
        .get_ref()
        .set_read_timeout(Some(PAGE_ANSWER))?;
    Ok(service)
}

pub(crate) fn restored_by_service(folder: &str) -> CommandResult {
    written_by_service()?;
    // i18n: coldplatectl, after the service restored a page of a backup; {0} is a folder such as before-write/highflow-12345-00042-1017
    let kept = trf(
        "What the device held before is kept in {0} in Coldplate's folder.",
        &[&folder],
    );
    print(&format!("{kept}\n"))
}

impl<R: BufRead, W: io::Write> Service<R, W> {
    pub(crate) fn subscribe_since(&mut self, since: u32) -> CommandResult {
        write_message(&mut self.writer, &Request::Subscribe)?;
        let until = Instant::now() + SERVICE_TIMEOUT;
        loop {
            match self.next(until)? {
                Event::Hello { protocol, .. } if protocol >= since => return Ok(()),
                Event::Hello { .. } => {
                    // i18n: error printed by coldplatectl when the running service is too old for a restore; {0} is a protocol number
                    return Err(trf(
                        "Nothing written. Update and restart the Coldplate service. This restore needs service protocol {0} or later.",
                        &[&since],
                    )
                    .into());
                }
                Event::Failed { message } => return Err(refusal(&message)),
                _ => {}
            }
        }
    }

    pub(crate) fn next(&mut self, until: Instant) -> Result<Event, Box<dyn Error>> {
        const LATE: &str = "the Coldplate service did not answer in time";
        loop {
            if Instant::now() > until {
                return Err(LATE.into());
            }
            match read_message::<Event>(&mut self.reader, MOST_EVENT_LINE) {
                Ok(Some(event)) => return Ok(event),
                Ok(None) => return Err("the Coldplate service closed the connection".into()),
                Err(error) => match error.kind() {
                    io::ErrorKind::InvalidData => {}
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => {
                        return Err(LATE.into());
                    }
                    _ => {
                        return Err(
                            format!("cannot read from the Coldplate service: {error}").into()
                        );
                    }
                },
            }
        }
    }

    pub(crate) fn held<T>(
        &mut self,
        mut pick: impl FnMut(Event) -> Option<T>,
    ) -> Result<T, Box<dyn Error>> {
        write_message(&mut self.writer, &Request::Subscribe)?;
        let until = Instant::now() + SERVICE_TIMEOUT;
        loop {
            match self.next(until)? {
                event @ Event::Device { device: None, .. } => {
                    return pick(event).ok_or_else(|| {
                        "the Coldplate service is running and has no OCTO open at the moment".into()
                    });
                }
                Event::Failed { message } => return Err(refusal(&message)),
                event => {
                    if let Some(found) = pick(event) {
                        return Ok(found);
                    }
                }
            }
        }
    }

    pub(crate) fn protocol(&mut self) -> Result<u32, Box<dyn Error>> {
        self.held(|event| match event {
            Event::Hello { protocol, .. } => Some(Ok(protocol)),
            Event::Device { .. } | Event::Settings { .. } | Event::Names { .. } => Some(Err(
                "The service sent OCTO data before its protocol version.".into(),
            )),
            _ => None,
        })?
    }

    pub(crate) fn status_report(&mut self) -> Result<Vec<u8>, Box<dyn Error>> {
        self.held(|event| match event {
            Event::History { samples } => hex::decode(samples.last()?.report.as_deref()?),
            Event::Sample(sample) => hex::decode(&sample.report?),
            _ => None,
        })
    }

    pub(crate) fn status(&mut self) -> Result<Status, Box<dyn Error>> {
        Ok(Status::parse(&self.status_report()?)?)
    }

    fn next_for_octo(&mut self, until: Instant) -> Result<Event, Box<dyn Error>> {
        match self.next(until)? {
            Event::Failed { message } => Err(refusal(&message)),
            Event::Device { .. }
            | Event::Hello { .. }
            | Event::Settings { .. }
            | Event::Names { .. } => Err("The OCTO changed during the review. Try again.".into()),
            event => Ok(event),
        }
    }

    pub(crate) fn current_pump_marks(&mut self) -> Result<Vec<Option<bool>>, Box<dyn Error>> {
        let until = Instant::now() + SERVICE_TIMEOUT;
        loop {
            match self.next_for_octo(until)? {
                Event::PumpMarks { marks } => return Ok(marks),
                Event::History { .. } | Event::Sample(_) => {
                    return Err("The Coldplate service did not send its pump marks.".into());
                }
                _ => {}
            }
        }
    }

    pub(crate) fn current_status(&mut self) -> Result<Status, Box<dyn Error>> {
        let until = Instant::now() + SERVICE_TIMEOUT;
        loop {
            let report = match self.next_for_octo(until)? {
                Event::History { samples } => samples.into_iter().last().and_then(|s| s.report),
                Event::Sample(sample) => sample.report,
                _ => None,
            };
            if let Some(report) = report {
                return Ok(Status::parse(
                    &hex::decode(&report).ok_or("Invalid status from service")?,
                )?);
            }
        }
    }

    pub(crate) fn current_octo(&mut self) -> Result<(Review, Settings, Names), Box<dyn Error>> {
        let until = Instant::now() + SERVICE_TIMEOUT;
        let device = loop {
            match self.next(until)? {
                Event::Device { device, .. } => {
                    break device
                        .filter(|info| !info.serial.trim().is_empty())
                        .ok_or("The Coldplate service has no identified OCTO open.")?;
                }
                Event::Failed { message } => return Err(refusal(&message)),
                Event::Hello { .. } | Event::Settings { .. } | Event::Names { .. } => {
                    return Err("The Coldplate service sent an incomplete OCTO snapshot.".into());
                }
                _ => {}
            }
        };
        let Event::Settings { report } = self.next(until)? else {
            return Err("The OCTO changed before its settings arrived. Try again.".into());
        };
        let settings =
            Settings::from_report(&hex::decode(&report).ok_or("Invalid settings from service")?)?;
        let Event::Names { report } = self.next(until)? else {
            return Err("The OCTO changed before its names arrived. Try again.".into());
        };
        let names = Names::from_report(&hex::decode(&report).ok_or("Invalid names from service")?)?;
        Ok((Review::new(&device, &settings, &names), settings, names))
    }

    pub(crate) fn reviewed(&mut self) -> Result<(Review, Settings, Names), Box<dyn Error>> {
        if self.protocol()? < coldplate_ipc::OCTO_REVIEW_SINCE {
            return Err("This service cannot check the reviewed settings and names together. Update and restart the Coldplate service.".into());
        }
        self.current_octo()
    }

    pub(crate) fn ask(&mut self, request: &Request) -> CommandResult {
        write_message(&mut self.writer, request)?;
        let until = Instant::now() + SERVICE_TIMEOUT;
        let mut asked = None;
        loop {
            match self.next(until)? {
                Event::ProfileAlarms { risks, .. } => asked = Some(risks.join("\n")),
                Event::Done => {
                    return asked.map_or(Ok(()), |risks| {
                        Err(format!(
                            "nothing was written, the Coldplate service asks first:\n{risks}\n\
                             Review it again, or answer in the window or on the web page."
                        )
                        .into())
                    });
                }
                Event::Failed { message } => return Err(refusal(&message)),
                _ => {}
            }
        }
    }
}

pub(crate) type Socket = Service<BufReader<UnixStream>, UnixStream>;

pub(crate) fn connect() -> io::Result<Option<(Socket, PathBuf)>> {
    for path in coldplate_ipc::socket_paths() {
        let Ok(stream) = UnixStream::connect(&path) else {
            continue;
        };
        stream.set_read_timeout(Some(SERVICE_TIMEOUT))?;
        let writer = stream.try_clone()?;
        let service = Service {
            reader: BufReader::new(stream),
            writer,
        };
        return Ok(Some((service, path)));
    }
    Ok(None)
}

pub(crate) fn needed() -> Result<Socket, Box<dyn Error>> {
    match connect()? {
        Some((service, _)) => Ok(service),
        // i18n: error printed by coldplatectl when a command that goes through the service finds none
        None => Err(tr("the Coldplate service is not running. Start it with the window.").into()),
    }
}

#[derive(Default)]
struct Seen {
    version: Option<String>,
    host: Vec<HostSensorInfo>,
    fed_by: Vec<Option<String>>,
    device: Option<Option<DeviceInfo>>,
    problem: Option<String>,
    names: Option<Names>,
    description: String,
    inputs: Option<Vec<InputValue>>,
}

impl Seen {
    fn take(&mut self, event: Event) -> Result<Option<Sample>, Box<dyn Error>> {
        match event {
            Event::Hello { version, .. } => self.version = Some(version),
            Event::HostSensors { sensors } => self.host = sensors,
            Event::SoftwareSensors { sources, .. } => self.fed_by = sources,
            Event::Device { device, .. } => {
                if device.is_none() {
                    self.names = None;
                    self.description.clear();
                } else {
                    self.problem = None;
                }
                self.device = Some(device);
            }
            Event::DeviceProblem { message, .. } => self.problem = Some(message),
            Event::Names { report } => {
                self.names =
                    hex::decode(&report).and_then(|report| Names::from_report(&report).ok());
            }
            Event::DeviceDescription { description } => self.description = description,
            Event::Inputs { inputs } => self.inputs = Some(inputs),
            Event::History { samples } => return Ok(samples.into_iter().last()),
            Event::Sample(sample) => return Ok(Some(sample)),
            Event::Failed { message } => return Err(refusal(&message)),
            _ => {}
        }
        Ok(None)
    }

    fn catalogue(&self) -> Vec<ValueInfo> {
        let folder = self
            .device
            .as_ref()
            .and_then(Option::as_ref)
            .map(|device| values::device_folder(&device.serial, &self.description));
        let named = match (folder.as_deref(), &self.names) {
            (Some(folder), Some(names)) => Some((folder, names)),
            _ => None,
        };
        values::catalogue(&self.host, named, &self.fed_by)
    }

    fn read(&self, info: &ValueInfo, sample: &Sample) -> Option<f64> {
        let status = sample
            .report
            .as_deref()
            .and_then(hex::decode)
            .and_then(|report| Status::parse(&report).ok())
            .map(|mut status| {
                values::settle_units(&mut status, sample);
                status
            });
        Source::parse(&info.id, &self.host, &self.fed_by)?.read(status.as_ref(), &sample.host)
    }
}

fn subscribed() -> Result<(Socket, Seen), Box<dyn Error>> {
    let mut service = needed()?;
    write_message(&mut service.writer, &Request::Subscribe)?;
    Ok((service, Seen::default()))
}

fn until<R: BufRead, W: io::Write>(
    service: &mut Service<R, W>,
    seen: &mut Seen,
    mut done: impl FnMut(&Seen, Option<&Sample>) -> bool,
) -> Result<Option<Sample>, Box<dyn Error>> {
    let until = Instant::now() + SERVICE_TIMEOUT;
    loop {
        let sample = seen.take(service.next(until)?)?;
        if done(seen, sample.as_ref()) {
            return Ok(sample);
        }
    }
}

pub fn profile(number: Option<u8>) -> CommandResult {
    let mut service = needed()?;
    if let Some(profile) = number {
        service.ask(&Request::SwitchGlobalProfile {
            profile,
            again: false,
            ask: false,
        })?;
        // i18n: printed by coldplatectl profile; {0} is the number of a global profile
        let line = trf("Global profile {0} is the active one now.", &[&profile]);
        print(&format!("{line}\n"))?;
        let limit = Duration::from_secs(1);
        if service
            .reader
            .get_ref()
            .set_read_timeout(Some(limit))
            .is_ok()
            && let Ok((_, active, status)) = profile_info(&mut service, limit)
            && active == profile
            && let Some(message) = status.notice(active)
        {
            print(&format!("{message}\n"))?;
        }
        return Ok(());
    }
    let (profiles, active, status) = profile_info(&mut service, SERVICE_TIMEOUT)?;
    let mut text = String::new();
    if let Some(chosen) = active
        .checked_sub(1)
        .and_then(|place| profiles.profiles.get(usize::from(place)))
    {
        writeln!(text, "{active} {}", chosen.name)?;
    }
    if let Some(message) = status.notice(active) {
        writeln!(text, "{message}")?;
    }
    if status.disabled {
        writeln!(text, "{}", tr("The global profiles are switched off."))?;
    }
    if profiles.automatic {
        // i18n: printed by coldplatectl profile, after the active global profile
        writeln!(text, "{}", tr("The rules choose the global profile."))?;
    }
    print(&text)
}

fn profile_info(
    service: &mut Socket,
    timeout: Duration,
) -> Result<(GlobalProfiles, u8, GlobalProfileStatus), Box<dyn Error>> {
    write_message(&mut service.writer, &Request::Subscribe)?;
    let deadline = Instant::now() + timeout;
    loop {
        match service.next(deadline)? {
            Event::GlobalProfiles {
                profiles,
                active,
                status,
            } => return Ok((profiles, active, status)),
            Event::Failed { message } => return Err(refusal(&message)),
            _ => {}
        }
    }
}

pub fn input(wanted: &str) -> CommandResult {
    if let Some((id, value)) = wanted.split_once('=') {
        let value = value
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
            .ok_or_else(|| {
                // i18n: error printed by coldplatectl input; {0} is what was typed after the =
                trf("{0} is not a number.", &[&format!("{value:?}")])
            })?;
        let mut service = needed()?;
        service.ask(&Request::SetInput {
            id: id.to_string(),
            value,
        })?;
        return Ok(());
    }
    let (mut service, mut seen) = subscribed()?;
    let sample = until(&mut service, &mut seen, |seen, sample| {
        seen.inputs.is_some() && sample.is_some()
    })?;
    let inputs = seen.inputs.as_deref().unwrap_or_default();
    let Some(input) = inputs.iter().find(|input| input.id == wanted) else {
        // i18n: error printed by coldplatectl input; {0} is the ID typed
        return Err(trf("There is no input value {0}.", &[&format!("{wanted:?}")]).into());
    };
    let id = format!("host/{}", input.host_id());
    let value = seen
        .catalogue()
        .into_iter()
        .find(|info| info.id == id)
        .zip(sample.as_ref())
        .and_then(|(info, sample)| seen.read(&info, sample));
    let line = format!("{} {}", shown(value), input.unit.symbol());
    print(&format!("{}\n", line.trim_end()))
}

#[derive(Debug, clap::Subcommand)]
pub enum ScreenAction {
    #[command(about = "Use the screen for all AMBIENTpx controllers until stopped or disconnected")]
    Start,
    #[command(about = "End screen sharing without changing the effect")]
    Stop,
}

pub fn screen(action: Option<ScreenAction>) -> CommandResult {
    use coldplate_ipc::Edge;
    let mut service = needed()?;
    write_message(&mut service.writer, &Request::Subscribe)?;
    let until = Instant::now() + SERVICE_TIMEOUT;
    let (areas, sharing, problem) = loop {
        match service.next(until)? {
            Event::Hello { protocol, .. } if protocol < coldplate_ipc::OCTO_SCREEN_SINCE => {
                return Err(
                    tr("Update and restart the Coldplate service to use screen lighting.").into(),
                );
            }
            Event::Device { device: None, .. } => return Err(tr("No OCTO is connected.").into()),
            Event::ScreenLighting {
                areas,
                sharing,
                problem,
            } => break (areas, sharing, problem),
            Event::Failed { message } => return Err(refusal(&message)),
            _ => {}
        }
    };
    match action {
        Some(ScreenAction::Start) => service.ask(&Request::ShareScreen { on: true }),
        Some(ScreenAction::Stop) => service.ask(&Request::ShareScreen { on: false }),
        None => {
            let mut text = format!("sharing={}\n", if sharing { "on" } else { "off" });
            if let Some(problem) = problem {
                writeln!(&mut text, "{problem}")?;
            }
            for (number, area) in (1..).zip(areas) {
                let edge = match area.edge {
                    Edge::Top => "top",
                    Edge::Bottom => "bottom",
                    Edge::Left => "left",
                    Edge::Right => "right",
                };
                let percent = |value| f64::from(value) / 10.;
                writeln!(
                    &mut text,
                    "led{number} {edge} start={:.1} end={:.1} depth={:.1} brightness={:.1} reverse={}",
                    percent(area.start),
                    percent(area.end),
                    percent(area.depth),
                    percent(area.brightness),
                    area.reverse
                )?;
            }
            print(&text)
        }
    }
}

pub fn hotkey(name: &str) -> CommandResult {
    needed()?.ask(&Request::PressHotkey {
        hotkey: name.to_string(),
    })
}

fn shown(value: Option<f64>) -> String {
    value.map_or_else(|| "-".to_string(), |value| value.to_string())
}

pub fn values(filter: Option<&str>, json: bool, watch: bool) -> CommandResult {
    let (mut service, mut seen) = subscribed()?;
    loop {
        let Some(sample) = until(&mut service, &mut seen, |_, sample| sample.is_some())? else {
            continue;
        };
        let wanted = |info: &ValueInfo| {
            filter.is_none_or(|filter| info.id.contains(filter) || info.title.contains(filter))
        };
        let read: Vec<(ValueInfo, Option<f64>)> = seen
            .catalogue()
            .into_iter()
            .filter(wanted)
            .map(|info| {
                let value = seen.read(&info, &sample);
                (info, value)
            })
            .collect();
        let text = if json {
            let listed: Vec<serde_json::Value> = read
                .iter()
                .map(|(info, value)| {
                    serde_json::json!({
                        "id": info.id,
                        "name": info.title,
                        "unit": info.unit,
                        "value": value,
                    })
                })
                .collect();
            let object = serde_json::json!({ "time": sample.time, "values": listed });
            format!("{object}\n")
        } else {
            let mut text = String::new();
            for (info, value) in &read {
                let line = format!("{} {} {}", info.id, shown(*value), info.unit);
                writeln!(text, "{}", line.trim_end())?;
            }
            if watch {
                text.push('\n');
            }
            text
        };
        print(&text)?;
        if !watch {
            return Ok(());
        }
    }
}

pub fn state() -> ExitCode {
    let reached = connect().map_err(|error| error.to_string());
    let (mut service, path) = match reached {
        Ok(Some(found)) => found,
        Ok(None) => {
            // i18n: printed by coldplatectl service
            println!("{}", tr("The Coldplate service is not running."));
            return ExitCode::from(2);
        }
        Err(error) => {
            eprintln!("coldplatectl: {error}");
            return ExitCode::from(2);
        }
    };
    let mut seen = Seen::default();
    let heard = write_message(&mut service.writer, &Request::Subscribe)
        .map_err(Box::<dyn Error>::from)
        .and_then(|()| until(&mut service, &mut seen, |seen, _| seen.device.is_some()));
    if let Err(error) = heard {
        eprintln!("coldplatectl: {error}");
        return ExitCode::from(2);
    }
    if matches!(seen.device, Some(None)) {
        let _ = service
            .next(Instant::now() + SERVICE_TIMEOUT)
            .and_then(|event| seen.take(event));
    }
    let version = seen.version.unwrap_or_default();
    let flatpak = path.ends_with(PathBuf::from("app").join(APP_ID).join("engine.sock"));
    let running = if flatpak {
        // i18n: printed by coldplatectl service; {0} is a version such as 0.9.0
        trf(
            "The Coldplate service {0} of the Flatpak is running.",
            &[&version],
        )
    } else {
        // i18n: printed by coldplatectl service; {0} is a version such as 0.9.0
        trf("The Coldplate service {0} is running.", &[&version])
    };
    let mut lines = vec![running];
    let code = match seen.device.flatten() {
        Some(device) => {
            // i18n: printed by coldplatectl service; {0} is the device's firmware version
            lines.push(trf(
                "It has the OCTO open, firmware {0}.",
                &[&device.firmware],
            ));
            0
        }
        None => {
            // i18n: printed by coldplatectl service
            lines.push(tr("It has no OCTO open."));
            lines.extend(seen.problem);
            1
        }
    };
    if let Err(error) = print(&format!("{}\n", lines.join("\n")))
        && !error.is::<crate::OutputClosed>()
    {
        eprintln!("coldplatectl: {error}");
    }
    ExitCode::from(code)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::octo::{
        NAMES_REPORT_ID, NAMES_REPORT_LEN, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN,
    };

    use super::*;

    #[test]
    fn settings_and_names_without_a_serial_number_are_not_taken_for_a_device() {
        let mut settings = vec![0u8; SETTINGS_REPORT_LEN];
        settings[0] = SETTINGS_REPORT_ID;
        settings[2] = 2;
        seal_report(&mut settings);
        let mut names = vec![0u8; NAMES_REPORT_LEN];
        names[0] = NAMES_REPORT_ID;
        seal_report(&mut names);
        let mut answers = Vec::new();
        for event in [
            Event::Settings {
                report: hex::encode(&settings),
            },
            Event::Names {
                report: hex::encode(&names),
            },
        ] {
            write_message(&mut answers, &event).unwrap();
        }
        let mut service = Service {
            reader: Cursor::new(answers),
            writer: Vec::new(),
        };
        assert!(service.current_octo().is_err());
    }

    #[test]
    fn a_question_from_the_service_is_no_success() {
        let ask = |events: &[Event]| {
            let mut answers = Vec::new();
            for event in events {
                write_message(&mut answers, event).unwrap();
            }
            let mut service = Service {
                reader: Cursor::new(answers),
                writer: Vec::new(),
            };
            let request = Request::SwitchProfile {
                profile: 1,
                alarm_now: false,
                put_back: None,
            };
            service.ask(&request).map_err(|error| error.to_string())
        };
        assert_eq!(ask(&[Event::Done]), Ok(()));
        let question = Event::ProfileAlarms {
            profile: 1,
            risks: vec!["Pump: can go down to 60 %".into()],
        };
        let refused = ask(&[question, Event::Done]).unwrap_err();
        assert!(refused.contains("nothing was written"), "{refused}");
        assert!(refused.contains("Pump: can go down to 60 %"), "{refused}");
    }
}

#[cfg(test)]
pub(crate) mod octo_stream {
    use super::*;
    use coldplate_ipc::MOST_REQUEST_LINE;
    use coldplate_proto::octo::{Fan, STATUS_REPORT_ID, STATUS_REPORT_LEN};
    use std::io::Cursor;

    pub(crate) fn service_with(
        settings: &Settings,
        names: &Names,
        last: &[Event],
    ) -> Service<Cursor<Vec<u8>>, Vec<u8>> {
        service_with_marks(settings, names, vec![None; Fan::COUNT], last)
    }

    pub(crate) fn service_with_marks(
        settings: &Settings,
        names: &Names,
        marks: Vec<Option<bool>>,
        last: &[Event],
    ) -> Service<Cursor<Vec<u8>>, Vec<u8>> {
        let mut status = vec![0u8; STATUS_REPORT_LEN];
        status[0] = STATUS_REPORT_ID;
        status[0x3F..0x41].copy_from_slice(&0x7FFFu16.to_be_bytes());
        let mut answers = Vec::new();
        let events = [
            Event::Device {
                connection: 1,
                device: Some(DeviceInfo {
                    name: "OCTO".into(),
                    serial: "12345-00042".into(),
                    firmware: 1021,
                    hardware: 1000,
                }),
            },
            Event::Settings {
                report: hex::encode(settings.as_report()),
            },
            Event::Names {
                report: hex::encode(names.as_report()),
            },
            Event::PumpMarks { marks },
            Event::History {
                samples: vec![coldplate_ipc::Sample {
                    octo_save_pending: false,
                    time: 1,
                    report: Some(hex::encode(&status)),
                    units: Vec::new(),
                    host: Vec::new(),
                    fine: Default::default(),
                }],
            },
        ];
        for event in events.iter().chain(last) {
            write_message(&mut answers, event).unwrap();
        }
        Service {
            reader: Cursor::new(answers),
            writer: Vec::new(),
        }
    }

    pub(crate) fn sent(service: Service<Cursor<Vec<u8>>, Vec<u8>>) -> Vec<Request> {
        let mut sent = Cursor::new(service.writer);
        std::iter::from_fn(|| read_message::<Request>(&mut sent, MOST_REQUEST_LINE).unwrap())
            .collect()
    }

    pub(crate) fn hello_then(
        mut service: Service<Cursor<Vec<u8>>, Vec<u8>>,
        protocol: u32,
    ) -> Service<Cursor<Vec<u8>>, Vec<u8>> {
        let mut answers = Vec::new();
        let hello = Event::Hello {
            version: "0".into(),
            protocol,
            newer_settings: None,
        };
        write_message(&mut answers, &Event::Tray { shown: false }).unwrap();
        write_message(&mut answers, &hello).unwrap();
        answers.extend(service.reader.into_inner());
        service.reader = Cursor::new(answers);
        service
    }
}
