use super::*;
use crate::octo::{Effect, HUE_STEPS, Hsv};

const BRIGHTNESS: usize = 0xed;
const FLAGS: usize = 0xef;
const OFF: u8 = 0x02;
const EFFECT: usize = 0x297;
const HUE: usize = 0x2c2;
const SATURATION: usize = 0x2c4;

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

fn known(effect: u8, hue: u16) -> bool {
    i32::from(hue) < HUE_STEPS && LIGHT_EFFECTS.iter().any(|e| e.code() == effect)
}

impl Settings {
    pub fn leds_enabled(&self) -> bool {
        self.report[FLAGS] & OFF == 0
    }

    pub fn led_effect(&self) -> u8 {
        self.report[EFFECT]
    }

    pub fn led_colour(&self) -> Hsv {
        Hsv {
            hue: u16_at(&self.report, HUE),
            saturation: self.report[SATURATION],
            value: self.report[BRIGHTNESS],
        }
    }

    pub fn can_edit_led_effect(&self) -> bool {
        known(self.led_effect(), self.led_colour().hue)
    }

    pub fn with_lighting(&self, enabled: bool, effect: u8, colour: Hsv) -> Result<Self, String> {
        let old = self.led_colour();
        if (self.led_effect(), old.hue, old.saturation) != (effect, colour.hue, colour.saturation)
            && !(self.can_edit_led_effect() && known(effect, colour.hue))
        {
            return Err(tr(
                "The D5 NEXT effect or colour is unknown. Only the lighting switch and brightness can change.",
            ));
        }
        let mut next = self.clone();
        let report = &mut next.report;
        report[FLAGS] = (report[FLAGS] & !OFF) | if enabled { 0 } else { OFF };
        report[BRIGHTNESS] = colour.value;
        report[EFFECT] = effect;
        report[HUE..HUE + 2].copy_from_slice(&colour.hue.to_be_bytes());
        report[SATURATION] = colour.saturation;
        seal_report(report);
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lighting_only_changes_the_master_controls_and_the_reported_effect_and_colour() {
        let mut bytes = std::array::from_fn::<_, SETTINGS_REPORT_LEN, _>(|i| i as u8);
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[239] = 0xad;
        bytes[663] = 1;
        bytes[706..709].copy_from_slice(&[0, 0, 0xff]);
        seal_report(&mut bytes);
        let before = Settings::from_report(&bytes).unwrap();
        let colour = Hsv {
            hue: 0x03ff,
            saturation: 187,
            value: 132,
        };
        for code in [1, 2, 3, 4, 5, 7, 8, 9, 10, 11, 12, 14, 15, 19] {
            let after = before.with_lighting(false, code, colour).unwrap();
            let mut expected = bytes;
            expected[237] = 132;
            expected[239] = 0xaf;
            expected[663] = code;
            expected[706..709].copy_from_slice(&[3, 255, 187]);
            seal_report(&mut expected);
            assert_eq!(after.as_report(), expected);
            assert_eq!(
                after.with_lighting(true, 1, before.led_colour()).unwrap(),
                before
            );
        }
        assert!(before.with_lighting(true, 13, colour).is_err());
        assert!(
            before
                .with_lighting(
                    true,
                    1,
                    Hsv {
                        hue: 1536,
                        ..colour
                    }
                )
                .is_err()
        );
        for (effect, hue) in [(0xff, 0), (1, 0xff)] {
            bytes[663] = effect;
            bytes[706] = hue;
            seal_report(&mut bytes);
            let unknown = Settings::from_report(&bytes).unwrap();
            assert!(unknown.with_lighting(true, 1, colour).is_err());
            let dim = Hsv {
                value: 0,
                ..unknown.led_colour()
            };
            let off = unknown.with_lighting(false, effect, dim).unwrap();
            bytes[237] = 0;
            bytes[239] |= 2;
            seal_report(&mut bytes);
            assert_eq!(off.as_report(), bytes);
        }
    }
}
