use coldplate_proto::highflow::{LedController, Setting, Settings, strip_leds};
use coldplate_proto::octo::{
    COLOUR_COUNT, CURVE_LIMIT, Effect, FLAG_BRIGHTNESS_BY_SOURCE, FLAG_SPEED_BY_SOURCE,
    LED_SOURCE_NONE, LedRecord, PARAMETER_COUNT,
};

use crate::i18n::trf;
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
