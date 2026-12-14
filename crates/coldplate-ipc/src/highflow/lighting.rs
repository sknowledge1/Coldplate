use coldplate_proto::highflow::{LedController, Setting, Settings, strip_leds};
use coldplate_proto::octo::{
    COLOUR_COUNT, CURVE_LIMIT, Effect, FLAG_BRIGHTNESS_BY_SOURCE, FLAG_SPEED_BY_SOURCE,
    LED_SOURCE_NONE, LedRecord, PARAMETER_COUNT,
};

use crate::i18n::{tr, trf};
use crate::rgbpx::{Control, controls};

pub fn local(effect: Effect) -> bool {
    !effect.follows_sound() && !effect.follows_screen()
}

fn preserve_unrelated(old: &LedRecord, new: &mut LedRecord) {
    let mut flags = 0;
    let mut params = [false; PARAMETER_COUNT];
    let mut colours = [false; COLOUR_COUNT];
    for effect in [old.known_effect(), new.known_effect()]
        .into_iter()
        .flatten()
    {
        flags |= FLAG_SPEED_BY_SOURCE | FLAG_BRIGHTNESS_BY_SOURCE;
        for control in controls(effect) {
            match control {
                Control::Slider(index, ..) => params[index] = true,
                Control::Switch(bit, _) => flags |= bit,
                Control::Colour(index, _) => colours[index] = true,
                Control::Colours => {
                    if let Some(list) = effect.colour_list() {
                        params[list.count] = true;
                        colours[list.first..].fill(true);
                    }
                }
                Control::Limits => {
                    if let Some(limits) = effect.limits() {
                        params[limits.count] = true;
                        if effect != Effect::ColourGradient || old.effect != new.effect {
                            params[limits.minimum] = true;
                            params[limits.maximum] = true;
                        }
                        params[limits.first..limits.first + limits.most].fill(true);
                        colours[limits.first_colour..].fill(true);
                    }
                }
            }
        }
        if old.effect != new.effect {
            let defaults = effect.defaults(0, 0, 1);
            flags |= i32::from(defaults.flags);
            for (used, value) in params.iter_mut().zip(defaults.parameters) {
                *used |= value != 0;
            }
        }
    }
    let mask = flags as u16;
    new.flags = (new.flags & mask) | (old.flags & !mask);
    for (index, used) in params.into_iter().enumerate() {
        if !used {
            new.parameters[index] = old.parameters[index];
        }
    }
    for (index, used) in colours.into_iter().enumerate() {
        if !used {
            new.colours[index] = old.colours[index];
        }
    }
}

pub fn replacement(led: LedController, old: &LedRecord, effect: Option<Effect>) -> LedRecord {
    let mut record = if let Some(effect) = effect {
        let (first, count) = if old.present() {
            (old.first_led, old.led_count)
        } else {
            (0, strip_leds(led).min(15) as u8)
        };
        let mut fresh = effect.defaults(old.strip, first, count);
        if effect.limits().is_some() {
            fresh.source = 1;
        }
        fresh
    } else {
        LedRecord::removed(old.strip)
    };
    preserve_unrelated(old, &mut record);
    record
}

fn copy_effect(from: &LedRecord, effect: Effect, mut to: LedRecord) -> LedRecord {
    to.effect = from.effect;
    to.source = from.source;
    to.flags &= !((FLAG_SPEED_BY_SOURCE | FLAG_BRIGHTNESS_BY_SOURCE) as u16);
    if i32::from(from.source) != LED_SOURCE_NONE {
        to.rising = from.rising;
        to.falling = from.falling;
        if !matches!(
            effect,
            Effect::SingleColour | Effect::Flame | Effect::ColourSwitch
        ) && from.flag(FLAG_SPEED_BY_SOURCE)
        {
            to.flags |= FLAG_SPEED_BY_SOURCE as u16;
            to.speed = from.speed;
        }
        let brightness = if effect == Effect::ColourSwitch {
            FLAG_SPEED_BY_SOURCE
        } else {
            FLAG_BRIGHTNESS_BY_SOURCE
        };
        if from.flag(brightness) {
            to.flags |= brightness as u16;
            to.brightness = from.brightness;
        }
    }

    for control in controls(effect) {
        match control {
            Control::Slider(i, ..) => to.parameters[i] = from.parameters[i],
            Control::Switch(bit, _) => {
                let mask = bit as u16;
                to.flags = (to.flags & !mask) | (from.flags & mask);
            }
            Control::Colour(i, _) => to.colours[i] = from.colours[i],
            Control::Colours => {
                if let Some((list, count)) = from.listed_colours() {
                    to.parameters[list.count] = from.parameters[list.count];
                    let colours = list.first..list.first + count;
                    to.colours[colours.clone()].copy_from_slice(&from.colours[colours]);
                }
            }
            Control::Limits => {
                if let Some((limits, count)) = from.limit_count() {
                    for i in [limits.minimum, limits.maximum, limits.count] {
                        to.parameters[i] = from.parameters[i];
                    }
                    let values = limits.first..limits.first + count;
                    let parts = limits.first_colour..limits.first_colour + count + 1;
                    to.parameters[values.clone()].copy_from_slice(&from.parameters[values.clone()]);
                    to.colours[parts.clone()].copy_from_slice(&from.colours[parts.clone()]);
                    if effect == Effect::ColourGradient {
                        to.parameters[values.end..limits.first + limits.most]
                            .fill(from.parameters[values.end - 1]);
                        to.colours[parts.end..].fill(from.colours[parts.end - 1]);
                    }
                }
            }
        }
    }
    if effect == Effect::ColourSequence {
        to.parameters[2] = 1;
    }
    if effect == Effect::ColourGradient {
        to.flags |= effect.defaults(to.strip, to.first_led, to.led_count).flags;
    }
    to
}

pub fn free_controller(
    before: &Settings,
    draft: &Settings,
    strip: u8,
) -> Result<LedController, String> {
    LedController::all()
        .find(|&led| {
            let slot = before.led(led);
            slot.strip == strip
                && !slot.present()
                && slot == draft.led(led)
                && validate(led, &slot).is_ok()
        })
        .ok_or_else(|| {
            tr("No free controller is available on this strip. Save any removals first.")
        })
}

pub fn duplicate(
    before: &Settings,
    draft: &Settings,
    source: LedController,
) -> Result<(LedController, Settings), String> {
    let from = draft.led(source);
    validate(source, &from)?;
    let effect = from
        .known_effect()
        .ok_or_else(|| tr("Choose an effect to duplicate."))?;
    let target = free_controller(before, draft, from.strip)?;
    let mut slot = before.led(target);
    slot.first_led = from.first_led;
    slot.led_count = from.led_count;
    let after = apply_copy(before, draft, target, copy_effect(&from, effect, slot))?;
    Ok((target, after))
}

pub fn copy_into(
    before: &Settings,
    draft: &Settings,
    source: LedController,
    destination: LedController,
) -> Option<Settings> {
    let old = before.led(destination);
    if source == destination || !old.present() || draft.led(destination) != old {
        return None;
    }
    validate(destination, &old).ok()?;
    let from = draft.led(source);
    validate(source, &from).ok()?;
    let effect = from.known_effect()?;
    let copy = if old.known_effect() == Some(effect) {
        let copy = copy_effect(&from, effect, old.clone());
        let current = copy_effect(&old, effect, old.clone());
        if copy == current {
            return None;
        }
        copy
    } else {
        copy_effect(&from, effect, replacement(destination, &old, Some(effect)))
    };
    apply_copy(before, draft, destination, copy).ok()
}

fn apply_copy(
    before: &Settings,
    draft: &Settings,
    target: LedController,
    copy: LedRecord,
) -> Result<Settings, String> {
    let mut after = draft.clone();
    for (field, value) in copy.fields() {
        let setting = Setting::Led(target, field);
        if after.get(setting) != value {
            after.set(setting, value).map_err(|e| e.to_string())?;
        }
    }
    if super::apply(before, &super::changes(before, &after))? != after
        || super::apply(&after, &super::changes(&after, before))? != *before
    {
        return Err(tr(
            "Coldplate cannot undo this copy exactly. Leave the controller unchanged.",
        ));
    }
    Ok(after)
}

pub fn validate(led: LedController, record: &LedRecord) -> Result<(), String> {
    let unknown = || {
        trf(
            "LED controller {0} has an unsupported effect, source or setting. Coldplate will leave it unchanged.",
            &[&led.number()],
        )
    };
    if i32::from(record.first_led) + i32::from(record.led_count) > strip_leds(led) {
        return Err(trf(
            "LED controller {0} extends past LED {1}. Reduce the number of LEDs or move the first LED.",
            &[&led.number(), &strip_leds(led)],
        ));
    }
    if record
        .fields()
        .into_iter()
        .any(|(field, value)| !Setting::Led(led, field).accepts(value))
    {
        return Err(unknown());
    }
    if !record.present() {
        return Ok(());
    }
    let effect = record
        .known_effect()
        .filter(|e| local(*e))
        .ok_or_else(unknown)?;
    for control in controls(effect) {
        if let Control::Slider(index, _, low, high) = control
            && !(low..=high).contains(&i32::from(record.parameters[index]))
        {
            return Err(unknown());
        }
    }
    if let Some((list, count)) = record.listed_colours()
        && (count == 0 || i16::try_from(count).ok() != Some(record.parameters[list.count]))
    {
        return Err(unknown());
    }
    if let Some((limits, count)) = record.limit_count() {
        if i16::try_from(count).ok() != Some(record.parameters[limits.count]) {
            return Err(unknown());
        }
        let low = record.parameters[limits.minimum];
        let high = record.parameters[limits.maximum];
        let values = &record.parameters[limits.first..limits.first + count];
        if i32::from(low) < -CURVE_LIMIT
            || i32::from(high) > CURVE_LIMIT
            || values[0] <= low
            || values[count - 1] >= high
            || values.windows(2).any(|w| w[0] >= w[1])
        {
            return Err(trf(
                "LED controller {0} needs increasing limits between its lowest and highest values.",
                &[&led.number()],
            ));
        }
    }
    if record.source != LED_SOURCE_NONE as u16 {
        let speed = record.flag(FLAG_SPEED_BY_SOURCE) && effect != Effect::ColourSwitch;
        let brightness = record.flag(if effect == Effect::ColourSwitch {
            FLAG_SPEED_BY_SOURCE
        } else {
            FLAG_BRIGHTNESS_BY_SOURCE
        });
        if speed
            && (record.speed.from >= record.speed.to
                || record.speed.at_from > 100
                || record.speed.at_to > 100)
            || brightness && record.brightness.from >= record.brightness.to
        {
            return Err(trf(
                "Check the source range for LED controller {0}. The first value must be lower than the second.",
                &[&led.number()],
            ));
        }
    }
    Ok(())
}

pub(super) fn check(before: &Settings, after: &Settings) -> Result<(), String> {
    for led in LedController::all() {
        let a = before.led(led);
        let b = after.led(led);
        if a == b {
            continue;
        }
        validate(led, &a)?;
        validate(led, &b)?;
        let mut allowed = b.clone();
        preserve_unrelated(&a, &mut allowed);
        if allowed != b || (!a.present() && !b.present()) {
            return Err(trf(
                "Keep the unknown settings of LED controller {0} unchanged.",
                &[&led.number()],
            ));
        }
    }
    Ok(())
}
