use coldplate_proto::octo::{Effect, HUE_STEPS, Hsv, LedRecord};
use slint::Color;

const LEDS: usize = 30;
const FULL_SPEED_TURN_MS: f32 = 360_000.0 / 583.3;

pub(in crate::controller) fn colours(effect: Effect, record: &LedRecord) -> Vec<Color> {
    let preview = if record.known_effect() == Some(effect) {
        record
    } else {
        &effect.defaults(record.strip, record.first_led, record.led_count)
    };
    let palette = &preview.colours;
    let listed = preview
        .listed_colours()
        .map_or(1, |(_, count)| count.max(1));
    let parts = preview.limit_count().map_or(1, |(_, count)| count + 1);
    (0..LEDS)
        .map(|led| {
            if effect == Effect::ColourGradient {
                return gradient(preview, led);
            }
            let i = led * 24 / LEDS;
            let band = (9..16).contains(&i);
            let hsv = match effect {
                Effect::RotatingRainbow => Hsv {
                    hue: rainbow_hue(preview, led),
                    ..palette[0]
                },
                Effect::ColourShift => Hsv {
                    hue: shift_hue(preview, led),
                    ..palette[0]
                },
                Effect::SwipingRainbow if (14..17).contains(&led) => palette[0],
                Effect::SwipingRainbow => Hsv {
                    hue: strip_hue(preview, led),
                    ..palette[1]
                },
                Effect::ColourChange | Effect::ColourSequence => {
                    palette[i * listed.max(3) / 24 % listed]
                }
                Effect::Blinking => match led * 2 * listed / LEDS {
                    part if part % 2 == 1 => palette[1 + part / 2],
                    _ => palette[0],
                },
                Effect::Sequence | Effect::Wave if band => palette[1 + (i - 9) * listed / 7],
                Effect::Scanner | Effect::Laser if (11..14).contains(&i) => palette[1],
                Effect::Scanner | Effect::Laser if band => palette[2],
                Effect::Flame => palette[led % 3],
                Effect::Rain | Effect::Snowfall | Effect::Stardust => {
                    palette[usize::from(led % 7 == 2)]
                }
                Effect::ColourSwitch => palette[i * parts / 24],
                Effect::BarGraph | Effect::SoundBars => {
                    palette[if i < 16 { 2 + i * parts / 16 } else { 0 }]
                }
                Effect::SoundFlash | Effect::SoundSlider | Effect::SoundShift => {
                    palette[1 + i / 12]
                }
                _ => palette[0],
            };
            let (red, green, blue) = hsv.to_rgb();
            Color::from_rgb_u8(red, green, blue)
        })
        .collect()
}

/// The first colour stays plain up to half the first limit; each further one is reached at its limit.
fn gradient(record: &LedRecord, led: usize) -> Color {
    let Some((limits, count)) = record.limit_count() else {
        return Color::default();
    };
    let limit = |index: usize| f32::from(record.parameters[limits.first + index]);
    let colour = |part: usize| {
        let (red, green, blue) = record.colours[limits.first_colour + part].to_rgb();
        Color::from_rgb_u8(red, green, blue)
    };
    let at = (led + 1) as f32 * 1000.0 / LEDS as f32;
    let mut start = limit(0) / 2.0;
    if at <= start {
        return colour(0);
    }
    for part in 0..count {
        let end = limit(part);
        if at < end {
            return colour(part + 1).mix(&colour(part), (at - start) / (end - start));
        }
        start = end;
    }
    colour(count)
}

pub(in crate::controller) fn ringed(effect: Effect) -> i32 {
    i32::from(matches!(
        effect,
        Effect::RotatingRainbow | Effect::ColourShift
    ))
}

fn hue_along(range: i16, led: usize) -> i32 {
    led as i32 * i32::from(range).clamp(0, 100) * HUE_STEPS / (100 * LEDS as i32)
}

fn strip_hue(record: &LedRecord, led: usize) -> u16 {
    let start = i32::from(record.colours[1].hue);
    (start - hue_along(record.parameters[4], led)).rem_euclid(HUE_STEPS) as u16
}

fn rainbow_hue(record: &LedRecord, led: usize) -> u16 {
    let along = hue_along(record.parameters[1], led);
    let hue = if record.flag(0x02) { along } else { -along };
    hue.rem_euclid(HUE_STEPS) as u16
}

/// The hue steps from one LED to the next, and the steps the whole strip swings through.
fn shift(record: &LedRecord) -> (i32, i32) {
    let share = |index: usize| i32::from(record.parameters[index]).clamp(0, 100);
    let band = 2 * share(2) * HUE_STEPS / 100;
    let step = band * share(1) / 100 / LEDS as i32;
    (step, band - step * LEDS as i32)
}

fn shift_hue(record: &LedRecord, led: usize) -> u16 {
    let along = (LEDS as i32 / 2 - led as i32) * shift(record).0;
    let along = if record.flag(0x02) { -along } else { along };
    (i32::from(record.colours[0].hue) + along).rem_euclid(HUE_STEPS) as u16
}

pub(super) fn swing(effect: Effect, record: &LedRecord) -> f32 {
    if effect == Effect::ColourShift {
        shift(record).1 as f32 * 360.0 / HUE_STEPS as f32
    } else {
        0.0
    }
}

pub(super) fn turn_ms(effect: Effect, record: &LedRecord) -> f32 {
    let speed = f32::from(record.parameters[0]).clamp(0.0, 100.0) / 100.0;
    let moves = effect == Effect::RotatingRainbow || swing(effect, record) > 0.0;
    if moves && speed > 0.0 {
        FULL_SPEED_TURN_MS / (speed * speed)
    } else {
        0.0
    }
}
