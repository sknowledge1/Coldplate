use coldplate_proto::octo::Hsv;
use coldplate_proto::quadro::{LedController, Settings, SingleColour};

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

pub fn changed_overlaps(before: &Settings, after: &Settings) -> Vec<String> {
    let changed = LedController::all().filter(|&led| {
        let old = before.led(led);
        let new = after.led(led);
        old.effect != new.effect || old.first_led != new.first_led || old.led_count != new.led_count
    });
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
