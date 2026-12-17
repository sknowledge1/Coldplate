mod backup;
mod shared;
mod write;

use write::Review;

use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use clap::Subcommand;
use coldplate_device::hidraw;
use coldplate_device::highflow::{HighFlow, SAVE_DELAY};
use coldplate_i18n::{tr, trf};
use coldplate_ipc::highflow::{
    self, AlarmReview, UsbLimits, Volume, check_flow_calibration, lighting,
};
use coldplate_proto::highflow::{
    AlarmRisk, Alarms, Difference, LedController, NameSlot, Names, Setting, Settings, Status,
    USB_SPEC_LIMIT, alarms_firing_at_once, strip_leds,
};
use coldplate_proto::octo::LedField;
use coldplate_proto::versions;

use crate::before_write::{Monitoring, open_refused};
use crate::{
    Access, CommandResult, DriverPwm, Keep, STATUS_FILE, STATUS_TIMEOUT, aquabus_address_warning,
    before_write_notice, firmware_note, keep_before_write, own_dump, print, refuse_foreign_bytes,
    save_file, unknown_bytes,
};

const UNTESTED: &str = "Note: Coldplate's high flow NEXT support is not yet tested on real \
                        hardware; it follows aqdctl, which checked these writes only against \
                        recordings of the Windows software.\n";

#[derive(Subcommand)]
pub enum Command {
    #[command(about = "Print the current readings of the connected high flow NEXT")]
    Status,
    #[command(about = "Print the settings and names stored on the high flow NEXT")]
    Get {
        #[arg(help = "Only print entries whose name contains this text")]
        filter: Option<String>,
    },
    #[command(
        about = "Change settings of one page through the service, for example: alarm.flow=on alarm.flow.limit=60"
    )]
    Set {
        #[arg(required = true, value_name = "NAME=VALUE")]
        changes: Vec<String>,
        #[arg(
            long,
            help = "Confirm the signal wiring for alarm changes and for standby triggers that affect alarms. Accept power and USB current risks"
        )]
        force: bool,
    },
    #[command(
        about = "Preview copying the effect of one LED controller into another in use. The destination keeps its LEDs and name"
    )]
    CopyEffect {
        #[arg(value_parser = led_controller, help = "Source LED controller number (1 to 8)")]
        from: LedController,
        #[arg(value_parser = led_controller, help = "Destination LED controller number (1 to 8), already in use")]
        to: LedController,
        #[arg(long, help = "Write and save the copy after a fresh review")]
        apply: bool,
    },
    #[command(
        about = "Change stored names through the service, for example: internal=\"Cold plate\". Names are always saved"
    )]
    Name {
        #[arg(required = true, value_name = "SLOT=TEXT")]
        names: Vec<String>,
    },
    #[command(about = "Save the raw reports and a Coldplate backup to a folder")]
    Dump {
        #[arg(help = "Folder to write the reports into; created if missing")]
        dir: PathBuf,
    },
    #[command(about = "Preview or apply a Coldplate backup or a raw settings report")]
    Restore {
        #[arg(
            help = "Coldplate backup (highflow-settings.json) or raw settings report (feature-03.bin)"
        )]
        file: PathBuf,
        #[arg(
            long,
            value_enum,
            help = "Select one page from a Coldplate backup. Required with --apply for JSON"
        )]
        page: Option<backup::Page>,
        #[arg(
            long,
            help = "Actually write; without this the changes are only listed"
        )]
        apply: bool,
        #[arg(
            long,
            help = "Write and read back the settings without sending the save command"
        )]
        no_save: bool,
        #[arg(
            long,
            help = "Confirm alarm actions and signal wiring for a JSON backup. With raw reports, accept power, USB current, standby and immediate alarm risks"
        )]
        force: bool,
        #[arg(
            long,
            help = "Write bytes Coldplate does not know from a file that is not this high flow NEXT's own dump"
        )]
        unknown_bytes: bool,
        #[arg(
            long,
            help = "Write without first keeping a copy of the settings or names read from the device in Coldplate's folder"
        )]
        no_keep: bool,
    },
    #[command(
        about = "Set the volume counter, its impulse count and its time to 0 through the service. This cannot be undone"
    )]
    ResetVolume {
        #[arg(long, help = "Really reset the counter; without this it is only shown")]
        yes: bool,
    },
}

#[derive(Clone, Copy)]
struct RestoreFlags {
    apply: bool,
    save: bool,
    force: bool,
    unknown_bytes: bool,
    keep: Keep,
}

pub fn run(command: Command, serial: Option<&str>) -> CommandResult {
    match command {
        Command::Status => status(serial),
        Command::Get { filter } => get(serial, filter.as_deref()),
        Command::Set { changes, force } => set(serial, &changes, force),
        Command::CopyEffect { from, to, apply } => copy_effect(serial, from, to, apply),
        Command::Name { names } => name(serial, &names),
        Command::Dump { dir } => dump(serial, &dir),
        Command::Restore {
            file,
            page,
            apply,
            no_save,
            force,
            unknown_bytes,
            no_keep,
        } => restore(
            serial,
            &file,
            page,
            RestoreFlags {
                apply,
                save: !no_save,
                force,
                unknown_bytes,
                keep: Keep::unless(no_keep),
            },
        ),
        Command::ResetVolume { yes } => reset_volume(serial, yes),
    }
}

fn open(serial: Option<&str>, access: Access) -> Result<HighFlow, Box<dyn Error>> {
    let found = HighFlow::selected(serial)?;
    let mut device = open_found(&found, access)?;
    if serial.is_some() || access == Access::ReadWrite {
        device.verified_status(&found, STATUS_TIMEOUT)?;
    }
    Ok(device)
}

fn open_found(found: &hidraw::Found, access: Access) -> Result<HighFlow, Box<dyn Error>> {
    let node = found
        .node
        .as_ref()
        .ok_or("the selected high flow NEXT has no hidraw device file")?;
    let device = match access {
        Access::ReadOnly => HighFlow::open_read_only(node),
        Access::ReadWrite => HighFlow::open_read_write(node),
    }
    .map_err(|error| open_refused(node, &error, Monitoring::Boards))?;
    Ok(device)
}

pub(crate) fn wrapped(text: &str) -> String {
    let mut out = String::new();
    let mut line = 0;
    for word in text.split_whitespace() {
        if line > 0 && line + 1 + word.len() > 78 {
            out.push('\n');
            line = 0;
        } else if line > 0 {
            out.push(' ');
            line += 1;
        }
        out.push_str(word);
        line += word.chars().count();
    }
    out.push('\n');
    out
}

fn hundredths(value: impl Into<i32>) -> String {
    let value: i32 = value.into();
    format!("{:.2}", f64::from(value) / 100.0)
}

fn tenths(value: impl Into<i32>) -> String {
    let value: i32 = value.into();
    format!("{:.1}", f64::from(value) / 10.0)
}

fn duration(seconds: u32) -> String {
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    format!(
        "{days} d {:02}:{:02}:{:02}",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

fn counters(volume: &Volume) -> String {
    format!(
        "{} l, {} impulses, {} since the last reset",
        volume.litres,
        volume.impulses,
        duration(volume.seconds)
    )
}

fn raised(alarms: Alarms) -> String {
    let raised: Vec<String> = [
        // i18n: an alarm of the high flow NEXT, in the list after "Alarms raised:"
        (alarms.flow(), tr("flow")),
        // i18n: an alarm of the high flow NEXT, in the list after "Alarms raised:"
        (alarms.internal(), tr("internal temperature")),
        // i18n: an alarm of the high flow NEXT, in the list after "Alarms raised:"
        (alarms.external(), tr("external temperature")),
        // i18n: an alarm of the high flow NEXT, in the list after "Alarms raised:"
        (alarms.water_quality(), tr("water quality")),
    ]
    .into_iter()
    .filter_map(|(on, name)| on.then_some(name))
    .collect();
    if raised.is_empty() {
        // i18n: printed by coldplatectl highflow status
        tr("Alarms raised: none")
    } else {
        // i18n: printed by coldplatectl highflow status; {0} lists alarms, such as "flow, water quality"
        trf("Alarms raised: {0}", &[&raised.join(", ")])
    }
}

fn status(serial: Option<&str>) -> CommandResult {
    let found = HighFlow::selected(serial)?;
    let mut device = open_found(&found, Access::ReadOnly)?;
    let status = if serial.is_some() {
        device.verified_status(&found, STATUS_TIMEOUT)?
    } else {
        device.read_status(STATUS_TIMEOUT)?
    };
    let reading = |value: Option<String>, unit: &str| {
        value.map_or_else(
            || "no reading".to_string(),
            |value| format!("{value} {unit}"),
        )
    };

    let mut text = String::new();
    writeln!(
        text,
        "high flow NEXT on {}, firmware {}{}",
        device.path().display(),
        status.firmware,
        firmware_note(&versions::HIGH_FLOW_NEXT, status.firmware)
    )?;
    writeln!(
        text,
        "Flow:                  {}",
        reading(status.flow_decilitres_per_hour.map(tenths), "l/h")
    )?;
    if let Some(second) = status
        .second_flow_decilitres_per_hour
        .filter(|&second| Some(second) != status.flow_decilitres_per_hour)
    {
        // i18n: printed by coldplatectl highflow status, under the flow, only when the report's second flow value differs from it; {0} is a flow such as 120.5. 0x53 stays as it is
        let line = trf("Second flow value (0x53): {0} l/h", &[&tenths(second)]);
        writeln!(text, "{line}")?;
    }
    writeln!(
        text,
        "Internal temperature:  {}",
        reading(status.internal_temperature().map(|t| hundredths(t.0)), "°C")
    )?;
    writeln!(
        text,
        "External temperature:  {}",
        if status.external.is_none() {
            "not connected".to_string()
        } else {
            reading(status.external_temperature().map(|t| hundredths(t.0)), "°C")
        }
    )?;
    writeln!(
        text,
        "Water quality:         {}",
        reading(status.water_quality().map(hundredths), "%")
    )?;
    writeln!(
        text,
        "Conductivity:          {}",
        reading(status.conductivity_deci_microsiemens.map(tenths), "µS/cm")
    )?;
    writeln!(
        text,
        "Power dissipation:     {}",
        if status.external.is_none() {
            "needs the external sensor".to_string()
        } else {
            reading(status.power().map(|watts| watts.to_string()), "W")
        }
    )?;
    writeln!(
        text,
        "Supply:                {}, USB {}",
        reading(status.supply_centivolts.map(hundredths), "V"),
        reading(status.usb_supply_centivolts.map(hundredths), "V")
    )?;
    writeln!(
        text,
        "Volume counter:        {}",
        counters(&Volume::from(&status))
    )?;
    writeln!(text, "{}", raised(status.alarms))?;
    print(&text)
}

fn shown(setting: Setting, raw: i32) -> String {
    if setting == Setting::UsbOverLimit && !setting.accepts(raw) {
        return trf("unknown value {0}", &[&raw]);
    }
    match setting.unit() {
        "" => setting.format(raw),
        unit => format!("{} {unit}", setting.format(raw)),
    }
}

fn get(serial: Option<&str>, filter: Option<&str>) -> CommandResult {
    let device = open(serial, Access::ReadOnly)?;
    let settings = device.read_settings()?;
    let names = device.read_names()?;
    let wanted = |key: &str| filter.is_none_or(|filter| key.contains(filter));

    let mut text = String::new();
    for setting in Setting::all() {
        let key = setting.to_string();
        if wanted(&key) {
            writeln!(text, "{key} = {}", shown(setting, settings.get(setting)))?;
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

fn noted_byte(offset: usize) -> Option<String> {
    match offset {
        // i18n: coldplatectl highflow restore, after a byte that differs; HighFlowNext is the name of another project and stays as it is
        0x290 | 0x291 => Some(tr("conductivity offset, from HighFlowNext's notes")),
        // i18n: coldplatectl highflow restore, after a byte that differs; HighFlowNext is the name of another project and stays as it is
        0x297 => Some(tr(
            "bit 0: automatic power offset compensation in standby, from HighFlowNext's notes",
        )),
        // i18n: coldplatectl highflow restore, after a byte that differs; HighFlowNext is the name of another project and stays as it is
        0x298 | 0x299 => Some(tr("power damping, from HighFlowNext's notes")),
        _ => None,
    }
}

fn check_usb(before: &Settings, after: &Settings, preview: bool) -> CommandResult {
    if !UsbLimits::changed(before, after) {
        return Ok(());
    }
    let target = UsbLimits::read(after).ok_or_else(|| {
        tr("Use a USB current limit from 500 to 2000 mA in steps of 100. Set system.usb-over-limit to on or off. Above 500 mA it must be on. Nothing written.")
    })?;
    if UsbLimits::read(before).is_none() {
        if target.over_limit {
            return Err(tr("The meter has unknown USB current settings. Only system.usb-over-limit=off with system.usb-current=500 can replace them. Nothing written.").into());
        }
        print(&wrapped(&tr(
            "The original USB current settings are unknown. Coldplate cannot restore them.",
        )))?;
    }
    if target.over_limit && i32::from(target.milliamps) == USB_SPEC_LIMIT {
        print(&wrapped(&tr(
            "The limit is 500 mA, but permission to exceed it is on.",
        )))?;
    } else if preview && target.over_limit {
        print(&wrapped(&tr(
            "A limit above 500 mA can damage the USB header. Coldplate cannot check the power supply. Applying this change requires --force.",
        )))?;
    }
    Ok(())
}

fn check_address(before: &Settings, after: &Settings) -> CommandResult {
    let address = Setting::AquabusAddress;
    let (from, to) = (before.get(address), after.get(address));
    if from == to {
        return Ok(());
    }
    if !address.accepts(from) || !address.accepts(to) {
        return Err(tr("The current and new aquabus addresses must both be between 58 and 61. Nothing written.").into());
    }
    print(&aquabus_address_warning(&from, &to))?;
    print(&wrapped(&tr(
        "Check that the new address is free and review any cooling controls that use this meter. An aquaero may lose its readings.",
    )))?;
    if after.get(Setting::StandbyWithoutAquabus) != 0 {
        print(&wrapped(&tr(
            "The meter can enter standby without an aquabus connection.",
        )))?;
    }
    Ok(())
}

fn check_risks(
    device: &mut HighFlow,
    before: &Settings,
    after: &Settings,
    force: bool,
) -> Result<Vec<AlarmRisk>, Box<dyn Error>> {
    let mut readings = Vec::new();
    let mut warnings: Vec<String> = before
        .risks(after)
        .iter()
        .map(ToString::to_string)
        .collect();
    if !alarms_firing_at_once(before, after, &Status::default()).is_empty() {
        match device.read_status(STATUS_TIMEOUT) {
            Ok(status) => {
                readings = alarms_firing_at_once(before, after, &status);
                warnings.extend(readings.iter().map(ToString::to_string));
            }
            Err(error) => warnings.push(format!(
                "An alarm is switched on or its limit moved, but the readings it would see \
                 are unknown: {error}."
            )),
        }
    }
    if warnings.is_empty() {
        return Ok(readings);
    }
    let mut text = String::new();
    for warning in &warnings {
        text.push_str(&wrapped(&format!("WARNING: {warning}")));
    }
    if !force {
        print(&text)?;
        return Err("nothing written. Add --force to write it anyway".into());
    }
    text.push_str("--force is given, so it is written anyway.\n");
    print(&text)?;
    Ok(readings)
}

fn direct_notice() -> CommandResult {
    // i18n: coldplatectl highflow is about to write settings or names without window undo
    let note = tr("Writing directly to the meter. The window cannot undo this change.");
    print(&format!("{note}\n"))
}

fn set(serial: Option<&str>, changes: &[String], force: bool) -> CommandResult {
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
    write_changes(serial, force, |_, before| {
        let mut after = before.clone();
        for &(setting, raw) in &wanted {
            after.set(setting, raw)?;
        }
        Ok(after)
    })
}

fn one_page(pages: &[Vec<Setting>]) -> String {
    let groups: Vec<String> = pages
        .iter()
        .map(|page| {
            page.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    // i18n: coldplatectl highflow set refuses changes to several pages at once; {0} lists the groups of settings, separated by semicolons. highflow set stays as it is
    trf(
        "The service changes one page of the high flow NEXT at a time. Run highflow set once for each group: {0}. Nothing written.",
        &[&groups.join("; ")],
    )
}

fn refused(reason: &str) -> String {
    // i18n: coldplatectl highflow set or copy-effect, when the service refuses the change; {0} is the service's reason. highflow restore stays as it is
    trf(
        "The service refuses this change: {0} Nothing written. The window cannot make it either. Only highflow restore with a raw settings file writes such values, with its own checks.",
        &[&reason],
    )
}

fn unconfirmed(before: &Settings, after: &Settings) -> String {
    if before.standby_affects_alarms(after) {
        return "confirm the alarm actions and wiring before changing standby. Nothing written"
            .into();
    }
    // i18n: coldplatectl highflow set, after warnings or the wiring to check; --force stays as it is
    tr("nothing written. Add --force after checking the wiring and the warnings above")
}

#[derive(Debug, PartialEq)]
enum Refusal {
    Refused(String),
    Unconfirmed,
}

#[derive(Debug, PartialEq)]
struct Route {
    since: u32,
    alarm_review: Option<AlarmReview>,
    confirmed: bool,
}

fn route(
    before: &Settings,
    after: &Settings,
    status: &Status,
    force: bool,
) -> Result<Route, Refusal> {
    let differences = before.differences(after);
    let pages = shared::pages(&differences);
    if pages.len() > 1 {
        return Err(Refusal::Refused(one_page(&pages)));
    }
    if let Some(reason) = shared::refused_settings(before, after) {
        return Err(Refusal::Refused(refused(&reason)));
    }
    highflow::check_status(before, after, status).map_err(Refusal::Refused)?;
    let alarm_review = highflow::alarm_review(before, after);
    let confirmed = before.standby_affects_alarms(after)
        || alarm_review.is_some()
        || !before.risks(after).is_empty();
    if confirmed && !force {
        return Err(Refusal::Unconfirmed);
    }
    Ok(Route {
        since: differences
            .first()
            .map_or(coldplate_ipc::HIGH_FLOW_STANDBY_SINCE, |d| {
                shared::since(d.setting)
            }),
        alarm_review,
        confirmed,
    })
}

fn show_confirmation(
    before: &Settings,
    after: &Settings,
    status: &Status,
    review: Option<AlarmReview>,
    force: bool,
) -> CommandResult {
    if before.standby_affects_alarms(after) {
        return write::standby_review(before, after, status, force);
    }
    let mut text = String::new();
    for risk in before.risks(after) {
        text.push_str(&wrapped(&format!("WARNING: {risk}")));
    }
    if let Some(review) = review {
        text.push_str(write::wiring(review));
    }
    if force {
        text.push_str("--force is given, so it is written anyway.\n");
    }
    print(&text)
}

fn write_changes(
    serial: Option<&str>,
    force: bool,
    plan: impl FnOnce(&HighFlow, &Settings) -> Result<Settings, Box<dyn Error>>,
) -> CommandResult {
    let found = HighFlow::selected(serial)?;
    let mut device = open_found(&found, Access::ReadOnly)?;
    let review = Review::read(&mut device, &found)?;
    let before = device.read_settings()?;
    let after = plan(&device, &before)?;
    drop(device);
    let differences = before.differences(&after);
    if differences.is_empty() {
        return print("The device already holds these values. Nothing written.\n");
    }
    let problems: Vec<String> = before
        .new_problems(&after)
        .iter()
        .map(ToString::to_string)
        .collect();
    if !problems.is_empty() {
        return Err(format!("nothing written: {}", problems.join("; ")).into());
    }
    print(&list_differences(&differences))?;
    check_address(&before, &after)?;
    check_usb(&before, &after, false)?;
    let status = &review.status;
    let route = match route(&before, &after, status, force) {
        Ok(route) => route,
        Err(Refusal::Refused(text)) => return Err(text.into()),
        Err(Refusal::Unconfirmed) => {
            let review = highflow::alarm_review(&before, &after);
            show_confirmation(&before, &after, status, review, false)?;
            return Err(unconfirmed(&before, &after).into());
        }
    };
    std::thread::sleep(hidraw::CONTROL_SPACING);
    let meter = shared::Meter::needed(&found, route.since)?;
    if route.confirmed {
        show_confirmation(&before, &after, status, route.alarm_review, true)?;
    }
    meter.write_set(status.firmware, &before, after, route.alarm_review)
}

fn led_controller(text: &str) -> Result<LedController, &'static str> {
    text.parse()
        .ok()
        .and_then(LedController::from_number)
        .ok_or("choose an LED controller from 1 to 8")
}

fn copy_changes(before: &Settings, from: LedController, to: LedController) -> Option<Settings> {
    lighting::copy_into(before, before, from, to)
}

fn not_copied(before: &Settings, from: LedController, to: LedController) -> String {
    // i18n: coldplatectl highflow copy-effect refuses; {0} and {1} are LED controller numbers. Keep rgbpx.led unchanged
    let text = trf(
        "Coldplate cannot copy rgbpx.led{0} into rgbpx.led{1}. Choose two different controllers in use with supported effects. The copy must change the destination and undo exactly. Nothing written.",
        &[&from.number(), &to.number()],
    );
    let sources: Vec<String> = LedController::all()
        .filter(|&led| lighting::copy_into(before, before, led, to).is_some())
        .map(|led| format!("rgbpx.led{}", led.number()))
        .collect();
    if sources.is_empty() {
        return text;
    }
    // i18n: coldplatectl highflow copy-effect, after a refusal; {0} is an LED controller number, {1} a list such as rgbpx.led1, rgbpx.led3. Keep rgbpx.led unchanged
    let offered = trf(
        "rgbpx.led{0} can take a copy from {1}.",
        &[&to.number(), &sources.join(", ")],
    );
    format!("{text} {offered}")
}

fn copy_plan(
    device: &HighFlow,
    before: &Settings,
    from: LedController,
    to: LedController,
) -> Result<Settings, Box<dyn Error>> {
    let plan = copy_changes(before, from, to).ok_or_else(|| not_copied(before, from, to))?;
    let names = device.read_names()?;
    let described = |led: LedController| {
        let record = before.led(led);
        let effect = Setting::Led(led, LedField::Effect);
        let first = i32::from(record.first_led);
        // i18n: coldplatectl highflow copy-effect. {0} is an LED controller number, {1} its name in quotes, {2} its effect as get prints it, such as colour-switch, {3} and {4} its first and last LED, {5} the number of LEDs on its strip. Keep rgbpx.led unchanged
        trf(
            "rgbpx.led{0} {1} ({2}, LEDs {3}–{4} of {5})",
            &[
                &led.number(),
                &format!("{:?}", names.get(NameSlot::LedController(led))),
                &shown(effect, before.get(effect)),
                &(first + 1),
                &(first + i32::from(record.led_count)),
                &strip_leds(led),
            ],
        )
    };
    // i18n: coldplatectl highflow copy-effect, before the changes; {0} and {1} each describe an LED controller, such as rgbpx.led2 "Reservoir" (colour-switch, LEDs 31–45 of 90)
    let line = trf(
        "Copy the effect of {0} into {1}. The destination keeps its LEDs and name.",
        &[&described(from), &described(to)],
    );
    print(&format!("{line}\n"))?;
    Ok(plan)
}

fn copy_effect(
    serial: Option<&str>,
    from: LedController,
    to: LedController,
    apply: bool,
) -> CommandResult {
    if apply {
        return write_changes(serial, false, |device, before| {
            copy_plan(device, before, from, to)
        });
    }
    let found = HighFlow::selected(serial)?;
    let mut device = open_found(&found, Access::ReadOnly)?;
    device.verified_status(&found, STATUS_TIMEOUT)?;
    let before = device.read_settings()?;
    let after = copy_plan(&device, &before, from, to)?;
    print(&list_differences(&before.differences(&after)))?;
    let line = tr("Preview only. Add --apply to copy the effect.");
    print(&format!("{line}\n"))
}

fn renamed(before: &Names, wanted: &[(NameSlot, &str)]) -> Result<Option<Names>, Box<dyn Error>> {
    let mut proposed = before.clone();
    for &(slot, new_name) in wanted {
        proposed.set(slot, new_name).map_err(|error| {
            // i18n: error printed by coldplatectl; {0} is a name slot such as flow or led1, {1} the name asked for in quotes, {2} the reason
            trf(
                "{0} cannot be named {1}: {2}",
                &[&slot, &format!("{new_name:?}"), &error],
            )
        })?;
    }
    let mut after = before.clone();
    let mut text = String::new();
    for slot in NameSlot::all() {
        let old_name = before.get(slot);
        let new_name = proposed.get(slot);
        if old_name != new_name {
            after.set(slot, &new_name)?;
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

fn name(serial: Option<&str>, names: &[String]) -> CommandResult {
    let mut wanted = Vec::new();
    for entry in names {
        let (key, text) = entry.split_once('=').ok_or_else(|| {
            // i18n: error printed by coldplatectl; {0} is what was typed, in quotes. SLOT=TEXT stays as it is
            trf("{0} is not of the form SLOT=TEXT", &[&format!("{entry:?}")])
        })?;
        wanted.push((key.parse::<NameSlot>()?, text));
    }
    let found = HighFlow::selected(serial)?;
    let mut device = open_found(&found, Access::ReadOnly)?;
    let review = Review::read(&mut device, &found)?;
    let before = device.read_names()?;
    let Some(after) = renamed(&before, &wanted)? else {
        return Ok(());
    };
    drop(device);
    if let Some(reason) = shared::refused_names(&before, &after) {
        // i18n: coldplatectl highflow name, when the service refuses the names; {0} is the service's reason
        return Err(trf(
            "The service refuses these names: {0} Nothing written. The window cannot set them either.",
            &[&reason],
        )
        .into());
    }
    std::thread::sleep(hidraw::CONTROL_SPACING);
    let meter = shared::Meter::needed(&found, coldplate_ipc::HIGH_FLOW_STANDBY_SINCE)?;
    meter.write_names(review.status.firmware, &before, after)
}

fn dump(serial: Option<&str>, dir: &Path) -> CommandResult {
    let found = HighFlow::selected(serial)?;
    let mut device = open_found(&found, Access::ReadOnly)?;
    if serial.is_some() {
        device.verified_status(&found, STATUS_TIMEOUT)?;
    }
    fs::create_dir_all(dir).map_err(|error| format!("cannot create {}: {error}", dir.display()))?;

    let mut summary = String::new();
    let status = device.read_status_report(STATUS_TIMEOUT)?;
    save_file(dir, STATUS_FILE, &status, &mut summary)?;
    let settings = device.read_settings()?;
    save_file(dir, "feature-03.bin", settings.as_report(), &mut summary)?;
    let names = device.read_names()?;
    save_file(dir, "feature-08.bin", names.as_report(), &mut summary)?;
    let start = Status::parse(&status)?;
    let end = device.verified_status(&found, STATUS_TIMEOUT)?;
    if start.serial != end.serial || start.firmware != end.firmware {
        return Err("the high flow NEXT changed during the backup".into());
    }
    let bytes =
        coldplate_ipc::highflow::backup::Target::from_status(&end).backup(&settings, &names)?;
    save_file(
        dir,
        coldplate_ipc::highflow::backup::FILE_NAME,
        &bytes,
        &mut summary,
    )?;
    print(&summary)
}

fn restore(
    serial: Option<&str>,
    file: &Path,
    page: Option<backup::Page>,
    flags: RestoreFlags,
) -> CommandResult {
    let report = coldplate_ipc::highflow::backup::read_file(file)
        .map_err(|error| format!("cannot read {}: {error}", file.display()))?;
    if report.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{') {
        return backup::restore(serial, &report, page, flags);
    }
    if page.is_some() {
        return Err("--page needs a Coldplate JSON backup".into());
    }
    let wanted =
        Settings::from_report(&report).map_err(|error| format!("{}: {error}", file.display()))?;
    let found = HighFlow::selected(serial)?;
    let access = if flags.apply {
        Access::ReadWrite
    } else {
        Access::ReadOnly
    };
    let mut device = open_found(&found, access)?;
    let review = (flags.apply || serial.is_some())
        .then(|| Review::read(&mut device, &found))
        .transpose()?;
    let current = device.read_settings()?;

    let differences = current.differences(&wanted);
    let unexplained = current.unexplained_differences(&wanted);
    let count = differences.len() + unexplained.len();
    if count == 0 {
        return print("The device already matches this file. Nothing written.\n");
    }
    let mut text = list_differences(&differences);
    text.push_str(&unknown_bytes(
        &unexplained,
        current.as_report(),
        wanted.as_report(),
        noted_byte,
    ));
    let mut own = true;
    if !unexplained.is_empty() {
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
    check_address(&current, &wanted)?;
    check_usb(&current, &wanted, !flags.apply)?;
    if !flags.apply {
        check_flow_calibration(&current, &wanted)?;
        if current.standby_affects_alarms(&wanted) {
            let status = device.verified_status(&found, STATUS_TIMEOUT)?;
            write::standby_review(&current, &wanted, &status, false)?;
        }
        return crate::preview_restore(count, own, flags.unknown_bytes);
    }
    refuse_foreign_bytes(own, unexplained.len(), flags.unknown_bytes)?;
    review.ok_or("read the meter before applying")?.write(
        &mut device,
        &current,
        &wanted,
        flags.keep,
        flags.force,
        flags.save,
    )
}

fn reset_volume(serial: Option<&str>, yes: bool) -> CommandResult {
    let found = HighFlow::selected(serial)?;
    let node = found
        .node
        .clone()
        .ok_or("the selected high flow NEXT has no hidraw device file")?;
    let shown = |volume: &Volume| {
        print(&format!(
            "Volume counter: {}.\nA reset sets all three to 0. It cannot be undone.\n",
            counters(volume)
        ))
    };
    if !yes {
        let mut device = open_found(&found, Access::ReadOnly)?;
        shown(&Volume::from(
            &device.verified_status(&found, STATUS_TIMEOUT)?,
        ))?;
        return Err("nothing sent. Add --yes to reset the volume counter".into());
    }
    let mut counter = shared::Counter::needed(&found)?;
    let before = counter.read()?;
    shown(&before)?;
    print(UNTESTED)?;
    before_write_notice(&node, DriverPwm::Apart)?;
    let after = counter.reset(before)?;
    print(&format!("Reset. Volume counter: {}.\n", counters(&after)))
}
