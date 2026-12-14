use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, BufRead};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use coldplate_device::hidraw::{self, HeldByColdplate};
use coldplate_device::octo::{Error as OctoError, Octo, OctoBulk, SAVE_DELAY, Target};
use coldplate_i18n::{tr, trf};
use coldplate_ipc::octo::{Change, touched};
use coldplate_ipc::{Event, Request, SettingChange, hex, package};
use coldplate_proto::octo::{
    Difference, NAMES_REPORT_ID, NAMES_REPORT_LEN, NameSlot, Names, SETTINGS_REPORT_ID,
    SETTINGS_REPORT_LEN, STATUS_FIRMWARE_OFFSET, STATUS_REPORT_ID, STATUS_REPORT_LEN, Setting,
    Settings, Status, alarm_settings_differ, alarms_raised_at_once,
};
#[cfg(feature = "bench")]
use coldplate_proto::octo::{SoftwareSensor, SoftwareSensorValue, Temperature};
use coldplate_proto::versions::{self, Look};

use crate::before_write::{Keep, keep_before_write, warn_octo_if_aquaero_present};
#[cfg(feature = "bench")]
use crate::pumps::check_feed;
use crate::pumps::{Pumps, engine_files};
use crate::recovery::check_direct_alarm;
use crate::reports::{
    dump_warning, own_dump, preview_restore, refuse_foreign_bytes, save_file, unknown_bytes,
};
use crate::saving::save_between;
use crate::through::{Service, saved_by_service, service, written_by_service};
use crate::{
    Access, CommandResult, Lifted, STATUS_TIMEOUT, firmware_note, highflow, listen, overrides,
    print,
};

fn service_octo() -> Result<Option<String>, Box<dyn Error>> {
    let Some(mut service) = service()? else {
        return Ok(None);
    };
    let selected = service.held(|event| match event {
        Event::Device { device, .. } => Some(device.map(|info| info.serial)),
        _ => None,
    })?;
    if selected.is_none() {
        eprintln!(
            "coldplatectl: the service has no OCTO open. Direct readings may come from another controller."
        );
    }
    Ok(selected)
}

struct OctoRead {
    device: Octo,
    report: Option<Vec<u8>>,
}

fn open_octo(serial: Option<&str>, features: bool) -> Result<OctoRead, Box<dyn Error>> {
    if serial.is_some() {
        let target = Target::find(serial)?.ok_or("the OCTO selected by the service is missing")?;
        let mut device = open_octo_at(target.node(), Access::ReadOnly)?;
        let report = device.read_status_report(STATUS_TIMEOUT)?;
        target.check_status(&Status::parse(&report)?)?;
        target.recheck()?;
        return Ok(OctoRead {
            device,
            report: Some(report),
        });
    }
    let nodes = Octo::find()?;
    let node = match nodes.as_slice() {
        [] => return Err("no OCTO is connected".into()),
        [node] => node,
        _ => {
            return Err(
                "several OCTOs are connected. Choose one on the Service page or with coldplatectl octo remember SERIAL".into(),
            );
        }
    };
    let mut device = open_octo_at(node, Access::ReadOnly)?;
    let report = match device.read_status_report(STATUS_TIMEOUT) {
        Ok(report) => Some(report),
        Err(OctoError::NoStatus) => None,
        Err(error) => return Err(error.into()),
    };
    if features {
        let heard = listen::Heard {
            name: "OCTO",
            find: Octo::find,
            report_id: STATUS_REPORT_ID,
            firmware_offset: STATUS_FIRMWARE_OFFSET,
            known_len: STATUS_REPORT_LEN,
            firmware_offset_confirmed: true,
        };
        let look = report.as_ref().map(|bytes| {
            versions::look(
                bytes,
                STATUS_REPORT_ID,
                STATUS_FIRMWARE_OFFSET,
                STATUS_REPORT_LEN,
            )
        });
        if let Some(warning) = listen::refuse_firmware_1(&heard, look)? {
            eprintln!("coldplatectl: {warning}");
        }
    }
    Ok(OctoRead { device, report })
}

pub(crate) fn open_octo_at(node: &Path, access: Access) -> Result<Octo, Box<dyn Error>> {
    let opened = match access {
        Access::ReadOnly => Octo::open_read_only(node),
        Access::ReadWrite => Octo::open_read_write(node),
    };
    opened.map_err(|error| {
        if error.kind() == io::ErrorKind::ResourceBusy {
            busy(&error)
        } else {
            hidraw::open_refused(node, &error, coldplate_ipc::udev::how_to_install).into()
        }
    })
}

pub(crate) struct OctoGuard {
    pub(crate) target: Target,
    last: Status,
    report: Vec<u8>,
}

impl OctoGuard {
    fn require_stopped() -> CommandResult {
        if coldplate_ipc::connect().is_some() {
            return Err("The Coldplate service is running. This direct OCTO command requires it to be stopped.".into());
        }
        Ok(())
    }

    pub(crate) fn open(access: Access) -> Result<(Octo, Self), Box<dyn Error>> {
        Self::require_stopped()?;
        let target = Target::find(None)?.ok_or("no OCTO is connected")?;
        let mut device = open_octo_at(target.node(), access)?;
        let report = device.read_status_report(STATUS_TIMEOUT)?;
        let last = Status::parse(&report)?;
        target.check_status(&last)?;
        target.recheck()?;
        Ok((
            device,
            Self {
                target,
                last,
                report,
            },
        ))
    }

    pub(crate) fn bulk(
        &self,
        device: &Octo,
    ) -> Result<(OctoBulk, coldplate_proto::octo::DeviceInfo), Box<dyn Error>> {
        Self::require_stopped()?;
        let bulk = open_bulk(device)?;
        self.target.recheck()?;
        let info = bulk.query()?;
        self.target.check_query(&self.last, &info)?;
        Ok((bulk, info))
    }

    pub(crate) fn read(
        &mut self,
        device: &mut Octo,
        timeout: Duration,
    ) -> Result<Status, OctoError> {
        let status = device.read_status(timeout)?;
        self.target.check_status(&status)?;
        if !same_run(&self.last, &status) {
            return Err(io::Error::other("the OCTO changed or restarted").into());
        }
        self.last.uptime_deciseconds = status.uptime_deciseconds;
        Ok(status)
    }

    fn before_write(&mut self, device: &mut Octo) -> CommandResult {
        let until = Instant::now() + STATUS_TIMEOUT;
        loop {
            match self.read(device, Duration::ZERO) {
                Err(OctoError::NoStatus) => break,
                Err(error) => return Err(error.into()),
                Ok(_) if Instant::now() >= until => return Err(OctoError::NoStatus.into()),
                Ok(_) => {}
            }
        }
        self.target.recheck()?;
        self.target.pin();
        Ok(())
    }

    pub(crate) fn save(&mut self, device: &mut Octo) -> CommandResult {
        self.before_write(device)?;
        #[expect(
            clippy::disallowed_methods,
            reason = "the OCTO save after the same device and run check; OctoGuard::save is listed, so each caller is marked"
        )]
        device.save()?;
        Ok(())
    }
}

pub(crate) fn same_run(last: &Status, now: &Status) -> bool {
    last.serial == now.serial
        && last.hardware == now.hardware
        && last.firmware == now.firmware
        && last.starts == now.starts
        && last.uptime_deciseconds <= now.uptime_deciseconds
}

fn open_bulk(device: &Octo) -> Result<OctoBulk, Box<dyn Error>> {
    OctoBulk::open(device.path()).map_err(|error| {
        if error.kind() == io::ErrorKind::ResourceBusy {
            busy(&error)
        } else {
            error.into()
        }
    })
}

fn busy(error: &io::Error) -> Box<dyn Error> {
    match hidraw::held_by(error) {
        Some(HeldByColdplate::DirectWrite) => error.to_string().into(),
        Some(HeldByColdplate::Service) => service_busy().into(),
        _ if coldplate_ipc::connect().is_some() => service_busy().into(),
        held => package::held_elsewhere(held.is_some()).into(),
    }
}

fn service_busy() -> String {
    // i18n: error printed by coldplatectl before a direct OCTO write
    let refused = tr(
        "the Coldplate service is using the device, so nothing was written. Make the change in the window: it works while the service runs. Stopping the service stops all its readings and feeds",
    );
    format!("{refused}. {}", crate::before_write::fallback())
}

pub(crate) fn status() -> CommandResult {
    let OctoRead { device, report } = open_octo(service_octo()?.as_deref(), false)?;
    let report = report.ok_or(OctoError::NoStatus)?;
    let look = versions::look(
        &report,
        STATUS_REPORT_ID,
        STATUS_FIRMWARE_OFFSET,
        STATUS_REPORT_LEN,
    );
    if report.len() < STATUS_REPORT_LEN
        && let Look::Not(not) = look
    {
        if let Some(firmware) = report
            .get(STATUS_FIRMWARE_OFFSET..STATUS_FIRMWARE_OFFSET + 2)
            .map(|bytes| u16::from_be_bytes([bytes[0], bytes[1]]))
        {
            print(&format!(
                "OCTO on {}, firmware {firmware}\n",
                device.path().display()
            ))?;
        }
        return Err(coldplate_device::octo::not_running(not).into());
    }
    let status = Status::parse(&report)?;

    let mut text = String::new();
    writeln!(
        text,
        "OCTO on {}, firmware {}{}",
        device.path().display(),
        status.firmware,
        firmware_note(&versions::OCTO, status.firmware)
    )?;
    if let Look::Not(not) = look {
        // i18n: printed by coldplatectl status; {0} says why Coldplate sends the device nothing
        let line = trf(
            "Coldplate sends nothing to this OCTO: {0}.",
            &[&coldplate_device::octo::not_running(not)],
        );
        writeln!(text, "{line}")?;
    }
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
    for (index, fan) in status.fans.iter().enumerate() {
        writeln!(
            text,
            "Fan {}: {:5} rpm  {:6.2} %  {:5.2} V  {:5.3} A  {:5.2} W",
            index + 1,
            fan.rpm,
            fan.power_percent(),
            fan.volts(),
            fan.amps(),
            fan.watts()
        )?;
    }
    if let Some(held) = overrides::active(&status) {
        writeln!(text, "Overrides: {held}")?;
    }
    print(&text)
}

fn shown(setting: Setting, raw: i32) -> String {
    match setting.unit() {
        "" => setting.format(raw),
        unit => format!("{} {unit}", setting.format(raw)),
    }
}

pub(crate) fn unknown_setup_bits(fan: usize, bits: u8) -> Option<String> {
    (bits != 0).then(|| {
        // i18n: coldplatectl get (OCTO) and coldplatectl quadro get, after an output's start-boost line; {0} is an output such as fan3, {1} bits in hex such as 0x04
        trf(
            "{0}: the setup byte also holds bits {1}, which Coldplate does not know. It \
             knows 0x01 (hold-minimum-power) and 0x02 (start-boost).",
            &[&format!("fan{fan}"), &format!("{bits:#04x}")],
        )
    })
}

pub(crate) fn get(filter: Option<&str>) -> CommandResult {
    let device = open_octo(service_octo()?.as_deref(), true)?.device;
    let settings = device.read_settings()?;
    let names = device.read_names()?;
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
    for slot in NameSlot::all() {
        let key = format!("name.{slot}");
        if wanted(&key) {
            writeln!(text, "{key} = {:?}", names.get(slot))?;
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

fn same_octo(device: &mut Octo, guard: &mut OctoGuard) -> CommandResult {
    guard.read(device, STATUS_TIMEOUT)?;
    guard.before_write(device)
}

fn unchanged(device: &mut Octo, guard: &mut OctoGuard, written: &Settings) -> CommandResult {
    same_octo(device, guard)?;
    if device.read_settings()? != *written {
        // i18n: coldplatectl, when the OCTO no longer holds the settings just written
        return Err(tr("The OCTO settings changed.").into());
    }
    Ok(())
}

pub(crate) fn finish_write(
    device: &mut Octo,
    guard: &mut OctoGuard,
    written: &Settings,
    save: bool,
) -> CommandResult {
    if !save {
        return print("Written and read back. Not saved: a power loss will undo this.\n");
    }
    let told = print(&format!(
        "Written and read back. Saving in {:.1} s.\n",
        SAVE_DELAY.as_secs_f32()
    ));
    save_between(
        SAVE_DELAY,
        told,
        &mut (device, guard),
        |(device, guard)| unchanged(device, guard, written),
        |(device, _)| {
            #[expect(
                clippy::disallowed_methods,
                reason = "the delayed OCTO save, after a check of the same OCTO in the same run and the settings just written, and before a check of the OCTO and run; finish_write is listed, so each caller is marked"
            )]
            device.save()?;
            Ok(())
        },
        |(device, guard)| same_octo(device, guard),
    )
}

pub(crate) fn save_after(
    wait: Duration,
    told: CommandResult,
    save: impl FnOnce() -> CommandResult,
) -> CommandResult {
    thread::sleep(wait);
    save()?;
    told?;
    print("Saved.\n")
}

pub(crate) fn warn_flow_source() {
    eprintln!(
        "coldplatectl: a flow source is not confirmed on a device: Coldplate assumes the \
         controller reads the flow as a temperature, 10 l/h as 1 °C"
    );
}

pub(crate) fn set(
    changes: &[String],
    save: bool,
    force: bool,
    alarm_now: bool,
    keep: Keep,
) -> CommandResult {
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
    if wanted
        .iter()
        .any(|&(setting, raw)| matches!(setting, Setting::Source(_)) && raw == 4)
    {
        warn_flow_source();
    }

    if let Some(mut service) = service()? {
        let pumps = Pumps::read(force, &engine_files(force)?)?;
        saved_by_service(save)?;
        return set_through(&mut service, &wanted, pumps.as_ref(), alarm_now);
    }
    let ((mut device, mut guard), pumps) =
        Pumps::read_holding(|| OctoGuard::open(Access::ReadWrite), force, engine_files)?;
    let before = device.read_settings()?;
    let Some(after) = changed(&before, &wanted)? else {
        return Ok(());
    };
    if let Some(pumps) = &pumps {
        pumps.check_on(
            &device,
            guard.target.serial(),
            &before,
            &touched(&before, &after),
        )?;
    }
    check_alarms(&before, &after, alarm_now, || {
        Ok(guard.read(&mut device, STATUS_TIMEOUT)?)
    })?;
    check_direct_alarm(&mut device, &mut guard)?;
    keep_before_write(keep, "octo", device.path(), before.as_report(), false)?;
    guard.before_write(&mut device)?;
    #[expect(
        clippy::disallowed_methods,
        reason = "OCTO settings from set, without a service"
    )]
    device.write_settings(&after)?;
    #[expect(
        clippy::disallowed_methods,
        reason = "the save after the write of set, after the unfinished-alarm check, between two checks of the OCTO and the settings written; none with --no-save"
    )]
    finish_write(&mut device, &mut guard, &after, save)
}

fn changed(
    before: &Settings,
    wanted: &[(Setting, i32)],
) -> Result<Option<Settings>, Box<dyn Error>> {
    let mut after = before.clone();
    for &(setting, raw) in wanted {
        after.set(setting, raw)?;
    }
    let differences = before.differences(&after);
    if differences.is_empty() {
        print("The device already holds these values. Nothing written.\n")?;
        return Ok(None);
    }
    print(&list_differences(&differences))?;
    warn_octo_if_aquaero_present()?;
    Ok(Some(after))
}

fn set_through<R: BufRead, W: io::Write>(
    service: &mut Service<R, W>,
    wanted: &[(Setting, i32)],
    pumps: Option<&Pumps>,
    alarm_now: bool,
) -> CommandResult {
    let (before, after) = if let Some(pumps) = pumps {
        let (serial, before, names) = service.device()?;
        let Some(after) = changed(&before, wanted)? else {
            return Ok(());
        };
        pumps.check(&serial, &before, &names, &touched(&before, &after))?;
        (before, after)
    } else {
        let before = service.settings()?;
        let Some(after) = changed(&before, wanted)? else {
            return Ok(());
        };
        (before, after)
    };
    check_alarms(&before, &after, alarm_now, || service.status())?;
    let changes = wanted
        .iter()
        .map(|&(setting, value)| SettingChange {
            name: setting.to_string(),
            value,
        })
        .collect();
    service.ask(&Request::SetSettings { changes })?;
    written_by_service()
}

pub(crate) fn retry_save() -> CommandResult {
    let mut service = service()?.ok_or("The Coldplate service is not running.")?;
    let (review, _, _) = service.reviewed()?;
    service.ask(&Request::ApplyOcto {
        review: Box::new(review),
        change: Change::RetrySave,
    })?;
    print("Save sent for the current settings and names.\n")
}

pub(crate) fn name(names: &[String], save: bool, force: bool, keep: Keep) -> CommandResult {
    let mut wanted = Vec::new();
    for entry in names {
        let (key, text) = entry.split_once('=').ok_or_else(|| {
            // i18n: error printed by coldplatectl; {0} is what was typed, in quotes. SLOT=TEXT stays as it is
            trf("{0} is not of the form SLOT=TEXT", &[&format!("{entry:?}")])
        })?;
        wanted.push((key.parse::<NameSlot>()?, text));
    }

    if let Some(mut service) = service()? {
        saved_by_service(save)?;
        let (review, _, names) = service.reviewed()?;
        if renamed(&names, &wanted)?.is_none() {
            return Ok(());
        }
        let changes = wanted
            .into_iter()
            .map(|(slot, name)| (slot.to_string(), name.to_owned()))
            .collect();
        service.ask(&Request::ApplyOcto {
            review: Box::new(review),
            change: Change::Rename { changes },
        })?;
        return written_by_service();
    }
    let ((mut device, mut guard), pumps) =
        Pumps::read_holding(|| OctoGuard::open(Access::ReadWrite), force, engine_files)?;
    let before = device.read_names()?;
    let Some(after) = renamed(&before, &wanted)? else {
        return Ok(());
    };
    if let Some(pumps) = &pumps {
        pumps.check_names(guard.target.serial(), &before, &after)?;
    }
    check_direct_alarm(&mut device, &mut guard)?;
    keep_before_write(keep, "octo", device.path(), before.as_report(), true)?;
    guard.before_write(&mut device)?;
    #[expect(
        clippy::disallowed_methods,
        reason = "OCTO names from name, without a service"
    )]
    let written = device.write_names(&after);
    if let Err(error) = written {
        let settings = device.read_settings();
        let names = device.read_names();
        let result = match names {
            Ok(names) if names == before => "The previous names are still on the OCTO.",
            Ok(names) if names == after => {
                "The requested names are on the OCTO but have not been saved."
            }
            _ => "The names on the OCTO are uncertain.",
        };
        let check = if settings.is_ok() {
            ""
        } else {
            " Settings could not be read."
        };
        return Err(
            format!("{error}. {result}{check} Check the device before another write.").into(),
        );
    }
    if !save {
        return print("Written and read back. Not saved: a power loss will undo this.\n");
    }
    #[expect(
        clippy::disallowed_methods,
        reason = "the save that follows an OCTO names write"
    )]
    let saved = guard.save(&mut device);
    if let Err(error) = saved {
        let settings = device.read_settings();
        let names = device.read_names();
        let check = if settings.is_ok() && names.as_ref().is_ok_and(|names| names == &after) {
            "The OCTO holds the requested names. They may be lost at power off."
        } else {
            "Check the settings and names before writing again."
        };
        return Err(format!("The save was not confirmed. {check} {error}").into());
    }
    print("Names written and read back. Save sent.\n")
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
    Ok(Some(after))
}

fn load_settings(file: &Path) -> Result<Settings, Box<dyn Error>> {
    let report =
        fs::read(file).map_err(|error| format!("cannot read {}: {error}", file.display()))?;
    Settings::from_report(&report).map_err(|error| format!("{}: {error}", file.display()).into())
}

fn describe_differences(from: &Settings, to: &Settings) -> (usize, String) {
    let differences = from.differences(to);
    let unexplained = from.unexplained_differences(to);
    let mut text = list_differences(&differences);
    text.push_str(&unknown_bytes(
        &unexplained,
        from.as_report(),
        to.as_report(),
        |_| None,
    ));
    (differences.len() + unexplained.len(), text)
}

pub(crate) fn diff(file: &Path, other: Option<&Path>) -> CommandResult {
    let from = load_settings(file)?;
    let to = match other {
        Some(other) => load_settings(other)?,
        None => open_octo(service_octo()?.as_deref(), true)?
            .device
            .read_settings()?,
    };
    let (count, text) = describe_differences(&from, &to);
    if count == 0 {
        return print("No differences.\n");
    }
    print(&text)
}

fn check_alarms(
    before: &Settings,
    after: &Settings,
    alarm_now: bool,
    status: impl FnOnce() -> Result<Status, Box<dyn Error>>,
) -> CommandResult {
    if alarm_now || !alarm_settings_differ(before, after) {
        return Ok(());
    }
    let status = status().map_err(|error| {
        format!(
            "cannot read what the alarms would see: {error}. Nothing written. Add --alarm-now \
             to write it anyway"
        )
    })?;
    let risks = alarms_raised_at_once(before, after, Some(&status));
    if risks.is_empty() {
        return Ok(());
    }
    let mut text = String::new();
    for risk in &risks {
        text.push_str(&highflow::wrapped(&format!("WARNING: {risk}")));
    }
    print(&text)?;
    Err(
        "this would act on the signal output at once; nothing written. Add --alarm-now to \
         write it anyway"
            .into(),
    )
}

fn own_octo_dump(
    file: &Path,
    unknown: usize,
    device_status: impl FnOnce() -> Option<Vec<u8>>,
) -> (bool, String) {
    if unknown == 0 {
        return (true, String::new());
    }
    if own_dump(file, device_status, |report| {
        Status::parse(report).ok().map(|s| s.serial)
    }) {
        return (true, String::new());
    }
    (false, dump_warning())
}

pub(crate) fn restore(
    file: &Path,
    apply: bool,
    save: bool,
    lifted: Lifted,
    keep: Keep,
) -> CommandResult {
    let wanted = load_settings(file)?;
    let pumps = Pumps::read(
        lifted.pumps || !apply,
        &engine_files(lifted.pumps || !apply)?,
    )?;
    if let Some(mut service) = service()? {
        if apply {
            saved_by_service(save)?;
        }
        let (review, current, names) = service.reviewed()?;
        let serial = &review.device.serial;
        let (count, mut text) = describe_differences(&current, &wanted);
        if count == 0 {
            return print("The device already matches this file. Nothing written.\n");
        }
        let unknown = current.unexplained_differences(&wanted).len();
        let (own, line) = own_octo_dump(file, unknown, || service.status_report().ok());
        text.push_str(&line);
        print(&text)?;
        if !apply {
            return preview_restore(count, own, lifted.unknown_bytes);
        }
        warn_octo_if_aquaero_present()?;
        check_limits(&wanted, &current)?;
        refuse_foreign_bytes(own, unknown, lifted.unknown_bytes)?;
        if let Some(pumps) = &pumps {
            pumps.check(serial, &current, &names, &touched(&current, &wanted))?;
        }
        check_alarms(&current, &wanted, lifted.alarms, || service.status())?;
        service.ask(&Request::ApplyOcto {
            review: Box::new(review),
            change: Change::Restore {
                settings: hex::encode(wanted.as_report()),
                force: lifted.pumps,
                alarm_now: lifted.alarms,
            },
        })?;
        return written_by_service();
    }
    let (mut device, guard, preview_report, pumps) = if apply {
        let ((device, guard), pumps) = Pumps::read_holding(
            || OctoGuard::open(Access::ReadWrite),
            lifted.pumps,
            engine_files,
        )?;
        (device, Some(guard), None, pumps)
    } else {
        let OctoRead { device, report } = open_octo(None, true)?;
        (device, None, report, pumps)
    };
    let current = device.read_settings()?;

    let (count, mut text) = describe_differences(&current, &wanted);
    if count == 0 {
        return print("The device already matches this file. Nothing written.\n");
    }
    let unknown = current.unexplained_differences(&wanted).len();
    let (own, line) = own_octo_dump(file, unknown, || match &guard {
        Some(guard) => Some(guard.report.clone()),
        None => preview_report,
    });
    text.push_str(&line);
    print(&text)?;
    let Some(mut guard) = guard else {
        return preview_restore(count, own, lifted.unknown_bytes);
    };
    warn_octo_if_aquaero_present()?;
    check_limits(&wanted, &current)?;
    refuse_foreign_bytes(own, unknown, lifted.unknown_bytes)?;
    if let Some(pumps) = &pumps {
        pumps.check_on(
            &device,
            guard.target.serial(),
            &current,
            &touched(&current, &wanted),
        )?;
    }
    check_alarms(&current, &wanted, lifted.alarms, || {
        Ok(guard.read(&mut device, STATUS_TIMEOUT)?)
    })?;
    check_direct_alarm(&mut device, &mut guard)?;
    keep_before_write(keep, "octo", device.path(), current.as_report(), false)?;
    guard.before_write(&mut device)?;
    #[expect(
        clippy::disallowed_methods,
        reason = "OCTO settings from restore --apply, without a service"
    )]
    device.write_settings(&wanted)?;
    #[expect(
        clippy::disallowed_methods,
        reason = "the save after the write of restore --apply, after the unfinished-alarm check, between two checks of the OCTO and the settings written; none with --no-save"
    )]
    finish_write(&mut device, &mut guard, &wanted, save)
}

fn check_limits(wanted: &Settings, current: &Settings) -> CommandResult {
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

pub(crate) fn info() -> CommandResult {
    let (device, guard) = OctoGuard::open(Access::ReadOnly)?;
    let (_, info) = guard.bulk(&device)?;
    print(&format!(
        "Serial number:    {}\nHardware version: {}\nFirmware:         {}\nActive profile:   {}\n",
        info.serial_text(),
        info.hardware,
        info.firmware,
        info.active_profile
    ))
}

#[cfg(feature = "bench")]
fn parse_feed_value(text: &str) -> Option<SoftwareSensorValue> {
    let (number, percent) = match text.strip_suffix('%') {
        Some(number) => (number, true),
        None => (text, false),
    };
    let hundredths = (number.trim().parse::<f64>().ok()? * 100.0).round();
    if !(-32_768.0..32_767.0).contains(&hundredths) {
        return None;
    }
    let hundredths = hundredths as i16;
    Some(if percent {
        SoftwareSensorValue::Percent(hundredths)
    } else {
        SoftwareSensorValue::Temperature(Temperature(hundredths))
    })
}

#[cfg(feature = "bench")]
pub(crate) fn feed(
    entries: &[String],
    seconds: u32,
    watch_after: u32,
    force: bool,
) -> CommandResult {
    let mut values = [None; SoftwareSensor::COUNT];
    for entry in entries {
        let (key, value) = entry
            .split_once('=')
            .ok_or_else(|| format!("{entry:?} is not of the form SOFTn=VALUE"))?;
        let sensor = key
            .strip_prefix("soft")
            .and_then(|number| number.parse().ok())
            .and_then(SoftwareSensor::from_number)
            .ok_or_else(|| format!("{key:?} is not one of soft1 to soft16"))?;
        values[sensor.index()] = Some(
            parse_feed_value(value)
                .ok_or_else(|| format!("{value:?} is not a temperature or a percentage"))?,
        );
    }

    let skip = force || seconds == 0;
    let ((mut device, mut guard), pumps) =
        Pumps::read_holding(|| OctoGuard::open(overrides::OPEN), skip, engine_files)?;
    check_feed(pumps.as_ref(), guard.target.serial(), &values, || {
        Ok((device.read_settings()?, device.read_names()?))
    })?;
    let (bulk, _) = guard.bulk(&device)?;
    for second in 1..=seconds + watch_after {
        let sending = second <= seconds;
        if sending {
            guard.before_write(&mut device)?;
            #[expect(
                clippy::disallowed_methods,
                reason = "OCTO software sensor values from feed, sent each second"
            )]
            bulk.send_software_sensors(&values)?;
        }
        let status = guard.read(&mut device, STATUS_TIMEOUT)?;
        let seen: Vec<String> = status
            .software_sensors
            .iter()
            .enumerate()
            .filter_map(|(index, value)| {
                value.map(|v| format!("soft{}={:.2}", index + 1, v.celsius()))
            })
            .collect();
        print(&format!(
            "{second:3} s  {}  device reports: {}\n",
            if sending { "sent   " } else { "silent " },
            if seen.is_empty() {
                "no software sensor values".to_string()
            } else {
                seen.join(" ")
            }
        ))?;
    }
    Ok(())
}

pub(crate) fn dump(dir: &Path) -> CommandResult {
    let OctoRead { device, report } = open_octo(service_octo()?.as_deref(), true)?;
    fs::create_dir_all(dir).map_err(|error| format!("cannot create {}: {error}", dir.display()))?;

    let mut summary = String::new();
    let status = report.ok_or(OctoError::NoStatus)?;
    save_file(dir, "input-01.bin", &status, &mut summary)?;
    let mut unread = Vec::new();
    let settings = feature_bytes(&device, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, |bytes| {
        Settings::from_report(bytes)
            .err()
            .map(|error| error.to_string())
    });
    save_feature(dir, SETTINGS_REPORT_ID, settings, &mut summary, &mut unread)?;
    let names = feature_bytes(&device, NAMES_REPORT_ID, NAMES_REPORT_LEN, |bytes| {
        Names::from_report(bytes)
            .err()
            .map(|error| error.to_string())
    });
    save_feature(dir, NAMES_REPORT_ID, names, &mut summary, &mut unread)?;
    print(&summary)?;
    if unread.is_empty() {
        Ok(())
    } else {
        Err(unread.join("; ").into())
    }
}

fn save_feature(
    dir: &Path,
    report_id: u8,
    read: io::Result<(Vec<u8>, Option<String>)>,
    summary: &mut String,
    unread: &mut Vec<String>,
) -> CommandResult {
    match read {
        Ok((report, error)) => {
            save_file(
                dir,
                &format!("feature-{report_id:02x}.bin"),
                &report,
                summary,
            )?;
            understood(error, summary)
        }
        Err(error) => {
            unread.push(format!(
                "cannot read feature report 0x{report_id:02x}: {error}"
            ));
            Ok(())
        }
    }
}

fn feature_bytes(
    device: &Octo,
    report_id: u8,
    known: usize,
    check: impl Fn(&[u8]) -> Option<String>,
) -> io::Result<(Vec<u8>, Option<String>)> {
    let described = || {
        device
            .described_feature_len(report_id)
            .filter(|&len| len != known)
    };
    let read = |len| {
        device.read_feature_report(report_id, len).map(|report| {
            let error = check(&report);
            (report, error)
        })
    };
    let first = match read(known) {
        Ok(first) => first,
        Err(error) => return described().and_then(|len| read(len).ok()).ok_or(error),
    };
    if first.1.is_none() {
        return Ok(first);
    }
    match described() {
        Some(len) => Ok(read(len).unwrap_or(first)),
        None => Ok(first),
    }
}

fn understood(error: Option<String>, summary: &mut String) -> CommandResult {
    let line = match error {
        // i18n: coldplatectl dump, after the line naming a saved report file
        None => tr("Coldplate understands these bytes."),
        // i18n: coldplatectl dump, after the line naming a saved report file; {0} is the reason, which starts with a small letter
        Some(error) => trf(
            "Coldplate does not understand these bytes: {0}. They are saved as the device sent them.",
            &[&error],
        ),
    };
    writeln!(summary, "    {line}")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::io::Cursor;

    use coldplate_ipc::{DeviceInfo, Event, MOST_REQUEST_LINE, read_message, write_message};
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::octo::Fan;

    use super::*;
    use crate::OutputClosed;
    use crate::pumps::tests::{blank_names, pumps_from};
    use crate::reports::STATUS_FILE;
    use crate::reports::tests::DUMP_SERIAL;

    #[test]
    fn an_octo_file_with_unknown_bytes_is_its_own_dump_only_beside_its_status() {
        let folder = env::temp_dir().join(format!("coldplate-own-dump-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("feature-03.bin");
        let mut status = vec![0u8; STATUS_REPORT_LEN];
        status[0] = STATUS_REPORT_ID;
        status[DUMP_SERIAL].copy_from_slice(&[0x01, 0x02, 0x03, 0x04]);
        let mut other = status.clone();
        other[DUMP_SERIAL.end - 1] = 0x05;

        assert!(own_octo_dump(&file, 0, || None).0);
        assert!(!own_octo_dump(&file, 1, || Some(status.clone())).0);
        fs::write(folder.join(STATUS_FILE), &status).unwrap();
        assert!(own_octo_dump(&file, 1, || Some(status.clone())).0);
        assert!(!own_octo_dump(&file, 1, || Some(other)).0);
        assert!(!own_octo_dump(&file, 1, || None).0);
        fs::remove_dir_all(&folder).unwrap();
    }

    fn service_with(
        settings: &Settings,
        names: &Names,
        last: &[Event],
    ) -> Service<Cursor<Vec<u8>>, Vec<u8>> {
        let mut status = vec![0u8; STATUS_REPORT_LEN];
        status[0] = STATUS_REPORT_ID;
        status[0x3F..0x41].copy_from_slice(&0x7FFFu16.to_be_bytes());
        let mut answers = Vec::new();
        let events = [
            Event::Device {
                connection: 1,
                device: Some(DeviceInfo {
                    name: "OCTO".into(),
                    serial: "12345-00042".into(),
                    firmware: 1021,
                    hardware: 1000,
                }),
            },
            Event::Settings {
                report: hex::encode(settings.as_report()),
            },
            Event::Names {
                report: hex::encode(names.as_report()),
            },
            Event::History {
                samples: vec![coldplate_ipc::Sample {
                    time: 1,
                    report: Some(hex::encode(&status)),
                    host: Vec::new(),
                }],
            },
        ];
        for event in events.iter().chain(last) {
            write_message(&mut answers, event).unwrap();
        }
        Service {
            reader: Cursor::new(answers),
            writer: Vec::new(),
        }
    }

    fn sent(service: Service<Cursor<Vec<u8>>, Vec<u8>>) -> Vec<Request> {
        let mut sent = Cursor::new(service.writer);
        std::iter::from_fn(|| read_message::<Request>(&mut sent, MOST_REQUEST_LINE).unwrap())
            .collect()
    }

    #[test]
    fn an_alarm_change_that_would_act_at_once_is_sent_only_with_alarm_now() {
        let mut report = vec![0u8; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[2] = 2;
        seal_report(&mut report);
        let settings = Settings::from_report(&report).unwrap();
        let names = blank_names();
        let wanted = [
            (Setting::SignalOutput, 1),
            ("alarm.sensor2".parse().unwrap(), 1),
        ];

        let mut service = service_with(&settings, &names, &[]);
        let refused = set_through(&mut service, &wanted, Some(&Pumps::default()), false)
            .unwrap_err()
            .to_string();
        assert!(
            refused.contains("act on the signal output at once"),
            "{refused}"
        );
        assert_eq!(sent(service), [Request::Subscribe, Request::Subscribe]);

        let mut service = service_with(&settings, &names, &[]);
        let refused = set_through(&mut service, &[(Setting::SignalOutput, 3)], None, false)
            .unwrap_err()
            .to_string();
        assert!(
            refused.contains("act on the signal output at once"),
            "{refused}"
        );
        assert_eq!(sent(service), [Request::Subscribe, Request::Subscribe]);

        let mut service = service_with(&settings, &names, &[Event::Done]);
        set_through(&mut service, &wanted, Some(&Pumps::default()), true).unwrap();
        let requests = sent(service);
        assert_eq!(requests.len(), 2, "{requests:?}");
        assert!(matches!(&requests[1], Request::SetSettings { changes } if changes.len() == 2));
    }

    #[test]
    fn alarm_now_does_not_let_a_change_to_a_pump_through() {
        let mut report = vec![0u8; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[2] = 2;
        seal_report(&mut report);
        let settings = Settings::from_report(&report).unwrap();
        let mut names = blank_names();
        names
            .set(NameSlot::Fan(Fan::from_number(7).unwrap()), "Pump")
            .unwrap();
        let pumps = pumps_from(&["[pump_outputs.\"12345-00042\"]\nfan7 = true\n"]);
        let wanted = [
            ("fan7.power".parse().unwrap(), 2500),
            (Setting::SignalOutput, 1),
        ];

        let mut service = service_with(&settings, &names, &[Event::Done]);
        let refused = set_through(&mut service, &wanted, Some(&pumps), true)
            .unwrap_err()
            .to_string();
        assert!(refused.contains("--force"), "{refused}");
        assert_eq!(sent(service), [Request::Subscribe]);
    }

    #[test]
    fn the_save_is_sent_when_the_line_before_it_could_not_be_printed() {
        let mut saved = false;
        let result = save_after(Duration::ZERO, Err(OutputClosed.into()), || {
            saved = true;
            Ok(())
        });
        assert!(saved);
        assert!(result.is_err_and(|error| error.is::<OutputClosed>()));
    }
}
