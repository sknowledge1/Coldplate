mod backup;
pub(crate) mod write;

use backup::{dump, restore};

use std::error::Error;
use std::fmt::Write as _;
use std::path::PathBuf;

use clap::Subcommand;
use coldplate_device::hidraw;
use coldplate_device::quadro::Quadro;
use coldplate_i18n::{tr, trf};
use coldplate_ipc::quadro;
use coldplate_proto::octo::LedRecord;
use coldplate_proto::quadro::{LedController, Lighting, NameSlot, Setting, Status};
use coldplate_proto::versions;

use crate::before_write::{Monitoring, open_refused};
use crate::{
    Access, CommandResult, Keep, STATUS_TIMEOUT, aquaero_for_quadro_present, print,
    unknown_setup_bits,
};

const UNTESTED: &str = "Note: Coldplate has read a real QUADRO, but has not yet written to one.\n";

#[derive(Subcommand)]
pub enum Command {
    #[command(about = "Print the current readings of the connected QUADRO")]
    Status,
    #[command(about = "Print the settings and names stored on the QUADRO")]
    Get {
        #[arg(help = "Only print entries whose name contains this text")]
        filter: Option<String>,
    },
    #[command(about = "Save the raw reports and a Coldplate settings backup to a folder")]
    Dump {
        #[arg(help = "Folder to write the reports into; created if missing")]
        dir: PathBuf,
    },
    #[command(about = "Compare a QUADRO backup or restore a Coldplate backup or raw report")]
    Restore {
        #[arg(
            help = "Coldplate JSON, raw settings (feature-03.bin) or Windows XML (comparison only)"
        )]
        file: PathBuf,
        #[arg(
            long,
            help = "Actually write; without this the changes are only listed"
        )]
        apply: bool,
        #[arg(
            long,
            help = "Do not make the device keep the change across a power loss"
        )]
        no_save: bool,
        #[arg(long, help = "Allow values that could run a pump below 20 %")]
        force: bool,
        #[arg(
            long,
            help = "Use the file’s aquabus address if nothing else differs (raw report only)"
        )]
        file_address: bool,
        #[arg(
            long,
            help = "Write bytes Coldplate does not know from a file that is not this QUADRO's own dump (raw report only)"
        )]
        unknown_bytes: bool,
        #[arg(
            long,
            help = "Write without first keeping a copy of the settings read from the device in Coldplate's folder"
        )]
        no_keep: bool,
    },
}

impl Command {
    pub(super) fn writes(&self) -> bool {
        match self {
            Self::Restore { apply, .. } => *apply,
            Self::Status | Self::Get { .. } | Self::Dump { .. } => false,
        }
    }
}

#[derive(Clone, Copy)]
struct RestoreFlags {
    apply: bool,
    save: bool,
    force: bool,
    file_address: bool,
    unknown_bytes: bool,
    keep: Keep,
}

pub fn run(command: Command, serial: Option<&str>) -> CommandResult {
    match command {
        Command::Status => status(serial),
        Command::Get { filter } => get(serial, filter.as_deref()),
        Command::Dump { dir } => dump(serial, &dir),
        Command::Restore {
            file,
            apply,
            no_save,
            force,
            file_address,
            unknown_bytes,
            no_keep,
        } => restore(
            serial,
            &file,
            RestoreFlags {
                apply,
                save: !no_save,
                force,
                file_address,
                unknown_bytes,
                keep: Keep::unless(no_keep),
            },
        ),
    }
}

pub(crate) fn selected(serial: Option<&str>) -> Result<hidraw::Found, Box<dyn Error>> {
    let mut candidates = hidraw::nodes(coldplate_proto::quadro::USB_VENDOR_ID)?
        .into_iter()
        .filter(|d| {
            d.product_id == coldplate_proto::quadro::USB_PRODUCT_ID
                && serial.is_none_or(|s| d.serial == s)
        });
    let Some(found) = candidates.next() else {
        return Err(if serial.is_some() {
            "no QUADRO matches that serial number"
        } else {
            "no QUADRO is connected"
        }
        .into());
    };
    if candidates.next().is_some() {
        return Err("more than one QUADRO matches. Select a unique device with coldplatectl quadro --serial NUMBER".into());
    }
    Ok(found)
}

fn open(serial: Option<&str>, access: Access) -> Result<Quadro, Box<dyn Error>> {
    let found = selected(serial)?;
    let mut device = open_selected(&found, access)?;
    if serial.is_some() || access == Access::ReadWrite {
        verify(&mut device, &found)?;
    }
    Ok(device)
}

fn open_selected(found: &hidraw::Found, access: Access) -> Result<Quadro, Box<dyn Error>> {
    let node = found
        .node
        .as_ref()
        .ok_or("the selected QUADRO has no hidraw device file")?;
    let device = match access {
        Access::ReadOnly => Quadro::open_read_only(node),
        Access::ReadWrite => Quadro::open_read_write(node),
    }
    .map_err(|error| open_refused(node, &error, Monitoring::Quadro))?;
    Ok(device)
}

fn verify(device: &mut Quadro, found: &hidraw::Found) -> Result<Status, Box<dyn Error>> {
    let status = device.read_status(STATUS_TIMEOUT)?;
    let (first, second) = status.serial;
    if found.serial != format!("{first:05}-{second:05}")
        || !matches!(
            versions::of_firmware(status.firmware),
            versions::Look::Running(_)
        )
    {
        return Err("the QUADRO did not confirm its USB serial number and running firmware".into());
    }
    Ok(status)
}

fn status(serial: Option<&str>) -> CommandResult {
    let mut device = open(serial, Access::ReadOnly)?;
    let status = device.read_status(STATUS_TIMEOUT)?;

    let mut text = String::new();
    writeln!(
        text,
        "QUADRO on {}, firmware {}",
        device.path().display(),
        status.firmware
    )?;
    for (index, sensor) in status.temperatures.iter().enumerate() {
        if let Some(temperature) = sensor {
            writeln!(
                text,
                "Temperature {}:      {:6.2} °C",
                index + 1,
                temperature.celsius()
            )?;
        }
    }
    for (index, sensor) in status.software_sensors.iter().enumerate() {
        let code = status.software_units[index];
        match sensor {
            Some(temperature) if code == 3 => writeln!(
                text,
                "Software sensor {:2}: {:6.2} °C",
                index + 1,
                temperature.celsius()
            )?,
            Some(value) if coldplate_ipc::quadro::shown_as(code).is_some() => writeln!(
                text,
                "Software sensor {:2}: {}",
                index + 1,
                coldplate_ipc::values::held_text(value.0, code)
            )?,
            _ => {}
        }
    }
    writeln!(
        text,
        "Flow:              {:6.1} l/h",
        f64::from(status.flow_decilitres_per_hour) / 10.0
    )?;
    // i18n: coldplatectl quadro status; {0} is the voltage of the 12 V supply, such as " 12.05". Keep the spaces: they line the values up
    let supply = trf(
        "Supply:            {0} V",
        &[&format!(
            "{:6.2}",
            f64::from(status.supply_centivolts) / 100.0
        )],
    );
    writeln!(text, "{supply}")?;
    for (index, fan) in status.fans.iter().enumerate() {
        write!(
            text,
            "Fan {}: {:5} rpm  {:6.2} %  {:5.2} V  {:5.3} A  {:5.2} W",
            index + 1,
            fan.rpm,
            f64::from(fan.power_centipercent) / 100.0,
            f64::from(fan.voltage_centivolts) / 100.0,
            f64::from(fan.current_milliamps) / 1000.0,
            f64::from(fan.power_centiwatts) / 100.0
        )?;
        if let Some(output) = fan.controller_centipercent {
            // i18n: coldplatectl quadro status, after a fan's readings; {0} is what its controller asks for, in %, before the minimum and maximum power apply
            let controller = trf(
                "  controller {0} %",
                &[&format!("{:6.2}", f64::from(output) / 100.0)],
            );
            text.push_str(&controller);
        }
        text.push('\n');
    }
    if let Some(profile) = status.profile {
        // i18n: coldplatectl quadro status; {0} is the number of the profile the device uses
        writeln!(text, "{}", trf("Active profile:    {0}", &[&profile]))?;
    }
    if status
        .fans
        .iter()
        .any(|fan| fan.controller_centipercent.is_some())
        && aquaero_for_quadro_present()
    {
        // i18n: coldplatectl quadro status, below the readings; aquabus is the name of a connection between devices
        let note = tr(
            "Note: an aquaero is connected too. If the QUADRO is connected to it by aquabus, the \
             QUADRO's outputs need not follow these controller values.",
        );
        writeln!(text, "{note}")?;
    }
    print(&text)
}

fn shown(setting: Setting, raw: i32) -> String {
    match setting.unit() {
        "" => setting.format(raw),
        unit => format!("{} {unit}", setting.format(raw)),
    }
}

fn overlap_notes(notes: Vec<String>) -> String {
    let mut text = String::new();
    for line in notes {
        let _ = writeln!(text, "{line}");
    }
    text
}

fn effect_name(record: &LedRecord) -> String {
    match record.effect {
        0 => "unused".to_string(),
        1 => "single-colour".to_string(),
        0x12 => "colour-switch".to_string(),
        code => match Lighting::of(record) {
            Some(Lighting::RotatingRainbow) => "rotating-rainbow".into(),
            Some(Lighting::Blinking { .. }) => "blinking".into(),
            Some(Lighting::Scanner) => "scanner".into(),
            Some(Lighting::ColourSequence) => "colour-sequence".into(),
            _ => Lighting::foreign(code)
                .map_or_else(|| format!("unknown ({code})"), |e| e.key().into()),
        },
    }
}

fn get(serial: Option<&str>, filter: Option<&str>) -> CommandResult {
    let device = open(serial, Access::ReadOnly)?;
    let settings = device.read_settings()?;
    let wanted = |key: &str| filter.is_none_or(|filter| key.contains(filter));
    let mut text = String::new();
    let mut ranges = Vec::new();
    for led in LedController::all() {
        let key = format!("rgbpx.led{}", led.number());
        let record = settings.led(led);
        if wanted(&format!("{key}.effect")) {
            writeln!(text, "{key}.effect = {}", effect_name(&record))?;
        }
        if record.effect != 0
            && ["effect", "first-led", "led-count"]
                .iter()
                .any(|field| wanted(&format!("{key}.{field}")))
        {
            ranges.push(led);
        }
        if record.effect == 0x12 && wanted(&format!("{key}.range")) {
            writeln!(
                text,
                "{key}.range = {}..{}",
                record.speed.from, record.speed.to
            )?;
        }
        if record.effect == 0x12 && record.source == 4 && wanted(&format!("{key}.source")) {
            writeln!(text, "{key}.source = flow")?;
        }
    }
    text.push_str(&overlap_notes(quadro::overlaps(&settings, ranges)));
    for setting in Setting::all().into_iter().filter(|s| settings.supports(*s)) {
        let key = setting.to_string();
        if wanted(&key) {
            writeln!(text, "{key} = {}", shown(setting, settings.get(setting)))?;
        }
        if let Setting::StartBoost(fan) = setting
            && (wanted(&key) || wanted(&Setting::HoldMinimumPower(fan).to_string()))
            && let Some(line) = unknown_setup_bits(fan.number(), settings.unknown_setup_bits(fan))
        {
            writeln!(text, "{line}")?;
        }
    }
    if wanted("aquabus.address") {
        writeln!(text, "aquabus.address = {}", settings.aquabus_address())?;
    }
    match device.read_names() {
        Ok(names) => {
            for slot in NameSlot::all() {
                let key = format!("name.{slot}");
                if wanted(&key) {
                    writeln!(text, "{key} = {:?}", names.get(slot))?;
                }
            }
        }
        Err(error) => {
            // i18n: coldplatectl quadro get, after the settings; {0} is the reason
            writeln!(text, "{}", trf("The names cannot be read: {0}", &[&error]))?;
        }
    }
    print(&text)
}
