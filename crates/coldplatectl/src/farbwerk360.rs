use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use clap::Subcommand;
use coldplate_device::farbwerk360::{Farbwerk360, SAVE_DELAY};
use coldplate_device::hidraw;
use coldplate_i18n::tr;
use coldplate_proto::farbwerk360::{Controller, Difference, Setting, Settings};
use coldplate_proto::versions;

use crate::{
    Access, CommandResult, DriverPwm, Keep, STATUS_TIMEOUT, before_write_notice, firmware_note,
    keep_before_write, print, save_after, save_file,
};

const UNTESTED: &str = "Coldplate's farbwerk 360 support is not yet tested on real hardware.\n";

#[derive(Subcommand)]
pub enum Command {
    /// Print the current readings of the connected farbwerk 360
    Status,
    /// Print the lighting settings and sensor offsets stored on the
    /// farbwerk 360
    Get {
        /// Only print entries whose name contains this text
        filter: Option<String>,
    },
    /// Change the lighting of LED controllers in use, for example:
    /// rgbpx.led3.effect=wave rgbpx.led3.colour1=#ff8800
    Set {
        #[arg(required = true, value_name = "NAME=VALUE")]
        changes: Vec<String>,
        /// Do not make the device keep the change across a power loss
        #[arg(long)]
        no_save: bool,
        /// Write without first keeping a copy of the settings read from
        /// the device in Coldplate's folder
        #[arg(long)]
        no_keep: bool,
    },
    /// Save the raw status and settings reports to a folder
    Dump {
        /// Folder to write the reports into; created if missing
        dir: PathBuf,
    },
    /// Write a saved settings report back to the farbwerk 360
    Restore {
        /// Settings report as saved by `dump` (feature-03.bin)
        file: PathBuf,
        /// Actually write; without this the changes are only listed
        #[arg(long)]
        apply: bool,
        /// Do not make the device keep the change across a power loss
        #[arg(long)]
        no_save: bool,
        /// Write without first keeping a copy of the settings read from
        /// the device in Coldplate's folder
        #[arg(long)]
        no_keep: bool,
    },
}

pub fn run(command: Command) -> CommandResult {
    match command {
        Command::Status => status(),
        Command::Get { filter } => get(filter.as_deref()),
        Command::Set {
            changes,
            no_save,
            no_keep,
        } => set(&changes, !no_save, Keep::unless(no_keep)),
        Command::Dump { dir } => dump(&dir),
        Command::Restore {
            file,
            apply,
            no_save,
            no_keep,
        } => restore(&file, apply, !no_save, Keep::unless(no_keep)),
    }
}

fn open(access: Access) -> Result<Farbwerk360, Box<dyn Error>> {
    let nodes = Farbwerk360::find()?;
    let Some(node) = nodes.first() else {
        return Err("no farbwerk 360 is connected".into());
    };
    let opened = match access {
        Access::ReadOnly => Farbwerk360::open_read_only(node),
        Access::ReadWrite => Farbwerk360::open_read_write(node),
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
        "farbwerk 360 on {}, firmware {}{}",
        device.path().display(),
        status.firmware,
        firmware_note(&versions::FARBWERK_360, status.firmware)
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
    print(&text)
}

fn shown(setting: Setting, raw: Option<i32>) -> String {
    let Some(raw) = raw else {
        return "not in use".to_string();
    };
    match setting.unit() {
        "" => setting.format(raw),
        unit => format!("{} {unit}", setting.format(raw)),
    }
}

fn offset_key(sensor: usize) -> String {
    format!("sensor{}.offset", sensor + 1)
}

fn get(filter: Option<&str>) -> CommandResult {
    let device = open(Access::ReadOnly)?;
    let settings = device.read_settings()?;
    let wanted = |key: &str| filter.is_none_or(|filter| key.contains(filter));
    let routes = settings.routes();

    let mut text = String::new();
    if routes.is_none() {
        text.push_str(
            "The table that places the LED controllers on the strips is not in a form \
             Coldplate knows; where each controller sits is not shown.\n",
        );
    }
    let mut offsets_shown = false;
    for (index, offset) in settings
        .temperature_offsets_centidegrees()
        .into_iter()
        .enumerate()
    {
        let key = offset_key(index);
        if wanted(&key) {
            writeln!(text, "{key} = {:.2} °C", f64::from(offset) / 100.0)?;
            offsets_shown = true;
        }
    }
    if offsets_shown {
        // i18n: coldplatectl farbwerk360 get, after the lines sensor1.offset to sensor4.offset; "set" and "restore" are command names
        let note = tr(
            "The sensor offsets are only shown: set does not change them, and restore writes them \
             back with the rest of the file.",
        );
        writeln!(text, "{note}")?;
    }
    let mut unused: Vec<Controller> = Vec::new();
    for setting in Setting::all() {
        if let Setting::Led(controller, _) = setting
            && routes.is_some()
            && !settings.in_use(controller)
        {
            if !unused.contains(&controller) {
                unused.push(controller);
                let key = format!("rgbpx.led{}", controller.number());
                if wanted(&key) {
                    writeln!(text, "{key} = not in use")?;
                }
            }
            continue;
        }
        let key = setting.to_string();
        if wanted(&key) {
            writeln!(text, "{key} = {}", shown(setting, settings.get(setting)))?;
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

fn write_and_save(
    device: &mut Farbwerk360,
    before: &Settings,
    settings: &Settings,
    save: bool,
    keep: Keep,
) -> CommandResult {
    print(UNTESTED)?;
    before_write_notice(device.path(), DriverPwm::Apart)?;
    keep_before_write(
        keep,
        "farbwerk360",
        device.path(),
        before.as_report(),
        false,
    )?;
    device.write_settings(settings)?;
    if !save {
        return print("Written and read back. Not saved: a power loss will undo this.\n");
    }
    let told = print(&format!(
        "Written and read back. Saving in {:.1} s.\n",
        SAVE_DELAY.as_secs_f32()
    ));
    save_after(SAVE_DELAY, told, || Ok(device.save()?))
}

fn set(changes: &[String], save: bool, keep: Keep) -> CommandResult {
    let mut wanted = Vec::new();
    for change in changes {
        let (key, value) = change
            .split_once('=')
            .ok_or_else(|| format!("{change:?} is not of the form NAME=VALUE"))?;
        let setting: Setting = key.parse()?;
        let raw = setting
            .parse(value)
            .map_err(|error| format!("{setting} cannot be set to {value:?}: {error}"))?;
        wanted.push((setting, raw));
    }

    let mut device = open(Access::ReadWrite)?;
    let before = device.read_settings()?;
    let mut after = before.clone();
    for &(setting, raw) in &wanted {
        after.set(setting, raw)?;
    }
    let differences = before.differences(&after);
    if differences.is_empty() {
        return print("The device already holds these values. Nothing written.\n");
    }
    print(&list_differences(&differences))?;
    write_and_save(&mut device, &before, &after, save, keep)
}

fn describe_differences(from: &Settings, to: &Settings) -> (usize, String) {
    let differences = from.differences(to);
    let unexplained = from.unexplained_differences(to);
    let mut text = list_differences(&differences);
    text.push_str(&crate::unknown_bytes(
        &unexplained,
        from.as_report(),
        to.as_report(),
        |offset| Settings::temperature_offset_sensor(offset).map(offset_key),
    ));
    (differences.len() + unexplained.len(), text)
}

fn restore(file: &Path, apply: bool, save: bool, keep: Keep) -> CommandResult {
    let report =
        fs::read(file).map_err(|error| format!("cannot read {}: {error}", file.display()))?;
    let wanted =
        Settings::from_report(&report).map_err(|error| format!("{}: {error}", file.display()))?;
    let mut device = open(if apply {
        Access::ReadWrite
    } else {
        Access::ReadOnly
    })?;
    let current = device.read_settings()?;

    let (count, text) = describe_differences(&current, &wanted);
    if count == 0 {
        return print("The device already matches this file. Nothing written.\n");
    }
    print(&text)?;
    if !apply {
        return print(&format!(
            "Nothing written. Add --apply to write these {count} differences.\n"
        ));
    }
    write_and_save(&mut device, &current, &wanted, save, keep)
}

fn dump(dir: &Path) -> CommandResult {
    let mut device = open(Access::ReadOnly)?;
    fs::create_dir_all(dir).map_err(|error| format!("cannot create {}: {error}", dir.display()))?;

    let mut summary = String::new();
    let status = device.read_status_report(STATUS_TIMEOUT)?;
    save_file(dir, "input-01.bin", &status, &mut summary)?;
    let settings = device.read_settings()?;
    save_file(dir, "feature-03.bin", settings.as_report(), &mut summary)?;
    print(&summary)
}
