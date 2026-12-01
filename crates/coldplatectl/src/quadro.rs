use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;

use clap::Subcommand;
use coldplate_device::quadro::{Quadro, SAVE_DELAY};
use coldplate_proto::quadro::{Difference, PumpRisk, Setting, Settings, pump_risk};

use crate::{Access, CommandResult, STATUS_TIMEOUT, print, save_file};

const UNTESTED: &str = "Note: Coldplate's QUADRO support is not yet tested on real hardware.\n";

#[derive(Subcommand)]
pub enum Command {
    /// Print the current readings of the connected QUADRO
    Status,
    /// Print the settings stored on the QUADRO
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
    },
    /// Save the raw status and settings reports to a folder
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
    },
}

pub fn run(command: Command) -> CommandResult {
    match command {
        Command::Status => status(),
        Command::Get { filter } => get(filter.as_deref()),
        Command::Set {
            changes,
            no_save,
            force,
        } => set(&changes, !no_save, force),
        Command::Dump { dir } => dump(&dir),
        Command::Restore {
            file,
            apply,
            no_save,
            force,
        } => restore(&file, apply, !no_save, force),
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
        if error.kind() == io::ErrorKind::PermissionDenied {
            format!(
                "no permission to open {}. Install the Coldplate udev rule \
                 (packaging/udev/install-udev-rule.sh) and try again",
                node.display()
            )
            .into()
        } else {
            format!("cannot open {}: {error}", node.display()).into()
        }
    })
}

fn status() -> CommandResult {
    let mut device = open(Access::ReadOnly)?;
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
    for (index, fan) in status.fans.iter().enumerate() {
        writeln!(
            text,
            "Fan {}: {:5} rpm  {:6.2} %  {:5.2} V  {:5.3} A  {:5.2} W",
            index + 1,
            fan.rpm,
            f64::from(fan.power_centipercent) / 100.0,
            f64::from(fan.voltage_centivolts) / 100.0,
            f64::from(fan.current_milliamps) / 1000.0,
            f64::from(fan.power_centiwatts) / 100.0
        )?;
    }
    print(&text)
}

fn shown(setting: Setting, raw: i32) -> String {
    match setting.unit() {
        "" => setting.format(raw),
        unit => format!("{} {unit}", setting.format(raw)),
    }
}

fn get(filter: Option<&str>) -> CommandResult {
    let settings = open(Access::ReadOnly)?.read_settings()?;
    let mut text = String::new();
    for setting in Setting::all() {
        let key = setting.to_string();
        if filter.is_none_or(|filter| key.contains(filter)) {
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

fn finish_write(device: &Quadro, save: bool) -> CommandResult {
    if !save {
        return print("Written and read back. Not saved: a power loss will undo this.\n");
    }
    print(&format!(
        "Written and read back. Saving in {:.1} s.\n",
        SAVE_DELAY.as_secs_f32()
    ))?;
    thread::sleep(SAVE_DELAY);
    device.save()?;
    print("Saved.\n")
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

fn set(changes: &[String], save: bool, force: bool) -> CommandResult {
    let wanted = parse_changes(changes)?;
    refuse_pump_risks(wanted.iter().copied(), force)?;

    let device = open(Access::ReadWrite)?;
    let before = device.read_settings()?;
    let after = changed(&before, &wanted)?;
    let differences = before.differences(&after);
    if differences.is_empty() {
        return print("The device already holds these values. Nothing written.\n");
    }
    print(&list_differences(&differences))?;
    print(UNTESTED)?;
    device.write_settings(&after)?;
    finish_write(&device, save)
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

fn restore(file: &Path, apply: bool, save: bool, force: bool) -> CommandResult {
    let report =
        fs::read(file).map_err(|error| format!("cannot read {}: {error}", file.display()))?;
    let wanted =
        Settings::from_report(&report).map_err(|error| format!("{}: {error}", file.display()))?;
    let device = open(if apply {
        Access::ReadWrite
    } else {
        Access::ReadOnly
    })?;
    let current = device.read_settings()?;

    let differences = current.differences(&wanted);
    let unexplained = current.unexplained_differences(&wanted);
    if differences.is_empty() && unexplained.is_empty() {
        return print("The device already matches this file. Nothing written.\n");
    }
    let mut text = list_differences(&differences);
    if !unexplained.is_empty() {
        let offsets: Vec<String> = unexplained
            .iter()
            .map(|offset| format!("{offset:#05x}"))
            .collect();
        writeln!(
            text,
            "{} bytes outside the known settings differ, at {}",
            unexplained.len(),
            offsets.join(" ")
        )?;
    }
    print(&text)?;
    let count = differences.len() + unexplained.len();
    if !apply {
        return print(&format!(
            "Nothing written. Add --apply to write these {count} differences.\n"
        ));
    }
    refuse_pump_risks(
        differences
            .iter()
            .map(|difference| (difference.setting, difference.to)),
        force,
    )?;
    print(UNTESTED)?;
    device.write_settings(&wanted)?;
    finish_write(&device, save)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_that_could_stop_a_pump_need_force() {
        let refused = |changes: &[&str], force: bool| {
            let changes: Vec<String> = changes.iter().map(|change| change.to_string()).collect();
            refuse_pump_risks(parse_changes(&changes).unwrap(), force).is_err()
        };
        assert!(refused(&["fan1.minimum-power=19.99"], false));
        assert!(refused(&["fan2.maximum-power=10"], false));
        assert!(refused(&["fan3.fallback-power=0"], false));
        assert!(refused(&["fan4.power=5"], false));
        assert!(refused(&["fan4.power=30", "fan4.curve16.power=15"], false));
        assert!(refused(&["fan1.hold-minimum-power=off"], false));
        assert!(!refused(&["fan4.power=5"], true));
        assert!(!refused(
            &["fan1.minimum-power=20", "fan1.curve1.power=20"],
            false
        ));
        assert!(!refused(
            &["fan1.target-temperature=0", "fan1.start-boost=off"],
            false
        ));
    }
}
