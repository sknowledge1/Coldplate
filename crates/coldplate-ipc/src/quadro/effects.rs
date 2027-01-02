use coldplate_proto::quadro::{LedController, Settings, SingleColour, Template};

use super::{AquabusReview, check_led, checked_review};
use crate::SettingChange;
use crate::i18n::{tr, trf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placed {
    pub template: Template,
    pub first_led: u8,
    pub led_count: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectSlot {
    pub led: LedController,
    pub effect: Option<Placed>,
}

fn field(led: LedController, key: &str, value: i32) -> SettingChange {
    SettingChange {
        name: format!("rgbpx.led{}.{key}", led.number()),
        value,
    }
}

fn led_of(changes: &[SettingChange], key: &str) -> Option<LedController> {
    let number = changes
        .first()?
        .name
        .strip_prefix("rgbpx.led")?
        .strip_suffix(key)?
        .strip_suffix('.')?;
    LedController::from_number(number.parse().ok()?)
}

impl EffectSlot {
    pub fn replaced(settings: &Settings, led: LedController, template: Template) -> Self {
        let record = settings.led(led);
        Self {
            led,
            effect: Some(Placed {
                template,
                first_led: record.first_led,
                led_count: record.led_count,
            }),
        }
    }

    pub fn changes(self) -> Vec<SettingChange> {
        let Some(placed) = self.effect else {
            return vec![field(self.led, "effect", 0)];
        };
        vec![
            field(self.led, "effect", placed.template.code().into()),
            field(self.led, "first-led", placed.first_led.into()),
            field(self.led, "led-count", placed.led_count.into()),
        ]
    }

    pub(super) fn parse(changes: &[SettingChange]) -> Option<Self> {
        let led = led_of(changes, "effect")?;
        let effect = match changes {
            [effect] if effect.value == 0 => None,
            [effect, first, count] => Some(Placed {
                template: Template::from_code(effect.value.try_into().ok()?)?,
                first_led: first.value.try_into().ok()?,
                led_count: count.value.try_into().ok()?,
            }),
            _ => return None,
        };
        let slot = Self { led, effect };
        (slot.changes() == changes).then_some(slot)
    }

    pub fn apply(self, before: &Settings) -> Result<Settings, String> {
        let current = before.led(self.led);
        let empty = current == SingleColour::empty_slot();
        if !empty {
            check_led(before, self.led)?;
        }
        let Some(placed) = self.effect else {
            return before
                .without_effect(self.led)
                .ok_or_else(|| tr("This RGBpx effect or source cannot be edited."));
        };
        if current.effect == placed.template.code() {
            return Err(trf(
                "LED controller {0} already holds this effect.",
                &[&self.led.number()],
            ));
        }
        if !empty && (current.first_led, current.led_count) != (placed.first_led, placed.led_count)
        {
            return Err(trf(
                "Keep the LEDs of controller {0} when you change its effect.",
                &[&self.led.number()],
            ));
        }
        let after = before
            .with_effect(
                self.led,
                placed.template,
                placed.first_led,
                placed.led_count,
            )
            .ok_or_else(|| {
                trf(
                    "Keep LED controller {0} within LEDs 1 to 90.",
                    &[&self.led.number()],
                )
            })?;
        check_led(&after, self.led)?;
        Ok(after)
    }

    pub fn between(before: &Settings, after: &Settings) -> Option<Self> {
        let led =
            LedController::all().find(|&led| before.led(led).effect != after.led(led).effect)?;
        let record = after.led(led);
        let effect = if record.present() {
            Some(Placed {
                template: Template::from_code(record.effect)?,
                first_led: record.first_led,
                led_count: record.led_count,
            })
        } else {
            None
        };
        let slot = Self { led, effect };
        (slot.apply(before).ok().as_ref() == Some(after)).then_some(slot)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotRestore {
    pub led: LedController,
}

impl SlotRestore {
    pub fn changes(self) -> Vec<SettingChange> {
        vec![field(self.led, "restore-previous", 1)]
    }

    fn parse(changes: &[SettingChange]) -> Option<Self> {
        let slot = Self {
            led: led_of(changes, "restore-previous")?,
        };
        (slot.changes() == changes).then_some(slot)
    }

    pub fn apply(self, before: &Settings, previous: Option<&Settings>) -> Result<Settings, String> {
        previous
            .and_then(|previous| before.with_slot_from(self.led, previous))
            .ok_or_else(|| {
                tr("Restore Previous is no longer available for this slot. Read the settings again.")
            })
    }

    pub fn between(before: &Settings, after: &Settings, kept: Option<&Settings>) -> Option<Self> {
        let kept = kept.filter(|kept| *kept == after)?;
        let led = LedController::all().find(|&led| before.led(led) != after.led(led))?;
        let slot = Self { led };
        (slot.apply(before, Some(kept)).ok().as_ref() == Some(after)).then_some(slot)
    }
}

/// Takes back a whole step, which may mix settings that otherwise go one by one.
pub fn restore_previous() -> Vec<SettingChange> {
    vec![SettingChange {
        name: "restore-previous".into(),
        value: 1,
    }]
}

pub fn checked_against(
    before: &Settings,
    changes: &[SettingChange],
    allow_low: bool,
    aquabus_review: Option<AquabusReview>,
    previous: Option<&Settings>,
) -> Result<Settings, String> {
    if changes == restore_previous() {
        if !allow_low || aquabus_review.is_some() {
            return Err(tr(
                "Confirm that Restore Previous brings back every setting.",
            ));
        }
        return previous
            .filter(|previous| *previous != before)
            .cloned()
            .ok_or_else(|| {
                tr("Restore Previous is no longer available. Read the settings again.")
            });
    }
    let Some(restore) = SlotRestore::parse(changes) else {
        return checked_review(before, changes, allow_low, aquabus_review);
    };
    if allow_low || aquabus_review.is_some() {
        return Err(tr(
            "Review the LED controller separately from other settings.",
        ));
    }
    restore.apply(before, previous)
}

#[cfg(test)]
mod tests {
    use super::*;
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::octo::LED_RECORD_LEN;
    use coldplate_proto::quadro::{
        Fan, Lighting, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, Setting,
    };

    fn recorded(text: &str) -> Settings {
        let mut bytes = vec![0u8; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[1..4].copy_from_slice(&[0, 3, 28]);
        bytes[0x3bd] = 1;
        for (index, line) in text.lines().enumerate() {
            let start = 0x18d + LED_RECORD_LEN * index;
            for at in 0..LED_RECORD_LEN {
                bytes[start + at] = u8::from_str_radix(&line[2 * at..2 * at + 2], 16).unwrap();
            }
        }
        seal_report(&mut bytes);
        let mut settings = Settings::from_report(&bytes).unwrap();
        for fan in Fan::all() {
            settings.set(Setting::MaximumPower(fan), 10000).unwrap();
            settings.set(Setting::PowerPreset(fan), 5000).unwrap();
        }
        settings
    }

    fn fan_report() -> Settings {
        recorded(include_str!(
            "../../../coldplate-proto/testdata/quadro-rgbpx-1028-fan1-100.hex"
        ))
    }

    fn live_report() -> Settings {
        recorded(include_str!(
            "../../../coldplate-proto/testdata/quadro-rgbpx-1033-live.hex"
        ))
    }

    fn led(number: usize) -> LedController {
        LedController::from_number(number).unwrap()
    }

    fn review(before: &Settings, changes: &[SettingChange]) -> Result<Settings, String> {
        checked_against(before, changes, false, None, None)
    }

    fn only_slot_changed(before: &Settings, after: &Settings, slot: LedController) {
        let start = 0x18d + LED_RECORD_LEN * slot.index();
        for at in
            (0..SETTINGS_REPORT_LEN - 2).filter(|at| !(start..start + LED_RECORD_LEN).contains(at))
        {
            assert_eq!(
                before.as_report()[at],
                after.as_report()[at],
                "byte {at:#x}"
            );
        }
    }

    #[test]
    fn adding_any_effect_to_an_empty_slot_writes_its_recorded_record_at_the_chosen_leds() {
        for before in [fan_report(), live_report()] {
            for slot in
                LedController::all().filter(|&l| before.led(l) == SingleColour::empty_slot())
            {
                for template in Template::ALL {
                    for (first, count) in [
                        (template.record().first_led, template.record().led_count),
                        (0, 1),
                        (75, 15),
                    ] {
                        let add = EffectSlot {
                            led: slot,
                            effect: Some(Placed {
                                template,
                                first_led: first,
                                led_count: count,
                            }),
                        };
                        let after = review(&before, &add.changes()).unwrap();
                        only_slot_changed(&before, &after, slot);
                        let record = after.led(slot);
                        assert_eq!(
                            (record.first_led, record.led_count, record.effect),
                            (first, count, template.code())
                        );
                        assert_eq!(EffectSlot::between(&before, &after), Some(add));
                        let undo = EffectSlot::between(&after, &before).unwrap();
                        assert_eq!(
                            undo,
                            EffectSlot {
                                led: slot,
                                effect: None
                            }
                        );
                        assert_eq!(review(&after, &undo.changes()).unwrap(), before);
                        let restore = SlotRestore::between(&after, &before, Some(&before)).unwrap();
                        assert_eq!(
                            checked_against(&after, &restore.changes(), false, None, Some(&before))
                                .unwrap(),
                            before
                        );
                    }
                    let past = EffectSlot {
                        led: slot,
                        effect: Some(Placed {
                            template,
                            first_led: 76,
                            led_count: 15,
                        }),
                    };
                    assert!(review(&before, &past.changes()).is_err());
                }
            }
        }
    }

    #[test]
    fn changing_or_removing_a_unique_effect_keeps_every_other_byte_and_undoes_exactly() {
        let before = fan_report();
        for (number, current) in [
            (1, Template::Single),
            (2, Template::Scanner),
            (3, Template::ColourSequence),
            (4, Template::Blinking),
        ] {
            let slot = led(number);
            assert_eq!(before.twin(slot), None);
            let removal = EffectSlot {
                led: slot,
                effect: None,
            };
            let removed = review(&before, &removal.changes()).unwrap();
            assert_eq!(removed.led(slot), SingleColour::empty_slot());
            only_slot_changed(&before, &removed, slot);
            assert_eq!(EffectSlot::between(&before, &removed), Some(removal));
            let restore = SlotRestore::between(&removed, &before, Some(&before)).unwrap();
            let back =
                checked_against(&removed, &restore.changes(), false, None, Some(&before)).unwrap();
            assert_eq!(back.as_report(), before.as_report());
            for template in Template::ALL.into_iter().filter(|&t| t != current) {
                let change = EffectSlot::replaced(&before, slot, template);
                let after = review(&before, &change.changes()).unwrap();
                only_slot_changed(&before, &after, slot);
                let record = after.led(slot);
                let old = before.led(slot);
                assert_eq!(
                    (record.first_led, record.led_count),
                    (old.first_led, old.led_count)
                );
                assert_eq!(EffectSlot::between(&before, &after), Some(change));
                let restore = SlotRestore::between(&after, &before, Some(&before)).unwrap();
                let back = checked_against(&after, &restore.changes(), false, None, Some(&before))
                    .unwrap();
                assert_eq!(back.as_report(), before.as_report());
            }
            assert!(
                review(
                    &before,
                    &EffectSlot::replaced(&before, slot, current).changes()
                )
                .is_err()
            );
        }
        let switch = live_report();
        let removed = review(
            &switch,
            &EffectSlot {
                led: led(1),
                effect: None,
            }
            .changes(),
        )
        .unwrap();
        assert_eq!(removed.led(led(1)), SingleColour::empty_slot());
        only_slot_changed(&switch, &removed, led(1));
    }

    #[test]
    fn dormant_and_occupied_slots_moved_ranges_and_stale_or_mixed_restores_are_refused() {
        let before = live_report();
        let dormant = led(7);
        assert!(Lighting::of(&before.led(dormant)).is_none());
        for template in Template::ALL {
            assert!(
                review(
                    &before,
                    &EffectSlot::replaced(&before, dormant, template).changes()
                )
                .is_err()
            );
        }
        assert!(
            review(
                &before,
                &EffectSlot {
                    led: dormant,
                    effect: None
                }
                .changes()
            )
            .is_err()
        );
        assert!(
            review(
                &before,
                &EffectSlot {
                    led: led(3),
                    effect: None
                }
                .changes()
            )
            .is_err()
        );
        let moved = EffectSlot {
            led: led(2),
            effect: Some(Placed {
                template: Template::Scanner,
                first_led: 0,
                led_count: 15,
            }),
        };
        assert!(review(&before, &moved.changes()).is_err());
        let add = EffectSlot {
            led: led(3),
            effect: Some(Placed {
                template: Template::Scanner,
                first_led: 0,
                led_count: 15,
            }),
        };
        let added = review(&before, &add.changes()).unwrap();
        assert!(review(&added, &add.changes()).is_err());
        assert!(checked_against(&before, &add.changes(), true, None, None).is_err());
        let mut mixed = add.changes();
        mixed.push(SettingChange {
            name: "fan1.power".into(),
            value: 4000,
        });
        assert!(review(&before, &mixed).is_err());
        let restore = SlotRestore { led: led(3) };
        assert!(checked_against(&added, &restore.changes(), false, None, None).is_err());
        assert!(checked_against(&added, &restore.changes(), true, None, Some(&before)).is_err());
        assert!(
            checked_against(
                &added,
                &SlotRestore { led: led(4) }.changes(),
                false,
                None,
                Some(&before)
            )
            .is_err()
        );
        let mut also_fan = before.clone();
        also_fan
            .set(Setting::PowerPreset(Fan::new(0).unwrap()), 3000)
            .unwrap();
        assert!(checked_against(&added, &restore.changes(), false, None, Some(&also_fan)).is_err());
        assert!(SlotRestore::between(&added, &before, None).is_none());
        assert!(SlotRestore::between(&added, &also_fan, Some(&also_fan)).is_none());
        let legacy = checked_review(&added, &restore.changes(), false, None);
        assert!(legacy.is_err());
        let factory = fan_report();
        let read_only = led(5);
        assert!(check_led(&factory, read_only).is_err());
        let removal = EffectSlot {
            led: read_only,
            effect: None,
        };
        assert!(review(&factory, &removal.changes()).is_err());
        let swap = EffectSlot::replaced(&factory, read_only, Template::Scanner);
        assert!(review(&factory, &swap.changes()).is_err());
    }

    #[test]
    fn a_whole_step_goes_back_only_to_the_kept_settings_and_when_confirmed() {
        let before = fan_report();
        let mut after = before.clone();
        after.set("fan1.power".parse().unwrap(), 4200).unwrap();
        let after = after.with_aquabus_address(29).unwrap_or(after);
        let step = restore_previous();
        let back = |confirmed, kept| checked_against(&after, &step, confirmed, None, kept);
        assert_eq!(back(true, Some(&before)).unwrap(), before);
        assert!(back(false, Some(&before)).is_err());
        assert!(back(true, None).is_err());
        assert!(back(true, Some(&after)).is_err());
    }
}
