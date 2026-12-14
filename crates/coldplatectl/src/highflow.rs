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
use coldplate_ipc::highflow::{UsbLimits, Volume, check_flow_calibration, lighting};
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
    #[command(about = "Change settings, for example: alarm.flow=on alarm.flow.limit=60")]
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
            help = "Confirm wiring for changes to standby triggers or alarm monitoring. Accept power, USB current and immediate alarm risks"
        )]
        force: bool,
        #[arg(
            long,
            help = "Write without first keeping a copy of the settings read from the device in Coldplate's folder"
        )]
        no_keep: bool,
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
        about = "Change stored names, for example: internal=\"Cold plate\". Names are always saved"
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
            help = "Do not make the device keep the change across a power loss"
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
        about = "Set the volume counter, its impulse count and its time to 0. This cannot be undone"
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
        Command::Set {
            changes,
            no_save,
            force,
            no_keep,
        } => set(serial, &changes, !no_save, force, Keep::unless(no_keep)),
        Command::CopyEffect { from, to, apply } => copy_effect(serial, from, to, apply),
        Command::Name { names, no_keep } => name(serial, &names, Keep::unless(no_keep)),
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

fn counters(status: &Status) -> String {
    format!(
        "{} l, {} impulses, {} since the last reset",
        status.volume_litres,
        status.impulses,
        duration(status.since_reset_seconds)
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
    let mut device = open(serial, Access::ReadOnly)?;
    let status = device.read_status(STATUS_TIMEOUT)?;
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
    writeln!(text, "Volume counter:        {}", counters(&status))?;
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

fn set(
    serial: Option<&str>,
    changes: &[String],
    save: bool,
    force: bool,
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
    write_changes(serial, save, force, keep, |_, before| {
        let mut after = before.clone();
        for &(setting, raw) in &wanted {
            after.set(setting, raw)?;
        }
        Ok((after, wanted))
    })
}

type Plan = (Settings, Vec<(Setting, i32)>);

fn write_changes(
    serial: Option<&str>,
    save: bool,
    force: bool,
    keep: Keep,
    plan: impl FnOnce(&HighFlow, &Settings) -> Result<Plan, Box<dyn Error>>,
) -> CommandResult {
    let found = HighFlow::selected(serial)?;
    let mut device = open_found(&found, Access::ReadOnly)?;
    let review = Review::read(&mut device, &found)?;
    let before = device.read_settings()?;
    let (after, wanted) = plan(&device, &before)?;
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
    if shared::routable(&before, &after, &wanted, save, keep) {
        std::thread::sleep(hidraw::CONTROL_SPACING);
        if let Some(meter) = shared::Meter::reviewed(&found)? {
            drop(device);
            return meter.write_set(review.status.firmware, &before, after);
        }
    }
    write_on_reopened(
        device,
        || open_found(&found, Access::ReadWrite),
        |device| review.verify(device, &before, None).map(drop),
        |device| review.write(device, &before, &after, keep, force, save),
    )
}

fn write_on_reopened<D>(
    planned: D,
    reopen: impl FnOnce() -> Result<D, Box<dyn Error>>,
    check: impl FnOnce(&mut D) -> CommandResult,
    write: impl FnOnce(&mut D) -> CommandResult,
) -> CommandResult {
    drop(planned);
    let mut device = reopen()?;
    check(&mut device)?;
    write(&mut device)
}

fn led_controller(text: &str) -> Result<LedController, &'static str> {
    text.parse()
        .ok()
        .and_then(LedController::from_number)
        .ok_or("choose an LED controller from 1 to 8")
}

fn copy_changes(before: &Settings, from: LedController, to: LedController) -> Option<Plan> {
    let after = lighting::copy_into(before, before, from, to)?;
    let wanted = before
        .differences(&after)
        .into_iter()
        .map(|d| (d.setting, d.to))
        .collect();
    Some((after, wanted))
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
) -> Result<Plan, Box<dyn Error>> {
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
        return write_changes(serial, true, false, Keep::Copy, |device, before| {
            copy_plan(device, before, from, to)
        });
    }
    let found = HighFlow::selected(serial)?;
    let mut device = open_found(&found, Access::ReadOnly)?;
    device.verified_status(&found, STATUS_TIMEOUT)?;
    let before = device.read_settings()?;
    let (after, _) = copy_plan(&device, &before, from, to)?;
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

fn name(serial: Option<&str>, names: &[String], keep: Keep) -> CommandResult {
    let mut wanted = Vec::new();
    for entry in names {
        let (key, text) = entry.split_once('=').ok_or_else(|| {
            // i18n: error printed by coldplatectl; {0} is what was typed, in quotes. SLOT=TEXT stays as it is
            trf("{0} is not of the form SLOT=TEXT", &[&format!("{entry:?}")])
        })?;
        wanted.push((key.parse::<NameSlot>()?, text));
    }
    let found = HighFlow::selected(serial)?;
    let reviewed = if keep == Keep::Copy
        && let Some(meter) = shared::Meter::reviewed(&found)?
    {
        let Some(after) = renamed(&meter.review.names, &wanted)? else {
            return Ok(());
        };
        if shared::can_restore_names(&meter.review.names, &after) {
            return meter.write(shared::Wanted::Names(after));
        }
        Some((meter.review, after))
    } else {
        None
    };
    if reviewed.is_some() {
        std::thread::sleep(hidraw::CONTROL_SPACING);
    }
    let mut device = open_found(&found, Access::ReadWrite)?;
    let review = Review::read(&mut device, &found)?;
    let (settings, before, after) = if let Some((prior, after)) = reviewed {
        if review.status.firmware != prior.firmware {
            // i18n: the high flow NEXT changed after the service read its names
            return Err(tr("The high flow NEXT firmware changed. Read the meter again.").into());
        }
        (prior.settings, prior.names, after)
    } else {
        let before = device.read_names()?;
        let Some(after) = renamed(&before, &wanted)? else {
            return Ok(());
        };
        (device.read_settings()?, before, after)
    };
    review.verify(&mut device, &settings, Some(&before))?;
    print(UNTESTED)?;
    direct_notice()?;
    before_write_notice(device.path(), DriverPwm::Apart)?;
    if keep == Keep::Copy {
        crate::keep_copy(
            "highflow",
            &crate::serial_key(&found.serial),
            before.as_report(),
            true,
        )?;
    }
    #[expect(
        clippy::disallowed_methods,
        reason = "high flow NEXT names from highflow name"
    )]
    device.write_names(&after)?;
    review.finish(&mut device, &settings, Some(&after), true)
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
    let mut device = open_found(
        &found,
        if yes {
            Access::ReadWrite
        } else {
            Access::ReadOnly
        },
    )?;
    let before = device.verified_status(&found, STATUS_TIMEOUT)?;
    print(&format!(
        "Volume counter: {}.\nA reset sets all three to 0. It cannot be undone.\n",
        counters(&before)
    ))?;
    if !yes {
        return Err("nothing sent. Add --yes to reset the volume counter".into());
    }
    print(UNTESTED)?;
    before_write_notice(device.path(), DriverPwm::Apart)?;
    let live = device.verified_status(&found, STATUS_TIMEOUT)?;
    if !Volume::from(&live).follows(Volume::from(&before)) || HighFlow::selected(serial)? != found {
        return Err("the high flow NEXT or its volume counter changed. Nothing was written".into());
    }
    #[expect(
        clippy::disallowed_methods,
        reason = "the high flow NEXT volume counter reset"
    )]
    let after = device.reset_and_check_volume(&found, &live)?;
    print(&format!("Reset. Volume counter: {}.\n", counters(&after)))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    struct Handle {
        writable: bool,
        checked: bool,
    }

    fn planned() -> Handle {
        Handle {
            writable: false,
            checked: false,
        }
    }

    fn reopened() -> Result<Handle, Box<dyn Error>> {
        Ok(Handle {
            writable: true,
            checked: false,
        })
    }

    #[test]
    fn a_direct_set_checks_the_device_again_once_it_is_reopened_for_writing() {
        let written = Cell::new(false);
        let refused = write_on_reopened(
            planned(),
            reopened,
            |device| {
                assert!(device.writable);
                Err("the device changed".into())
            },
            |_| {
                written.set(true);
                Ok(())
            },
        );
        assert!(refused.is_err());
        assert!(!written.get());
    }

    #[test]
    fn a_direct_set_writes_on_the_handle_it_reopened_and_checked() {
        let written = Cell::new(false);
        write_on_reopened(
            planned(),
            reopened,
            |device| {
                device.checked = true;
                Ok(())
            },
            |device| {
                assert!(device.writable && device.checked);
                written.set(true);
                Ok(())
            },
        )
        .unwrap();
        assert!(written.get());
    }
}
