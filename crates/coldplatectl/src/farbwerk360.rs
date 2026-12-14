use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use clap::Subcommand;
use coldplate_device::farbwerk360::{Farbwerk360, SAVE_DELAY};
use coldplate_device::hidraw;
use coldplate_i18n::{tr, trf};
use coldplate_ipc::farbwerk::backup::{self, Target};
use coldplate_ipc::farbwerk::{self, Slot};
use coldplate_ipc::{
    Event, FARBWERK_360_OFFSETS_SINCE, FARBWERK_360_SINCE, FARBWERK_360_SLOTS_SINCE, Request,
    write_message,
};
use coldplate_proto::farbwerk360::{
    CONTROLLER_COUNT, CONTROLLER_LEDS, Controller, Difference, LedField, Setting, Settings, Status,
    TemperatureSensor,
};
use coldplate_proto::versions;

use crate::saving::save_checked;
use crate::{
    Access, CommandResult, DriverPwm, Keep, STATUS_FILE, STATUS_TIMEOUT, before_write_notice,
    firmware_note, own_dump, preview_restore, print, refuse_foreign_bytes, save_file,
};

const UNTESTED: &str = "Coldplate's farbwerk 360 support is not yet tested on real hardware.\n";
const REVIEW: u32 = 1;
const WRITE: u32 = 2;
const ANSWER: Duration = Duration::from_secs(30);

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
    connect(Farbwerk360::selected(serial)?, access, serial.is_some())
}

fn connect(
    found: hidraw::Found,
    access: Access,
    by_serial: bool,
) -> Result<Connection, Box<dyn Error>> {
    let mut device = open_found(&found, access)?;
    let firmware = if by_serial || access == Access::ReadWrite {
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
    prepare_write(&connection.found, before, keep)?;
    connection.check(before)?;
    #[expect(
        clippy::disallowed_methods,
        reason = "farbwerk 360 settings, after the device, firmware and settings check"
    )]
    connection.device.write_settings(settings)?;
    if !save {
        return print("Written and read back. Not saved: a power loss will undo this.\n");
    }
    let told = print(&format!(
        "Written and read back. Saving in {:.1} s.\n",
        SAVE_DELAY.as_secs_f32()
    ));
    save_checked(
        SAVE_DELAY,
        told,
        connection,
        |connection| connection.check(settings),
        |connection| {
            #[expect(
                clippy::disallowed_methods,
                reason = "the farbwerk 360 save, between two checks of device, firmware and written settings"
            )]
            connection.device.save()?;
            Ok(())
        },
    )
}

fn prepare_write(found: &hidraw::Found, before: &Settings, keep: Keep) -> CommandResult {
    let node = found
        .node
        .as_ref()
        .ok_or("the selected farbwerk 360 has no hidraw device file")?;
    check_selection(found)?;
    print(UNTESTED)?;
    before_write_notice(node, DriverPwm::Apart)?;
    if keep == Keep::Copy {
        let key = crate::serial_key(&found.serial);
        crate::keep_copy("farbwerk360", &key, before.as_report(), false)?;
    }
    Ok(())
}

fn check_selection(found: &hidraw::Found) -> CommandResult {
    if Farbwerk360::selected(Some(&found.serial))? != *found {
        return Err(tr("The selected farbwerk 360 has changed. Read it again.").into());
    }
    Ok(())
}

enum Change<'a> {
    Set(&'a [(Setting, i32)]),
    Page,
    Controller(Slot),
}

enum Writer {
    Direct(Connection),
    Service(crate::through::Socket, hidraw::Found, u16),
}

impl Writer {
    fn open(
        serial: Option<&str>,
        apply: bool,
        since: Option<u32>,
    ) -> Result<(Self, Settings), Box<dyn Error>> {
        let found = Farbwerk360::selected(serial)?;
        if apply
            && let Some(since) = since
            && !found.serial.is_empty()
            && found.node.is_some()
            && let Some(mut service) = crate::service()?
            && let Some((firmware, before)) = reviewed(&mut service, &found.serial, since)?
        {
            std::thread::sleep(hidraw::CONTROL_SPACING);
            return Ok((Self::Service(service, found, firmware), before));
        }
        let access = if apply {
            Access::ReadWrite
        } else {
            Access::ReadOnly
        };
        let connection = connect(found, access, serial.is_some())?;
        let before = connection.device.read_settings()?;
        Ok((Self::Direct(connection), before))
    }

    fn serial(&self) -> &str {
        match self {
            Self::Direct(connection) => &connection.found.serial,
            Self::Service(_, found, _) => &found.serial,
        }
    }

    fn target(&mut self) -> Result<Target, Box<dyn Error>> {
        Ok(match self {
            Self::Direct(connection) => Target::from_status(
                &connection
                    .device
                    .verified_status(&connection.found, STATUS_TIMEOUT)?,
            ),
            Self::Service(_, found, firmware) => Target {
                serial: found.serial.clone(),
                firmware: *firmware,
                demo: false,
            },
        })
    }

    fn write(
        self,
        before: &Settings,
        after: &Settings,
        change: Change<'_>,
        save: bool,
        keep: Keep,
    ) -> CommandResult {
        let mut connection = match self {
            Self::Direct(connection) => connection,
            Self::Service(mut service, found, firmware) => {
                let edit = match change {
                    Change::Set(wanted) => named_edit(before, after, wanted),
                    Change::Page => Some(farbwerk::edit(before, after, None, REVIEW, None)?),
                    Change::Controller(slot) => {
                        Some(farbwerk::edit(before, after, None, REVIEW, Some(slot))?)
                    }
                };
                if let Some(edit) = edit {
                    prepare_write(&found, before, keep)?;
                    let expected = farbwerk::Snapshot::new(firmware, after, Some(before));
                    return written_through(&mut service, &found.serial, edit, &expected);
                }
                drop(service);
                check_selection(&found)?;
                let connection = connect(found, Access::ReadWrite, true)?;
                if connection.firmware != Some(firmware) {
                    return Err(tr("The selected farbwerk 360 has changed. Read it again.").into());
                }
                connection
            }
        };
        if matches!(change, Change::Set(_)) && keep == Keep::Copy {
            // i18n: coldplatectl writes the settings itself. restore is the command name.
            let line = tr(
                "Writing directly. The window cannot undo this change. To undo, preview restore with the copy kept before writing.",
            );
            print(&format!("{line}\n"))?;
        }
        write_and_save(&mut connection, before, after, save, keep)
    }
}

fn reviewed(
    service: &mut crate::Service<impl BufRead, impl Write>,
    serial: &str,
    since: u32,
) -> Result<Option<(u16, Settings)>, Box<dyn Error>> {
    write_message(&mut service.writer, &Request::Subscribe)?;
    let until = Instant::now() + crate::SERVICE_TIMEOUT;
    loop {
        match service.next(until)? {
            Event::Hello { protocol, .. } if protocol < since => return Ok(None),
            Event::Hello { .. } => break,
            Event::Failed { message } => return Err(crate::refusal(&message)),
            _ => {}
        }
    }
    let snapshot = answer(service, serial, REVIEW, None)?;
    let before = snapshot
        .current()
        .ok_or_else(|| tr("Coldplate cannot read the farbwerk 360 settings the service sent."))?;
    if !matches!(
        versions::of_firmware(snapshot.firmware),
        versions::Look::Running(_)
    ) {
        return Err(
            tr("The service could not confirm that the farbwerk 360 firmware is running.").into(),
        );
    }
    Ok(Some((snapshot.firmware, before)))
}

fn answer(
    service: &mut crate::Service<impl BufRead, impl Write>,
    serial: &str,
    query: u32,
    edit: Option<farbwerk::Edit>,
) -> Result<farbwerk::Snapshot, Box<dyn Error>> {
    let request = Request::Farbwerk360Settings {
        serial: serial.to_owned(),
        query,
        edit,
    };
    write_message(&mut service.writer, &request)?;
    let until = Instant::now() + ANSWER;
    loop {
        match service.next(until)? {
            Event::Farbwerk360Settings {
                serial: id,
                query: answered,
                result,
            } if id == serial && answered == query => {
                return result.map_err(|message| crate::refusal(&message));
            }
            Event::Failed { message } => return Err(crate::refusal(&message)),
            _ => {}
        }
    }
}

fn written_through(
    service: &mut crate::Service<impl BufRead, impl Write>,
    serial: &str,
    edit: farbwerk::Edit,
    expected: &farbwerk::Snapshot,
) -> CommandResult {
    let written = answer(service, serial, WRITE, Some(edit)).map_err(|error| {
        let advice = tr("Check the farbwerk 360 settings before trying again.");
        format!("{error}\n{advice}")
    })?;
    if written != *expected {
        return Err(
            tr("The service says it saved the change, but its reply differs from the review. Read the farbwerk 360 settings again. To undo, check Restore Previous in the window or preview a restore from the kept copy.").into(),
        );
    }
    crate::written_by_service()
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

    let (writer, before) = Writer::open(serial, true, named_since(&wanted, save, keep))?;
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
    writer.write(&before, &after, Change::Set(&wanted), save, keep)
}

fn named_since(wanted: &[(Setting, i32)], save: bool, keep: Keep) -> Option<u32> {
    if !save || keep == Keep::Nothing {
        return None;
    }
    if wanted
        .iter()
        .any(|(setting, _)| matches!(setting, Setting::TemperatureOffset(_)))
    {
        Some(FARBWERK_360_OFFSETS_SINCE)
    } else {
        Some(FARBWERK_360_SINCE)
    }
}

fn named_edit(
    before: &Settings,
    after: &Settings,
    wanted: &[(Setting, i32)],
) -> Option<farbwerk::Edit> {
    let edit = farbwerk::edit(before, after, None, REVIEW, None).ok()?;
    let named = edit.changes.iter().all(|change| {
        let setting = change.name.parse::<Setting>().ok();
        wanted
            .iter()
            .rev()
            .find(|(asked, _)| Some(*asked) == setting)
            .is_some_and(|&(_, raw)| raw == change.value)
    });
    let undone = farbwerk::apply(after, &farbwerk::changes(after, before));
    (named && undone.as_ref() == Ok(before)).then_some(edit)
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
    let since = (save && keep == Keep::Copy).then_some(FARBWERK_360_SINCE);
    let (writer, before) = Writer::open(serial, apply, since)?;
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
    writer.write(&before, &after, Change::Page, save, keep)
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
    let (writer, before) = Writer::open(serial, apply, Some(FARBWERK_360_SLOTS_SINCE))?;
    let number = led.number() as u8;
    let (after, slot) = if remove {
        (
            farbwerk::remove(&before, led)?,
            Slot::Remove { led: number },
        )
    } else {
        (
            farbwerk::duplicate(&before, led)?,
            Slot::Duplicate { from: number },
        )
    };
    let mut text = format!("farbwerk 360 {}\n", writer.serial());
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
    writer.write(&before, &after, Change::Controller(slot), true, Keep::Copy)
}

fn move_controller(
    serial: Option<&str>,
    led: Controller,
    strip: u8,
    first_led: u8,
    apply: bool,
) -> CommandResult {
    let (writer, before) = Writer::open(serial, apply, Some(FARBWERK_360_SINCE))?;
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
    writer.write(&before, &after, Change::Page, true, Keep::Copy)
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
    let folder = root.join(format!("farbwerk360-{}", crate::serial_key(serial)));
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
    if json {
        if allowed {
            return Err("a Coldplate backup always preserves unknown bytes".into());
        }
        if apply && page.is_none() {
            return Err(
                "choose one page with --page sensors or --page rgbpx before applying a backup"
                    .into(),
            );
        }
        return restore_backup(serial, &report, page, apply, save, keep);
    }
    if page.is_some() {
        return Err("--page needs a Coldplate JSON backup".into());
    }
    let wanted =
        Settings::from_report(&report).map_err(|error| format!("{}: {error}", file.display()))?;
    let mut connection = open(
        serial,
        if apply {
            Access::ReadWrite
        } else {
            Access::ReadOnly
        },
    )?;
    let current = connection.device.read_settings()?;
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
    write_and_save(&mut connection, &current, &wanted, save, keep)
}

fn restore_backup(
    serial: Option<&str>,
    report: &[u8],
    page: Option<Page>,
    apply: bool,
    save: bool,
    keep: Keep,
) -> CommandResult {
    let since = match page {
        Some(Page::Sensors) => Some(FARBWERK_360_OFFSETS_SINCE),
        Some(Page::Rgbpx) => Some(FARBWERK_360_SINCE),
        None => None,
    }
    .filter(|_| save && keep == Keep::Copy);
    let (mut writer, current) = Writer::open(serial, apply, since)?;
    let backup = writer.target()?.open(report)?;
    let pending = review_backup(&backup, &current, page)?;
    if !apply {
        return print("Nothing written. Review one page with --page before adding --apply.\n");
    }
    let Some(after) = pending else {
        return print("Nothing written.\n");
    };
    writer.write(&current, &after, Change::Page, save, keep)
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
    use coldplate_ipc::farbwerk::Snapshot;
    use coldplate_ipc::{MOST_REQUEST_LINE, read_message};
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::farbwerk360::{
        SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, STATUS_REPORT_ID, STATUS_REPORT_LEN,
    };
    use std::io::Cursor;

    type Fake = crate::Service<Cursor<Vec<u8>>, Vec<u8>>;

    fn lighting() -> Settings {
        let mut report = settings(0, 0).as_report().to_vec();
        report[19..27].copy_from_slice(&[15, 1, 0xf0, 0, 0, 0, 0xff, 0xff]);
        report[1419] = 1;
        seal_report(&mut report);
        Settings::from_report(&report).unwrap()
    }

    fn fake(protocol: u32, answers: &[(&str, u32, Result<Snapshot, String>)]) -> Fake {
        let mut lines = Vec::new();
        let hello = Event::Hello {
            version: String::new(),
            protocol,
            newer_settings: None,
        };
        write_message(&mut lines, &hello).unwrap();
        for (serial, query, result) in answers {
            write_message(&mut lines, &Event::Done).unwrap();
            let answer = Event::Farbwerk360Settings {
                serial: (*serial).into(),
                query: *query,
                result: result.clone(),
            };
            write_message(&mut lines, &answer).unwrap();
        }
        crate::Service {
            reader: Cursor::new(lines),
            writer: Vec::new(),
        }
    }

    fn sent(service: Fake) -> Vec<Request> {
        let mut sent = Cursor::new(service.writer);
        std::iter::from_fn(|| read_message::<Request>(&mut sent, MOST_REQUEST_LINE).unwrap())
            .collect()
    }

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

        let before = lighting();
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

    #[test]
    fn the_service_request_reproduces_the_reviewed_change_and_checks_the_undo_copy() {
        let serial = "00000-00004";
        let before = lighting();
        let first = Controller::new(0).unwrap();
        let second = Controller::new(1).unwrap();
        let copied = farbwerk::duplicate(&before, first).unwrap();
        let removed = farbwerk::remove(&copied, second).unwrap();
        let mut different = copied.clone();
        different
            .set(Setting::Led(second, LedField::Intensity(0)), 42)
            .unwrap();
        let moved = farbwerk::move_controller(&before, first, 1, 0).unwrap();
        let effect = farbwerk::copy_effect(&different, first, second).unwrap();
        for (old, new, slot) in [
            (&before, &copied, Some(Slot::Duplicate { from: 1 })),
            (&copied, &removed, Some(Slot::Remove { led: 2 })),
            (&before, &moved, None),
            (&different, &effect, None),
        ] {
            let since = if slot.is_some() {
                FARBWERK_360_SLOTS_SINCE
            } else {
                FARBWERK_360_SINCE
            };
            let read = Snapshot::new(1025, old, None);
            let expected = Snapshot::new(1025, new, Some(old));
            let mut service = fake(
                since,
                &[
                    ("00000-00005", REVIEW, Err("another farbwerk 360".into())),
                    (serial, REVIEW, Ok(read.clone())),
                    (serial, WRITE, Ok(expected.clone())),
                ],
            );
            let seen = reviewed(&mut service, serial, since).unwrap();
            assert_eq!(seen, Some((1025, old.clone())));
            let edit = farbwerk::edit(old, new, None, REVIEW, slot).unwrap();
            written_through(&mut service, serial, edit.clone(), &expected).unwrap();
            let request = |query, edit| Request::Farbwerk360Settings {
                serial: serial.into(),
                query,
                edit,
            };
            assert_eq!(
                sent(service),
                [
                    Request::Subscribe,
                    request(REVIEW, None),
                    request(WRITE, Some(edit.clone()))
                ]
            );
            assert_eq!(farbwerk::apply_edit(old, None, &edit).as_ref(), Ok(new));
            for reply in [
                Err("busy".into()),
                Ok(read),
                Ok(Snapshot::new(1025, new, None)),
                Ok(Snapshot::new(1022, new, Some(old))),
            ] {
                let mut failed = fake(since, &[(serial, WRITE, reply)]);
                assert!(written_through(&mut failed, serial, edit.clone(), &expected).is_err());
            }
            let mut busy = fake(since, &[]);
            write_message(
                busy.reader.get_mut(),
                &Event::Failed {
                    message: "busy".into(),
                },
            )
            .unwrap();
            assert!(
                written_through(&mut busy, serial, edit.clone(), &expected)
                    .unwrap_err()
                    .to_string()
                    .contains("busy")
            );
            assert_eq!(sent(busy), [request(WRITE, Some(edit))]);

            let stopped = Snapshot::new(1, old, None);
            let mut updating = fake(since, &[(serial, REVIEW, Ok(stopped))]);
            assert!(reviewed(&mut updating, serial, since).is_err());
            assert_eq!(sent(updating), [Request::Subscribe, request(REVIEW, None)]);

            let mut older = fake(since - 1, &[]);
            assert_eq!(reviewed(&mut older, serial, since).unwrap(), None);
            assert_eq!(sent(older), [Request::Subscribe]);
        }
    }

    #[test]
    fn a_set_reaches_the_service_only_as_the_named_reversible_change() {
        use coldplate_ipc::SettingChange;

        let serial = "00000-00004";
        let before = lighting();
        let mut report = before.as_report().to_vec();
        report[1419] = 21;
        seal_report(&mut report);
        let unknown_table = Settings::from_report(&report).unwrap();
        let setting = |name: &str| name.parse::<Setting>().unwrap();
        let changed = |from: &Settings, wanted: &[(Setting, i32)]| {
            let mut after = from.clone();
            for &(setting, raw) in wanted {
                after.set(setting, raw).unwrap();
            }
            after
        };
        let brightness = setting("rgbpx.brightness");
        let offset = setting("sensor1.offset");
        let twice = [(brightness, 10), (brightness, 99)];
        let offsets = [(offset, 150)];
        let mixed = [(offset, 150), (brightness, 99)];

        assert_eq!(
            named_since(&twice, true, Keep::Copy),
            Some(FARBWERK_360_SINCE)
        );
        assert_eq!(
            named_since(&offsets, true, Keep::Copy),
            Some(FARBWERK_360_OFFSETS_SINCE)
        );
        assert_eq!(
            named_since(&mixed, true, Keep::Copy),
            Some(FARBWERK_360_OFFSETS_SINCE)
        );
        assert_eq!(named_since(&twice, false, Keep::Copy), None);
        assert_eq!(named_since(&twice, true, Keep::Nothing), None);

        let brighter = changed(&before, &twice);
        let edit = named_edit(&before, &brighter, &twice).unwrap();
        let same_offset = [(offset, before.get(offset).unwrap()), (brightness, 99)];
        assert_eq!(
            named_edit(&before, &brighter, &same_offset),
            Some(edit.clone())
        );
        assert_eq!(
            edit.changes,
            [SettingChange {
                name: "rgbpx.brightness".into(),
                value: 99
            }]
        );
        for from in [&before, &unknown_table] {
            assert!(named_edit(from, &changed(from, &offsets), &offsets).is_some());
        }
        for (from, wanted) in [
            (&before, &mixed[..]),
            (&before, &[(setting("rgbpx.led1.p9"), 1)][..]),
            (&before, &[(setting("rgbpx.led1.flags"), 0x40)][..]),
            (&unknown_table, &twice[..]),
        ] {
            assert!(named_edit(from, &changed(from, wanted), wanted).is_none());
        }

        let expected = Snapshot::new(1025, &brighter, Some(&before));
        let mut service = fake(
            FARBWERK_360_SINCE,
            &[
                (serial, REVIEW, Ok(Snapshot::new(1025, &before, None))),
                (serial, WRITE, Ok(expected.clone())),
            ],
        );
        assert_eq!(
            reviewed(&mut service, serial, FARBWERK_360_SINCE).unwrap(),
            Some((1025, before))
        );
        written_through(&mut service, serial, edit.clone(), &expected).unwrap();
        assert_eq!(
            sent(service)[2],
            Request::Farbwerk360Settings {
                serial: serial.into(),
                query: WRITE,
                edit: Some(edit),
            }
        );
        let mut older = fake(FARBWERK_360_OFFSETS_SINCE - 1, &[]);
        assert_eq!(
            reviewed(&mut older, serial, FARBWERK_360_OFFSETS_SINCE).unwrap(),
            None
        );
    }
}
