use super::rgbpx::base;
use super::{LedController, Lighting, SETTINGS_REPORT_LEN, Settings, SingleColour};
use crate::octo::{LED_RECORD_LEN, LedRecord, STRIP_LEDS};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Template {
    Single,
    Switch,
    RotatingRainbow,
    Blinking,
    Scanner,
    ColourSequence,
}

const SINGLE: &str = "00000f010000ffff0a0f0000006400ff0000006400ff00000000000000000000000000000000000000000000000003a310ff0000000000000000000000000000000000000000";
const SWITCH: &str = "00001e12000000000a0f0014004600ff0014004600ff000200000023002d0064006400640046000000000000000001ffffff00ffffff0000ffff0300ffff0400ffff0500ffff";
const RAINBOW: &str = "00000f030000ffff0f19000003e801ff000003e801ff0032006400000000000000000000000000000000000000000000ffff0000ffff0000ffff0000ffff0000ffff0000ffff";
const BLINKING: &str = "002d0f040006ffff0f19000003e80164000003e801ff0028000500000000000000000000000000000000000000000000000f0000ffff01fdffff03ffffff00faffff01ce10ff";
const SCANNER: &str = "000f0f080000ffff0f19000003e80164000003e801ff0019002800140000000000000000000000000000000000000000000f03e7ffff00feffff0000ffff0000ffff0000ffff";
const SEQUENCE: &str = "001e0f0b0008ffff0f19000003e80164000003e801ff00150064000100060064000000000000000000000000000002ff02ff01fbffff0525ffff00c5ffff03f5ffff05f3ffff";

impl Template {
    pub const ALL: [Self; 6] = [
        Self::Single,
        Self::Switch,
        Self::RotatingRainbow,
        Self::Blinking,
        Self::Scanner,
        Self::ColourSequence,
    ];

    pub fn code(self) -> u8 {
        match self {
            Self::Single => 1,
            Self::Switch => 0x12,
            Self::RotatingRainbow => 3,
            Self::Blinking => 4,
            Self::Scanner => 8,
            Self::ColourSequence => 0x0B,
        }
    }

    pub fn from_code(code: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.code() == code)
    }

    pub fn recorded_on(self) -> u16 {
        match self {
            Self::Switch => 1033,
            _ => 1028,
        }
    }

    pub fn record(self) -> LedRecord {
        let hex = match self {
            Self::Single => SINGLE,
            Self::Switch => SWITCH,
            Self::RotatingRainbow => RAINBOW,
            Self::Blinking => BLINKING,
            Self::Scanner => SCANNER,
            Self::ColourSequence => SEQUENCE,
        };
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .filter_map(|at| u8::from_str_radix(&hex[at..at + 2], 16).ok())
            .collect();
        LedRecord::parse(&bytes).unwrap_or_else(SingleColour::empty_slot)
    }

    pub fn placed(self, first_led: u8, led_count: u8) -> Option<LedRecord> {
        if led_count == 0 || i32::from(first_led) + i32::from(led_count) > STRIP_LEDS {
            return None;
        }
        let record = LedRecord {
            first_led,
            led_count,
            ..self.record()
        };
        Lighting::of(&record)?;
        Some(record)
    }
}

impl Settings {
    pub fn with_effect(
        &self,
        led: LedController,
        template: Template,
        first_led: u8,
        led_count: u8,
    ) -> Option<Self> {
        let current = self.led(led);
        let record = template.placed(first_led, led_count)?;
        let empty = current == SingleColour::empty_slot();
        let replaced = Lighting::of(&current).is_some()
            && current.effect != template.code()
            && (current.first_led, current.led_count) == (first_led, led_count);
        (empty || replaced).then(|| self.with_led(led, &record))
    }

    pub fn without_effect(&self, led: LedController) -> Option<Self> {
        Lighting::of(&self.led(led))?;
        Some(self.with_led(led, &SingleColour::empty_slot()))
    }

    pub fn with_slot_from(&self, led: LedController, previous: &Self) -> Option<Self> {
        let start = base(led);
        let slot = start..start + LED_RECORD_LEN;
        let (now, then) = (self.as_report(), previous.as_report());
        let elsewhere = (0..SETTINGS_REPORT_LEN - 2)
            .filter(|at| !slot.contains(at))
            .all(|at| now[at] == then[at]);
        (elsewhere && now[slot.clone()] != then[slot]).then(|| previous.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checksum::seal_report;
    use crate::quadro::SETTINGS_REPORT_ID;

    fn recorded(text: &str) -> Vec<[u8; LED_RECORD_LEN]> {
        text.lines()
            .map(|line| {
                let bytes: Vec<u8> = (0..line.len())
                    .step_by(2)
                    .map(|at| u8::from_str_radix(&line[at..at + 2], 16).unwrap())
                    .collect();
                bytes.try_into().unwrap()
            })
            .collect()
    }

    fn report(records: &[[u8; LED_RECORD_LEN]]) -> Settings {
        let mut bytes = vec![0u8; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[1..3].copy_from_slice(&[0, 3]);
        bytes[3] = 28;
        bytes[0x37..0x39].copy_from_slice(&5000u16.to_be_bytes());
        bytes[0x3bd] = 1;
        for (index, record) in records.iter().enumerate() {
            let start = 0x18d + LED_RECORD_LEN * index;
            bytes[start..start + LED_RECORD_LEN].copy_from_slice(record);
        }
        seal_report(&mut bytes);
        Settings::from_report(&bytes).unwrap()
    }

    fn reports() -> [(u16, Vec<[u8; LED_RECORD_LEN]>); 3] {
        [
            (
                1028,
                recorded(include_str!("../../testdata/quadro-rgbpx-1028-factory.hex")),
            ),
            (
                1028,
                recorded(include_str!(
                    "../../testdata/quadro-rgbpx-1028-fan1-100.hex"
                )),
            ),
            (
                1033,
                recorded(include_str!("../../testdata/quadro-rgbpx-1033-live.hex")),
            ),
        ]
    }

    fn led(number: usize) -> LedController {
        LedController::from_number(number).unwrap()
    }

    #[test]
    fn each_template_is_a_recorded_record_byte_for_byte() {
        let [factory, fan, live] = reports();
        for (template, (firmware, records), slot) in [
            (Template::Single, &fan, 1),
            (Template::Switch, &live, 1),
            (Template::RotatingRainbow, &factory, 1),
            (Template::Blinking, &fan, 4),
            (Template::Scanner, &fan, 2),
            (Template::ColourSequence, &fan, 3),
        ] {
            assert_eq!(template.record().to_bytes(), records[slot - 1]);
            assert_eq!(template.recorded_on(), *firmware);
            assert_eq!(Template::from_code(template.code()), Some(template));
            let recognised = Lighting::of(&template.record()).unwrap();
            assert_eq!(
                recognised.animated(),
                template.recorded_on() == 1028 && template != Template::Single
            );
        }
        assert_eq!(fan.1[6], SingleColour::empty_slot().to_bytes());
        assert_eq!(live.1[2], SingleColour::empty_slot().to_bytes());
    }

    #[test]
    fn filling_any_recorded_empty_slot_changes_only_that_slot_and_the_checksum() {
        let [_, fan, live] = reports();
        for (_, records) in [fan, live] {
            let before = report(&records);
            let empty: Vec<_> = LedController::all()
                .filter(|&l| before.led(l) == SingleColour::empty_slot())
                .collect();
            assert!(!empty.is_empty());
            for &slot in &empty {
                for template in Template::ALL {
                    for (first, count) in [
                        (template.record().first_led, template.record().led_count),
                        (0, 1),
                        (75, 15),
                    ] {
                        let after = before.with_effect(slot, template, first, count).unwrap();
                        let start = base(slot);
                        let mut expected = before.as_report().to_vec();
                        let mut record = template.record();
                        record.first_led = first;
                        record.led_count = count;
                        expected[start..start + LED_RECORD_LEN].copy_from_slice(&record.to_bytes());
                        seal_report(&mut expected);
                        assert_eq!(after.as_report(), expected, "{template:?} {first} {count}");
                        assert!(Lighting::of(&after.led(slot)).is_some());
                        assert_eq!(Template::from_code(after.led(slot).effect), Some(template));
                        assert_eq!(after.without_effect(slot), Some(before.clone()));
                        assert_eq!(before.with_slot_from(slot, &after), Some(after.clone()));
                        assert_eq!(after.with_slot_from(slot, &before), Some(before.clone()));
                    }
                    assert!(before.with_effect(slot, template, 76, 15).is_none());
                    assert!(before.with_effect(slot, template, 0, 0).is_none());
                }
            }
        }
    }

    #[test]
    fn changing_an_effect_keeps_its_range_and_removing_a_unique_one_writes_the_empty_slot() {
        let [factory, fan, live] = reports();
        for (_, records) in [factory, fan, live] {
            let before = report(&records);
            for slot in LedController::all() {
                let current = before.led(slot);
                if current == SingleColour::empty_slot() {
                    continue;
                }
                let Some(_) = Lighting::of(&current) else {
                    assert!(before.without_effect(slot).is_none());
                    for template in Template::ALL {
                        assert!(
                            before
                                .with_effect(slot, template, current.first_led, current.led_count)
                                .is_none()
                        );
                    }
                    continue;
                };
                let removed = before.without_effect(slot).unwrap();
                assert_eq!(removed.led(slot), SingleColour::empty_slot());
                assert_eq!(before.with_slot_from(slot, &removed), Some(removed.clone()));
                assert_eq!(removed.with_slot_from(slot, &before), Some(before.clone()));
                for template in Template::ALL {
                    let changed =
                        before.with_effect(slot, template, current.first_led, current.led_count);
                    if template.code() == current.effect {
                        assert!(changed.is_none());
                        continue;
                    }
                    let Some(changed) = changed else {
                        assert!(
                            template
                                .placed(current.first_led, current.led_count)
                                .is_none()
                        );
                        continue;
                    };
                    let record = changed.led(slot);
                    assert_eq!(
                        (record.strip, record.first_led, record.led_count),
                        (0, current.first_led, current.led_count)
                    );
                    assert_eq!(
                        LedRecord {
                            first_led: 0,
                            led_count: 0,
                            ..record
                        },
                        LedRecord {
                            first_led: 0,
                            led_count: 0,
                            ..template.record()
                        }
                    );
                    assert_eq!(changed.with_slot_from(slot, &before), Some(before.clone()));
                    let moved = current.first_led.wrapping_add(1);
                    assert!(
                        before
                            .with_effect(slot, template, moved, current.led_count)
                            .is_none()
                    );
                }
            }
        }
    }

    #[test]
    fn a_kept_report_restores_only_when_it_differs_in_that_one_slot() {
        let [_, fan, _] = reports();
        let before = report(&fan.1);
        let removed = before.without_effect(led(2)).unwrap();
        assert!(removed.with_slot_from(led(3), &before).is_none());
        assert!(before.with_slot_from(led(2), &before).is_none());
        let both = removed.without_effect(led(4)).unwrap();
        assert!(both.with_slot_from(led(2), &before).is_none());
        let mut bytes = before.as_report().to_vec();
        bytes[0x37] ^= 1;
        seal_report(&mut bytes);
        let fan_changed = Settings::from_report(&bytes).unwrap();
        assert!(removed.with_slot_from(led(2), &fan_changed).is_none());
        bytes = before.as_report().to_vec();
        bytes[3] = 29;
        seal_report(&mut bytes);
        let moved = Settings::from_report(&bytes).unwrap();
        assert!(removed.with_slot_from(led(2), &moved).is_none());
    }
}
