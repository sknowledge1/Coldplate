use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use clap::Subcommand;
use coldplate_device::hidraw;
use coldplate_device::quadro::{Quadro, SAVE_DELAY};
use coldplate_i18n::{tr, trf};
use coldplate_ipc::quadro::{self, AquabusReview, EffectCopy, SlotChange, Target};
use coldplate_ipc::{Event, Request, SeenDevice, SettingChange, write_message};
use coldplate_proto::octo::{Hsv, LedRecord};
use coldplate_proto::quadro::{
    Coolant, Difference, FACTORY_FLOW_PULSES, Fan, FlowSensorChoice, LedController, Lighting,
    NameSlot, Names, PumpRisk, Setting, Settings, SingleColour, Status, pump_risk,
};
use coldplate_proto::versions;

use crate::{
    Access, CommandResult, DriverPwm, Keep, STATUS_FILE, STATUS_TIMEOUT, aquabus_address_warning,
    aquaero_for_quadro_present, before_write_notice, firmware_note, keep_before_write, own_dump,
    print, refuse_foreign_bytes, save_after, save_file, unknown_bytes, unknown_setup_bits,
};

const UNTESTED: &str = "Note: Coldplate has read a real QUADRO, but has not yet written to one.\n";
const FOLLOW_CHECK_TIME: Duration = Duration::from_secs(4);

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
    .map_err(|error| hidraw::open_refused(node, &error, coldplate_ipc::udev::how_to_install))?;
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

fn note_unknown_flow_rate(differences: &[Difference]) -> CommandResult {
    let Some(difference) = differences
        .iter()
        .find(|difference| difference.setting == Setting::FlowPulsesPerLitre)
    else {
        return Ok(());
    };
    let pulses = difference.to;
    if known_flow_sensor(pulses).is_some() || pulses == i32::from(FACTORY_FLOW_PULSES) {
        return Ok(());
    }
    // i18n: coldplatectl quadro set, before writing; {0} is a number of flow sensor pulses per litre
    let text = trf(
        "Note: {0} pulses per litre belongs to none of the flow sensors the Windows software \
         offers on an OCTO. It is written all the same.",
        &[&pulses],
    );
    print(&format!("{text}\n"))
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
            _ => format!("unknown ({code})"),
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

fn list_differences(differences: &[Difference]) -> String {
    let mut text = String::new();
    for difference in differences {
        let setting = difference.setting;
        let _ = writeln!(
            text,
            "{setting}: {} -> {}",
            shown(setting, difference.from),
            shown(setting, difference.to)
        );
    }
    text
}

fn refuse_pump_risks(
    wanted: impl IntoIterator<Item = (Setting, i32)>,
    force: bool,
) -> CommandResult {
    let risks: Vec<PumpRisk> = wanted
        .into_iter()
        .filter_map(|(setting, value)| pump_risk(setting, value))
        .collect();
    if risks.is_empty() || force {
        return Ok(());
    }
    let mut text = String::from(
        "Refused: a QUADRO output may drive a pump, and these values could run it below 20 %:\n",
    );
    for risk in &risks {
        let _ = writeln!(text, "  {risk}");
    }
    text.push_str("Nothing written. If no pump is on these outputs, add --force.");
    Err(text.into())
}

fn warn_if_aquaero_present() -> CommandResult {
    if !aquaero_for_quadro_present() {
        return Ok(());
    }
    // i18n: coldplatectl quadro set and restore, before writing; aquabus is the name of a connection between devices
    let text = tr(
        "Warning: an aquaero is connected too. A QUADRO connected to an aquaero by aquabus stores \
         what is written, but does not act on it.",
    );
    print(&format!("{text}\n"))
}

fn fans_to_watch(before: &Settings, after: &Settings) -> Vec<Fan> {
    Fan::all()
        .filter(|&fan| {
            after.get(Setting::Mode(fan)) == 0
                && (before.get(Setting::Mode(fan)) != 0
                    || before.get(Setting::PowerPreset(fan))
                        != after.get(Setting::PowerPreset(fan)))
        })
        .collect()
}

fn check_followed(
    device: &mut Quadro,
    baseline: &Status,
    fans: &[Fan],
    save: bool,
) -> CommandResult {
    let power = |status: &Status, fan: Fan| status.fans[fan.index()].power_centipercent;
    let mut unchanged = fans.to_vec();
    let mut heard = 0;
    let until = Instant::now() + FOLLOW_CHECK_TIME;
    while !unchanged.is_empty() {
        let Some(left) = until.checked_duration_since(Instant::now()) else {
            break;
        };
        let Ok(status) = device.read_status(left) else {
            break;
        };
        heard += 1;
        unchanged.retain(|&fan| power(&status, fan) == power(baseline, fan));
    }
    if unchanged.is_empty() || heard < 2 {
        return Ok(());
    }
    let mut text = String::new();
    for &fan in &unchanged {
        let percent = format!("{:.2}", f64::from(power(baseline, fan)) / 100.0);
        // i18n: coldplatectl quadro set, a few seconds after a fan's power was changed; {0} is the fan's number, {1} its power in %
        let line = trf(
            "Warning: fan {0} still runs at {1} %, as before the change.",
            &[&fan.number(), &percent],
        );
        writeln!(text, "{line}")?;
    }
    // i18n: coldplatectl quadro set; follows "Warning: fan … still runs at … %"; aquabus is the name of a connection between devices
    let reasons = tr(
        "The minimum or maximum power may hold it there, start boost may keep a fan without a \
         speed signal at 100 %, an aquaero connected by aquabus may be in control, or another fan \
         program may have set it back.",
    );
    writeln!(text, "{reasons}")?;
    if !save {
        // i18n: coldplatectl quadro set, when --no-save was given and a fan did not follow the change
        let unsaved = tr("Without the save, the QUADRO may not act on a change at all.");
        writeln!(text, "{unsaved}")?;
    }
    print(&text)
}

pub(super) fn finish_write(device: &Quadro, save: bool) -> CommandResult {
    if !save {
        return print("Written and read back. Not saved: a power loss will undo this.\n");
    }
    let told = print(&format!(
        "Written and read back. Saving in {:.1} s.\n",
        SAVE_DELAY.as_secs_f32()
    ));
    save_after(SAVE_DELAY, told, || {
        #[expect(
            clippy::disallowed_methods,
            reason = "the delayed QUADRO save; finish_write is listed, so each caller is marked"
        )]
        device.save()?;
        Ok(())
    })
}

fn parse_changes(changes: &[String]) -> Result<Vec<(Setting, i32)>, Box<dyn Error>> {
    changes
        .iter()
        .map(|change| {
            let (key, value) = change
                .split_once('=')
                .ok_or_else(|| format!("{change:?} is not of the form NAME=VALUE"))?;
            let setting: Setting = key.parse()?;
            let raw = setting
                .parse(value)
                .map_err(|error| format!("{setting} cannot be set to {value:?}: {error}"))?;
            Ok((setting, raw))
        })
        .collect()
}

fn changed(before: &Settings, wanted: &[(Setting, i32)]) -> Result<Settings, Box<dyn Error>> {
    let changes = wanted
        .iter()
        .map(|(setting, value)| coldplate_ipc::SettingChange {
            name: setting.to_string(),
            value: *value,
        })
        .collect::<Vec<_>>();
    Ok(quadro::preview(before, &changes)?.settings)
}

fn feed(
    serial: Option<&str>,
    assignment: Option<&str>,
    scale: f64,
    offset: f64,
    apply: bool,
) -> CommandResult {
    use coldplate_ipc::quadro::{Feed, Feeds};

    let mut service = crate::service()?.ok_or("start the Coldplate service first")?;
    write_message(&mut service.writer, &Request::Subscribe)?;
    let until = Instant::now() + crate::SERVICE_TIMEOUT;
    let mut saved = Vec::new();
    let mut sources = Vec::new();
    let devices = loop {
        match service.next(until)? {
            Event::Hello { protocol, .. } if protocol < coldplate_ipc::QUADRO_FEEDS_SINCE => {
                return Err("update the Coldplate service to use QUADRO software sensors".into());
            }
            Event::SoftwareSensors { quadros, .. } => saved = quadros,
            Event::HostSensors { sensors } => sources = sensors,
            Event::Devices { devices } => break devices,
            Event::Failed { message } => return Err(crate::refusal(&message)),
            _ => {}
        }
    };
    let mut text = String::new();
    for set in saved
        .iter()
        .filter(|s| serial.is_none_or(|id| s.target.serial == id))
    {
        let seen = devices.iter().find(|d| {
            d.product == coldplate_proto::quadro::USB_PRODUCT_ID && d.serial == set.target.serial
        });
        let state = match seen {
            Some(device) if device.quadro_target.as_ref() == Some(&set.target) => {
                device.feed_problem.as_str()
            }
            _ => "paused",
        };
        writeln!(
            text,
            "QUADRO {}  firmware {}  profile {}  {state}",
            set.target.serial,
            set.target.firmware,
            set.target
                .profile
                .map_or_else(|| "—".to_owned(), |p| p.to_string())
        )?;
        for slot in &set.slots {
            writeln!(
                text,
                "soft{}=host/{}  × {:.3}  {:+.2} K",
                slot.sensor,
                slot.source,
                slot.thousandths as f64 / 1000.0,
                slot.offset_hundredths as f64 / 100.0
            )?;
        }
    }
    let Some(assignment) = assignment else {
        if text.is_empty() {
            text.push_str("No QUADRO software sensors are set.\n");
        }
        return print(&text);
    };
    let id = serial.ok_or("select the QUADRO with --serial NUMBER")?;
    let (key, value) = assignment
        .split_once('=')
        .ok_or("expected soft1=SOURCE or soft1=off")?;
    let Ok(NameSlot::SoftwareSensor(sensor)) = key.parse() else {
        return Err("choose soft1 to soft16".into());
    };
    let number = sensor.number() as u8;
    let previous = saved.into_iter().find(|set| set.target.serial == id);
    let (set, replacement) = if value == "off" {
        let set = previous
            .filter(|set| set.slots.iter().any(|s| s.sensor == number))
            .ok_or("this software sensor is already off")?;
        (set, None)
    } else {
        let mut matches = devices
            .iter()
            .filter_map(|d| d.quadro_target.as_ref())
            .filter(|t| t.serial == id && !t.demo);
        let target = matches
            .next()
            .ok_or("wait for live readings from this QUADRO")?;
        if matches.next().is_some() {
            return Err("more than one QUADRO has this serial number".into());
        }
        let set = previous.unwrap_or_else(|| Feeds {
            target: target.clone(),
            slots: Vec::new(),
        });
        if set.target != *target {
            return Err(
                "firmware or profile changed. Switch back or remove the saved sources first".into(),
            );
        }
        let source = value.strip_prefix("host/").unwrap_or(value);
        if !sources.iter().any(|s| s.id == source && Feed::offered(s)) {
            return Err("choose a local temperature in °C from coldplatectl values".into());
        }
        if !(0.001..=10.0).contains(&scale) || !(-327.66..=327.66).contains(&offset) {
            return Err("scale must be 0.001 to 10 and offset must be -327.66 to 327.66".into());
        }
        let feed = Feed {
            sensor: number,
            source: source.to_owned(),
            thousandths: (scale * 1000.0).round() as i32,
            offset_hundredths: (offset * 100.0).round() as i32,
        };
        (set, Some(feed))
    };
    writeln!(text, "{UNTESTED}QUADRO {id}  {assignment}")?;
    if let Some(slot) = &replacement {
        writeln!(
            text,
            "Multiplier {:.3}, offset {:+.2} K",
            f64::from(slot.thousandths) / 1000.0,
            f64::from(slot.offset_hundredths) / 100.0
        )?;
    }
    text.push_str("The service replaces all 16 readings and resumes after restart. Only soft1 to soft8 are confirmed for curves. A pump could stop. Check all outputs and fallback power.\n");
    if !apply {
        text.push_str("Preview only. Add --apply to save this change.\n");
        return print(&text);
    }
    print(&text)?;
    write_message(&mut service.writer, &set.change(number, replacement))?;
    let until = Instant::now() + crate::SERVICE_TIMEOUT;
    loop {
        match service.next(until)? {
            Event::Done => {
                return print(
                    "Saved by the service. Check the readings with coldplatectl quadro status.\n",
                );
            }
            Event::Failed { message } => return Err(crate::refusal(&message)),
            _ => {}
        }
    }
}

struct Writer {
    socket: crate::through::Socket,
    protocol: u32,
}

impl Writer {
    fn since(self, since: u32) -> Option<crate::through::Socket> {
        (self.protocol >= since).then_some(self.socket)
    }
}

fn writer(enabled: bool) -> Result<Option<Writer>, Box<dyn Error>> {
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

fn report(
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

fn selected_target(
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

enum ColourEdit {
    Set(Option<SingleColour>),
    Duplicate(LedController),
}

fn reviewed(
    serial: Option<&str>,
    since: u32,
) -> Result<(crate::through::Socket, Target, Settings), Box<dyn Error>> {
    let mut service = writer(true)?.and_then(|w| w.since(since)).ok_or(
        "start or update the Coldplate service and enable QUADRO monitoring to change RGBpx slots",
    )?;
    let until = Instant::now() + crate::SERVICE_TIMEOUT;
    let target = loop {
        match service.next(until)? {
            Event::Devices { devices } => break selected_target(devices, serial)?,
            Event::Failed { message } => return Err(crate::refusal(&message)),
            _ => {}
        }
    };
    let read = Request::ReadQuadroSettings {
        serial: target.serial.clone(),
        query: 1,
    };
    let before = Settings::from_report(&report(&mut service, &read, Some(&target))?)?;
    Ok((service, target, before))
}

fn write_slot(
    mut service: crate::through::Socket,
    target: &Target,
    changes: Vec<SettingChange>,
    after: &Settings,
) -> CommandResult {
    if let Ok(found) = selected(Some(&target.serial))
        && let Some(node) = found.node
    {
        before_write_notice(&node, DriverPwm::Outputs)?;
    }
    warn_if_aquaero_present()?;
    let request = Request::ApplyQuadroSettings {
        serial: target.serial.clone(),
        read: 1,
        query: 2,
        changes,
        allow_low: false,
        aquabus_review: None,
    };
    let stored = report(&mut service, &request, Some(target))
        .map_err(|error| format!("{error}\nCheck the QUADRO settings before trying again."))?;
    if stored != after.as_report() {
        return Err("the QUADRO read-back differs. Check the settings before trying again".into());
    }
    crate::written_by_service()
}

fn single_colour(
    serial: Option<&str>,
    led: LedController,
    edit: ColourEdit,
    apply: bool,
) -> CommandResult {
    let (service, target, before) = reviewed(serial, coldplate_ipc::QUADRO_SINGLE_COLOUR_SINCE)?;
    let change = match edit {
        ColourEdit::Set(single) => SlotChange { led, single },
        ColourEdit::Duplicate(source) => SlotChange::duplicate(&before, source, led)?,
    };
    let after = change.apply(&before)?;
    let (active, transition) = if change.single.is_some() {
        (&after, "unused -> single-colour")
    } else {
        (&before, "single-colour -> unused")
    };
    let record = active.led(change.led);
    let (r, g, b) = record.colours[0].to_rgb();
    let brightness = active.get(Setting::LedBrightness);
    let mut text = format!(
        "{UNTESTED}QUADRO {}  firmware {}{}  profile {}\n\
         rgbpx.led{}.effect: {transition}\n\
         LEDs {} to {} (numbered from 1), colour #{r:02X}{g:02X}{b:02X}\n\
         Strip {}, brightness {brightness}/255 ({:.1} %)\n",
        target.serial,
        target.firmware,
        firmware_note(&versions::QUADRO, target.firmware),
        target
            .profile
            .map_or_else(|| "—".to_owned(), |p| p.to_string()),
        change.led.number(),
        record.first_led + 1,
        record.first_led + record.led_count,
        shown(
            Setting::LedStripsEnabled,
            active.get(Setting::LedStripsEnabled)
        ),
        f64::from(brightness) * 100.0 / 255.0
    );
    if let ColourEdit::Duplicate(source) = edit {
        let colour = record.colours[0];
        writeln!(
            text,
            "Copy rgbpx.led{} to rgbpx.led{} with the same range and HSV ({}, {}, {}).",
            source.number(),
            led.number(),
            colour.hue,
            colour.saturation,
            colour.value
        )?;
    }
    text.push_str(&overlap_notes(quadro::overlaps(active, [change.led])));
    if matches!(edit, ColourEdit::Set(_)) {
        text.push_str("Off clears the slot. ");
    }
    text.push_str("Use Restore Previous on the RGBpx page to undo the last change.\n");
    if !apply {
        text.push_str("Preview only. Add --apply to write and save this change.\n");
        return print(&text);
    }
    print(&text)?;
    write_slot(service, &target, change.changes(), &after)
}

struct EffectSource {
    source: LedController,
    first: Option<u8>,
    count: Option<u8>,
}

fn effect_copy(
    serial: Option<&str>,
    led: LedController,
    copy: Option<EffectSource>,
    apply: bool,
) -> CommandResult {
    let (service, target, before) = reviewed(serial, coldplate_ipc::QUADRO_EFFECT_COPY_SINCE)?;
    let change = match copy {
        Some(EffectSource {
            source,
            first,
            count,
        }) => {
            let mut change = EffectCopy::duplicate(&before, source, led)?;
            if let Some(of) = &mut change.of {
                if let Some(first) = first {
                    of.first_led = first - 1;
                }
                if let Some(count) = count {
                    of.led_count = count;
                }
            }
            change
        }
        None if Lighting::of(&before.led(led)) == Some(Lighting::Single) => {
            return Err(format!(
                "use single-colour {} off to preview removing a single colour",
                led.number()
            )
            .into());
        }
        None => EffectCopy { led, of: None },
    };
    let after = change.apply(&before)?;
    let active = if change.of.is_some() { &after } else { &before };
    let record = active.led(led);
    let name = effect_name(&record);
    let transition = if change.of.is_some() {
        format!("unused -> {name}")
    } else {
        format!("{name} -> unused")
    };
    let brightness = active.get(Setting::LedBrightness);
    let mut text = format!(
        "{UNTESTED}QUADRO {}  firmware {}{}  profile {}\n\
         rgbpx.led{}.effect: {transition}\n\
         LEDs {} to {} (numbered from 1)\n\
         Strip {}, brightness {brightness}/255 ({:.1} %)\n",
        target.serial,
        target.firmware,
        firmware_note(&versions::QUADRO, target.firmware),
        target
            .profile
            .map_or_else(|| "—".to_owned(), |p| p.to_string()),
        led.number(),
        record.first_led + 1,
        record.first_led + record.led_count,
        shown(
            Setting::LedStripsEnabled,
            active.get(Setting::LedStripsEnabled)
        ),
        f64::from(brightness) * 100.0 / 255.0
    );
    if let Some(of) = change.of {
        writeln!(
            text,
            "Copy rgbpx.led{} to rgbpx.led{}. Only the LED range may differ.",
            of.from.number(),
            led.number()
        )?;
    } else if let Some(twin) = before.twin(led) {
        writeln!(text, "rgbpx.led{} keeps the same effect.", twin.number())?;
    }
    text.push_str(&overlap_notes(quadro::overlaps(active, [led])));
    if change.of.is_some() {
        write!(
            text,
            "Preview removal with coldplatectl quadro --serial {} remove-effect {}. ",
            target.serial,
            led.number()
        )?;
    } else if let Some(twin) = before.twin(led) {
        write!(
            text,
            "Preview restoring this effect with coldplatectl quadro --serial {} duplicate-effect {} {} --first {} --count {}. ",
            target.serial,
            twin.number(),
            led.number(),
            record.first_led + 1,
            record.led_count
        )?;
    }
    text.push_str("Use Restore Previous on the RGBpx page to undo the last change.\n");
    if !apply {
        text.push_str("Preview only. Add --apply to write and save this change.\n");
        return print(&text);
    }
    print(&text)?;
    write_slot(service, &target, change.changes(), &after)
}

#[derive(Clone, Copy)]
struct MadeCurve {
    fan: Fan,
    to: i32,
    last: (Setting, i32),
    apply: bool,
}

fn curve(
    serial: Option<&str>,
    fan: Fan,
    to: i32,
    made: &[(Setting, i32)],
    apply: bool,
    force: bool,
) -> CommandResult {
    let last = made
        .iter()
        .copied()
        .rfind(|(setting, _)| matches!(setting, Setting::CurveTemperature(..)))
        .ok_or("the generated curve has no points")?;
    let changes: Vec<String> = made
        .iter()
        .map(|&(setting, value)| format!("{setting}={}", setting.format(value)))
        .collect();
    let made = MadeCurve {
        fan,
        to,
        last,
        apply,
    };
    set(serial, &changes, true, force, Keep::Copy, Some(made))
}

fn curve_notes(
    before: &Settings,
    after: &Settings,
    made: MadeCurve,
    wanted: &[(Setting, i32)],
) -> Result<String, Box<dyn Error>> {
    let review = quadro::preview(before, &quadro::changes(before, after))?;
    let mode = Setting::Mode(made.fan);
    let mut text = format!("{mode}: {}. ", shown(mode, before.get(mode)));
    if before.get(mode) == 2 {
        text.push_str("The new curve takes effect when written.\n");
    } else {
        writeln!(
            text,
            "The mode stays, so the new curve takes effect only after {mode}=curve."
        )?;
    }
    let (point, last) = made.last;
    if last != made.to {
        writeln!(
            text,
            "Point 16 lands at {} for a requested {}. Each of the 15 steps is rounded to 0.1 K.",
            shown(point, last),
            shown(point, made.to)
        )?;
    }
    let startup = Setting::StartupTemperature(made.fan);
    let (old, new) = (before.get(startup), after.get(startup));
    if new > old {
        writeln!(
            text,
            "{startup} rises from {} to {}. This may delay the restart of a stopped fan or pump.",
            shown(startup, old),
            shown(startup, new)
        )?;
    }
    let outputs: Vec<String> = review
        .outputs
        .iter()
        .map(|&fan| {
            let mode = Setting::Mode(fan);
            if before.get(mode) >= 3 {
                format!(
                    "fan{} (follows {})",
                    fan.number(),
                    shown(mode, before.get(mode))
                )
            } else {
                format!("fan{}", fan.number())
            }
        })
        .collect();
    writeln!(text, "Affected outputs: {}.", outputs.join(", "))?;
    if review.low
        || wanted
            .iter()
            .any(|&(setting, value)| pump_risk(setting, value).is_some())
    {
        text.push_str("Points below 20 % could stop a pump on an affected output. Writing them needs --force.\n");
    }
    Ok(text)
}

fn requested_address(changes: &[String]) -> Result<Option<u8>, String> {
    let Some(value) = changes
        .iter()
        .find_map(|s| s.strip_prefix("aquabus.address="))
    else {
        return Ok(None);
    };
    if changes.len() != 1 {
        return Err(tr(
            "Change the QUADRO aquabus address separately from other settings.",
        ));
    }
    match value {
        "28" => Ok(Some(28)),
        "29" => Ok(Some(29)),
        _ => Err(tr("Use 28 or 29 for the QUADRO aquabus address.")),
    }
}

fn address_warning(review: AquabusReview) -> String {
    format!(
        "aquabus.address: {} -> {}\n{}{}\n",
        review.from,
        review.to,
        aquabus_address_warning(&review.from, &review.to),
        tr(
            "Check that the address is free on this bus. Changing it can interrupt cooling control by an aquaero. Check the readings and outputs afterwards."
        )
    )
}

pub(super) fn write_checked(
    device: &mut Quadro,
    found: &hidraw::Found,
    status: &Status,
    before: &Settings,
    after: &Settings,
    save: bool,
) -> CommandResult {
    let check = |device: &mut Quadro, wanted: &Settings| -> CommandResult {
        if selected(Some(&found.serial))? != *found
            || !device.still_connected(status)?
            || device.read_settings()? != *wanted
        {
            return Err(tr(
                "The QUADRO, its profile or its settings changed. Read the device again.",
            )
            .into());
        }
        Ok(())
    };
    check(device, before)?;
    let mut write = || -> CommandResult {
        #[expect(
            clippy::disallowed_methods,
            reason = "the whole QUADRO settings report, after the device, profile and settings check; each caller of write_checked is marked"
        )]
        device.write_settings(after)?;
        if !save {
            check(device, after)?;
            #[expect(
                clippy::disallowed_methods,
                reason = "with --no-save finish_write sends nothing and only prints"
            )]
            return finish_write(device, false);
        }
        let told = print(&format!(
            "Written and read back. Saving in {:.1} s.\n",
            SAVE_DELAY.as_secs_f32()
        ));
        save_after(SAVE_DELAY, told, || {
            check(device, after)?;
            #[expect(
                clippy::disallowed_methods,
                reason = "the QUADRO save, between two checks of device, profile and written settings"
            )]
            device.save()?;
            check(device, after)
        })
    };
    write().map_err(|error| {
        let warning = if before.aquabus_address() != after.aquabus_address() {
            tr("The address change is unconfirmed. Read the QUADRO again and check cooling before retrying.")
        } else if quadro::changes_animation(before, after) {
            tr("The lighting change is unconfirmed. Read the QUADRO again before retrying.")
        } else {
            tr("The save is unconfirmed. Read the QUADRO again before making another change.")
        };
        format!("{error}\n{warning}").into()
    })
}

fn set(
    serial: Option<&str>,
    changes: &[String],
    save: bool,
    force: bool,
    keep: Keep,
    curve: Option<MadeCurve>,
) -> CommandResult {
    let address = requested_address(changes)?;
    let wanted = if address.is_some() {
        Vec::new()
    } else {
        parse_changes(changes)?
    };
    if curve.is_none() {
        refuse_pump_risks(wanted.iter().copied(), force)?;
    }
    if wanted
        .iter()
        .any(|&(setting, raw)| matches!(setting, Setting::Source(_)) && raw == 4)
    {
        crate::warn_flow_source();
    }

    let found = selected(serial)?;
    let lighting = wanted.iter().any(|(setting, _)| setting.is_lighting());
    let since = if address.is_some() {
        coldplate_ipc::QUADRO_AQUABUS_SINCE
    } else if lighting {
        coldplate_ipc::QUADRO_RGBPX_SINCE
    } else {
        coldplate_ipc::QUADRO_EDITS_SINCE
    };
    let service = writer(save && keep == Keep::Copy)?;
    if curve.is_some() && service.as_ref().is_some_and(|w| w.protocol < since) {
        return Err("update the Coldplate service to change QUADRO curves".into());
    }
    let old_effects = service
        .as_ref()
        .is_some_and(|w| w.protocol < coldplate_ipc::QUADRO_EFFECTS_SINCE);
    let mut writer = service.and_then(|w| w.since(since));
    let serial = &found.serial;
    let access = if writer.is_some() || curve.is_some_and(|made| !made.apply) {
        Access::ReadOnly
    } else {
        Access::ReadWrite
    };
    let mut device = open_selected(&found, access)?;
    let status = verify(&mut device, &found)?;
    if curve.is_some() {
        print(&format!(
            "QUADRO {serial}  firmware {}{}  profile {}\n",
            status.firmware,
            firmware_note(&versions::QUADRO, status.firmware),
            status
                .profile
                .map_or_else(|| "—".to_owned(), |p| p.to_string())
        ))?;
    }
    let before = if let Some(service) = &mut writer {
        Settings::from_report(&report(
            service,
            &Request::ReadQuadroSettings {
                serial: serial.clone(),
                query: 1,
            },
            None,
        )?)?
    } else {
        device.read_settings()?
    };
    let aquabus_review = address.map(|to| AquabusReview {
        from: before.aquabus_address(),
        to,
    });
    let after = match aquabus_review {
        Some(review) if review.from != review.to => review.apply(&before)?,
        Some(_) => before.clone(),
        None => changed(&before, &wanted)?,
    };
    if old_effects && quadro::changes_animation(&before, &after) {
        return Err("update the Coldplate service to edit this QUADRO RGBpx effect".into());
    }
    if after == before {
        return print("The device already holds these values. Nothing written.\n");
    }
    let changes = match aquabus_review {
        Some(review) => {
            print(&address_warning(review))?;
            vec![review.change()]
        }
        None => {
            let changes = quadro::changes(&before, &after);
            if curve.is_none() {
                quadro::checked(&before, &changes, force)?;
            }
            if lighting && !save {
                print("Without a save the lighting may stay unchanged until the next save.\n")?;
            }
            let differences = before.differences(&after);
            print(&list_differences(&differences))?;
            if lighting {
                print(&overlap_notes(quadro::changed_overlaps(&before, &after)))?;
            }
            note_unknown_flow_rate(&differences)?;
            if let Some(made) = curve {
                print(&curve_notes(&before, &after, made, &wanted)?)?;
                if !made.apply {
                    return print(&format!(
                        "{UNTESTED}Preview only. Add --apply to write and save this curve.\n"
                    ));
                }
                refuse_pump_risks(wanted.iter().copied(), force)?;
                quadro::checked(&before, &changes, force)?;
            }
            changes
        }
    };
    print(UNTESTED)?;
    before_write_notice(device.path(), DriverPwm::Outputs)?;
    warn_if_aquaero_present()?;
    let watched = fans_to_watch(&before, &after);
    let baseline = if watched.is_empty() {
        None
    } else {
        device.read_status(STATUS_TIMEOUT).ok()
    };
    if let Some(service) = &mut writer {
        let request = Request::ApplyQuadroSettings {
            serial: serial.clone(),
            read: 1,
            query: 2,
            changes,
            allow_low: force && aquabus_review.is_none(),
            aquabus_review,
        };
        let stored = report(service, &request, None)
            .map_err(|error| format!("{error}\nCheck the QUADRO settings before trying again."))?;
        if stored != after.as_report() {
            return Err("the QUADRO read-back differs from the requested settings".into());
        }
        crate::written_by_service()?;
    } else {
        keep_before_write(keep, "quadro", device.path(), before.as_report(), false)?;
        if curve.is_some() || aquabus_review.is_some() || quadro::changes_animation(&before, &after)
        {
            #[expect(
                clippy::disallowed_methods,
                reason = "QUADRO settings from quadro set with a curve, an aquabus address or an RGBpx effect, not through the service, after the pump check unless --force, or for the address the 28-or-29 check and the printed warning"
            )]
            write_checked(&mut device, &found, &status, &before, &after, save)?;
        } else {
            #[expect(
                clippy::disallowed_methods,
                reason = "QUADRO settings from quadro set, not through the service"
            )]
            device.write_settings(&after)?;
            #[expect(
                clippy::disallowed_methods,
                reason = "the save after the write of quadro set, which passed the pump check unless --force; none with --no-save"
            )]
            finish_write(&device, save)?;
        }
    }
    match baseline {
        Some(baseline) => check_followed(&mut device, &baseline, &watched, save),
        None => Ok(()),
    }
}

fn name(serial: Option<&str>, names: &[String], keep: Keep) -> CommandResult {
    let mut changes: Vec<quadro::NameChange> = Vec::new();
    for entry in names {
        let (key, text) = entry.split_once('=').ok_or_else(|| {
            // i18n: error printed by coldplatectl; {0} is what was typed, in quotes. SLOT=TEXT stays as it is
            trf("{0} is not of the form SLOT=TEXT", &[&format!("{entry:?}")])
        })?;
        let slot = key.parse::<NameSlot>()?.to_string();
        if let Some(change) = changes.iter_mut().find(|c| c.slot == slot) {
            change.name = text.into();
        } else {
            changes.push(quadro::NameChange {
                slot,
                name: text.into(),
            });
        }
    }
    let found = selected(serial)?;
    let mut writer =
        writer(keep == Keep::Copy)?.and_then(|w| w.since(coldplate_ipc::QUADRO_NAMES_SINCE));
    let serial = &found.serial;
    let access = if writer.is_some() {
        Access::ReadOnly
    } else {
        Access::ReadWrite
    };
    let mut device = open_selected(&found, access)?;
    verify(&mut device, &found)?;
    let before = if let Some(service) = &mut writer {
        let request = Request::ReadQuadroNames {
            serial: serial.clone(),
            query: 1,
        };
        Names::from_report(&report(service, &request, None)?)?
    } else {
        device.read_names()?
    };
    let mut text = String::new();
    for change in &changes {
        let slot = change.slot.parse::<NameSlot>()?;
        let old = before.get(slot);
        if old != change.name {
            writeln!(text, "name.{slot}: {old:?} -> {:?}", change.name)?;
        }
    }
    if text.is_empty() {
        return print(&format!(
            "{}\n",
            tr("The device already holds these names. Nothing written.")
        ));
    }
    let after = quadro::renamed(&before, &changes)?;
    print(&text)?;
    print(UNTESTED)?;
    before_write_notice(device.path(), DriverPwm::Outputs)?;
    if let Some(service) = &mut writer {
        let request = Request::ApplyQuadroNames {
            serial: serial.clone(),
            read: 1,
            query: 2,
            changes,
        };
        let stored = report(service, &request, None)
            .map_err(|error| format!("{error}. Check the QUADRO names before trying again."))?;
        if stored != after.as_report() {
            return Err("the QUADRO read-back differs from the requested names".into());
        }
        crate::written_by_service()
    } else {
        keep_before_write(keep, "quadro", device.path(), before.as_report(), true)?;
        #[expect(
            clippy::disallowed_methods,
            reason = "QUADRO names from quadro name, not through the service"
        )]
        device.write_names(&after)?;
        #[expect(
            clippy::disallowed_methods,
            reason = "the save after the write of quadro name; names hold no fan values, so no pump check applies"
        )]
        finish_write(&device, true)
    }
}

fn dump(serial: Option<&str>, dir: &Path) -> CommandResult {
    let mut device = open(serial, Access::ReadOnly)?;
    fs::create_dir_all(dir).map_err(|error| format!("cannot create {}: {error}", dir.display()))?;

    let mut summary = String::new();
    let status = device.read_status_report(STATUS_TIMEOUT)?;
    save_file(dir, STATUS_FILE, &status, &mut summary)?;
    let settings = device.read_settings_report()?;
    save_file(dir, "feature-03.bin", &settings, &mut summary)?;
    if let (Ok(status), Ok(report)) = (Status::parse(&status), Settings::from_report(&settings)) {
        let target = Target::from_status(&status);
        if device.still_connected(&status)? {
            save_file(
                dir,
                quadro::BACKUP_NAME,
                &target.backup(&report)?,
                &mut summary,
            )?;
        } else {
            return Err("the QUADRO or its profile changed during the backup".into());
        }
    }
    match device.read_names_report() {
        Ok(names) => save_file(dir, "feature-08.bin", &names, &mut summary)?,
        Err(error) => writeln!(
            summary,
            "{}",
            trf("The names cannot be read: {0}", &[&error])
        )?,
    }
    print(&summary)
}

fn address_line(
    current: &Settings,
    wanted: &mut Settings,
    file_address: bool,
) -> Result<String, String> {
    let (device, file) = (current.aquabus_address(), wanted.aquabus_address());
    if device == file {
        return Ok(String::new());
    }
    if file_address {
        let review = AquabusReview {
            from: device,
            to: file,
        };
        if review.apply(current)? != *wanted {
            return Err(tr(
                "Restore the other settings without --file-address. Then change aquabus.address separately.",
            ));
        }
        return Ok(address_warning(review));
    }
    wanted.keep_aquabus_address(current);
    // i18n: coldplatectl quadro restore, before the list of changes; aquabus is the name of a connection between devices; {0} is the device's address, {1} the file's
    let line = trf(
        "The aquabus address stays {0}. The file holds {1}.",
        &[&device, &file],
    );
    Ok(format!("{line}\n"))
}

fn refuse_out_of_range(wanted: &Settings, current: &Settings) -> CommandResult {
    let refused = wanted.refused_changes(current);
    if refused.is_empty() {
        return Ok(());
    }
    Err(refused
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
        .into())
}

fn restore(serial: Option<&str>, file: &Path, flags: RestoreFlags) -> CommandResult {
    let report = quadro::read_file(file)
        .map_err(|error| format!("cannot read {}: {error}", file.display()))?;
    if quadro::is_windows_xml(&report) {
        if flags.apply
            || flags.file_address
            || flags.unknown_bytes
            || flags.force
            || !flags.save
            || matches!(flags.keep, Keep::Nothing)
        {
            return Err(
                "Windows XML backups are read-only. Omit all write options to compare settings."
                    .into(),
            );
        }
        let found = selected(serial)?;
        let mut device = open_selected(&found, Access::ReadOnly)?;
        let status = verify(&mut device, &found)?;
        let backup = Target::from_status(&status).windows_backup(&report)?;
        let current = device.read_settings()?;
        if !device.still_connected(&status)? {
            return Err("the QUADRO or its profile changed during the comparison".into());
        }
        let summary = backup.summary(&current)?;
        let details = list_differences(&current.differences(&backup.settings));
        return print(&format!(
            "Read-only comparison: QUADRO -> Windows backup\n{summary}\n{details}"
        ));
    }
    let portable = report.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{');
    if portable && (flags.file_address || flags.unknown_bytes) {
        return Err(
            "a Coldplate backup always keeps the current aquabus address and unknown bytes".into(),
        );
    }
    let found = selected(serial)?;
    let access = if flags.apply {
        Access::ReadWrite
    } else {
        Access::ReadOnly
    };
    let mut device = open_selected(&found, access)?;
    let expected = (flags.apply || portable || serial.is_some())
        .then(|| verify(&mut device, &found))
        .transpose()?;
    let current = device.read_settings()?;
    let mut wanted = if let Some(status) = expected.as_ref().filter(|_| portable) {
        let target = Target::from_status(status);
        let restore = target.restore(&report, &current)?;
        print(&format!(
            "Keeping aquabus address {} and {} differing unknown bytes.\n",
            current.aquabus_address(),
            restore.skipped
        ))?;
        restore.settings
    } else {
        Settings::from_report(&report).map_err(|error| format!("{}: {error}", file.display()))?
    };

    let mut text = address_line(&current, &mut wanted, flags.file_address)?;
    let differences = current.differences(&wanted);
    let unexplained = current.unexplained_differences(&wanted);
    let address = usize::from(current.aquabus_address() != wanted.aquabus_address());
    if differences.is_empty() && unexplained.is_empty() && address == 0 {
        if text.is_empty() {
            return print("All settings selected for restore already match. Nothing written.\n");
        }
        // i18n: coldplatectl quadro restore, after the line that the device keeps its aquabus address
        let line = tr("Nothing else differs. Nothing written.");
        return print(&format!("{text}{line}\n"));
    }
    text.push_str(&list_differences(&differences));
    text.push_str(&overlap_notes(quadro::changed_overlaps(&current, &wanted)));
    let mut own = true;
    if !unexplained.is_empty() {
        text.push_str(&unknown_bytes(
            &unexplained,
            current.as_report(),
            wanted.as_report(),
            |_| None,
        ));
        own = own_dump(
            file,
            || device.read_status_report(STATUS_TIMEOUT).ok(),
            |report| Status::parse(report).ok().map(|s| s.serial),
        );
        if !own {
            text.push_str(&crate::dump_warning());
        }
    }
    print(&text)?;
    let count = differences.len() + unexplained.len() + address;
    if !flags.apply {
        return crate::preview_restore(count, own, flags.unknown_bytes);
    }
    if !flags.save
        && (differences.iter().any(|d| d.setting.is_lighting())
            || LedController::all().any(|led| current.led(led) != wanted.led(led)))
    {
        print("Without a save the lighting may stay unchanged until the next save.\n")?;
    }
    refuse_out_of_range(&wanted, &current)?;
    if !differences.is_empty() {
        coldplate_ipc::quadro::checked(
            &current,
            &coldplate_ipc::quadro::changes(&current, &wanted),
            flags.force,
        )?;
    }
    refuse_foreign_bytes(own, unexplained.len(), flags.unknown_bytes)?;
    refuse_pump_risks(
        differences
            .iter()
            .map(|difference| (difference.setting, difference.to)),
        flags.force,
    )?;
    print(UNTESTED)?;
    before_write_notice(device.path(), DriverPwm::Outputs)?;
    warn_if_aquaero_present()?;
    keep_before_write(
        flags.keep,
        "quadro",
        device.path(),
        current.as_report(),
        false,
    )?;
    if address != 0 || quadro::changes_animation(&current, &wanted) {
        let status = expected.as_ref().ok_or("missing QUADRO status")?;
        #[expect(
            clippy::disallowed_methods,
            reason = "a backup that changes the aquabus address or an RGBpx effect, from quadro restore --apply, after the backup review and the pump check unless --force"
        )]
        return write_checked(&mut device, &found, status, &current, &wanted, flags.save);
    }
    if let Some(status) = &expected
        && portable
        && (!device.still_connected(status)? || current != device.read_settings()?)
    {
        return Err(
            "the QUADRO, its profile or its settings changed. Review the backup again".into(),
        );
    }
    #[expect(
        clippy::disallowed_methods,
        reason = "QUADRO settings from quadro restore --apply"
    )]
    device.write_settings(&wanted)?;
    #[expect(
        clippy::disallowed_methods,
        reason = "the save after the write of quadro restore --apply, which passed the pump check unless --force; none with --no-save"
    )]
    finish_write(&device, flags.save)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_that_could_stop_a_pump_need_force() {
        let refused = |changes: &[&str]| {
            let changes: Vec<String> = changes.iter().map(|change| change.to_string()).collect();
            refuse_pump_risks(parse_changes(&changes).unwrap(), false).is_err()
        };
        assert!(refused(&["fan1.minimum-power=19.99"]));
        assert!(refused(&["fan2.maximum-power=10"]));
        assert!(refused(&["fan3.fallback-power=0"]));
        assert!(refused(&["fan4.power=5"]));
        assert!(refused(&["fan4.power=30", "fan4.curve16.power=15"]));
        assert!(refused(&["fan1.hold-minimum-power=off"]));
        assert!(!refused(&["fan1.minimum-power=20", "fan1.curve1.power=20"]));
    }
}
