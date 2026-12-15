use std::error::Error;
use std::fmt::Write as _;
use std::time::{Duration, Instant};

use coldplate_device::hidraw;
use coldplate_device::quadro::{Error as QuadroError, Quadro, SAVE_DELAY};
use coldplate_i18n::{tr, trf};
use coldplate_ipc::Request;
use coldplate_ipc::quadro::{self, AquabusReview};
use coldplate_proto::quadro::{
    Difference, FACTORY_FLOW_PULSES, Fan, NameSlot, Names, PumpRisk, Setting, Settings, Status,
    pump_risk,
};
use coldplate_proto::versions;

use super::service::{report, required, writer};
use super::{UNTESTED, known_flow_sensor, open_selected, overlap_notes, selected, shown, verify};
use crate::saving::save_checked;
use crate::{
    Access, CommandResult, DriverPwm, STATUS_TIMEOUT, aquabus_address_warning,
    aquaero_for_quadro_present, before_write_notice, firmware_note, print,
};

const FOLLOW_CHECK_TIME: Duration = Duration::from_secs(4);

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

pub(super) fn list_differences(differences: &[Difference]) -> String {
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

pub(super) fn refuse_pump_risks(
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

pub(super) fn warn_if_aquaero_present() -> CommandResult {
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

fn check_followed(device: &mut Quadro, baseline: &Status, fans: &[Fan]) -> CommandResult {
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
    print(&text)
}

fn unchanged(
    device: &mut Quadro,
    found: &hidraw::Found,
    status: &Status,
    written: &Settings,
) -> CommandResult {
    if selected(Some(&found.serial))? != *found
        || !device.still_connected(status)?
        || device.read_settings()? != *written
    {
        return Err(tr("The QUADRO, its profile or its settings changed.").into());
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub(crate) enum RestoreChange {
    Settings,
    Address,
    Lighting,
}

impl RestoreChange {
    fn context(self, error: Box<dyn Error>) -> Box<dyn Error> {
        let warning = match self {
            Self::Settings => return error,
            Self::Address => tr("Check cooling before retrying the address change."),
            Self::Lighting => tr("The lighting change is unconfirmed."),
        };
        format!("{error}\n{warning}").into()
    }

    fn failed(self, error: Box<dyn Error>, step: String) -> Box<dyn Error> {
        let detail = self.context(error);
        let advice = tr("Read the QUADRO again before making another change.");
        format!("{detail}\n{step} {advice}").into()
    }
}

fn confirm_restore<D>(
    device: &mut D,
    change: RestoreChange,
    delay: Option<Duration>,
    check: impl Fn(&mut D) -> CommandResult,
    save: impl FnOnce(&mut D) -> Result<(), QuadroError>,
) -> CommandResult {
    let Some(wait) = delay else {
        check(device).map_err(|error| {
            change.failed(error, tr("The final check failed. No save was sent."))
        })?;
        return print("Written and read back. Not saved: a power loss will undo this.\n");
    };
    let told = print(&format!(
        "Written and read back. Saving in {:.1} s.\n",
        wait.as_secs_f32()
    ));
    save_checked(
        wait,
        told,
        device,
        |device| check(device).map_err(|error| change.context(error)),
        |device| {
            save(device).map_err(|error| {
                let message = match &error {
                    QuadroError::Io(io) if hidraw::sent_nothing(io) => {
                        tr("The settings may still be active. No save was sent.")
                    }
                    _ => tr("The save request failed. It may have reached the QUADRO."),
                };
                change.failed(error.into(), message)
            })
        },
    )
}

pub(crate) fn finish_write(
    device: &mut Quadro,
    found: &hidraw::Found,
    status: &Status,
    written: &Settings,
    change: RestoreChange,
    save: bool,
) -> CommandResult {
    confirm_restore(
        device,
        change,
        save.then_some(SAVE_DELAY),
        |device| unchanged(device, found, status, written),
        |device| {
            #[expect(
                clippy::disallowed_methods,
                reason = "the delayed QUADRO save, between two checks of device, profile and the report just written; finish_write is listed, so each caller is marked"
            )]
            device.save()
        },
    )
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

#[derive(Clone, Copy)]
pub(super) struct MadeCurve {
    fan: Fan,
    to: i32,
    last: (Setting, i32),
    apply: bool,
}

pub(super) fn curve(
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
    set(serial, &changes, force, Some(made))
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

pub(super) fn address_warning(review: AquabusReview) -> String {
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

pub(crate) fn write_checked(
    device: &mut Quadro,
    found: &hidraw::Found,
    status: &Status,
    before: &Settings,
    after: &Settings,
    save: bool,
) -> CommandResult {
    unchanged(device, found, status, before)
        .map_err(|error| format!("{error}\n{}", tr("Nothing written. Read the device again.")))?;
    let change = if before.aquabus_address() != after.aquabus_address() {
        RestoreChange::Address
    } else if quadro::changes_animation(before, after) {
        RestoreChange::Lighting
    } else {
        RestoreChange::Settings
    };
    #[expect(
        clippy::disallowed_methods,
        reason = "the whole QUADRO settings report, after the device, profile and settings check; each caller of write_checked is marked"
    )]
    device.write_settings(after).map_err(|error| {
        change.failed(
            error.into(),
            tr("Coldplate could not confirm the settings write. No save was sent."),
        )
    })?;
    #[expect(
        clippy::disallowed_methods,
        reason = "check the written report before and after the delayed save, or once without saving for --no-save"
    )]
    finish_write(device, found, status, after, change, save).map_err(|error| {
        if error.is::<crate::OutputClosed>() && !matches!(change, RestoreChange::Settings) {
            tr("The QUADRO passed its final check, but standard output was closed.").into()
        } else {
            error
        }
    })
}

pub(super) fn set(
    serial: Option<&str>,
    changes: &[String],
    force: bool,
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
    let service = if curve.is_some_and(|made| !made.apply) {
        writer()?.filter(|w| w.protocol >= since)
    } else {
        Some(required(since)?)
    };
    let old_effects = service
        .as_ref()
        .is_some_and(|w| w.protocol < coldplate_ipc::QUADRO_EFFECTS_SINCE);
    let mut service = service.and_then(|w| w.since(since));
    let serial = &found.serial;
    let mut device = open_selected(&found, Access::ReadOnly)?;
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
    let before = if let Some(service) = &mut service {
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
    let service = service
        .as_mut()
        .ok_or("the Coldplate service is needed for this QUADRO change")?;
    print(UNTESTED)?;
    before_write_notice(device.path(), DriverPwm::Outputs)?;
    warn_if_aquaero_present()?;
    let watched = fans_to_watch(&before, &after);
    let baseline = if watched.is_empty() {
        None
    } else {
        device.read_status(STATUS_TIMEOUT).ok()
    };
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
    match baseline {
        Some(baseline) => check_followed(&mut device, &baseline, &watched),
        None => Ok(()),
    }
}

pub(super) fn name(serial: Option<&str>, names: &[String]) -> CommandResult {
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
    let mut service = required(coldplate_ipc::QUADRO_NAMES_SINCE)?
        .since(coldplate_ipc::QUADRO_NAMES_SINCE)
        .ok_or("the Coldplate service is needed for this QUADRO change")?;
    let serial = &found.serial;
    let mut device = open_selected(&found, Access::ReadOnly)?;
    verify(&mut device, &found)?;
    let request = Request::ReadQuadroNames {
        serial: serial.clone(),
        query: 1,
    };
    let before = Names::from_report(&report(&mut service, &request, None)?)?;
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
    let request = Request::ApplyQuadroNames {
        serial: serial.clone(),
        read: 1,
        query: 2,
        changes,
    };
    let stored = report(&mut service, &request, None)
        .map_err(|error| format!("{error}. Check the QUADRO names before trying again."))?;
    if stored != after.as_report() {
        return Err("the QUADRO read-back differs from the requested names".into());
    }
    crate::written_by_service()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_reports_the_failed_step_once_and_never_retries_the_save() {
        for change in [
            RestoreChange::Settings,
            RestoreChange::Lighting,
            RestoreChange::Address,
        ] {
            let checks = ["check", "save", "check"];
            for (save, fail_at, expected, message) in [
                (false, 0, &checks[..1], ""),
                (
                    false,
                    1,
                    &checks[..1],
                    "final check failed. No save was sent",
                ),
                (true, 0, &checks[..], ""),
                (true, 1, &checks[..1], "not saved"),
                (true, 2, &checks[..2], "save request failed"),
                (true, 3, &checks[..], "save was sent"),
            ] {
                let mut calls = Vec::new();
                let step = |calls: &mut Vec<&str>, step: &'static str| -> std::io::Result<()> {
                    calls.push(step);
                    if calls.len() == fail_at {
                        return Err(std::io::Error::other("lost reply"));
                    }
                    Ok(())
                };
                let result = confirm_restore(
                    &mut calls,
                    change,
                    save.then_some(Duration::ZERO),
                    |calls| step(calls, "check").map_err(Into::into),
                    |calls| step(calls, "save").map_err(Into::into),
                );
                assert_eq!(calls, expected);
                if fail_at == 0 {
                    result.unwrap();
                    continue;
                }
                let error = result.unwrap_err().to_string();
                assert!(
                    error.contains("lost reply") && error.contains(message),
                    "{error}"
                );
                assert_eq!(error.matches("Read the ").count(), 1, "{error}");
                assert_eq!(
                    error.contains("Check cooling"),
                    matches!(change, RestoreChange::Address)
                );
                assert_eq!(
                    error.contains("lighting"),
                    matches!(change, RestoreChange::Lighting)
                );
            }
        }
    }

    #[test]
    fn a_refused_turn_keeps_the_settings_write_separate_from_the_unsent_save() {
        let mut checks = 0;
        let error = confirm_restore(
            &mut checks,
            RestoreChange::Settings,
            Some(Duration::ZERO),
            |checks| {
                *checks += 1;
                Ok(())
            },
            |_| Err(std::io::Error::other(hidraw::Unsent("busy".into())).into()),
        )
        .unwrap_err()
        .to_string();
        assert_eq!(checks, 1);
        assert!(error.contains("busy") && error.contains("No save was sent."));
        assert!(!error.contains("may have reached"));
        assert_eq!(error.matches("Read the ").count(), 1);
    }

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
