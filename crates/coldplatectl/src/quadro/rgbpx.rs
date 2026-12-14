use std::error::Error;
use std::fmt::Write as _;
use std::time::Instant;

use coldplate_ipc::quadro::{self, EffectCopy, SlotChange, Target};
use coldplate_ipc::{Event, Request, SettingChange};
use coldplate_proto::quadro::{LedController, Lighting, Setting, Settings};
use coldplate_proto::versions;

use super::service::{report, selected_target, writer};
use super::write::warn_if_aquaero_present;
use super::{ColourEdit, EffectSource, UNTESTED, effect_name, overlap_notes, selected, shown};
use crate::{CommandResult, DriverPwm, before_write_notice, firmware_note, print};

fn reviewed(
    serial: Option<&str>,
    since: u32,
) -> Result<(crate::through::Socket, Target, Settings), Box<dyn Error>> {
    let mut service = writer(true)?.and_then(|w| w.since(since)).ok_or(
        "start or update the Coldplate service and enable QUADRO monitoring to change RGBpx slots",
    )?;
    let until = Instant::now() + crate::SERVICE_TIMEOUT;
    let target = loop {
        match service.next(until)? {
            Event::Devices { devices } => break selected_target(devices, serial)?,
            Event::Failed { message } => return Err(crate::refusal(&message)),
            _ => {}
        }
    };
    let read = Request::ReadQuadroSettings {
        serial: target.serial.clone(),
        query: 1,
    };
    let before = Settings::from_report(&report(&mut service, &read, Some(&target))?)?;
    Ok((service, target, before))
}

fn write_slot(
    mut service: crate::through::Socket,
    target: &Target,
    changes: Vec<SettingChange>,
    after: &Settings,
) -> CommandResult {
    if let Ok(found) = selected(Some(&target.serial))
        && let Some(node) = found.node
    {
        before_write_notice(&node, DriverPwm::Outputs)?;
    }
    warn_if_aquaero_present()?;
    let request = Request::ApplyQuadroSettings {
        serial: target.serial.clone(),
        read: 1,
        query: 2,
        changes,
        allow_low: false,
        aquabus_review: None,
    };
    let stored = report(&mut service, &request, Some(target))
        .map_err(|error| format!("{error}\nCheck the QUADRO settings before trying again."))?;
    if stored != after.as_report() {
        return Err("the QUADRO read-back differs. Check the settings before trying again".into());
    }
    crate::written_by_service()
}

pub(super) fn single_colour(
    serial: Option<&str>,
    led: LedController,
    edit: ColourEdit,
    apply: bool,
) -> CommandResult {
    let (service, target, before) = reviewed(serial, coldplate_ipc::QUADRO_SINGLE_COLOUR_SINCE)?;
    let change = match edit {
        ColourEdit::Set(single) => SlotChange { led, single },
        ColourEdit::Duplicate(source) => SlotChange::duplicate(&before, source, led)?,
    };
    let after = change.apply(&before)?;
    let (active, transition) = if change.single.is_some() {
        (&after, "unused -> single-colour")
    } else {
        (&before, "single-colour -> unused")
    };
    let record = active.led(change.led);
    let (r, g, b) = record.colours[0].to_rgb();
    let brightness = active.get(Setting::LedBrightness);
    let mut text = format!(
        "{UNTESTED}QUADRO {}  firmware {}{}  profile {}\n\
         rgbpx.led{}.effect: {transition}\n\
         LEDs {} to {} (numbered from 1), colour #{r:02X}{g:02X}{b:02X}\n\
         Strip {}, brightness {brightness}/255 ({:.1} %)\n",
        target.serial,
        target.firmware,
        firmware_note(&versions::QUADRO, target.firmware),
        target
            .profile
            .map_or_else(|| "—".to_owned(), |p| p.to_string()),
        change.led.number(),
        record.first_led + 1,
        record.first_led + record.led_count,
        shown(
            Setting::LedStripsEnabled,
            active.get(Setting::LedStripsEnabled)
        ),
        f64::from(brightness) * 100.0 / 255.0
    );
    if let ColourEdit::Duplicate(source) = edit {
        let colour = record.colours[0];
        writeln!(
            text,
            "Copy rgbpx.led{} to rgbpx.led{} with the same range and HSV ({}, {}, {}).",
            source.number(),
            led.number(),
            colour.hue,
            colour.saturation,
            colour.value
        )?;
    }
    text.push_str(&overlap_notes(quadro::overlaps(active, [change.led])));
    if matches!(edit, ColourEdit::Set(_)) {
        text.push_str("Off clears the slot. ");
    }
    text.push_str("Use Restore Previous on the RGBpx page to undo the last change.\n");
    if !apply {
        text.push_str("Preview only. Add --apply to write and save this change.\n");
        return print(&text);
    }
    print(&text)?;
    write_slot(service, &target, change.changes(), &after)
}

pub(super) fn effect_copy(
    serial: Option<&str>,
    led: LedController,
    copy: Option<EffectSource>,
    apply: bool,
) -> CommandResult {
    let (service, target, before) = reviewed(serial, coldplate_ipc::QUADRO_EFFECT_COPY_SINCE)?;
    let change = match copy {
        Some(EffectSource {
            source,
            first,
            count,
        }) => {
            let mut change = EffectCopy::duplicate(&before, source, led)?;
            if let Some(of) = &mut change.of {
                if let Some(first) = first {
                    of.first_led = first - 1;
                }
                if let Some(count) = count {
                    of.led_count = count;
                }
            }
            change
        }
        None if Lighting::of(&before.led(led)) == Some(Lighting::Single) => {
            return Err(format!(
                "use single-colour {} off to preview removing a single colour",
                led.number()
            )
            .into());
        }
        None => EffectCopy { led, of: None },
    };
    let after = change.apply(&before)?;
    let active = if change.of.is_some() { &after } else { &before };
    let record = active.led(led);
    let name = effect_name(&record);
    let transition = if change.of.is_some() {
        format!("unused -> {name}")
    } else {
        format!("{name} -> unused")
    };
    let brightness = active.get(Setting::LedBrightness);
    let mut text = format!(
        "{UNTESTED}QUADRO {}  firmware {}{}  profile {}\n\
         rgbpx.led{}.effect: {transition}\n\
         LEDs {} to {} (numbered from 1)\n\
         Strip {}, brightness {brightness}/255 ({:.1} %)\n",
        target.serial,
        target.firmware,
        firmware_note(&versions::QUADRO, target.firmware),
        target
            .profile
            .map_or_else(|| "—".to_owned(), |p| p.to_string()),
        led.number(),
        record.first_led + 1,
        record.first_led + record.led_count,
        shown(
            Setting::LedStripsEnabled,
            active.get(Setting::LedStripsEnabled)
        ),
        f64::from(brightness) * 100.0 / 255.0
    );
    if let Some(of) = change.of {
        writeln!(
            text,
            "Copy rgbpx.led{} to rgbpx.led{}. Only the LED range may differ.",
            of.from.number(),
            led.number()
        )?;
    } else if let Some(twin) = before.twin(led) {
        writeln!(text, "rgbpx.led{} keeps the same effect.", twin.number())?;
    }
    text.push_str(&overlap_notes(quadro::overlaps(active, [led])));
    if change.of.is_some() {
        write!(
            text,
            "Preview removal with coldplatectl quadro --serial {} remove-effect {}. ",
            target.serial,
            led.number()
        )?;
    } else if let Some(twin) = before.twin(led) {
        write!(
            text,
            "Preview restoring this effect with coldplatectl quadro --serial {} duplicate-effect {} {} --first {} --count {}. ",
            target.serial,
            twin.number(),
            led.number(),
            record.first_led + 1,
            record.led_count
        )?;
    }
    text.push_str("Use Restore Previous on the RGBpx page to undo the last change.\n");
    if !apply {
        text.push_str("Preview only. Add --apply to write and save this change.\n");
        return print(&text);
    }
    print(&text)?;
    write_slot(service, &target, change.changes(), &after)
}
