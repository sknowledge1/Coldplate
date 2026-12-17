use coldplate_proto::octo::Hsv;
use coldplate_proto::quadro::{LedController, Lighting, Settings, SingleColour};

use super::check_led;
use crate::SettingChange;
use crate::i18n::{tr, trf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotChange {
    pub led: LedController,
    pub single: Option<SingleColour>,
}

impl SlotChange {
    pub fn duplicate(
        settings: &Settings,
        source: LedController,
        destination: LedController,
    ) -> Result<Self, String> {
        let single = SingleColour::from_record(&settings.led(source)).ok_or_else(|| {
            trf(
                "LED controller {0} does not hold a single colour that Coldplate can duplicate.",
                &[&source.number()],
            )
        })?;
        if settings.led(destination) != SingleColour::empty_slot() {
            return Err(trf(
                "LED controller {0} is not an empty slot. Choose a slot without stored settings.",
                &[&destination.number()],
            ));
        }
        Ok(Self {
            led: destination,
            single: Some(single),
        })
    }

    pub fn changes(self) -> Vec<SettingChange> {
        let field = |key: &str, value: i32| SettingChange {
            name: format!("rgbpx.led{}.{key}", self.led.number()),
            value,
        };
        let mut changes = vec![field("single-colour", i32::from(self.single.is_some()))];
        if let Some(single) = self.single {
            changes.extend([
                field("first-led", single.first_led.into()),
                field("led-count", single.led_count.into()),
                field("colour1.hue", single.colour.hue.into()),
                field("colour1.saturation", single.colour.saturation.into()),
                field("colour1.value", single.colour.value.into()),
            ]);
        }
        changes
    }

    pub(super) fn parse(changes: &[SettingChange]) -> Option<Self> {
        let name = &changes.first()?.name;
        let number = name
            .strip_prefix("rgbpx.led")?
            .strip_suffix(".single-colour")?;
        let led = LedController::from_number(number.parse().ok()?)?;
        let single = match changes {
            [_] => None,
            [_, first, count, hue, saturation, value] => Some(SingleColour {
                first_led: first.value.try_into().ok()?,
                led_count: count.value.try_into().ok()?,
                colour: Hsv {
                    hue: hue.value.try_into().ok()?,
                    saturation: saturation.value.try_into().ok()?,
                    value: value.value.try_into().ok()?,
                },
            }),
            _ => return None,
        };
        let slot = Self { led, single };
        (slot.changes() == changes).then_some(slot)
    }

    pub fn apply(self, before: &Settings) -> Result<Settings, String> {
        before.with_single_colour(self.led, self.single).ok_or_else(|| {
            tr("Check the LED range and colour. Only a recognised empty slot or single colour can be replaced.")
        })
    }

    pub fn between(before: &Settings, after: &Settings) -> Option<Self> {
        let led =
            LedController::all().find(|&led| before.led(led).effect != after.led(led).effect)?;
        let slot = Self {
            led,
            single: SingleColour::from_record(&after.led(led)),
        };
        (before.with_single_colour(led, slot.single).as_ref() == Some(after)).then_some(slot)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CopyOf {
    pub from: LedController,
    pub first_led: u8,
    pub led_count: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectCopy {
    pub led: LedController,
    pub of: Option<CopyOf>,
}

impl EffectCopy {
    pub fn duplicate(
        settings: &Settings,
        source: LedController,
        destination: LedController,
    ) -> Result<Self, String> {
        let record = settings.led(source);
        let copy = Self {
            led: destination,
            of: Some(CopyOf {
                from: source,
                first_led: record.first_led,
                led_count: record.led_count,
            }),
        };
        copy.apply(settings)?;
        Ok(copy)
    }

    pub fn changes(self) -> Vec<SettingChange> {
        let field = |key: &str, value: i32| SettingChange {
            name: format!("rgbpx.led{}.{key}", self.led.number()),
            value,
        };
        let Some(of) = self.of else {
            return vec![field("copy-of", 0)];
        };
        vec![
            field("copy-of", of.from.number() as i32),
            field("first-led", of.first_led.into()),
            field("led-count", of.led_count.into()),
        ]
    }

    pub(super) fn parse(changes: &[SettingChange]) -> Option<Self> {
        let number = changes
            .first()?
            .name
            .strip_prefix("rgbpx.led")?
            .strip_suffix(".copy-of")?;
        let led = LedController::from_number(number.parse().ok()?)?;
        let of = match changes {
            [copy] if copy.value == 0 => None,
            [copy, first, count] => Some(CopyOf {
                from: LedController::from_number(usize::try_from(copy.value).ok()?)?,
                first_led: first.value.try_into().ok()?,
                led_count: count.value.try_into().ok()?,
            }),
            _ => return None,
        };
        let copy = Self { led, of };
        (copy.changes() == changes).then_some(copy)
    }

    pub fn apply(self, before: &Settings) -> Result<Settings, String> {
        let Some(of) = self.of else {
            check_led(before, self.led)?;
            return before.without_copy(self.led).ok_or_else(|| {
                trf(
                    "Coldplate removes LED controller {0} only while another controller holds the same effect.",
                    &[&self.led.number()],
                )
            });
        };
        if Lighting::of(&before.led(of.from)).is_none_or(|l| l == Lighting::Single)
            || check_led(before, of.from).is_err()
        {
            return Err(trf(
                "LED controller {0} does not hold a switch or animation that Coldplate can duplicate.",
                &[&of.from.number()],
            ));
        }
        if before.led(self.led) != SingleColour::empty_slot() {
            return Err(trf(
                "LED controller {0} is not an empty slot. Choose a slot without stored settings.",
                &[&self.led.number()],
            ));
        }
        let after = before
            .with_copy(self.led, of.from, of.first_led, of.led_count)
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
        let of = if record.present() {
            Some(CopyOf {
                from: after.twin(led)?,
                first_led: record.first_led,
                led_count: record.led_count,
            })
        } else {
            None
        };
        let copy = Self { led, of };
        (copy.apply(before).ok().as_ref() == Some(after)).then_some(copy)
    }
}

pub fn changed_overlaps(before: &Settings, after: &Settings) -> Vec<String> {
    let changed = LedController::all().filter(|&led| before.led(led) != after.led(led));
    overlaps(after, changed)
}

pub fn overlaps(settings: &Settings, leds: impl IntoIterator<Item = LedController>) -> Vec<String> {
    let mut selected = [false; LedController::COUNT];
    for led in leds {
        selected[led.index()] = true;
    }
    let range = |index| {
        let record = settings.led(index);
        let first = u16::from(record.first_led) + 1;
        let last = u16::from(record.first_led) + u16::from(record.led_count);
        (record.strip == 0 && record.present() && first <= last && last <= 90)
            .then_some((first, last))
    };
    let mut notes = Vec::new();
    for led in LedController::all() {
        let Some((first, last)) = range(led) else {
            continue;
        };
        for other in LedController::all().skip(led.number()) {
            if !selected[led.index()] && !selected[other.index()] {
                continue;
            }
            let Some((start, end)) = range(other) else {
                continue;
            };
            let shared = first.max(start);
            let until = last.min(end);
            if shared <= until {
                notes.push(trf(
                    "LED controllers {0} and {1} share LEDs {2}–{3}.",
                    &[&led.number(), &other.number(), &shared, &until],
                ));
            }
        }
    }
    if !notes.is_empty() {
        notes.push(tr("Which effect takes priority is unknown."));
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::octo::LED_RECORD_LEN;
    use coldplate_proto::quadro::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, Template};

    fn shared_strip() -> Settings {
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[2] = 3;
        let mut neighbour = Template::Single.placed(15, 10).unwrap();
        neighbour.effect = 2;
        assert!(Lighting::of(&neighbour).is_none());
        let mut invalid = neighbour.clone();
        invalid.led_count = 90;
        let records = [
            Template::Switch.placed(0, 20).unwrap(),
            Template::Scanner.placed(10, 5).unwrap(),
            neighbour,
            invalid,
        ];
        let (slots, _) = bytes[0x18d..].as_chunks_mut::<LED_RECORD_LEN>();
        for (slot, record) in slots.iter_mut().zip(records) {
            slot.copy_from_slice(&record.to_bytes());
        }
        seal_report(&mut bytes);
        Settings::from_report(&bytes).unwrap()
    }

    #[test]
    fn a_colour_or_source_change_shows_shared_leds_even_with_a_read_only_neighbour() {
        let before = shared_strip();
        assert!(changed_overlaps(&before, &before).is_empty());
        for field in ["rgbpx.led1.colour1.hue", "rgbpx.led1.source"] {
            let mut after = before.clone();
            after.set(field.parse().unwrap(), 1).unwrap();
            let notes = changed_overlaps(&before, &after);
            assert_eq!(notes.len(), 3);
            assert!(notes[0].contains("11–15"));
            assert!(notes[1].contains("16–20"));
            assert_eq!(changed_overlaps(&after, &before), notes);
        }
    }

    #[test]
    fn changing_two_effects_lists_each_shared_range_once_in_the_proposed_layout() {
        let before = shared_strip();
        let mut after = before.clone();
        after.set("rgbpx.led2.speed".parse().unwrap(), 15).unwrap();
        let notes = changed_overlaps(&before, &after);
        assert_eq!(notes.len(), 2);
        assert!(notes[0].contains("11–15"));
        after
            .set("rgbpx.led1.led-count".parse().unwrap(), 12)
            .unwrap();
        let notes = changed_overlaps(&before, &after);
        assert_eq!(notes.len(), 2);
        assert!(notes[0].contains("11–12"));
    }
}
