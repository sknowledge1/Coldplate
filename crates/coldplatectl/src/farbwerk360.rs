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
    Event, FARBWERK_360_OFFSETS_SINCE, FARBWERK_360_RETURN_SINCE, FARBWERK_360_SINCE,
    FARBWERK_360_SLOTS_SINCE, Request, write_message,
};
use coldplate_proto::farbwerk360::{
    CONTROLLER_COUNT, CONTROLLER_LEDS, Controller, Difference, LedField, Setting, Settings, Status,
    TemperatureSensor,
};
use coldplate_proto::versions;

use crate::before_write::{Monitoring, open_refused};
use crate::saving::save_checked;
use crate::through::Socket;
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
        about = "Change temperature offsets or lighting on existing LED controllers through the service. Examples include sensor1.offset=-0.25 and rgbpx.led3.effect=wave"
    )]
    Set {
        #[arg(required = true, value_name = "NAME=VALUE")]
        changes: Vec<String>,
    },
    #[command(about = "Copy the visible effect settings between two existing LED controllers")]
    CopyEffect {
        #[arg(value_parser = controller, help = "Source LED controller number (1 to 20)")]
        from: Controller,
        #[arg(value_parser = controller, help = "Destination LED controller number (1 to 20)")]
        to: Controller,
        #[arg(
            long,
            help = "Write the changes through the service. Without this option, only list them"
        )]
        apply: bool,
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
    #[command(
        about = "Preview removing the last LED controller. Without an identical copy, only an undo or a backup brings it back"
    )]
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
        Command::Set { changes } => set(serial, &changes),
        Command::CopyEffect { from, to, apply } => copy_effect(serial, from, to, apply),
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
    .map_err(|error| open_refused(node, &error, Monitoring::Boards))?;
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
    Page,
    Return(&'a Settings),
}

enum Writer {
    Direct(Connection),
    Service(Socket, hidraw::Found, u16, u32),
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
            && let Some(mut service) = crate::service()?.map(patient).transpose()?
            && let Some((firmware, before, protocol)) =
                reviewed(&mut service, &found.serial, since)?
        {
            std::thread::sleep(hidraw::CONTROL_SPACING);
            return Ok((Self::Service(service, found, firmware, protocol), before));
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

    fn older_than(&self, since: u32) -> bool {
        matches!(self, Self::Service(.., protocol) if *protocol < since)
    }

    fn target(&mut self) -> Result<Target, Box<dyn Error>> {
        Ok(match self {
            Self::Direct(connection) => Target::from_status(
                &connection
                    .device
                    .verified_status(&connection.found, STATUS_TIMEOUT)?,
            ),
            Self::Service(_, found, firmware, _) => Target {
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
            Self::Service(mut service, found, firmware, _) => {
                if let Some(edit) = service_edit(before, after, &change)? {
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
        write_and_save(&mut connection, before, after, save, keep)
    }
}

fn service_edit(
    before: &Settings,
    after: &Settings,
    change: &Change<'_>,
) -> Result<Option<farbwerk::Edit>, String> {
    Ok(match *change {
        Change::Page => Some(farbwerk::edit(before, after, None, REVIEW, None)?),
        Change::Return(backup) => {
            let (expected, edit) = farbwerk::put_back_edit(before, backup, REVIEW)?;
            (expected == *after).then_some(edit)
        }
    })
}

fn backup_change<'a>(
    backup: &'a backup::Backup,
    current: &Settings,
    page: Option<Page>,
) -> Change<'a> {
    if matches!(page, Some(Page::Rgbpx)) && backup.puts_back(current) {
        Change::Return(backup.saved())
    } else {
        Change::Page
    }
}

type Reviewed = (u16, Settings, u32);

fn patient(service: Socket) -> Result<Socket, Box<dyn Error>> {
    service.reader.get_ref().set_read_timeout(Some(ANSWER))?;
    Ok(service)
}

fn reviewed(
    service: &mut crate::Service<impl BufRead, impl Write>,
    serial: &str,
    since: u32,
) -> Result<Option<Reviewed>, Box<dyn Error>> {
    write_message(&mut service.writer, &Request::Subscribe)?;
    let until = Instant::now() + crate::SERVICE_TIMEOUT;
    let protocol = loop {
        match service.next(until)? {
            Event::Hello { protocol, .. } if protocol < since => return Ok(None),
            Event::Hello { protocol, .. } => break protocol,
            Event::Failed { message } => return Err(crate::refusal(&message)),
            _ => {}
        }
    };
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
    Ok(Some((snapshot.firmware, before, protocol)))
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

fn older(since: u32) -> String {
    // i18n: error printed by coldplatectl when the running service is too old for a farbwerk 360 change; {0} is a protocol number
    trf(
        "Update and restart the Coldplate service. This farbwerk 360 change needs service protocol {0} or later. Nothing written.",
        &[&since],
    )
}

fn current(serial: Option<&str>) -> Result<(Connection, Settings), Box<dyn Error>> {
    let connection = connect(Farbwerk360::selected(serial)?, Access::ReadOnly, true)?;
    let before = connection.device.read_settings()?;
    Ok((connection, before))
}

fn refused(reason: &str) -> String {
    // i18n: coldplatectl farbwerk360, when the service refuses a change; {0} is the service's reason. farbwerk360 restore stays as it is
    trf(
        "The service refuses this change: {0} Nothing written. The window cannot make it either. Only farbwerk360 restore with a raw settings file writes such values, with its own checks.",
        &[&reason],
    )
}

fn slot_since(before: &Settings, led: Controller, remove: bool) -> u32 {
    if remove && !farbwerk::has_copy(before, led) {
        FARBWERK_360_RETURN_SINCE
    } else {
        FARBWERK_360_SLOTS_SINCE
    }
}

fn route(before: &Settings, after: &Settings) -> Result<u32, String> {
    check_offsets(before, after).map_err(|error| error.to_string())?;
    let differences = before.differences(after);
    let offsets = differences
        .iter()
        .filter(|d| matches!(d.setting, Setting::TemperatureOffset(_)))
        .count();
    if offsets > 0 && offsets < differences.len() {
        // i18n: coldplatectl farbwerk360 set refuses a change of offsets and lighting together. set stays as it is
        return Err(tr(
            "Change the temperature offsets and the lighting with two set commands. Nothing written.",
        ));
    }
    if let Err(reason) = farbwerk::apply(before, &farbwerk::changes(before, after)) {
        return Err(refused(&reason));
    }
    Ok(if offsets > 0 {
        FARBWERK_360_OFFSETS_SINCE
    } else {
        FARBWERK_360_SINCE
    })
}

fn write_change(
    connection: Connection,
    before: &Settings,
    after: &Settings,
    slot: Option<(Slot, u32)>,
) -> CommandResult {
    let since = match slot {
        Some((_, since)) => since,
        None => route(before, after)?,
    };
    let Connection {
        found, firmware, ..
    } = connection;
    std::thread::sleep(hidraw::CONTROL_SPACING);
    let change = Planned {
        firmware,
        before,
        after,
        slot: slot.map(|(slot, _)| slot),
        since,
    };
    through_service(
        crate::through::needed().and_then(patient),
        &found,
        &change,
        || prepare_write(&found, before, Keep::Copy),
    )
}

struct Planned<'a> {
    firmware: Option<u16>,
    before: &'a Settings,
    after: &'a Settings,
    slot: Option<Slot>,
    since: u32,
}

fn through_service<R: BufRead, W: Write>(
    service: Result<crate::Service<R, W>, Box<dyn Error>>,
    found: &hidraw::Found,
    change: &Planned<'_>,
    ready: impl FnOnce() -> CommandResult,
) -> CommandResult {
    let mut service = service?;
    let since = change.since;
    let (firmware, before, _) =
        reviewed(&mut service, &found.serial, since)?.ok_or_else(|| older(since))?;
    if Some(firmware) != change.firmware || before != *change.before {
        return Err("the farbwerk 360 or its settings changed. Check the device again".into());
    }
    let edit = farbwerk::edit(change.before, change.after, None, REVIEW, change.slot)?;
    ready()?;
    let expected = farbwerk::Snapshot::new(firmware, change.after, Some(change.before));
    written_through(&mut service, &found.serial, edit, &expected)
}

fn set(serial: Option<&str>, changes: &[String]) -> CommandResult {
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

    let (connection, before) = current(serial)?;
    let mut after = before.clone();
    for &(setting, raw) in &wanted {
        after.set(setting, raw)?;
    }
    let differences = before.differences(&after);
    if differences.is_empty() {
        return print("The device already holds these values. Nothing written.\n");
    }
    print(&list_differences(&differences))?;
    write_change(connection, &before, &after, None)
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
) -> CommandResult {
    let (connection, before) = current(serial)?;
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
    write_change(connection, &before, &after, None)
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
    let (connection, before) = current(serial)?;
    let since = slot_since(&before, led, remove);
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
        if !farbwerk::has_copy(&before, led) {
            writeln!(
                text,
                "{}",
                // i18n: coldplatectl preview. Keep the command name restore unchanged.
                tr(
                    "No other controller holds these settings, and Coldplate cannot create them from defaults. Only restore with the kept copy or a backup of this farbwerk 360 brings it back."
                )
            )?;
        }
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
    write_change(connection, &before, &after, Some((slot, since)))
}

fn move_controller(
    serial: Option<&str>,
    led: Controller,
    strip: u8,
    first_led: u8,
    apply: bool,
) -> CommandResult {
    let (connection, before) = current(serial)?;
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
    write_change(connection, &before, &after, None)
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
        Some(Slot::Duplicate { .. } | Slot::Remove { .. } | Slot::Return { .. })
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
        let putting_back = area == backup::Page::Rgbpx && file.puts_back(current);
        let result = if putting_back {
            file.put_back(current, REVIEW).map(|(after, _)| Some(after))
        } else {
            file.settings(current, area)
        };
        match result {
            Ok(None) => print(&format!("{name} already matches.\n"))?,
            Ok(Some(after)) => {
                let mut text = format!("--page {name}\n");
                if putting_back {
                    let led = changed_controller(current, &after)?;
                    writeln!(
                        text,
                        "{}",
                        // i18n: coldplatectl restore. {0} is a controller number, {1} its LEDs. Keep rgbpx.led unchanged.
                        trf(
                            "Put back rgbpx.led{0} ({1}) from the backup. Preview again afterwards for other changes.",
                            &[&led.number(), &range(&after, led)?]
                        )
                    )?;
                    writeln!(
                        text,
                        "{}",
                        tr(
                            "The controller comes back with every setting the backup holds for it, including hidden ones."
                        )
                    )?;
                    overlaps(&mut text, &after, led)?;
                }
                text.push_str(&list_differences(&current.differences(&after)));
                print(&text)?;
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
    let (mut writer, mut current) = Writer::open(serial, apply, since)?;
    let mut backup = writer.target()?.open(report)?;
    let putting_back = matches!(backup_change(&backup, &current, page), Change::Return(_));
    if putting_back && writer.older_than(FARBWERK_360_RETURN_SINCE) {
        drop(writer);
        (writer, current) = Writer::open(serial, apply, None)?;
        backup = writer.target()?.open(report)?;
    }
    let pending = review_backup(&backup, &current, page)?;
    if !apply {
        return print("Nothing written. Review one page with --page before adding --apply.\n");
    }
    let Some(after) = pending else {
        return print("Nothing written.\n");
    };
    let change = backup_change(&backup, &current, page);
    writer.write(&current, &after, change, save, keep)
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
mod tests;
