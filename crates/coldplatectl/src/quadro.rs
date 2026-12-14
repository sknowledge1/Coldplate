mod backup;
mod feed;
mod rgbpx;
mod service;
pub(crate) mod write;

use backup::{dump, restore};
use feed::feed;
use rgbpx::{effect_copy, single_colour};
use write::{curve, name, set};

use std::error::Error;
use std::fmt::Write as _;
use std::path::PathBuf;

use clap::Subcommand;
use coldplate_device::hidraw;
use coldplate_device::quadro::Quadro;
use coldplate_i18n::{tr, trf};
use coldplate_ipc::quadro;
use coldplate_proto::octo::{Hsv, LedRecord};
use coldplate_proto::quadro::{
    Coolant, FACTORY_FLOW_PULSES, Fan, FlowSensorChoice, LedController, Lighting, NameSlot,
    Setting, SingleColour, Status,
};
use coldplate_proto::versions;

use crate::before_write::{Monitoring, open_refused};
use crate::{
    Access, CommandResult, Keep, STATUS_TIMEOUT, aquaero_for_quadro_present, firmware_note, print,
    unknown_setup_bits,
};

const UNTESTED: &str = "Note: Coldplate has read a real QUADRO, but has not yet written to one.\n";

#[derive(Subcommand)]
pub enum Command {
    #[command(
        about = "Show saved software sensors or preview soft1=ID from coldplatectl values, or soft1=off"
    )]
    Feed {
        #[arg(help = "soft1 to soft16, an equals sign, then a local temperature ID or off")]
        assignment: Option<String>,
        #[arg(
            long,
            default_value_t = 1.0,
            help = "Multiply the input by this factor (0.001 to 10)"
        )]
        scale: f64,
        #[arg(
            long,
            default_value_t = 0.0,
            allow_negative_numbers = true,
            help = "Add this many degrees after multiplying (-327.66 to 327.66)"
        )]
        offset: f64,
        #[arg(
            long,
            requires = "assignment",
            help = "Save the change and let the service replace all 16 readings. Check pump and fallback power first"
        )]
        apply: bool,
    },
    #[command(about = "Print the current readings of the connected QUADRO")]
    Status,
    #[command(about = "Print the settings and names stored on the QUADRO")]
    Get {
        #[arg(help = "Only print entries whose name contains this text")]
        filter: Option<String>,
    },
    #[command(
        about = "Preview adding or removing a single-colour RGBpx controller through the service"
    )]
    SingleColour {
        #[arg(value_parser = led_slot, help = "RGBpx controller number (1 to 8)")]
        slot: LedController,
        #[arg(value_parser = ["on", "off"], help = "Add to an empty slot or clear a single colour")]
        state: String,
        #[arg(long, value_parser = clap::value_parser!(u8).range(1..=90), help = "First LED (1 to 90), for on only")]
        first: Option<u8>,
        #[arg(long, value_parser = clap::value_parser!(u8).range(1..=90), help = "Number of LEDs (1 to 90), for on only")]
        count: Option<u8>,
        #[arg(long, value_parser = parse_colour, help = "Quoted '#RRGGBB', for on only")]
        colour: Option<Hsv>,
        #[arg(long, help = "Write and save the change after a fresh review")]
        apply: bool,
    },
    #[command(
        about = "Preview copying a single-colour RGBpx controller to an empty slot through the service"
    )]
    DuplicateSingleColour {
        #[arg(value_parser = led_slot, help = "Single-colour controller number (1 to 8)")]
        source: LedController,
        #[arg(value_parser = led_slot, help = "Empty controller number (1 to 8)")]
        destination: LedController,
        #[arg(long, help = "Write and save the copy after a fresh review")]
        apply: bool,
    },
    #[command(
        about = "Preview copying a colour switch or animation to an empty RGBpx slot through the service"
    )]
    DuplicateEffect {
        #[arg(value_parser = led_slot, help = "Controller number (1 to 8) holding a colour switch or animation")]
        source: LedController,
        #[arg(value_parser = led_slot, help = "Empty controller number (1 to 8)")]
        destination: LedController,
        #[arg(long, value_parser = clap::value_parser!(u8).range(1..=90), help = "First LED of the copy (1 to 90). Defaults to the source's first LED")]
        first: Option<u8>,
        #[arg(long, value_parser = clap::value_parser!(u8).range(1..=90), help = "Number of LEDs in the copy (1 to 90). Defaults to the source's count")]
        count: Option<u8>,
        #[arg(long, help = "Write and save the copy after a fresh review")]
        apply: bool,
    },
    #[command(
        about = "Preview clearing a colour switch or animation that another RGBpx slot also holds"
    )]
    RemoveEffect {
        #[arg(value_parser = led_slot, help = "Controller number (1 to 8)")]
        slot: LedController,
        #[arg(long, help = "Write and save the change after a fresh review")]
        apply: bool,
    },
    #[command(
        about = "Preview replacing a fan's 16 curve points and startup temperature with ones made from two temperatures and two powers, as Automatic Setup does in the window"
    )]
    Curve {
        #[arg(value_parser = fan_output, help = "Fan output (1 to 4)")]
        fan: Fan,
        #[arg(long, value_parser = curve_temperature, allow_negative_numbers = true, help = "Temperature of point 1 in °C (-20 to 109)")]
        from: i32,
        #[arg(long, value_parser = curve_temperature, allow_negative_numbers = true, help = "Temperature near point 16 in °C, at least 1 above --from. The 15 steps are rounded to 0.1 K, so point 16 lands within 0.8 of this, and no higher than 110")]
        to: i32,
        #[arg(long, value_parser = curve_power, help = "Power at point 1 in % (0 to 100)")]
        low: i32,
        #[arg(long, value_parser = curve_power, help = "Power at point 16 in % (0 to 100)")]
        high: i32,
        #[arg(long, default_value_t = 0, allow_negative_numbers = true, value_parser = clap::value_parser!(i32).range(-30..=30), help = "0 is a straight line. Above 0 the curve rises late, below 0 early (-30 to 30)")]
        shape: i32,
        #[arg(
            long,
            help = "Write and save the curve after the same checks as set. The mode stays as it is"
        )]
        apply: bool,
        #[arg(long, help = "Allow points that could run a pump below 20 %")]
        force: bool,
    },
    #[command(
        about = "Change settings, for example: fan4.mode=power-preset fan4.power=25 Change aquabus.address to 28 or 29 separately, after checking the bus and dependent outputs"
    )]
    Set {
        #[arg(required = true, value_name = "NAME=VALUE")]
        changes: Vec<String>,
        #[arg(
            long,
            help = "Do not make the device keep the change across a power loss"
        )]
        no_save: bool,
        #[arg(long, help = "Allow values that could run a pump below 20 %")]
        force: bool,
        #[arg(
            long,
            help = "Write without first keeping a copy of the settings read from the device in Coldplate's folder"
        )]
        no_keep: bool,
    },
    #[command(
        about = "Change stored names, for example: fan1=\"Rear fan\". Names are always saved"
    )]
    Name {
        #[arg(required = true, value_name = "SLOT=TEXT")]
        names: Vec<String>,
        #[arg(
            long,
            help = "Write without first keeping a copy of the names read from the device in Coldplate's folder"
        )]
        no_keep: bool,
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
        Command::Feed {
            assignment,
            scale,
            offset,
            apply,
        } => feed(serial, assignment.as_deref(), scale, offset, apply),
        Command::Get { filter } => get(serial, filter.as_deref()),
        Command::SingleColour {
            slot,
            state,
            first,
            count,
            colour,
            apply,
        } => {
            let single = match (state.as_str(), first, count, colour) {
                ("off", None, None, None) => None,
                ("off", ..) => return Err("off takes no --first, --count or --colour".into()),
                ("on", Some(first), Some(count), Some(colour)) => {
                    if first - 1 + count > 90 {
                        return Err("the range must fit within LEDs 1 to 90".into());
                    }
                    Some(SingleColour {
                        first_led: first - 1,
                        led_count: count,
                        colour,
                    })
                }
                _ => return Err("on requires --first, --count and --colour '#RRGGBB'".into()),
            };
            single_colour(serial, slot, ColourEdit::Set(single), apply)
        }
        Command::DuplicateSingleColour {
            source,
            destination,
            apply,
        } => single_colour(serial, destination, ColourEdit::Duplicate(source), apply),
        Command::DuplicateEffect {
            source,
            destination,
            first,
            count,
            apply,
        } => effect_copy(
            serial,
            destination,
            Some(EffectSource {
                source,
                first,
                count,
            }),
            apply,
        ),
        Command::RemoveEffect { slot, apply } => effect_copy(serial, slot, None, apply),
        Command::Curve {
            fan,
            from,
            to,
            low,
            high,
            shape,
            apply,
            force,
        } => curve(
            serial,
            fan,
            to,
            &quadro::made_curve(fan, from, to, low, high, shape)?,
            apply,
            force,
        ),
        Command::Set {
            changes,
            no_save,
            force,
            no_keep,
        } => set(
            serial,
            &changes,
            !no_save,
            force,
            Keep::unless(no_keep),
            None,
        ),
        Command::Name { names, no_keep } => name(serial, &names, Keep::unless(no_keep)),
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
        "QUADRO on {}, firmware {}{}",
        device.path().display(),
        status.firmware,
        firmware_note(&versions::QUADRO, status.firmware)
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
        if let Some(temperature) = sensor
            && status.software_units[index] == 3
        {
            writeln!(
                text,
                "Software sensor {:2}: {:6.2} °C",
                index + 1,
                temperature.celsius()
            )?;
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

fn known_flow_sensor(pulses: i32) -> Option<FlowSensorChoice> {
    u16::try_from(pulses)
        .ok()
        .and_then(|pulses| FlowSensorChoice::from_pulses(pulses, false))
}

fn flow_sensor(pulses: i32) -> String {
    let Some(choice) = known_flow_sensor(pulses) else {
        if pulses == i32::from(FACTORY_FLOW_PULSES) {
            // i18n: coldplatectl quadro get, the value of flow.sensor when the flow pulses per litre are the factory value
            return tr("factory value");
        }
        // i18n: coldplatectl quadro get, the value of flow.sensor when the flow pulses per litre match no flow sensor Coldplate knows
        return tr("not a known sensor's rate");
    };
    let coolant = match choice.coolant {
        Coolant::DpUltra => String::from("DP Ultra"),
        // i18n: a coolant; "DP Ultra" is the name of another one
        Coolant::Water => tr("Water"),
    };
    let mut text = format!("{}, {coolant}", choice.sensor.name());
    if choice.sensor.minds_fittings() {
        let fittings = if choice.small_fittings {
            // i18n: fittings of the flow sensor
            tr("Inner diameter of 7 mm or less")
        } else {
            // i18n: fittings of the flow sensor
            tr("Inner diameter over 7 mm")
        };
        text.push_str(", ");
        text.push_str(&fittings);
    }
    // i18n: coldplatectl quadro get, where {0} names the sensor, coolant and any fittings that match the stored pulses per litre
    trf("{0} (OCTO rate, unverified on QUADRO)", &[&text])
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
    if wanted("flow.sensor") {
        let pulses = settings.get(Setting::FlowPulsesPerLitre);
        writeln!(text, "flow.sensor = {}", flow_sensor(pulses))?;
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

fn fan_output(text: &str) -> Result<Fan, &'static str> {
    text.parse()
        .ok()
        .and_then(Fan::from_number)
        .ok_or("choose a fan from 1 to 4")
}

fn curve_temperature(text: &str) -> Result<i32, String> {
    exact(text, Setting::StartupTemperature)
}

fn curve_power(text: &str) -> Result<i32, String> {
    exact(text, Setting::PowerPreset)
}

fn exact(text: &str, setting: fn(Fan) -> Setting) -> Result<i32, String> {
    let fan = Fan::new(0).ok_or("the QUADRO has no fan 1")?;
    setting(fan).parse(text).map_err(|error| error.to_string())
}

fn led_slot(text: &str) -> Result<LedController, &'static str> {
    text.parse()
        .ok()
        .and_then(LedController::from_number)
        .ok_or("choose a slot from 1 to 8")
}

fn parse_colour(text: &str) -> Result<Hsv, &'static str> {
    let bytes = text.strip_prefix('#').and_then(coldplate_ipc::hex::decode);
    match bytes.as_deref() {
        Some(&[r, g, b]) => Ok(Hsv::from_rgb(r, g, b)),
        _ => Err("use a colour such as '#FF8000'"),
    }
}

enum ColourEdit {
    Set(Option<SingleColour>),
    Duplicate(LedController),
}

struct EffectSource {
    source: LedController,
    first: Option<u8>,
    count: Option<u8>,
}
