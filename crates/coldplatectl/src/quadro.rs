use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use clap::Subcommand;
use coldplate_device::hidraw;
use coldplate_device::quadro::{Quadro, SAVE_DELAY};
use coldplate_i18n::{tr, trf, trn};
use coldplate_proto::quadro::{
    Coolant, Difference, FACTORY_FLOW_PULSES, Fan, FlowSensorChoice, NameSlot, Names, PumpRisk,
    STATUS_REPORT_ID, Setting, Settings, Status, pump_risk,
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
    /// Print the current readings of the connected QUADRO
    Status,
    /// Print the settings and names stored on the QUADRO
    Get {
        /// Only print entries whose name contains this text
        filter: Option<String>,
    },
    /// Change settings, for example: fan4.mode=power-preset fan4.power=25
    Set {
        #[arg(required = true, value_name = "NAME=VALUE")]
        changes: Vec<String>,
        /// Do not make the device keep the change across a power loss
        #[arg(long)]
        no_save: bool,
        /// Allow values that could run a pump below 20 %
        #[arg(long)]
        force: bool,
        /// Write without first keeping a copy of the settings read from
        /// the device in Coldplate's folder
        #[arg(long)]
        no_keep: bool,
    },
    /// Change stored names, for example: fan1="Rear fan". Names are always
    /// saved
    Name {
        #[arg(required = true, value_name = "SLOT=TEXT")]
        names: Vec<String>,
        /// Write without first keeping a copy of the names read from the
        /// device in Coldplate's folder
        #[arg(long)]
        no_keep: bool,
    },
    /// Save the raw status, settings and names reports to a folder
    Dump {
        /// Folder to write the reports into; created if missing
        dir: PathBuf,
    },
    /// Write a saved settings report back to the QUADRO
    Restore {
        /// Settings report as saved by `quadro dump` (feature-03.bin)
        file: PathBuf,
        /// Actually write; without this the changes are only listed
        #[arg(long)]
        apply: bool,
        /// Do not make the device keep the change across a power loss
        #[arg(long)]
        no_save: bool,
        /// Allow values that could run a pump below 20 %
        #[arg(long)]
        force: bool,
        /// Write the file's aquabus address too
        #[arg(long)]
        file_address: bool,
        /// Write bytes Coldplate does not know from a file that is not this
        /// QUADRO's own dump
        #[arg(long)]
        unknown_bytes: bool,
        /// Write without first keeping a copy of the settings read from
        /// the device in Coldplate's folder
        #[arg(long)]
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

pub fn run(command: Command) -> CommandResult {
    match command {
        Command::Status => status(),
        Command::Get { filter } => get(filter.as_deref()),
        Command::Set {
            changes,
            no_save,
            force,
            no_keep,
        } => set(&changes, !no_save, force, Keep::unless(no_keep)),
        Command::Name { names, no_keep } => name(&names, Keep::unless(no_keep)),
        Command::Dump { dir } => dump(&dir),
        Command::Restore {
            file,
            apply,
            no_save,
            force,
            file_address,
            unknown_bytes,
            no_keep,
        } => restore(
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

fn open(access: Access) -> Result<Quadro, Box<dyn Error>> {
    let nodes = Quadro::find()?;
    let Some(node) = nodes.first() else {
        return Err("no QUADRO is connected".into());
    };
    let opened = match access {
        Access::ReadOnly => Quadro::open_read_only(node),
        Access::ReadWrite => Quadro::open_read_write(node),
    };
    opened.map_err(|error| {
        hidraw::open_refused(node, &error, coldplate_ipc::udev::how_to_install).into()
    })
}

fn status() -> CommandResult {
    let mut device = open(Access::ReadOnly)?;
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
        if let Some(temperature) = sensor {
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
    text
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

fn get(filter: Option<&str>) -> CommandResult {
    let device = open(Access::ReadOnly)?;
    let settings = device.read_settings()?;
    let wanted = |key: &str| filter.is_none_or(|filter| key.contains(filter));
    let mut text = String::new();
    for setting in Setting::all() {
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

fn finish_write(device: &Quadro, save: bool) -> CommandResult {
    if !save {
        return print("Written and read back. Not saved: a power loss will undo this.\n");
    }
    let told = print(&format!(
        "Written and read back. Saving in {:.1} s.\n",
        SAVE_DELAY.as_secs_f32()
    ));
    save_after(SAVE_DELAY, told, || Ok(device.save()?))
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
    let mut after = before.clone();
    for &(setting, raw) in wanted {
        after.set(setting, raw)?;
    }
    Ok(after)
}

fn set(changes: &[String], save: bool, force: bool, keep: Keep) -> CommandResult {
    let wanted = parse_changes(changes)?;
    refuse_pump_risks(wanted.iter().copied(), force)?;
    if wanted
        .iter()
        .any(|&(setting, raw)| matches!(setting, Setting::Source(_)) && raw == 4)
    {
        crate::warn_flow_source();
    }

    let mut device = open(Access::ReadWrite)?;
    let before = device.read_settings()?;
    let after = changed(&before, &wanted)?;
    let differences = before.differences(&after);
    if differences.is_empty() {
        return print("The device already holds these values. Nothing written.\n");
    }
    print(&list_differences(&differences))?;
    note_unknown_flow_rate(&differences)?;
    print(UNTESTED)?;
    before_write_notice(device.path(), DriverPwm::Outputs)?;
    warn_if_aquaero_present()?;
    let watched = fans_to_watch(&before, &after);
    let baseline = if watched.is_empty() {
        None
    } else {
        device.read_status(STATUS_TIMEOUT).ok()
    };
    keep_before_write(keep, "quadro", device.path(), before.as_report(), false)?;
    device.write_settings(&after)?;
    finish_write(&device, save)?;
    match baseline {
        Some(baseline) => check_followed(&mut device, &baseline, &watched, save),
        None => Ok(()),
    }
}

fn renamed(before: &Names, wanted: &[(NameSlot, &str)]) -> Result<Option<Names>, Box<dyn Error>> {
    let mut after = before.clone();
    let mut text = String::new();
    for &(slot, new_name) in wanted {
        let old_name = before.get(slot);
        after.set(slot, new_name).map_err(|error| {
            // i18n: error printed by coldplatectl; {0} is a name slot such as flow or led1, {1} the name asked for in quotes, {2} the reason
            trf(
                "{0} cannot be named {1}: {2}",
                &[&slot, &format!("{new_name:?}"), &error],
            )
        })?;
        if old_name != new_name {
            writeln!(text, "name.{slot}: {old_name:?} -> {new_name:?}")?;
        }
    }
    if after == *before {
        print(&format!(
            "{}\n",
            // i18n: printed by coldplatectl
            tr("The device already holds these names. Nothing written.")
        ))?;
        return Ok(None);
    }
    print(&text)?;
    print(UNTESTED)?;
    Ok(Some(after))
}

fn name(names: &[String], keep: Keep) -> CommandResult {
    let mut wanted = Vec::new();
    for entry in names {
        let (key, text) = entry.split_once('=').ok_or_else(|| {
            // i18n: error printed by coldplatectl; {0} is what was typed, in quotes. SLOT=TEXT stays as it is
            trf("{0} is not of the form SLOT=TEXT", &[&format!("{entry:?}")])
        })?;
        wanted.push((key.parse::<NameSlot>()?, text));
    }
    let device = open(Access::ReadWrite)?;
    let before = device.read_names()?;
    let Some(after) = renamed(&before, &wanted)? else {
        return Ok(());
    };
    before_write_notice(device.path(), DriverPwm::Outputs)?;
    keep_before_write(keep, "quadro", device.path(), before.as_report(), true)?;
    device.write_names(&after)?;
    finish_write(&device, true)
}

fn dump(dir: &Path) -> CommandResult {
    let mut device = open(Access::ReadOnly)?;
    fs::create_dir_all(dir).map_err(|error| format!("cannot create {}: {error}", dir.display()))?;

    let mut summary = String::new();
    let status = device.read_status_report(STATUS_TIMEOUT)?;
    save_file(dir, STATUS_FILE, &status, &mut summary)?;
    let settings = device.read_settings_report()?;
    save_file(dir, "feature-03.bin", &settings, &mut summary)?;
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

fn address_line(current: &Settings, wanted: &mut Settings, file_address: bool) -> String {
    let (device, file) = (current.aquabus_address(), wanted.aquabus_address());
    if device == file {
        return String::new();
    }
    if file_address {
        return format!(
            "aquabus.address: {device} -> {file}\n{}",
            aquabus_address_warning(&device, &file)
        );
    }
    wanted.keep_aquabus_address(current);
    // i18n: coldplatectl quadro restore, before the list of changes; aquabus is the name of a connection between devices; {0} is the device's address, {1} the file's. --file-address stays as it is
    let line = trf(
        "The aquabus address stays {0}; the file holds {1}. To write the file's, add \
         --file-address.",
        &[&device, &file],
    );
    format!("{line}\n")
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

fn restore(file: &Path, flags: RestoreFlags) -> CommandResult {
    let report =
        fs::read(file).map_err(|error| format!("cannot read {}: {error}", file.display()))?;
    let mut wanted =
        Settings::from_report(&report).map_err(|error| format!("{}: {error}", file.display()))?;
    let mut device = open(if flags.apply {
        Access::ReadWrite
    } else {
        Access::ReadOnly
    })?;
    let current = device.read_settings()?;

    let mut text = address_line(&current, &mut wanted, flags.file_address);
    let differences = current.differences(&wanted);
    let unexplained = current.unexplained_differences(&wanted);
    let address = usize::from(current.aquabus_address() != wanted.aquabus_address());
    if differences.is_empty() && unexplained.is_empty() && address == 0 {
        if text.is_empty() {
            return print("The device already matches this file. Nothing written.\n");
        }
        // i18n: coldplatectl quadro restore, after the line that the device keeps its aquabus address
        let line = tr("Nothing else differs. Nothing written.");
        return print(&format!("{text}{line}\n"));
    }
    text.push_str(&list_differences(&differences));
    let mut own = true;
    if !unexplained.is_empty() {
        text.push_str(&unknown_bytes(
            &unexplained,
            current.as_report(),
            wanted.as_report(),
            |_| None,
        ));
        let file_status = fs::read(file.with_file_name(STATUS_FILE)).ok();
        let device_status = device.read_status_report(STATUS_TIMEOUT).ok();
        own = own_dump(
            STATUS_REPORT_ID,
            file_status.as_deref(),
            device_status.as_deref(),
        );
        if !own {
            // i18n: coldplatectl quadro restore; {n} is a count of bytes. input-01.bin is a file name and stays as it is
            let line = trn(
                "Coldplate cannot tell that this file is this QUADRO's own dump: no input-01.bin \
                 beside it holds the serial number the device reports. {n} byte Coldplate does not \
                 know differs.",
                "Coldplate cannot tell that this file is this QUADRO's own dump: no input-01.bin \
                 beside it holds the serial number the device reports. {n} bytes Coldplate does not \
                 know differ.",
                unexplained.len(),
                &[],
            );
            writeln!(text, "{line}")?;
        }
    }
    print(&text)?;
    let count = differences.len() + unexplained.len() + address;
    if !flags.apply {
        print(&format!(
            "Nothing written. Add --apply to write these {count} differences.\n"
        ))?;
        if !own && !flags.unknown_bytes {
            // i18n: coldplatectl restore without --apply, after the line that the file may not be the device's own dump. --apply and --unknown-bytes stay as they are
            let line = tr("For these bytes, --apply needs --unknown-bytes too.");
            print(&format!("{line}\n"))?;
        }
        return Ok(());
    }
    refuse_out_of_range(&wanted, &current)?;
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
    device.write_settings(&wanted)?;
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
