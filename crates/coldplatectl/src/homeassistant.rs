use std::error::Error;
use std::io::{BufRead, Write};
use std::process::ExitCode;
use std::time::Instant;

use clap::{Subcommand, ValueEnum};
use coldplate_i18n::{tr, trf};
use coldplate_ipc::{Event, HOME_ASSISTANT_SINCE, HomeAssistantSwitches, Request, write_message};

use crate::{CommandResult, SERVICE_TIMEOUT, Service, print, refusal, through};
use coldplate_ipc::assistant::RemoteValue;

#[derive(Subcommand)]
pub enum Command {
    #[command(about = "Let Home Assistant choose the marked profiles and input values")]
    Control {
        #[arg(value_enum)]
        switch: Switch,
    },
    #[command(about = "Accept readings for the declared values")]
    Values {
        #[arg(value_enum)]
        switch: Switch,
    },
    #[command(about = "Announce the service on the local network")]
    Announce {
        #[arg(value_enum)]
        switch: Switch,
    },
    #[command(about = "Allow or withdraw one global profile")]
    Profile {
        number: u8,
        #[arg(value_enum)]
        switch: Switch,
    },
    #[command(about = "Allow or withdraw one input value by its ID")]
    Input {
        id: String,
        #[arg(value_enum)]
        switch: Switch,
    },
    #[command(about = "Put an input back at its startup value")]
    ResetInput { id: String },
    #[command(about = "Add or replace a reading from Home Assistant")]
    Source {
        id: String,
        name: String,
        #[arg(long, default_value = "celsius")]
        unit: String,
        #[arg(long, allow_hyphen_values = true, default_value = "-20")]
        min: f64,
        #[arg(long, allow_hyphen_values = true, default_value = "60")]
        max: f64,
        #[arg(long, default_value = "90")]
        age: u16,
    },
    #[cfg(feature = "bench")]
    #[command(about = "Supply one reading locally with the same limits and expiry")]
    Feed {
        id: String,
        #[arg(allow_hyphen_values = true)]
        value: f64,
        #[arg(long, default_value = "celsius")]
        unit: String,
    },
    #[command(about = "Remove a reading and forget its last value")]
    RemoveSource { id: String },
    #[command(about = "Make the Water minus room virtual sensor from a declared room value")]
    WaterMinusRoom {
        room: String,
        #[arg(long, default_value = "1")]
        water: u8,
    },
    #[command(
        about = "Switch the Home Assistant API on. The first time, the service makes the key Home Assistant pairs with"
    )]
    On,
    #[command(about = "Switch the Home Assistant API off. The key is kept")]
    Off,
    #[command(about = "Make a new key. Home Assistant has to be paired again")]
    NewKey,
    #[command(about = "Print the pairing string to paste into Home Assistant. It holds the key")]
    Pairing,
    #[command(
        about = "Print the switches, the port, the addresses, when the key was made and when Home Assistant was last heard. Prints no key. Exit status 2: the service does not run"
    )]
    Status,
    #[command(
        about = "Let Home Assistant in from other private networks too, not only from this computer's own"
    )]
    OtherNetworks {
        #[arg(value_enum)]
        switch: Switch,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Switch {
    On,
    Off,
}

struct Shown {
    protocol: u32,
    settings: HomeAssistantSwitches,
    port: u16,
    addresses: Vec<String>,
    key_made: Option<u64>,
    heard: Option<u64>,
    heard_from: Option<String>,
    public: bool,
    problem: Option<String>,
}

pub fn run(command: Command) -> CommandResult {
    let mut service = through::needed()?;
    let shown = reached(&mut service)??;
    let mut settings = shown.settings;
    let access = &mut settings.access;
    let widening = matches!(
        command,
        Command::Control { switch: Switch::On } | Command::Values { switch: Switch::On }
    );
    let setting = match command {
        Command::Status
        | Command::On
        | Command::Off
        | Command::OtherNetworks { .. }
        | Command::NewKey
        | Command::Pairing => false,
        _ if shown.protocol < coldplate_ipc::HOME_CONTROL_SINCE => {
            return Err(
                tr("Update and restart the Coldplate service to use these controls.").into(),
            );
        }
        Command::Control { switch } => {
            access.control = matches!(switch, Switch::On);
            true
        }
        Command::Values { switch } => {
            access.values = matches!(switch, Switch::On);
            true
        }
        Command::Announce { switch } => {
            access.announce = matches!(switch, Switch::On);
            true
        }
        Command::Profile { number, switch } => {
            if matches!(switch, Switch::On) {
                access.profiles.insert(number);
            } else {
                access.profiles.remove(&number);
            }
            true
        }
        Command::Input { ref id, switch } => {
            if matches!(switch, Switch::On) {
                access.inputs.insert(id.clone());
            } else {
                access.inputs.remove(id);
            }
            true
        }
        #[cfg(feature = "bench")]
        Command::Feed { id, value, unit } => {
            if !value.is_finite() {
                return Err(tr("The reading must be a number.").into());
            }
            let unit = serde_json::from_value(serde_json::Value::String(unit))?;
            return service.ask(&Request::SupplyHomeAssistantValue {
                id,
                reading: coldplate_ipc::assistant::Reading { value, unit },
            });
        }
        Command::ResetInput { id } => return service.ask(&Request::ResetHomeAssistantInput { id }),
        Command::WaterMinusRoom { room, water } => {
            return service.ask(&Request::MakeWaterDifference { room, water });
        }
        Command::Source {
            ref id,
            ref name,
            ref unit,
            min,
            max,
            age,
        } => {
            if !min.is_finite() || !max.is_finite() {
                return Err(tr("The limits must be numbers.").into());
            }
            let unit = serde_json::from_value(serde_json::Value::String(unit.clone()))?;
            access.sources.retain(|source| source.id != *id);
            access.sources.push(RemoteValue {
                id: id.clone(),
                name: name.clone(),
                unit,
                age,
                min_hundredths: (min * 100.0).round() as i64,
                max_hundredths: (max * 100.0).round() as i64,
            });
            true
        }
        Command::RemoveSource { ref id } => {
            access.sources.retain(|source| source.id != *id);
            true
        }
    };
    if setting {
        if widening {
            print(&format!(
                "{}\n",
                tr(
                    "Anyone with the pairing key can use the new permissions. Make a new key if anyone else has it."
                )
            ))?;
        }
        return service.ask(&Request::SetHomeAssistant { settings });
    }
    match command {
        Command::Status => Ok(()),
        Command::On | Command::Off => {
            let settings = HomeAssistantSwitches {
                on: matches!(command, Command::On),
                ..settings
            };
            service.ask(&Request::SetHomeAssistant { settings })
        }
        Command::OtherNetworks { switch } => {
            let settings = HomeAssistantSwitches {
                other_networks: matches!(switch, Switch::On),
                ..settings
            };
            service.ask(&Request::SetHomeAssistant { settings })
        }
        Command::NewKey => {
            service.ask(&Request::NewHomeAssistantKey)?;
            // i18n: printed by coldplatectl homeassistant new-key
            let line = tr("A new key was made. Pair Home Assistant again.");
            print(&format!("{line}\n"))
        }
        Command::Pairing => {
            let pairing = pairing(&mut service)?;
            print(&format!("{pairing}\n"))
        }
        _ => Ok(()),
    }
}

fn reached<R: BufRead, W: Write>(
    service: &mut Service<R, W>,
) -> Result<Result<Shown, Box<dyn Error>>, Box<dyn Error>> {
    write_message(&mut service.writer, &Request::Subscribe)?;
    let until = Instant::now() + SERVICE_TIMEOUT;
    let mut greeted = false;
    let mut version = 0;
    loop {
        match service.next(until)? {
            Event::Hello { protocol, .. } if protocol < HOME_ASSISTANT_SINCE => {
                // i18n: error printed by coldplatectl homeassistant
                return Ok(Err(tr(
                    "the Coldplate service that runs is older and has no Home Assistant API. Restart it after the update.",
                )
                .into()));
            }
            Event::Hello { protocol, .. } => {
                version = protocol;
                greeted = true;
            }
            Event::DeviceProblem { message, .. } if !greeted => {
                // i18n: error printed by coldplatectl homeassistant; {0} says why the service waits
                return Ok(Err(trf(
                    "the Coldplate service waits and does nothing yet: {0}",
                    &[&message],
                )
                .into()));
            }
            Event::Failed { message } => return Ok(Err(refusal(&message))),
            Event::HomeAssistant {
                settings,
                port,
                addresses,
                key_made,
                heard,
                heard_from,
                public,
                problem,
            } if greeted => {
                return Ok(Ok(Shown {
                    protocol: version,
                    settings,
                    port,
                    addresses,
                    key_made,
                    heard,
                    heard_from,
                    public,
                    problem,
                }));
            }
            _ => {}
        }
    }
}

fn pairing<R: BufRead, W: Write>(service: &mut Service<R, W>) -> Result<String, Box<dyn Error>> {
    write_message(&mut service.writer, &Request::HomeAssistantPairing)?;
    let until = Instant::now() + SERVICE_TIMEOUT;
    let mut given = None;
    loop {
        match service.next(until)? {
            Event::HomeAssistantPairing { pairing } => given = Some(pairing),
            Event::Done => {
                return given.ok_or_else(|| {
                    // i18n: error printed by coldplatectl homeassistant pairing
                    tr("the Coldplate service gave no pairing string.").into()
                });
            }
            Event::Failed { message } => return Err(refusal(&message)),
            _ => {}
        }
    }
}

fn local_time(seconds: u64) -> String {
    i64::try_from(seconds)
        .ok()
        .and_then(|seconds| chrono::DateTime::from_timestamp(seconds, 0))
        .map_or_else(
            || seconds.to_string(),
            |time| {
                time.with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M")
                    .to_string()
            },
        )
}

fn lines(shown: Shown) -> Vec<String> {
    let mut lines = vec![if shown.settings.on {
        // i18n: printed by coldplatectl homeassistant status
        tr("Home Assistant is switched on.")
    } else {
        // i18n: printed by coldplatectl homeassistant status
        tr("Home Assistant is switched off.")
    }];
    lines.push(if shown.settings.other_networks {
        // i18n: printed by coldplatectl homeassistant status
        tr("It is let in from other private networks too.")
    } else {
        // i18n: printed by coldplatectl homeassistant status
        tr("It is let in from this computer's own networks only.")
    });
    if shown.protocol >= coldplate_ipc::HOME_CONTROL_SINCE {
        let a = &shown.settings.access;
        for (label, enabled) in [
            ("control", a.control),
            ("values", a.values),
            ("announce", a.announce),
        ] {
            lines.push(format!("{label} = {}", if enabled { "on" } else { "off" }));
        }
        for n in &a.profiles {
            lines.push(format!("profile {n}"));
        }
        for id in &a.inputs {
            lines.push(format!("input {id}"));
        }
        for source in &a.sources {
            lines.push(format!(
                "host/{}  {}  {} … {} {}  {} s",
                source.host_id(),
                source.name,
                source.min_hundredths as f64 / 100.0,
                source.max_hundredths as f64 / 100.0,
                source.unit.symbol(),
                source.age
            ));
        }
        lines.extend(shown.settings.activity);
    }
    if !shown.settings.name.is_empty() {
        // i18n: printed by coldplatectl homeassistant status; {0} is the name the owner gave
        lines.push(trf("Name in Home Assistant: {0}", &[&shown.settings.name]));
    }
    // i18n: printed by coldplatectl homeassistant status; {0} is a port number
    lines.push(trf("Port: {0}", &[&shown.port]));
    if shown.settings.on && shown.addresses.is_empty() {
        // i18n: printed by coldplatectl homeassistant status
        lines.push(tr(
            "No address of this computer in its own network is known.",
        ));
    } else if shown.settings.on {
        // i18n: printed by coldplatectl homeassistant status; {0} is a list of network addresses
        lines.push(trf("Addresses: {0}", &[&shown.addresses.join(", ")]));
    }
    lines.push(match shown.key_made {
        // i18n: printed by coldplatectl homeassistant status; {0} is a date and time
        Some(made) => trf("The key was made {0}.", &[&local_time(made)]),
        // i18n: printed by coldplatectl homeassistant status
        None => tr("No key was made yet."),
    });
    lines.push(match (shown.heard, shown.heard_from) {
        // i18n: printed by coldplatectl homeassistant status; {0} is a date and time, {1} a network address
        (Some(heard), Some(from)) => trf(
            "Home Assistant was last heard {0} from {1}.",
            &[&local_time(heard), &from],
        ),
        // i18n: printed by coldplatectl homeassistant status; {0} is a date and time
        (Some(heard), None) => trf("Home Assistant was last heard {0}.", &[&local_time(heard)]),
        // i18n: printed by coldplatectl homeassistant status
        (None, _) => tr("Home Assistant was not heard from since the service started."),
    });
    if shown.public {
        // i18n: printed by coldplatectl homeassistant status
        lines.push(tr(
            "This computer has a public address. Coldplate does not listen on it. Keep the port private and do not forward it on the router.",
        ));
    }
    lines.extend(shown.problem);
    // i18n: printed by coldplatectl homeassistant status
    lines.push(tr("The firewall was not checked."));
    lines
}

pub fn status() -> ExitCode {
    let mut service = match through::connect() {
        Ok(Some((service, _))) => service,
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
    let shown = match reached(&mut service) {
        Ok(Ok(shown)) => shown,
        Ok(Err(refused)) => {
            eprintln!("coldplatectl: {refused}");
            return ExitCode::FAILURE;
        }
        Err(error) => {
            eprintln!("coldplatectl: {error}");
            return ExitCode::from(2);
        }
    };
    match print(&format!("{}\n", lines(shown).join("\n"))) {
        Err(error) if !error.is::<crate::OutputClosed>() => {
            eprintln!("coldplatectl: {error}");
            ExitCode::FAILURE
        }
        _ => ExitCode::SUCCESS,
    }
}
