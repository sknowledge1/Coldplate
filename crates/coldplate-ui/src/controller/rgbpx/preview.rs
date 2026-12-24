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
    let listed = preview.listed_colours().map_or(1, |(_, count)| count);
    let parts = preview.limit_count().map_or(1, |(_, count)| count + 1);
    (0..LEDS)
        .map(|led| {
            let i = led * 24 / LEDS;
            let hsv = match effect {
                Effect::RotatingRainbow => Hsv {
                    hue: rainbow_hue(preview, led),
                    ..palette[0]
                },
                Effect::SwipingRainbow => Hsv {
                    hue: (led * HUE_STEPS as usize / LEDS) as u16,
                    ..Hsv::RED
                },
                Effect::ColourChange | Effect::ColourSequence => {
                    palette[i / 8 % listed.clamp(1, 2)]
                }
                Effect::Sequence | Effect::Scanner | Effect::Laser | Effect::Wave => {
                    palette[usize::from((9..16).contains(&i))]
                }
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
                Effect::ColourGradient => palette[2 + i / 6],
                _ => palette[0],
            };
            let (red, green, blue) = hsv.to_rgb();
            Color::from_rgb_u8(red, green, blue)
        })
        .collect()
}

pub(in crate::controller) fn ringed(effect: Effect) -> i32 {
    i32::from(matches!(
        effect,
        Effect::RotatingRainbow | Effect::ColourShift
    ))
}

fn rainbow_hue(record: &LedRecord, led: usize) -> u16 {
    let range = i32::from(record.parameters[1]).clamp(0, 100);
    let along = led as i32 * range * HUE_STEPS / (100 * LEDS as i32);
    let hue = if record.flag(0x02) { along } else { -along };
    hue.rem_euclid(HUE_STEPS) as u16
}

pub(super) fn turn_ms(effect: Effect, record: &LedRecord) -> f32 {
    let speed = f32::from(record.parameters[0]).clamp(0.0, 100.0) / 100.0;
    if effect == Effect::RotatingRainbow && speed > 0.0 {
        FULL_SPEED_TURN_MS / (speed * speed)
    } else {
        0.0
    }
}
