use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use clap::Subcommand;
use coldplate_device::farbwerk360::{Farbwerk360, SAVE_DELAY};
use coldplate_device::hidraw;
use coldplate_i18n::{tr, trf};
use coldplate_ipc::farbwerk;
use coldplate_ipc::farbwerk::backup::{self, Target};
use coldplate_proto::farbwerk360::{
    CONTROLLER_COUNT, CONTROLLER_LEDS, Controller, Difference, LedField, Setting, Settings, Status,
    TemperatureSensor,
};
use coldplate_proto::versions;

use crate::{
    Access, CommandResult, DriverPwm, Keep, STATUS_FILE, STATUS_TIMEOUT, before_write_notice,
    firmware_note, keep_before_write, own_dump, preview_restore, print, refuse_foreign_bytes,
    save_after, save_file,
};

const UNTESTED: &str = "Coldplate's farbwerk 360 support is not yet tested on real hardware.\n";

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum Page {
    Sensors,
    Rgbpx,
}

#[derive(Subcommand)]
pub enum Command {
    #[command(about = "Print the current readings of the connected farbwerk 360")]
    Status,
    #[command(about = "Print the lighting settings and sensor offsets stored on the farbwerk 360")]
    Get {
        #[arg(help = "Only print entries whose name contains this text")]
        filter: Option<String>,
    },
    #[command(
        about = "Change temperature offsets or lighting on existing LED controllers. Examples include sensor1.offset=-0.25 and rgbpx.led3.effect=wave"
    )]
    Set {
        #[arg(required = true, value_name = "NAME=VALUE")]
        changes: Vec<String>,
        #[arg(
            long,
            help = "Do not make the device keep the change across a power loss"
        )]
        no_save: bool,
        #[arg(
            long,
            help = "Write without first keeping a copy of the settings read from the device in Coldplate's folder"
        )]
        no_keep: bool,
    },
    #[command(about = "Copy the visible effect settings between two existing LED controllers")]
    CopyEffect {
        #[arg(value_parser = controller, help = "Source LED controller number (1 to 20)")]
        from: Controller,
        #[arg(value_parser = controller, help = "Destination LED controller number (1 to 20)")]
        to: Controller,
        #[arg(long, help = "Write the changes. Without this option, only list them")]
        apply: bool,
        #[arg(
            long,
            help = "Do not make the device keep the change across a power loss"
        )]
        no_save: bool,
        #[arg(
            long,
            help = "Write without first keeping a copy of the settings read from the device in Coldplate's folder"
        )]
        no_keep: bool,
    },
    #[command(about = "Preview moving an existing LED controller to another position or output")]
    MoveController {
        #[arg(value_parser = controller, help = "LED controller number (1 to 20)")]
        controller: Controller,
        #[arg(long, value_parser = clap::value_parser!(u8).range(0..=3), help = "Destination output (0 to 3 for RGBpx 1 to 4)")]
        strip: u8,
        #[arg(long, value_parser = clap::value_parser!(u8).range(0..=75), help = "Start position (0 to 75 for LED 1 to 76)")]
        first_led: u8,
        #[arg(long, help = "Write and save the move")]
        apply: bool,
    },
    #[command(
        about = "Preview a copy of an LED controller at the same position in the next free slot"
    )]
    DuplicateController {
        #[arg(value_parser = controller, help = "Source LED controller number (1 to 20)")]
        controller: Controller,
        #[arg(long, help = "Write and save the copy")]
        apply: bool,
    },
    #[command(about = "Preview removing the last LED controller while an identical effect remains")]
    RemoveController {
        #[arg(value_parser = controller, help = "LED controller number (1 to 20)")]
        controller: Controller,
        #[arg(long, help = "Write and save the removal")]
        apply: bool,
    },
    #[command(about = "Save the raw reports and a Coldplate backup to a folder")]
    Dump {
        #[arg(help = "Folder to write the reports into; created if missing")]
        dir: PathBuf,
    },
    #[command(about = "Preview or apply a Coldplate backup or a raw settings report")]
    Restore {
        #[arg(
            help = "Coldplate backup (farbwerk360-settings.json) or raw settings report (feature-03.bin)"
        )]
        file: PathBuf,
        #[arg(
            long,
            value_enum,
            help = "Select one page from a Coldplate backup. Required with --apply for JSON"
        )]
        page: Option<Page>,
        #[arg(
            long,
            help = "Actually write; without this the changes are only listed"
        )]
        apply: bool,
        #[arg(
            long,
            help = "Write bytes Coldplate does not know from a file that is not this farbwerk 360's own dump"
        )]
        unknown_bytes: bool,
        #[arg(
            long,
            help = "Do not make the device keep the change across a power loss"
        )]
        no_save: bool,
        #[arg(
            long,
            help = "Write without first keeping a copy of the settings read from the device in Coldplate's folder"
        )]
        no_keep: bool,
    },
}

pub fn run(serial: Option<&str>, command: Command) -> CommandResult {
    match command {
        Command::Status => status(serial),
        Command::Get { filter } => get(serial, filter.as_deref()),
        Command::Set {
            changes,
            no_save,
            no_keep,
        } => set(serial, &changes, !no_save, Keep::unless(no_keep)),
        Command::CopyEffect {
            from,
            to,
            apply,
            no_save,
            no_keep,
        } => copy_effect(serial, from, to, apply, !no_save, Keep::unless(no_keep)),
        Command::MoveController {
            controller,
            strip,
            first_led,
            apply,
        } => move_controller(serial, controller, strip, first_led, apply),
        Command::DuplicateController { controller, apply } => {
            change_slot(serial, controller, false, apply)
        }
        Command::RemoveController { controller, apply } => {
            change_slot(serial, controller, true, apply)
        }
        Command::Dump { dir } => dump(serial, &dir),
        Command::Restore {
            file,
            page,
            apply,
            unknown_bytes,
            no_save,
            no_keep,
        } => restore(
            serial,
            &file,
            page,
            apply,
            unknown_bytes,
            !no_save,
            Keep::unless(no_keep),
        ),
    }
}

struct Connection {
    device: Farbwerk360,
    found: hidraw::Found,
    firmware: Option<u16>,
}

impl Connection {
    fn check(&mut self, expected: &Settings) -> CommandResult {
        let status = self.device.verified_status(&self.found, STATUS_TIMEOUT)?;
        if Some(status.firmware) != self.firmware || self.device.read_settings()? != *expected {
            return Err("the farbwerk 360 or its settings changed. Check the device again".into());
        }
        Ok(())
    }
}

fn open(serial: Option<&str>, access: Access) -> Result<Connection, Box<dyn Error>> {
    let found = Farbwerk360::selected(serial)?;
    let mut device = open_found(&found, access)?;
    let firmware = if serial.is_some() || access == Access::ReadWrite {
        Some(device.verified_status(&found, STATUS_TIMEOUT)?.firmware)
    } else {
        None
    };
    Ok(Connection {
        device,
        found,
        firmware,
    })
}

fn open_found(found: &hidraw::Found, access: Access) -> Result<Farbwerk360, Box<dyn Error>> {
    let node = found
        .node
        .as_ref()
        .ok_or("the selected farbwerk 360 has no hidraw device file")?;
    let device = match access {
        Access::ReadOnly => Farbwerk360::open_read_only(node),
        Access::ReadWrite => Farbwerk360::open_read_write(node),
    }
    .map_err(|error| hidraw::open_refused(node, &error, coldplate_ipc::udev::how_to_install))?;
    Ok(device)
}

fn status(serial: Option<&str>) -> CommandResult {
    let found = Farbwerk360::selected(serial)?;
    let mut device = open_found(&found, Access::ReadOnly)?;
    let status = device.verified_status(&found, STATUS_TIMEOUT)?;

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

fn get(serial: Option<&str>, filter: Option<&str>) -> CommandResult {
    let device = open(serial, Access::ReadOnly)?.device;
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

fn check_offsets(current: &Settings, wanted: &Settings) -> CommandResult {
    for sensor in TemperatureSensor::all() {
        let key = Setting::TemperatureOffset(sensor);
        let (old, new) = (current.get(key), wanted.get(key));
        if old != new
            && ![old, new]
                .into_iter()
                .all(|v| v.is_some_and(|v| key.accepts(v)))
        {
            return Err(
                format!("Cannot change or restore {key} outside -15.00 to 15.00 °C.").into(),
            );
        }
    }
    Ok(())
}

fn write_and_save(
    connection: &mut Connection,
    before: &Settings,
    settings: &Settings,
    save: bool,
    keep: Keep,
) -> CommandResult {
    let device = &connection.device;
    print(UNTESTED)?;
    before_write_notice(device.path(), DriverPwm::Apart)?;
    keep_before_write(
        keep,
        "farbwerk360",
        device.path(),
        before.as_report(),
        false,
    )?;
    connection.check(before)?;
    connection.device.write_settings(settings)?;
    if !save {
        return print("Written and read back. Not saved: a power loss will undo this.\n");
    }
    let told = print(&format!(
        "Written and read back. Saving in {:.1} s.\n",
        SAVE_DELAY.as_secs_f32()
    ));
    save_after(SAVE_DELAY, told, || {
        connection.check(settings)?;
        connection.device.save()?;
        connection.check(settings)
    })
}

fn set(serial: Option<&str>, changes: &[String], save: bool, keep: Keep) -> CommandResult {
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

    let mut connection = open(serial, Access::ReadWrite)?;
    let before = connection.device.read_settings()?;
    let mut after = before.clone();
    for &(setting, raw) in &wanted {
        after.set(setting, raw)?;
    }
    let differences = before.differences(&after);
    if differences.is_empty() {
        return print("The device already holds these values. Nothing written.\n");
    }
    print(&list_differences(&differences))?;
    check_offsets(&before, &after)?;
    write_and_save(&mut connection, &before, &after, save, keep)
}

fn controller(text: &str) -> Result<Controller, String> {
    text.parse()
        .ok()
        .and_then(Controller::from_number)
        .ok_or_else(|| format!("expected an LED controller number from 1 to {CONTROLLER_COUNT}"))
}

fn copy_effect(
    serial: Option<&str>,
    from: Controller,
    to: Controller,
    apply: bool,
    save: bool,
    keep: Keep,
) -> CommandResult {
    let access = if apply {
        Access::ReadWrite
    } else {
        Access::ReadOnly
    };
    let mut connection = open(serial, access)?;
    let before = connection.device.read_settings()?;
    let after = farbwerk::copy_effect(&before, from, to)?;
    let label = |led: Controller| -> Result<String, &'static str> {
        let strip = before
            .get(Setting::Led(led, LedField::Strip))
            .ok_or("LED controller is not in use")?;
        Ok(format!("rgbpx.led{} (RGBpx {})", led.number(), strip + 1))
    };
    print(&format!("{} -> {}\n", label(from)?, label(to)?))?;
    if before == after {
        let message = tr("The device already holds these values. Nothing written.");
        return print(&format!("{message}\n"));
    }
    print(&list_differences(&before.differences(&after)))?;
    if !apply {
        let message = tr("Preview only. Add --apply to copy the effect.");
        return print(&format!("{message}\n"));
    }
    write_and_save(&mut connection, &before, &after, save, keep)
}

fn range(settings: &Settings, led: Controller) -> Result<String, &'static str> {
    let route = settings
        .placements()
        .and_then(|routes| routes.into_iter().find(|r| r.controller == led))
        .ok_or("LED controller is not in use")?;
    let first = i32::from(route.first_led);
    Ok(format!(
        "RGBpx {}, LEDs {}–{}",
        route.strip + 1,
        first + 1,
        first + CONTROLLER_LEDS
    ))
}

fn overlaps(text: &mut String, settings: &Settings, led: Controller) -> CommandResult {
    writeln!(
        text,
        "{}",
        tr("Coldplate assumes each controller lights 15 LEDs.")
    )?;
    for note in farbwerk::overlaps(settings, [led]) {
        writeln!(text, "{note}")?;
    }
    Ok(())
}

fn changed_controller(before: &Settings, after: &Settings) -> Result<Controller, &'static str> {
    match before.changed_records(after).as_deref() {
        Some([led]) => Ok(*led),
        _ => Err("cannot identify the changed LED controller"),
    }
}

fn change_slot(serial: Option<&str>, led: Controller, remove: bool, apply: bool) -> CommandResult {
    let access = if apply {
        Access::ReadWrite
    } else {
        Access::ReadOnly
    };
    let mut connection = open(serial, access)?;
    let before = connection.device.read_settings()?;
    let after = if remove {
        farbwerk::remove(&before, led)?
    } else {
        farbwerk::duplicate(&before, led)?
    };
    let mut text = format!("farbwerk 360 {}\n", connection.found.serial);
    if remove {
        writeln!(
            text,
            "{}",
            // i18n: coldplatectl preview. {0} is a controller number, {1} its LEDs. Keep rgbpx.led unchanged.
            trf(
                "Remove rgbpx.led{0} ({1})",
                &[&led.number(), &range(&before, led)?]
            )
        )?;
        overlaps(&mut text, &before, led)?;
    } else {
        let added = changed_controller(&before, &after)?;
        writeln!(
            text,
            "{}",
            // i18n: coldplatectl preview. {0} is the source, {1} the copy, {2} its LEDs. Keep rgbpx.led unchanged.
            trf(
                "Duplicate rgbpx.led{0} as rgbpx.led{1} ({2})",
                &[&led.number(), &added.number(), &range(&after, added)?]
            )
        )?;
        writeln!(
            text,
            "{}",
            tr(
                "The copy keeps all settings, including hidden ones. Overlapping effects may change the colours. Apply before moving the copy."
            )
        )?;
        overlaps(&mut text, &after, added)?;
    }
    writeln!(
        text,
        "{}",
        // i18n: coldplatectl. Keep the command name restore unchanged.
        tr("To undo this change, preview restore with the copy kept before writing.")
    )?;
    if !apply {
        writeln!(
            text,
            "{}",
            // i18n: coldplatectl. Keep --apply unchanged.
            tr("Preview only. Add --apply to write and save.")
        )?;
        return print(&text);
    }
    print(&text)?;
    write_and_save(&mut connection, &before, &after, true, Keep::Copy)
}

fn move_controller(
    serial: Option<&str>,
    led: Controller,
    strip: u8,
    first_led: u8,
    apply: bool,
) -> CommandResult {
    let access = if apply {
        Access::ReadWrite
    } else {
        Access::ReadOnly
    };
    let mut connection = open(serial, access)?;
    let before = connection.device.read_settings()?;
    let after = farbwerk::move_controller(&before, led, strip, first_led)?;
    let mut text = format!(
        "rgbpx.led{}: {} -> {}\n",
        led.number(),
        range(&before, led)?,
        range(&after, led)?
    );
    overlaps(&mut text, &after, led)?;
    if before == after {
        writeln!(
            text,
            "{}",
            tr("The device already holds these values. Nothing written.")
        )?;
        return print(&text);
    }
    text.push_str(&list_differences(&before.differences(&after)));
    if !apply {
        writeln!(
            text,
            "{}",
            tr("Preview only. Add --apply to move the controller.")
        )?;
        return print(&text);
    }
    print(&text)?;
    write_and_save(&mut connection, &before, &after, true, Keep::Copy)
}

fn describe_differences(from: &Settings, to: &Settings) -> (usize, usize, String) {
    let differences = from.differences(to);
    let unexplained = from.unexplained_differences(to);
    let mut text = list_differences(&differences);
    let count = differences.len() + unexplained.len();
    text.push_str(&crate::unknown_bytes(
        &unexplained,
        from.as_report(),
        to.as_report(),
        |_| None,
    ));
    (count, unexplained.len(), text)
}

fn kept_undo(
    file: &Path,
    before_write: &Path,
    serial: &str,
    current: &Settings,
    wanted: &Settings,
) -> bool {
    if serial.trim().is_empty()
        || !file
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with("-feature-03.bin"))
        || !file.symlink_metadata().is_ok_and(|entry| entry.is_file())
    {
        return false;
    }
    let (Ok(file), Ok(root)) = (file.canonicalize(), before_write.canonicalize()) else {
        return false;
    };
    let folder = root.join(format!(
        "farbwerk360-{:08x}",
        coldplate_ipc::short_hash(serial.trim())
    ));
    if file.parent() != Some(folder.as_path()) {
        return false;
    }
    matches!(
        farbwerk::slot_change(wanted, current),
        Some(farbwerk::Slot::Duplicate { .. } | farbwerk::Slot::Remove { .. })
    )
}

fn check_restore(
    file: &Path,
    serial: &str,
    current: &Settings,
    wanted: &Settings,
    apply: bool,
    allowed: bool,
    device_status: impl FnOnce() -> Option<Vec<u8>>,
) -> Result<bool, Box<dyn Error>> {
    let (count, unknown, mut text) = describe_differences(current, wanted);
    if count == 0 {
        print("The device already matches this file. Nothing written.\n")?;
        return Ok(false);
    }
    let undo = crate::Folders::current()
        .is_some_and(|folders| kept_undo(file, &folders.before_write, serial, current, wanted));
    if undo {
        let led = changed_controller(current, wanted)?;
        let placed = if current.in_use(led) { current } else { wanted };
        writeln!(
            text,
            "{}",
            // i18n: coldplatectl restore. {0} is a controller number, {1} its LEDs. Keep rgbpx.led unchanged.
            trf(
                "Undo the change to rgbpx.led{0} ({1}) from the kept copy.",
                &[&led.number(), &range(placed, led)?]
            )
        )?;
        overlaps(&mut text, placed, led)?;
    }
    let own = unknown == 0
        || undo
        || own_dump(file, device_status, |report| {
            Status::parse(report).ok().map(|s| s.serial)
        });
    if !own {
        text.push_str(&crate::dump_warning());
    }
    print(&text)?;
    check_offsets(current, wanted)?;
    if !apply {
        preview_restore(count, own, allowed)?;
        return Ok(false);
    }
    refuse_foreign_bytes(own, unknown, allowed)?;
    Ok(true)
}

fn review_backup(
    file: &backup::Backup,
    current: &Settings,
    page: Option<Page>,
) -> Result<Option<Settings>, Box<dyn Error>> {
    if file.keeps_other_values(current) {
        print("The device keeps differing unknown bytes and unused LED controllers.\n")?;
    }
    let pages: &[_] = match page {
        Some(Page::Sensors) => &[backup::Page::Sensors],
        Some(Page::Rgbpx) => &[backup::Page::Rgbpx],
        None => &[backup::Page::Sensors, backup::Page::Rgbpx],
    };
    let mut pending = None;
    for &area in pages {
        let name = match area {
            backup::Page::Sensors => "sensors",
            backup::Page::Rgbpx => "rgbpx",
        };
        match file.settings(current, area) {
            Ok(None) => print(&format!("{name} already matches.\n"))?,
            Ok(Some(after)) => {
                print(&format!(
                    "--page {name}\n{}",
                    list_differences(&current.differences(&after))
                ))?;
                pending = Some(after);
            }
            Err(message) if page.is_none() => {
                print(&format!("{name} cannot be restored. {message}\n"))?
            }
            Err(message) => return Err(message.into()),
        }
    }
    Ok(pending)
}

fn restore(
    serial: Option<&str>,
    file: &Path,
    page: Option<Page>,
    apply: bool,
    allowed: bool,
    save: bool,
    keep: Keep,
) -> CommandResult {
    let report = backup::read_file(file)
        .map_err(|error| format!("cannot read {}: {error}", file.display()))?;
    let json = report.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{');
    let raw = if json {
        if allowed {
            return Err("a Coldplate backup always preserves unknown bytes".into());
        }
        if apply && page.is_none() {
            return Err(
                "choose one page with --page sensors or --page rgbpx before applying a backup"
                    .into(),
            );
        }
        None
    } else {
        if page.is_some() {
            return Err("--page needs a Coldplate JSON backup".into());
        }
        Some(
            Settings::from_report(&report)
                .map_err(|error| format!("{}: {error}", file.display()))?,
        )
    };
    let mut connection = open(
        serial,
        if apply {
            Access::ReadWrite
        } else {
            Access::ReadOnly
        },
    )?;
    let current = connection.device.read_settings()?;
    let wanted = if let Some(wanted) = raw {
        if !check_restore(
            file,
            &connection.found.serial,
            &current,
            &wanted,
            apply,
            allowed,
            || connection.device.read_status_report(STATUS_TIMEOUT).ok(),
        )? {
            return Ok(());
        }
        wanted
    } else {
        let status = connection
            .device
            .verified_status(&connection.found, STATUS_TIMEOUT)?;
        let backup = Target::from_status(&status).open(&report)?;
        let pending = review_backup(&backup, &current, page)?;
        if !apply {
            return print("Nothing written. Review one page with --page before adding --apply.\n");
        }
        let Some(after) = pending else {
            return print("Nothing written.\n");
        };
        after
    };
    write_and_save(&mut connection, &current, &wanted, save, keep)
}

fn dump(serial: Option<&str>, dir: &Path) -> CommandResult {
    let Connection {
        mut device, found, ..
    } = open(serial, Access::ReadOnly)?;
    fs::create_dir_all(dir).map_err(|error| format!("cannot create {}: {error}", dir.display()))?;

    let mut summary = String::new();
    let status = device.read_status_report(STATUS_TIMEOUT)?;
    save_file(dir, STATUS_FILE, &status, &mut summary)?;
    let settings = device.read_settings()?;
    save_file(dir, "feature-03.bin", settings.as_report(), &mut summary)?;
    let start = Status::parse(&status)?;
    let end = device.verified_status(&found, STATUS_TIMEOUT)?;
    if start.serial != end.serial || start.firmware != end.firmware {
        return Err("the farbwerk 360 changed during the backup".into());
    }
    let bytes = Target::from_status(&end).backup(&settings)?;
    save_file(dir, backup::FILE_NAME, &bytes, &mut summary)?;
    print(&summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::farbwerk360::{
        SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, STATUS_REPORT_ID, STATUS_REPORT_LEN,
    };

    fn settings(offset: i16, unknown: u8) -> Settings {
        let mut report = vec![0; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[2] = 1;
        report[8..10].copy_from_slice(&offset.to_be_bytes());
        report[14..16].copy_from_slice(&(-offset).to_be_bytes());
        report[0x11] = unknown;
        seal_report(&mut report);
        Settings::from_report(&report).unwrap()
    }

    #[test]
    fn a_restore_of_temperature_offsets_alone_needs_no_unknown_byte_permission() {
        let file = Path::new("feature-03.bin");
        let current = settings(0, 0);
        let wanted = settings(-150, 0);
        let (count, unknown, text) = describe_differences(&current, &wanted);
        assert_eq!((count, unknown), (2, 0));
        assert!(text.contains("sensor1.offset: 0.00 °C -> -1.50 °C"));
        assert!(text.contains("sensor4.offset: 0.00 °C -> 1.50 °C"));
        let no_status = || panic!("known changes need no status report");
        assert!(!check_restore(file, "", &current, &current, true, false, no_status).unwrap());
        assert!(check_restore(file, "", &current, &wanted, true, false, no_status).unwrap());
    }

    #[test]
    fn restoring_raw_bytes_cannot_bypass_temperature_offset_limits() {
        let file = Path::new("feature-03.bin");
        let normal = settings(0, 0);
        let outside = settings(1501, 0);
        for (current, wanted) in [(&normal, &outside), (&outside, &normal)] {
            assert!(check_restore(file, "", current, wanted, true, true, || None).is_err());
        }
        assert!(check_offsets(&outside, &settings(1501, 1)).is_ok());
    }

    #[test]
    fn only_a_kept_copy_for_this_unit_can_reverse_one_controller_change_without_permission() {
        use std::os::unix::fs::symlink;

        let mut report = settings(0, 0).as_report().to_vec();
        report[19..27].copy_from_slice(&[15, 1, 0xf0, 0, 0, 0, 0xff, 0xff]);
        report[1419] = 1;
        seal_report(&mut report);
        let before = Settings::from_report(&report).unwrap();
        let first = Controller::new(0).unwrap();
        let copied = farbwerk::duplicate(&before, first).unwrap();
        let removed = farbwerk::remove(&copied, Controller::new(1).unwrap()).unwrap();
        let twice = farbwerk::duplicate(&copied, first).unwrap();

        let serial = "00000-00004";
        let root =
            std::env::temp_dir().join(format!("coldplate-farbwerk-undo-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let folder = root.join(format!(
            "farbwerk360-{:08x}",
            coldplate_ipc::short_hash(serial)
        ));
        fs::create_dir(&folder).unwrap();
        let name = "saved-feature-03.bin";
        let file = folder.join(name);
        let alias = root.join("alias");
        symlink(&folder, &alias).unwrap();
        let link = folder.join("linked-feature-03.bin");
        symlink(&file, &link).unwrap();
        let qualifies = |path: &Path| kept_undo(path, &root, serial, &copied, &before);
        assert!(!qualifies(&file));
        fs::write(&file, before.as_report()).unwrap();
        assert!(qualifies(&file));
        assert!(qualifies(&alias.join(name)));
        assert!(qualifies(&folder.join("../alias").join(name)));
        assert!(!qualifies(&link));
        for other in [root.join(name), folder.join("renamed.bin")] {
            fs::copy(&file, &other).unwrap();
            assert!(!qualifies(&other));
        }
        let other = "00000-00005";
        let foreign = root.join(format!(
            "farbwerk360-{:08x}",
            coldplate_ipc::short_hash(other)
        ));
        fs::create_dir(&foreign).unwrap();
        fs::copy(&file, foreign.join(name)).unwrap();
        assert!(!qualifies(&foreign.join(name)));
        assert!(!kept_undo(&file, &root, other, &copied, &before));
        fs::remove_dir_all(&foreign).unwrap();
        symlink(&folder, &foreign).unwrap();
        assert!(!kept_undo(
            &foreign.join(name),
            &root,
            other,
            &copied,
            &before
        ));
        assert!(!kept_undo(&file, &root, "", &copied, &before));
        assert!(!kept_undo(&file, &root, serial, &twice, &before));
        let mut offset = before.clone();
        offset.set("sensor1.offset".parse().unwrap(), 25).unwrap();
        assert!(!kept_undo(&file, &root, serial, &offset, &before));
        fs::write(&file, copied.as_report()).unwrap();
        assert!(kept_undo(&file, &root, serial, &removed, &copied));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn restoring_unexplained_bytes_needs_a_matching_status_or_permission() {
        let folder =
            std::env::temp_dir().join(format!("coldplate-farbwerk-restore-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("feature-03.bin");
        let path = folder.join(STATUS_FILE);
        let current = settings(0, 0);
        let wanted = settings(-150, 0xab);
        let (count, unknown, text) = describe_differences(&current, &wanted);
        assert_eq!((count, unknown), (3, 1));
        assert!(text.contains("0x011: 00 -> ab"));
        let mut live = vec![0; STATUS_REPORT_LEN];
        live[0] = STATUS_REPORT_ID;
        live[3..7].copy_from_slice(&[1, 2, 3, 4]);
        let check = |apply, allowed| {
            check_restore(&file, "", &current, &wanted, apply, allowed, || {
                Some(live.clone())
            })
        };
        assert!(!check(false, false).unwrap());
        assert!(check(true, false).is_err());
        assert!(check(true, true).unwrap());
        for byte in [0, 3, 6] {
            let mut other = live.clone();
            other[byte] ^= 1;
            fs::write(&path, other).unwrap();
            assert!(check(true, false).is_err());
        }
        for len in [0, 7, STATUS_REPORT_LEN - 1] {
            fs::write(&path, &live[..len]).unwrap();
            assert!(check(true, false).is_err());
        }
        let mut blank = live.clone();
        blank[3..7].fill(0);
        fs::write(&path, &blank).unwrap();
        assert!(check_restore(&file, "", &current, &wanted, true, false, || Some(blank)).is_err());
        fs::write(&path, &live).unwrap();
        assert!(check_restore(&file, "", &current, &wanted, true, false, || None).is_err());
        assert!(!check(false, true).unwrap());
        assert!(check(true, false).unwrap());
        fs::remove_dir_all(&folder).unwrap();
    }
}
