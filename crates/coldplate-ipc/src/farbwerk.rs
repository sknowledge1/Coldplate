pub mod backup;

use std::collections::HashSet;

use coldplate_proto::farbwerk360::{
    CONTROLLER_LEDS, Controller, LedField, PALETTE_COLOURS, Setting, Settings,
};
use coldplate_proto::octo::Effect;
use serde::{Deserialize, Serialize};

use crate::i18n::{tr, trf};
use crate::rgbpx::{Control, controls};
use crate::{SettingChange, hex};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub firmware: u16,
    pub settings: String,
    pub previous: Option<String>,
}

impl Snapshot {
    pub fn new(firmware: u16, settings: &Settings, previous: Option<&Settings>) -> Self {
        Self {
            firmware,
            settings: hex::encode(settings.as_report()),
            previous: previous.map(|s| hex::encode(s.as_report())),
        }
    }

    pub fn current(&self) -> Option<Settings> {
        Settings::from_report(&hex::decode(&self.settings)?).ok()
    }

    pub fn restore(&self, current: &Settings) -> Option<Settings> {
        if self.current().as_ref() != Some(current) {
            return None;
        }
        let previous = Settings::from_report(&hex::decode(self.previous.as_ref()?)?).ok()?;
        (apply(current, &changes(current, &previous)).as_ref() == Ok(&previous)).then_some(previous)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edit {
    pub read: u32,
    pub changes: Vec<SettingChange>,
}

pub fn changes(before: &Settings, after: &Settings) -> Vec<SettingChange> {
    before
        .differences(after)
        .into_iter()
        .filter_map(|difference| {
            Some(SettingChange {
                name: difference.setting.to_string(),
                value: difference.to?,
            })
        })
        .collect()
}

pub fn switches(effect: Effect) -> i32 {
    controls(effect)
        .into_iter()
        .fold(0, |mask, control| match control {
            Control::Switch(bit, _) => mask | bit,
            _ => mask,
        })
}

pub fn number_of_colours(
    settings: &Settings,
    controller: Controller,
    effect: Effect,
) -> Option<usize> {
    let list = effect.colour_list()?;
    let count = settings.get(Setting::Led(
        controller,
        LedField::Parameter(list.count as u8),
    ))?;
    (1..=PALETTE_COLOURS - list.first)
        .contains(&(count as usize))
        .then_some(count as usize)
}

fn invalid() -> String {
    tr("Coldplate cannot make or undo this change to the farbwerk 360. Read the settings again.")
}

pub fn shows_colour(settings: &Settings, led: Controller, index: u8) -> bool {
    let Some(effect) = settings.effect(led) else {
        return false;
    };
    if effect == Effect::RotatingRainbow {
        return false;
    }
    let index = usize::from(index);
    if let Some(list) = effect.colour_list() {
        return number_of_colours(settings, led, effect).is_some_and(|n| index < list.first + n);
    }
    controls(effect)
        .iter()
        .any(|c| matches!(c,Control::Colour(i,_) if *i==index))
}

fn visible_parameters(effect: Effect) -> impl Iterator<Item = u8> {
    let count = effect.colour_list().map(|list| list.count as u8);
    controls(effect)
        .into_iter()
        .filter_map(|control| match control {
            Control::Slider(index, ..) => Some(index as u8),
            _ => None,
        })
        .chain(count)
}

pub fn copy_effect(
    before: &Settings,
    source: Controller,
    destination: Controller,
) -> Result<Settings, String> {
    if source == destination {
        return Err(tr("Choose two different LED controllers."));
    }
    let placements = before.placements().ok_or_else(invalid)?;
    let checked_effect = |led| {
        let effect = before.effect(led).ok_or_else(invalid)?;
        if !placements.iter().any(|route| route.controller == led)
            || (effect.colour_list().is_some() && number_of_colours(before, led, effect).is_none())
            || visible_parameters(effect).any(|index| {
                let setting = Setting::Led(led, LedField::Parameter(index));
                !before
                    .get(setting)
                    .is_some_and(|value| setting.accepts(value))
            })
        {
            return Err(invalid());
        }
        Ok(effect)
    };
    let effect = checked_effect(source)?;
    checked_effect(destination)?;

    let mut after = before.clone();
    let mut copy = |field| {
        let target = Setting::Led(destination, field);
        let mut value = before
            .get(Setting::Led(source, field))
            .ok_or_else(invalid)?;
        if field == LedField::Flags {
            let mask = switches(effect);
            value = (before.get(target).ok_or_else(invalid)? & !mask) | (value & mask);
        }
        after.set(target, value).map_err(|_| invalid())
    };
    copy(LedField::Effect)?;
    copy(LedField::Flags)?;
    for index in visible_parameters(effect) {
        copy(LedField::Parameter(index))?;
    }
    for index in 0..PALETTE_COLOURS as u8 {
        if shows_colour(before, source, index) {
            copy(LedField::Colour(index))?;
            copy(LedField::Intensity(index))?;
        }
    }
    reversible(before, after)
}

pub fn can_move(settings: &Settings, led: Controller) -> bool {
    settings
        .placements()
        .is_some_and(|routes| routes.iter().any(|r| r.controller == led))
        && settings.effect(led).is_some_and(|effect| {
            effect.colour_list().is_none() || number_of_colours(settings, led, effect).is_some()
        })
}

pub fn move_controller(
    before: &Settings,
    led: Controller,
    strip: u8,
    first_led: u8,
) -> Result<Settings, String> {
    if !can_move(before, led) {
        return Err(invalid());
    }
    let mut after = before.clone();
    for (field, value) in [(LedField::Strip, strip), (LedField::FirstLed, first_led)] {
        after
            .set(Setting::Led(led, field), value.into())
            .map_err(|_| invalid())?;
    }
    reversible(before, after)
}

fn reversible(before: &Settings, after: Settings) -> Result<Settings, String> {
    if &after != before
        && (apply(before, &changes(before, &after))? != after
            || &apply(&after, &changes(&after, before))? != before)
    {
        return Err(invalid());
    }
    Ok(after)
}

pub fn overlaps(settings: &Settings, leds: impl IntoIterator<Item = Controller>) -> Vec<String> {
    let selected: HashSet<_> = leds.into_iter().collect();
    let mut routes = settings.placements().unwrap_or_default();
    routes.sort_by_key(|r| (r.strip, r.controller));
    let mut notes = Vec::new();
    for (index, a) in routes.iter().enumerate() {
        for b in &routes[index + 1..] {
            if a.strip != b.strip
                || !(selected.contains(&a.controller) || selected.contains(&b.controller))
            {
                continue;
            }
            let first = i32::from(a.first_led.max(b.first_led)) + 1;
            let last = i32::from(a.first_led.min(b.first_led)) + CONTROLLER_LEDS;
            if first > last {
                continue;
            }
            let span = if first == last {
                trf("LED {0}", &[&first])
            } else {
                trf("LEDs {0}–{1}", &[&first, &last])
            };
            notes.push(trf(
                "RGBpx {0} · Controllers {1} and {2} share {3}.",
                &[
                    &(a.strip + 1),
                    &a.controller.number(),
                    &b.controller.number(),
                    &span,
                ],
            ));
        }
    }
    if !notes.is_empty() {
        notes.push(tr("Which effect takes priority is unknown."));
    }
    notes
}

fn permits(settings: &Settings, led: Controller, effect: Effect, field: LedField) -> bool {
    match field {
        LedField::Effect | LedField::Strip | LedField::FirstLed | LedField::Flags => true,
        LedField::Parameter(index) => {
            visible_parameters(effect).any(|i| i == index)
                || matches!(
                    (effect, index),
                    (Effect::Wave, 4) | (Effect::ColourSequence, 2)
                )
        }
        LedField::Colour(index) | LedField::Intensity(index) => shows_colour(settings, led, index),
    }
}

pub fn apply(before: &Settings, edits: &[SettingChange]) -> Result<Settings, String> {
    let mut after = before.clone();
    let mut touched = HashSet::new();
    for edit in edits {
        let setting: Setting = edit.name.parse().map_err(|_| invalid())?;
        if !touched.insert(setting)
            || !before
                .get(setting)
                .is_some_and(|value| setting.accepts(value))
        {
            return Err(invalid());
        }
        after.set(setting, edit.value).map_err(|_| invalid())?;
    }
    if before == &after {
        return Err(invalid());
    }
    let offsets = touched
        .iter()
        .filter(|s| matches!(s, Setting::TemperatureOffset(_)))
        .count();
    if offsets == touched.len() {
        return Ok(after);
    }
    if offsets > 0 || before.placements().is_none() || after.placements().is_none() {
        return Err(invalid());
    }
    for setting in touched {
        let Setting::Led(controller, field) = setting else {
            continue;
        };
        let old = before.effect(controller).ok_or_else(invalid)?;
        let new = after.effect(controller).ok_or_else(invalid)?;
        for (settings, effect) in [(before, old), (&after, new)] {
            if effect.colour_list().is_some()
                && number_of_colours(settings, controller, effect).is_none()
            {
                return Err(invalid());
            }
        }
        if !permits(before, controller, old, field) && !permits(&after, controller, new, field) {
            return Err(invalid());
        }
        if field == LedField::Flags {
            let changed = before.get(setting).ok_or_else(invalid)?
                ^ after.get(setting).ok_or_else(invalid)?;
            if changed & !(switches(old) | switches(new)) != 0 {
                return Err(invalid());
            }
        }
    }
    Ok(after)
}

#[cfg(test)]
mod tests {
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::farbwerk360::SETTINGS_REPORT_LEN;

    use super::*;

    fn original() -> Vec<u8> {
        let mut report = vec![0; SETTINGS_REPORT_LEN];
        report[..3].copy_from_slice(&[3, 0, 1]);
        report[12] = 149;
        report[19..25].copy_from_slice(&[15, 1, 240, 0, 0, 129]);
        report[89..91].copy_from_slice(&[15, 0x7e]);
        report[1419..1425].copy_from_slice(&[1, 0, 30, 2, 2, 12]);
        report[1550] = 240;
        seal_report(&mut report);
        report
    }

    fn change(name: &str, value: i32) -> SettingChange {
        SettingChange {
            name: name.into(),
            value,
        }
    }

    #[test]
    fn moving_a_controller_reorders_only_the_placement_table_and_undoes_exactly() {
        let mut bytes = original();
        bytes[16] = 127;
        bytes[158] = 251;
        seal_report(&mut bytes);
        let before = Settings::from_report(&bytes).unwrap();
        let led = Controller::from_number(1).unwrap();
        for (strip, first) in [(2, 0), (2, 12), (3, 75)] {
            let after = move_controller(&before, led, strip, first).unwrap();
            let mut expected = bytes.clone();
            expected[1419..1425].copy_from_slice(&[2, 2, 12, 1, strip, first]);
            seal_report(&mut expected);
            assert_eq!(after.as_report(), expected);
            assert_eq!(move_controller(&after, led, 0, 30).as_ref(), Ok(&before));
            assert_eq!(
                Snapshot::new(1025, &after, Some(&before))
                    .restore(&after)
                    .as_ref(),
                Some(&before)
            );
        }
        assert_eq!(move_controller(&before, led, 0, 30).as_ref(), Ok(&before));
        assert!(move_controller(&before, led, 4, 0).is_err());
        assert!(move_controller(&before, led, 0, 76).is_err());
        assert!(move_controller(&before, Controller::from_number(2).unwrap(), 0, 0).is_err());
        for (offset, value) in [(19, 0), (20, 4), (1422, 1), (1424, 76), (1426, 1)] {
            let mut bad = bytes.clone();
            bad[offset] = value;
            seal_report(&mut bad);
            let settings = Settings::from_report(&bad).unwrap();
            assert!(
                move_controller(&settings, led, 1, 0).is_err(),
                "offset {offset}"
            );
        }
    }

    #[test]
    fn copying_each_effect_writes_only_its_visible_fields_and_undoes_exactly() {
        use coldplate_proto::farbwerk360::EFFECTS;
        let source = Controller::from_number(2).unwrap();
        let destination = Controller::from_number(1).unwrap();
        let cases: [(u8, &[usize], u8, usize); EFFECTS.len()] = [
            (0x01, &[], 0x00, 1),
            (0x02, &[0, 1, 2, 3], 0x00, 1),
            (0x03, &[0, 1], 0x02, 0),
            (0x04, &[0, 1], 0x1e, 4),
            (0x05, &[0, 1], 0x1c, 3),
            (0x07, &[0, 1, 2, 3, 4], 0x0e, 5),
            (0x08, &[0, 1, 2, 3, 4, 5], 0xea, 3),
            (0x09, &[0, 1, 2, 3, 4, 5], 0xea, 3),
            (0x0a, &[0, 1, 2, 3, 5, 7], 0x8a, 6),
            (0x0b, &[0, 1, 3, 4], 0x0a, 5),
            (0x0c, &[0, 1, 2], 0x02, 1),
            (0x0e, &[0], 0x00, 3),
            (0x0f, &[0, 1, 2, 3, 4, 5, 6], 0x1a, 2),
            (0x10, &[0, 1, 2, 3, 4, 5, 6], 0x1a, 2),
            (0x11, &[0, 1, 2, 3, 4, 5, 6], 0x1a, 2),
            (0x13, &[0, 1, 2, 3, 4], 0x01, 2),
        ];
        for (code, parameters, mask, colours) in cases {
            let mut bytes = original();
            bytes[16] = 217;
            bytes[20] = Effect::ColourChange.code();
            bytes[44] = 6;
            bytes[65..89].fill(123);
            bytes[90..111].fill(0x7e);
            bytes[90] = code;
            for index in 0..9 {
                bytes[112 + 2 * index] = index as u8 + 2;
            }
            for (index, byte) in bytes[129..159].iter_mut().enumerate() {
                *byte = 200 + index as u8;
            }
            seal_report(&mut bytes);
            let before = Settings::from_report(&bytes).unwrap();
            let after = copy_effect(&before, source, destination).unwrap();
            bytes[20] = code;
            bytes[24] ^= mask;
            for &index in parameters {
                bytes[42 + 2 * index] = bytes[112 + 2 * index];
            }
            bytes.copy_within(135..135 + 4 * colours, 65);
            seal_report(&mut bytes);
            assert_eq!(after.as_report(), bytes, "effect {code:#x}");
            assert_eq!(copy_effect(&after, source, destination), Ok(after.clone()));
            assert_eq!(
                Snapshot::new(1025, &after, Some(&before)).restore(&after),
                Some(before)
            );
        }
    }

    #[test]
    fn copying_requires_two_placed_controllers_with_valid_and_reversible_effects() {
        let first = Controller::from_number(1).unwrap();
        let second = Controller::from_number(2).unwrap();
        let mut bytes = original();
        bytes[20] = 4;
        bytes[44] = 1;
        bytes[90] = 10;
        bytes[118] = 2;
        seal_report(&mut bytes);
        let before = Settings::from_report(&bytes).unwrap();
        assert!(copy_effect(&before, first, first).is_err());
        assert!(copy_effect(&before, second, first).is_ok());
        for (offset, value) in [
            (19, 0),
            (89, 0),
            (1421, 76),
            (1422, 1),
            (20, 0xff),
            (90, 0xff),
            (44, 0),
            (118, 6),
            (42, 101),
            (112, 101),
            (52, 101),
        ] {
            let mut bad = bytes.clone();
            bad[offset] = value;
            seal_report(&mut bad);
            let settings = Settings::from_report(&bad).unwrap();
            assert!(
                copy_effect(&settings, second, first).is_err(),
                "offset {offset}"
            );
        }
        bytes[1422..1425].fill(0);
        seal_report(&mut bytes);
        let unplaced = Settings::from_report(&bytes).unwrap();
        assert!(copy_effect(&unplaced, first, second).is_err());
        assert!(copy_effect(&unplaced, second, first).is_err());
    }

    #[test]
    fn backup_writes_only_the_selected_page_on_the_same_controller() {
        use backup::{Page, Target};
        let target = Target {
            serial: "00000-00004".into(),
            firmware: 1025,
            demo: false,
        };
        let bytes = original();
        let current = Settings::from_report(&bytes).unwrap();
        let mut saved = bytes.clone();
        saved[8..10].copy_from_slice(&(-125_i16).to_be_bytes());
        saved[16] = 147;
        saved[1421] = 67;
        saved[160] = 4;
        saved[1550] = 18;
        seal_report(&mut saved);
        let json = target
            .backup(&Settings::from_report(&saved).unwrap())
            .unwrap();
        let file = target.open(&json).unwrap();
        assert!(file.keeps_other_values(&current));
        for page in [Page::Sensors, Page::Rgbpx] {
            let mut expected = bytes.clone();
            match page {
                Page::Sensors => expected[8..10].copy_from_slice(&saved[8..10]),
                Page::Rgbpx => {
                    expected[16] = 147;
                    expected[1421] = 67;
                }
            }
            seal_report(&mut expected);
            let after = file.settings(&current, page).unwrap().unwrap();
            assert_eq!(after.as_report(), expected);
            assert_eq!(file.settings(&after, page), Ok(None));
            assert_eq!(
                apply(&after, &changes(&after, &current)),
                Ok(current.clone())
            );
        }
        for other in [
            Target {
                serial: "00000-00005".into(),
                ..target.clone()
            },
            Target {
                firmware: 1022,
                ..target.clone()
            },
            Target {
                demo: true,
                ..target
            },
        ] {
            assert!(other.open(&json).is_err());
        }
    }

    #[test]
    fn a_backup_cannot_remove_controllers_or_copy_an_unrecognised_layout() {
        use backup::{Page, Target};
        let target = Target {
            serial: "00000-00004".into(),
            firmware: 1025,
            demo: true,
        };
        let current = Settings::from_report(&original()).unwrap();
        for (at, value) in [(1422, 0), (1419, 21), (1421, 76), (20, 0xfe)] {
            let mut saved = original();
            saved[9] = 25;
            saved[16] = 147;
            saved[at] = value;
            seal_report(&mut saved);
            let json = target
                .backup(&Settings::from_report(&saved).unwrap())
                .unwrap();
            let file = target.open(&json).unwrap();
            assert!(file.settings(&current, Page::Rgbpx).is_err());
            let after = file.settings(&current, Page::Sensors).unwrap().unwrap();
            assert_eq!(
                after,
                apply(&current, &[change("sensor1.offset", 25)]).unwrap()
            );
        }
    }

    #[test]
    fn calibration_preserves_unrecognised_lighting_and_can_only_undo_its_own_changes() {
        let mut bytes = original();
        bytes[1419] = 0xff;
        seal_report(&mut bytes);
        let before = Settings::from_report(&bytes).unwrap();
        let edits = [
            change("sensor1.offset", -120),
            change("sensor4.offset", 1500),
        ];
        let after = apply(&before, &edits).unwrap();
        bytes[8..10].copy_from_slice(&(-120_i16).to_be_bytes());
        bytes[14..16].copy_from_slice(&1500_i16.to_be_bytes());
        seal_report(&mut bytes);
        assert_eq!(after.as_report(), bytes);
        let saved = Snapshot::new(1025, &after, Some(&before));
        assert_eq!(saved.restore(&after), Some(before.clone()));
        assert!(apply(&before, &[change("sensor1.offset", -1501)]).is_err());
        assert!(apply(&before, &[change("sensor5.offset", 20)]).is_err());
        let regular = Settings::from_report(&original()).unwrap();
        assert!(
            apply(
                &regular,
                &[edits[0].clone(), change("rgbpx.brightness", 42)]
            )
            .is_err()
        );
    }

    #[test]
    fn moving_a_light_and_changing_its_effect_leaves_every_other_byte_in_place() {
        let mut expected = original();
        let before = Settings::from_report(&expected).unwrap();
        let edits = [
            change("rgbpx.led1.strip", 2),
            change("rgbpx.led1.first-led", 75),
            change("rgbpx.led1.effect", 4),
            change("rgbpx.led1.p1", 40),
            change("rgbpx.led1.p2", 1),
            change("rgbpx.led1.flags", 135),
            change("rgbpx.led1.colour2", 0xfc8247),
            change("rgbpx.led1.colour2.intensity", 179),
        ];
        let after = apply(&before, &edits).unwrap();
        expected[20] = 4;
        expected[24] = 135;
        expected[41..45].copy_from_slice(&[0, 40, 0, 1]);
        expected[69..73].copy_from_slice(&[179, 0x82, 0xfc, 0x47]);
        expected[1419..1425].copy_from_slice(&[2, 2, 12, 1, 2, 75]);
        seal_report(&mut expected);
        assert_eq!(after.as_report(), expected);
        let saved = Snapshot::new(1025, &after, Some(&before));
        assert_eq!(saved.restore(&before), None);
        assert_eq!(saved.restore(&after), Some(before));
    }

    #[test]
    fn unknown_ranges_effects_and_unrelated_fields_are_never_sent() {
        let mut bytes = original();
        let before = Settings::from_report(&bytes).unwrap();
        for edit in [
            change("rgbpx.led1.first-led", 76),
            change("rgbpx.led1.p9", 1),
            change("rgbpx.led1.flags", 0),
            change("rgbpx.led1.effect", 5),
            change("rgbpx.led1.colour7", 1),
            change("rgbpx.led2.effect", 1),
            change("rgbpx.led3.effect", 1),
        ] {
            assert!(apply(&before, &[edit]).is_err());
        }
        let brightness = change("rgbpx.brightness", 99);
        assert!(apply(&before, &[brightness.clone(), brightness.clone()]).is_err());
        for (index, value) in [(19, 7), (1421, 76), (1422, 1), (1419, 0)] {
            bytes[index] = value;
            seal_report(&mut bytes);
            let changed = Settings::from_report(&bytes).unwrap();
            assert!(apply(&changed, std::slice::from_ref(&brightness)).is_err());
            bytes = original();
        }
    }
}
