use super::*;
use crate::octo::{Effect, HUE_STEPS, Hsv, LED_RECORD_LEN, LedRecord};

const BRIGHTNESS: usize = 0xed;
const FLAGS: usize = 0xef;
const OFF: u8 = 0x02;
const RECORD: usize = 0x294;
const EFFECT: usize = RECORD + LED_PLACE_LEN;

pub const LED_PLACE_LEN: usize = 3;
pub const LED_EFFECT_LEN: usize = LED_RECORD_LEN - LED_PLACE_LEN;

pub const LIGHT_EFFECTS: [Effect; 14] = [
    Effect::SingleColour,
    Effect::Breathing,
    Effect::RotatingRainbow,
    Effect::Blinking,
    Effect::ColourChange,
    Effect::Sequence,
    Effect::Scanner,
    Effect::Laser,
    Effect::Wave,
    Effect::ColourSequence,
    Effect::ColourShift,
    Effect::Flame,
    Effect::Rain,
    Effect::SwipingRainbow,
];

fn known(record: &LedRecord) -> bool {
    i32::from(record.colours[0].hue) < HUE_STEPS
        && LIGHT_EFFECTS.iter().any(|e| e.code() == record.effect)
}

pub(super) fn known_bits(known: &mut [u8]) {
    known[BRIGHTNESS] = 0xFF;
    known[FLAGS] |= OFF;
    known[EFFECT..EFFECT + LED_EFFECT_LEN].fill(0xFF);
}

impl Settings {
    pub fn leds_enabled(&self) -> bool {
        self.report[FLAGS] & OFF == 0
    }

    pub fn led_brightness(&self) -> u8 {
        self.report[BRIGHTNESS]
    }

    pub fn led_record(&self) -> LedRecord {
        LedRecord::parse(&self.report[RECORD..RECORD + LED_RECORD_LEN])
            .unwrap_or_else(|| LedRecord::removed(0))
    }

    pub fn led_colour(&self) -> Hsv {
        let colour = self.led_record().colours[0];
        let value = u16::from(colour.value) * u16::from(self.led_brightness()) / 255;
        Hsv {
            value: value as u8,
            ..colour
        }
    }

    pub fn can_edit_led_effect(&self) -> bool {
        known(&self.led_record())
    }

    pub fn with_lighting(
        &self,
        enabled: bool,
        brightness: u8,
        record: &LedRecord,
    ) -> Result<Self, String> {
        let mut next = self.clone();
        let report = &mut next.report;
        report[EFFECT..EFFECT + LED_EFFECT_LEN]
            .copy_from_slice(&record.to_bytes()[LED_PLACE_LEN..]);
        if *report != self.report && !(self.can_edit_led_effect() && known(record)) {
            return Err(tr(
                "The D5 NEXT effect or colour is unknown. Only the lighting switch and brightness can change.",
            ));
        }
        report[FLAGS] = (report[FLAGS] & !OFF) | if enabled { 0 } else { OFF };
        report[BRIGHTNESS] = brightness;
        seal_report(report);
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECORDED: [(u8, &str); 13] = [
        (
            19,
            "130000ffff0a0f0000006401640000006400ff0023000a0005005a00190000000000000000000000000000000000ff0100ffff00000000000000000000000000000000",
        ),
        (
            1,
            "010000ffff0a0f0000006400ff0000006400ff0000000000000000000000000000000000000000000000000000ffff0000000000000000000000000000000000000000",
        ),
        (
            2,
            "020000ffff0a0f000000640164000000640164003c005000050014000000000000000000000000000000000080ffff0000000000000000000000000000000000000000",
        ),
        (
            12,
            "0c0000ffff0a0f0000006401640000006400ff001e003200190000000000000000000000000000000000000100ffff0000000000000000000000000000000000000000",
        ),
        (
            5,
            "050004ffff0a0f0000006401640000006400ff0028000200000000000000000000000000000000000000000000ffff0100ffff0200ffff000000000000000000000000",
        ),
        (
            4,
            "040006ffff0a0f0000006401640000006400ff0028000100000000000000000000000000000000000000000000000f0000ffff00000000000000000000000000000000",
        ),
        (
            11,
            "0b0000ffff0a0f0000006400640000006400ff001e002800010002005000000000000000000000000000000000ffff0100ffff00000000000000000000000000000000",
        ),
        (
            7,
            "070000ffff0a0f0000006401640000006400ff0019001e0002000a000500000000000000000000000000000000000f0000ffff0400ffff000000000000000000000000",
        ),
        (
            8,
            "080000ffff0a0f0000006400640000006400ff0019002800140000000000000000000000000000000000000000000f0000ffff0200ffff000000000000000000000000",
        ),
        (
            9,
            "090000ffff0a0f0000006400640000006400ff0019002800140000000000000000000000000000000000000000000f0200ffff0400ffff000000000000000000000000",
        ),
        (
            10,
            "0a0000ffff0a0f0000006400640000006400ff0019002800140001000000000000000000000000000000000000000f0000ffff00000000000000000000000000000000",
        ),
        (
            14,
            "0e0000ffff0a0f0000006401640000006400ff00320000000000000000000000000000000000000000000000c8c81900c8ff960078ffff000000000000000000000000",
        ),
        (
            15,
            "0f0000ffff0a0f0000006401640000006400ff002800040019001e0000000000000000000000000000000000000001007800ff00000000000000000000000000000000",
        ),
    ];

    fn pump(edit: impl FnOnce(&mut [u8])) -> Settings {
        let mut bytes = std::array::from_fn::<_, SETTINGS_REPORT_LEN, _>(|i| i as u8);
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[239] = 0xad;
        bytes[663] = 3;
        bytes[706..709].copy_from_slice(&[0, 0, 0xff]);
        edit(&mut bytes);
        seal_report(&mut bytes);
        Settings::from_report(&bytes).unwrap()
    }

    #[test]
    fn a_new_effect_brings_the_recorded_defaults_and_keeps_its_leds() {
        let before = pump(|_| ());
        for (code, recorded) in RECORDED {
            let effect = Effect::from_code(code).unwrap();
            assert!(LIGHT_EFFECTS.contains(&effect));
            let after = before
                .with_lighting(false, 132, &effect.defaults(9, 8, 7))
                .unwrap();
            let mut expected = before.as_report().to_vec();
            expected[237] = 132;
            expected[239] = 0xaf;
            for (i, byte) in expected[663..730].iter_mut().enumerate() {
                *byte = u8::from_str_radix(&recorded[2 * i..2 * i + 2], 16).unwrap();
            }
            seal_report(&mut expected);
            assert_eq!(after.as_report(), expected, "{effect:?}");
            assert_eq!(
                after.with_lighting(true, before.led_brightness(), &before.led_record()),
                Ok(before.clone())
            );
            assert!(before.unexplained_differences(&after).is_empty());
        }
    }

    #[test]
    fn unknown_effects_and_colours_keep_their_record_but_not_the_switch() {
        let before = pump(|_| ());
        let colour = LedRecord {
            colours: [Hsv {
                hue: 1536,
                ..Hsv::RED
            }; 6],
            ..before.led_record()
        };
        assert!(before.with_lighting(true, 1, &colour).is_err());
        let snow = Effect::Snowfall.defaults(0, 0, 0);
        assert!(before.with_lighting(true, 1, &snow).is_err());
        for (offset, value) in [(663, 0xff), (706, 0xff)] {
            let unknown = pump(|bytes| bytes[offset] = value);
            let rainbow = Effect::RotatingRainbow.defaults(0, 0, 0);
            assert!(unknown.with_lighting(true, 1, &rainbow).is_err());
            let off = unknown
                .with_lighting(false, 0, &unknown.led_record())
                .unwrap();
            let expected = pump(|bytes| {
                bytes[offset] = value;
                bytes[237] = 0;
                bytes[239] |= 2;
            });
            assert_eq!(off, expected);
        }
    }
}
