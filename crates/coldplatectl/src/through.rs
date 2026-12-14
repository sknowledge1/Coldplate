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
    MOST_EVENT_LINE, OCTO_SOUND_INPUTS_SINCE, OCTO_SOUND_SINCE, Request, Sample, SoundSource,
    SpeedScaleAction, hex, read_message, write_message,
};
use coldplate_proto::octo::{LedController, Names, Setting, Settings, Status};

use crate::{CommandResult, SERVICE_TIMEOUT, print};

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

impl<R: BufRead, W: io::Write> Service<R, W> {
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

    pub(crate) fn settings(&mut self) -> Result<Settings, Box<dyn Error>> {
        let report = self.held(|event| match event {
            Event::Settings { report } => hex::decode(&report),
            _ => None,
        })?;
        Ok(Settings::from_report(&report)?)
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

    pub(crate) fn device(&mut self) -> Result<(String, Settings, Names), Box<dyn Error>> {
        let (mut serial, mut settings) = (String::new(), None);
        let names = self.held(|event| match event {
            Event::Device {
                device: Some(device),
                ..
            } => {
                serial = device.serial;
                None
            }
            Event::Settings { report } => {
                settings = hex::decode(&report);
                None
            }
            Event::Names { report } if settings.is_some() && !serial.is_empty() => {
                hex::decode(&report)
            }
            _ => None,
        })?;
        let settings = Settings::from_report(&settings.unwrap_or_default())?;
        Ok((serial, settings, Names::from_report(&names)?))
    }

    pub(crate) fn reviewed(&mut self) -> Result<(Review, Settings, Names), Box<dyn Error>> {
        let (mut protocol, mut device, mut settings) = (0, None, None);
        let names = self.held(|event| match event {
            Event::Hello { protocol: number, .. } => {
                protocol = number;
                None
            }
            Event::Device { device: Some(info), .. } => {
                if protocol < coldplate_ipc::OCTO_REVIEW_SINCE {
                    return Some(Err("This service cannot check the reviewed settings and names together. Update and restart the Coldplate service.".to_string()));
                }
                device = Some(info);
                settings = None;
                None
            }
            Event::Settings { report } => {
                settings = hex::decode(&report);
                None
            }
            Event::Names { report } if device.is_some() && settings.is_some() => {
                Some(hex::decode(&report).ok_or_else(|| "Invalid names from service".to_string()))
            }
            _ => None,
        })??;
        let settings = Settings::from_report(&settings.unwrap_or_default())?;
        let names = Names::from_report(&names)?;
        let review = Review::new(&device.ok_or("No OCTO connected")?, &settings, &names);
        Ok((review, settings, names))
    }

    pub(crate) fn ask(&mut self, request: &Request) -> CommandResult {
        write_message(&mut self.writer, request)?;
        let until = Instant::now() + SERVICE_TIMEOUT;
        loop {
            match self.next(until)? {
                Event::Done => return Ok(()),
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
            .and_then(|report| Status::parse(&report).ok());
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
    #[command(about = "Set one controller's screen area. Percentages have one decimal place")]
    Area {
        #[arg(value_parser=clap::value_parser!(u8).range(1..=12))]
        led: u8,
        #[arg(value_parser=["top","bottom","left","right"])]
        edge: String,
        #[arg(long, default_value = "0")]
        start: f64,
        #[arg(long, default_value = "100")]
        end: f64,
        #[arg(long, default_value = "15")]
        depth: f64,
        #[arg(long, default_value = "100")]
        brightness: f64,
        #[arg(long)]
        reverse: bool,
    },
}

pub fn screen(action: Option<ScreenAction>) -> CommandResult {
    use coldplate_ipc::{Edge, ScreenArea};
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
        Some(ScreenAction::Area {
            led,
            edge,
            start,
            end,
            depth,
            brightness,
            reverse,
        }) => {
            let tenths = |value: f64| -> Result<u16, String> {
                if !(0.0..=100.).contains(&value) {
                    return Err(tr("Enter a percentage from 0 to 100."));
                }
                Ok((10. * value).round() as u16)
            };
            let edge = match edge.as_str() {
                "bottom" => Edge::Bottom,
                "left" => Edge::Left,
                "right" => Edge::Right,
                _ => Edge::Top,
            };
            let area = ScreenArea {
                edge,
                start: tenths(start)?,
                end: tenths(end)?,
                depth: tenths(depth)?,
                brightness: tenths(brightness)?,
                reverse,
            };
            service.ask(&Request::SetScreenArea { led, area })
        }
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

pub fn sound(wanted: &[String]) -> CommandResult {
    let mut chosen = Vec::new();
    for item in wanted {
        let parsed = item.split_once('=').and_then(|(led, source)| {
            let key = led.trim().strip_prefix("led")?;
            let (led, input) = key.split_once('.').unwrap_or((key, "1"));
            let input = input.parse::<usize>().ok()?.checked_sub(1)?;
            Some((
                led.parse::<u8>().ok()?,
                input,
                SoundSource::from_key(source.trim())?,
            ))
        });
        chosen.push(parsed.ok_or_else(|| {
            // i18n: error printed by coldplatectl sound; {0} is what was typed. Leave ledN=SOURCE, ledN.M=SOURCE, none, both, left, right and filterN as they are
            trf(
                "{0} is not ledN=SOURCE or ledN.M=SOURCE, with none, both, left, right or filterN as the source.",
                &[&format!("{item:?}")],
            )
        })?);
    }
    let mut service = needed()?;
    write_message(&mut service.writer, &Request::Subscribe)?;
    let until = Instant::now() + SERVICE_TIMEOUT;
    let mut audio = None;
    let mut settings = None;
    let (sources, extra) = loop {
        match service.next(until)? {
            Event::Hello { protocol, .. }
                if protocol < OCTO_SOUND_SINCE
                    || (protocol < OCTO_SOUND_INPUTS_SINCE
                        && chosen.iter().any(|(_, part, _)| *part != 0)) =>
            {
                return Err(tr(
                    "Update and restart the Coldplate service to send sound to the OCTO.",
                )
                .into());
            }
            Event::Service { settings, .. } => audio = Some(settings.audio),
            Event::Settings { report } => {
                settings =
                    hex::decode(&report).and_then(|report| Settings::from_report(&report).ok());
            }
            Event::Device { device: None, .. } => {
                return Err(tr("No OCTO is connected.").into());
            }
            Event::SoundSources { sources, extra } => break (sources, extra),
            Event::Failed { message } => return Err(refusal(&message)),
            _ => {}
        }
    };
    if !chosen.is_empty() {
        let mut requests = Vec::new();
        for (led, part, source) in chosen {
            let controller = LedController::from_number(usize::from(led))
                .ok_or_else(|| trf("There is no LED controller {0}.", &[&led]))?;
            requests.push(if part == 0 {
                Request::SetSoundSource { led, source }
            } else {
                let slot = settings
                    .as_ref()
                    .and_then(|s| s.led_record(controller).known_effect())
                    .and_then(|effect| effect.sound_slots().get(part))
                    .ok_or_else(|| tr("This sound effect has no such input."))?;
                Request::SetSoundInput {
                    led,
                    slot: *slot as u8,
                    source,
                }
            });
        }
        for request in requests {
            service.ask(&request)?;
        }
        return Ok(());
    }
    let audio = audio.unwrap_or_default();
    let mut text = String::new();
    for controller in LedController::all() {
        let Some(effect) = settings
            .as_ref()
            .map(|settings| settings.led_record(controller))
            .filter(|record| record.present())
            .and_then(|record| record.known_effect())
            .filter(|effect| effect.follows_sound())
        else {
            continue;
        };
        for (part, &slot) in effect.sound_slots().iter().enumerate() {
            let source = if slot == 0 {
                sources.get(controller.index()).copied().unwrap_or_default()
            } else if let Some(more) = extra.get(controller.index()) {
                more[slot - 1]
            } else {
                continue;
            };
            write!(text, "led{}", controller.number())?;
            if part > 0 {
                write!(text, ".{}", part + 1)?;
            }
            write!(text, " {} {}", effect.key(), source.key())?;
            if let SoundSource::Filter(_) = source {
                write!(text, " ({})", source.name(&audio.filters))?;
            }
            text.push('\n');
        }
    }
    if text.is_empty() {
        // i18n: printed by coldplatectl sound
        let none = tr("No LED controller of the OCTO has a sound effect.");
        writeln!(text, "{none}")?;
    } else if !audio.enabled {
        // i18n: printed by coldplatectl sound, below the LED controllers with a sound effect
        let note = tr(
            "The audio analysis is off, so the OCTO gets no sound. Switch it on on the Audio and Video page.",
        );
        writeln!(text, "{note}")?;
    }
    print(&text)
}

pub fn hotkey(name: &str) -> CommandResult {
    needed()?.ask(&Request::PressHotkey {
        hotkey: name.to_string(),
    })
}

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum ScaleAction {
    Automatic,
    Manual,
    Reset,
}

pub fn speed_scale(wanted: Option<&str>, action: Option<ScaleAction>) -> CommandResult {
    let mut service = needed()?;
    write_message(&mut service.writer, &Request::Subscribe)?;
    let until = Instant::now() + SERVICE_TIMEOUT;
    let mut settings = None;
    let scales = loop {
        match service.next(until)? {
            Event::Hello { protocol, .. } if protocol < coldplate_ipc::SPEED_SCALES_SINCE => {
                return Err(
                    tr("Update and restart the Coldplate service to use these controls.").into(),
                );
            }
            Event::Settings { report } => {
                settings =
                    hex::decode(&report).and_then(|bytes| Settings::from_report(&bytes).ok());
            }
            Event::SpeedScales { scales } => break scales,
            Event::Failed { message } => return Err(refusal(&message)),
            _ => {}
        }
    };
    if let Some(id) = wanted {
        let scale = scales.get(id).ok_or_else(|| {
            // i18n: error printed by coldplatectl speed-scale; {0} is the ID typed
            trf("There is no speed scale for {0}.", &[&format!("{id:?}")])
        })?;
        if let Some(action) = action {
            return service.ask(&Request::SetSpeedScale {
                key: scale.key.clone(),
                action: match action {
                    ScaleAction::Automatic => SpeedScaleAction::Automatic,
                    ScaleAction::Manual => SpeedScaleAction::Manual,
                    ScaleAction::Reset => SpeedScaleAction::Reset,
                },
            });
        }
    }
    let mut text = String::new();
    for (id, scale) in scales {
        if wanted.is_some_and(|wanted| wanted != id) {
            continue;
        }
        let manual = match (&settings, Source::parse(&id, &[], &[])) {
            (Some(settings), Some(Source::Fan(fan, _))) => {
                settings.get(Setting::ChartMaximumSpeed(fan))
            }
            _ => 0,
        };
        let mode = if scale.automatic {
            tr("Automatic")
        } else {
            tr("Manual")
        };
        let range = match scale.effective(manual) {
            0 => tr("Default chart range"),
            top => trf("0–{} rpm", &[&top]),
        };
        let peak = match scale.peak {
            0 if scale.automatic => tr("Waiting for a sustained speed"),
            0 => tr("No peak recorded"),
            peak => trf("Highest sustained: {} rpm", &[&peak]),
        };
        writeln!(text, "{id}  {mode}  {range}  {peak}")?;
    }
    print(&text)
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
        assert!(service.device().is_err());
    }
}
