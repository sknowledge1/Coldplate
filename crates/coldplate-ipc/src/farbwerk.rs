pub mod backup;
mod returns;

use std::collections::HashSet;

use coldplate_proto::farbwerk360::{
    CONTROLLER_LEDS, Controller, LedField, PALETTE_COLOURS, Setting, Settings,
};
use coldplate_proto::octo::Effect;
use serde::{Deserialize, Serialize};

use crate::i18n::{tr, trf};
use crate::rgbpx::{Control, controls};
use crate::{SettingChange, hex};

pub use returns::{put_back, put_back_edit};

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
        (slot_change(current, &previous).is_some()
            || apply(current, &changes(current, &previous)).as_ref() == Ok(&previous))
        .then_some(previous)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Slot {
    Duplicate { from: u8 },
    Remove { led: u8 },
    Undo { led: u8 },
    Return { led: u8 },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edit {
    pub read: u32,
    pub changes: Vec<SettingChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<Slot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup: Option<String>,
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
    let effect = shown(before, source).ok_or_else(invalid)?;
    shown(before, destination).ok_or_else(invalid)?;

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

fn shown(settings: &Settings, led: Controller) -> Option<Effect> {
    let effect = settings.effect(led)?;
    let placed = settings
        .placements()?
        .iter()
        .any(|route| route.controller == led);
    (placed
        && (effect.colour_list().is_none() || number_of_colours(settings, led, effect).is_some())
        && visible_parameters(effect).all(|index| {
            let setting = Setting::Led(led, LedField::Parameter(index));
            settings
                .get(setting)
                .is_some_and(|value| setting.accepts(value))
        }))
    .then_some(effect)
}

fn as_led(number: u8) -> Result<Controller, String> {
    Controller::from_number(usize::from(number)).ok_or_else(invalid)
}

fn as_number(led: Controller) -> u8 {
    led.number() as u8
}

fn placed(settings: &Settings) -> impl Iterator<Item = Controller> + use<> {
    settings
        .placements()
        .unwrap_or_default()
        .into_iter()
        .map(|route| route.controller)
}

fn gapless(settings: &Settings) -> Option<usize> {
    let count = settings.placements()?.len();
    (placed(settings).all(|led| led.index() < count)
        && Controller::all()
            .skip(count)
            .all(|led| settings.is_blank(led))
        && settings.no_assignments_past_table())
    .then_some(count)
}

fn copyable(settings: &Settings, led: Controller) -> bool {
    shown(settings, led).is_some() && settings.follows_no_source(led)
}

fn duplicated(before: &Settings, source: Controller) -> Option<Settings> {
    let destination = Controller::new(gapless(before)?)?;
    let mut after = before.clone();
    (copyable(before, source) && after.duplicate(source, destination).is_ok()).then_some(after)
}

pub fn has_copy(settings: &Settings, led: Controller) -> bool {
    placed(settings).any(|other| other != led && settings.same_record(led, other))
}

fn removed(before: &Settings, led: Controller) -> Option<Settings> {
    let last = gapless(before)?.checked_sub(1).and_then(Controller::new)?;
    let mut after = before.clone();
    (led == last && copyable(before, led) && after.remove(led).is_ok()).then_some(after)
}

pub fn slot_change(before: &Settings, after: &Settings) -> Option<Slot> {
    if before
        .placements()?
        .len()
        .abs_diff(after.placements()?.len())
        != 1
    {
        return None;
    }
    if let Some(from) = placed(before).find(|&led| duplicated(before, led).as_ref() == Some(after))
    {
        return Some(Slot::Duplicate {
            from: as_number(from),
        });
    }
    if let Some(led) = placed(before).find(|&led| removed(before, led).as_ref() == Some(after)) {
        return Some(Slot::Remove {
            led: as_number(led),
        });
    }
    if let Some(led) = returns::returned(before, after) {
        return Some(Slot::Return {
            led: as_number(led),
        });
    }
    if let Some(led) = returns::returned(after, before) {
        return Some(Slot::Undo {
            led: as_number(led),
        });
    }
    if placed(after).any(|led| duplicated(after, led).as_ref() == Some(before)) {
        let led = Controller::new(gapless(after)?)?;
        return Some(Slot::Undo {
            led: as_number(led),
        });
    }
    placed(after)
        .find(|&led| removed(after, led).as_ref() == Some(before))
        .map(|led| Slot::Undo {
            led: as_number(led),
        })
}

pub fn slot_undo(current: &Settings, previous: &Settings) -> Option<Slot> {
    slot_change(current, previous)?;
    let records = current.changed_records(previous)?;
    let [led] = records.as_slice() else {
        return None;
    };
    Some(Slot::Undo {
        led: as_number(*led),
    })
}

fn unknown_layout() -> String {
    tr("Coldplate cannot add or remove LED controllers because it does not recognise this layout.")
}

fn check_source(settings: &Settings, led: Controller) -> Result<(), String> {
    if shown(settings, led).is_none() {
        return Err(tr(
            "Coldplate cannot duplicate or remove an LED controller with an unknown effect or settings.",
        ));
    }
    if !settings.follows_no_source(led) {
        return Err(tr(
            "Coldplate can duplicate or remove only LED controllers that follow no sensor.",
        ));
    }
    Ok(())
}

fn exact(before: &Settings, after: Option<Settings>, led: Controller) -> Result<Settings, String> {
    let after = after.ok_or_else(invalid)?;
    if before.changed_records(&after) != Some(vec![led]) || slot_change(&after, before).is_none() {
        return Err(invalid());
    }
    Ok(after)
}

pub fn can_duplicate(settings: &Settings, led: Controller) -> bool {
    duplicated(settings, led).is_some()
}

pub fn duplicate(before: &Settings, source: Controller) -> Result<Settings, String> {
    let count = gapless(before).ok_or_else(unknown_layout)?;
    let destination =
        Controller::new(count).ok_or_else(|| tr("All 20 LED controllers are in use."))?;
    check_source(before, source)?;
    exact(before, duplicated(before, source), destination)
}

pub fn can_remove(settings: &Settings, led: Controller) -> bool {
    removed(settings, led).is_some()
}

pub fn remove(before: &Settings, led: Controller) -> Result<Settings, String> {
    let count = gapless(before).ok_or_else(unknown_layout)?;
    let last = count
        .checked_sub(1)
        .and_then(Controller::new)
        .ok_or_else(invalid)?;
    if led != last {
        return Err(trf(
            "Only the last LED controller ({0}) can be removed.",
            &[&last.number()],
        ));
    }
    check_source(before, led)?;
    exact(before, removed(before, led), led)
}

pub fn edit(
    before: &Settings,
    after: &Settings,
    previous: Option<&Settings>,
    read: u32,
    slot: Option<Slot>,
) -> Result<Edit, String> {
    let edit = Edit {
        read,
        changes: match slot {
            Some(_) => Vec::new(),
            None => changes(before, after),
        },
        slot,
        backup: None,
    };
    (apply_edit(before, previous, &edit)? == *after)
        .then_some(edit)
        .ok_or_else(invalid)
}

pub fn apply_edit(
    before: &Settings,
    previous: Option<&Settings>,
    edit: &Edit,
) -> Result<Settings, String> {
    let returning = matches!(edit.slot, Some(Slot::Return { .. }));
    if edit.backup.is_some() != returning {
        return Err(invalid());
    }
    let Some(slot) = edit.slot else {
        return apply(before, &edit.changes);
    };
    if !edit.changes.is_empty() {
        return Err(invalid());
    }
    match slot {
        Slot::Return { led } => returns::apply(before, edit.backup.as_deref(), led),
        Slot::Duplicate { from } => duplicate(before, as_led(from)?),
        Slot::Remove { led } => remove(before, as_led(led)?),
        Slot::Undo { .. } => previous
            .filter(|previous| slot_undo(before, previous) == Some(slot))
            .cloned()
            .ok_or_else(invalid),
    }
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
                "RGBpx {0}: controllers {1} and {2} share {3}.",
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
    fn copying_each_effect_writes_only_its_visible_fields() {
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
        let after = copy_effect(&before, second, first).unwrap();
        assert_eq!(copy_effect(&after, second, first).as_ref(), Ok(&after));
        assert_eq!(
            Snapshot::new(1025, &after, Some(&before)).restore(&after),
            Some(before)
        );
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
                demo: true,
                ..target.clone()
            },
        ] {
            assert!(other.open(&json).is_err());
        }
        let unknown = Target {
            firmware: 4321,
            ..target
        };
        let moved = unknown.open(&json).unwrap();
        assert_eq!(moved.device, unknown);
        assert_eq!(
            moved.settings(&current, Page::Rgbpx),
            file.settings(&current, Page::Rgbpx)
        );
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

    pub(super) fn led(number: usize) -> Controller {
        Controller::from_number(number).unwrap()
    }

    pub(super) fn gapless_layout() -> Vec<u8> {
        let mut report = vec![0; SETTINGS_REPORT_LEN];
        report[..6].copy_from_slice(&[3, 0, 1, 2, 0, 0xa9]);
        report[16] = 0xff;
        for (number, effect, parameters) in [
            (1, 0x01, &[][..]),
            (2, 0x05, &[40, 2][..]),
            (3, 0x02, &[60, 80, 5, 20][..]),
        ] {
            let at = 19 + 70 * (number - 1);
            report[at..at + 22].copy_from_slice(&[
                15, effect, 0xf0, 0, 0, 0x04, 0xff, 0xff, 10, 15, 0, 0, 0, 100, 1, 100, 0, 0, 0,
                100, 0, 0xff,
            ]);
            for (index, &value) in parameters.iter().enumerate() {
                report[at + 23 + 2 * index] = value;
            }
            for (index, colour) in report[at + 46..at + 70].chunks_mut(4).enumerate() {
                colour.copy_from_slice(&[0xff, 10 * number as u8, index as u8, 0x80]);
            }
        }
        let empty = 19 + 70 * 3;
        report[empty + 2..empty + 22].copy_from_slice(&[
            0xf0, 0, 0, 0, 0xff, 0xff, 10, 15, 0, 0, 0, 100, 1, 100, 0, 0, 0, 100, 0, 100,
        ]);
        for colour in report[empty + 46..empty + 70].chunks_mut(4) {
            colour.copy_from_slice(&[0xff, 0, 0xff, 0]);
        }
        report[1419..1428].copy_from_slice(&[3, 0, 15, 1, 0, 0, 2, 2, 30]);
        report[0x642..0x648].copy_from_slice(&[0xff, 0xff, 0, 0, 0, 0x78]);
        report[0x67f] = 1;
        seal_report(&mut report);
        report
    }

    #[test]
    fn a_duplicate_fills_the_next_empty_record_and_undo_restores_every_byte() {
        let bytes = gapless_layout();
        let before = Settings::from_report(&bytes).unwrap();
        for (from, table) in [
            (1, [4, 0, 0, 3, 0, 15, 1, 0, 0, 2, 2, 30]),
            (2, [3, 0, 15, 1, 0, 0, 4, 2, 30, 2, 2, 30]),
            (3, [4, 0, 15, 3, 0, 15, 1, 0, 0, 2, 2, 30]),
        ] {
            let after = duplicate(&before, led(from)).unwrap();
            let mut expected = bytes.clone();
            let at = 19 + 70 * (from - 1);
            expected.copy_within(at..at + 70, 19 + 70 * 3);
            expected[1419..1431].copy_from_slice(&table);
            seal_report(&mut expected);
            assert_eq!(after.as_report(), expected, "from {from}");
            let slot = Slot::Duplicate { from: from as u8 };
            let undo = Slot::Undo { led: 4 };
            assert_eq!(slot_change(&before, &after), Some(slot));
            assert_eq!(slot_change(&after, &before), Some(undo));
            let forward = edit(&before, &after, None, 7, Some(slot)).unwrap();
            assert_eq!(
                forward,
                Edit {
                    read: 7,
                    changes: Vec::new(),
                    slot: Some(slot),
                    backup: None,
                }
            );
            assert_eq!(apply_edit(&before, None, &forward).as_ref(), Ok(&after));
            let back = edit(&after, &before, Some(&before), 8, Some(undo)).unwrap();
            assert_eq!(back.slot, Some(undo));
            assert_eq!(
                apply_edit(&after, Some(&before), &back).as_ref(),
                Ok(&before)
            );
            assert!(apply_edit(&after, None, &back).is_err());
            assert_eq!(
                Snapshot::new(1025, &after, Some(&before)).restore(&after),
                Some(before.clone())
            );
            assert_eq!(
                Snapshot::new(1025, &before, Some(&after)).restore(&before),
                Some(after.clone())
            );
            assert!(can_move(&after, led(4)));
            assert!(!overlaps(&after, [led(4)]).is_empty());
        }
    }

    #[test]
    fn the_twentieth_controller_fills_the_table_and_then_none_is_added() {
        let mut bytes = gapless_layout();
        bytes[1419..1479].fill(0);
        let mut table = Vec::new();
        for strip in 0..4 {
            for number in (1..=19u8).rev().filter(|n| (n - 1) % 4 == strip) {
                table.extend([number, strip, 3 * (number - 1)]);
                bytes.copy_within(19..89, 19 + 70 * usize::from(number - 1));
            }
        }
        bytes[1419..1419 + table.len()].copy_from_slice(&table);
        seal_report(&mut bytes);
        let before = Settings::from_report(&bytes).unwrap();
        let after = duplicate(&before, led(19)).unwrap();
        let mut expected = bytes.clone();
        expected.copy_within(19 + 70 * 18..19 + 70 * 19, 19 + 70 * 19);
        let mut full = table[..30].to_vec();
        full.extend([20, 2, 54]);
        full.extend(&table[30..]);
        expected[1419..1479].copy_from_slice(&full);
        seal_report(&mut expected);
        assert_eq!(after.as_report(), expected);
        let back = edit(
            &after,
            &before,
            Some(&before),
            1,
            Some(Slot::Undo { led: 20 }),
        )
        .unwrap();
        assert_eq!(
            apply_edit(&after, Some(&before), &back).as_ref(),
            Ok(&before)
        );
        for number in 1..=20 {
            assert!(!can_duplicate(&after, led(number)));
            assert!(duplicate(&after, led(number)).is_err());
        }
        assert!(can_remove(&after, led(20)));
        let removed = remove(&after, led(20)).unwrap();
        assert_eq!(removed.as_report()[1419..1479], bytes[1419..1479]);
        assert!(removed.is_blank(led(20)));
    }

    #[test]
    fn the_last_controller_is_removed_with_or_without_a_copy_and_restored_exactly() {
        let mut twin = gapless_layout();
        twin.copy_within(19..89, 159);
        twin[159 + 21] ^= 1;
        seal_report(&mut twin);
        let hidden = twin.clone();
        twin[159 + 21] ^= 1;
        seal_report(&mut twin);
        for (bytes, copy) in [(gapless_layout(), false), (hidden, false), (twin, true)] {
            let before = Settings::from_report(&bytes).unwrap();
            assert_eq!(has_copy(&before, led(3)), copy);
            assert!(can_remove(&before, led(3)));
            let after = remove(&before, led(3)).unwrap();
            let mut expected = bytes.clone();
            expected[159..161].fill(0);
            expected[1419..1428].copy_from_slice(&[1, 0, 0, 2, 2, 30, 0, 0, 0]);
            seal_report(&mut expected);
            assert_eq!(after.as_report(), expected);
            let slot = Slot::Remove { led: 3 };
            assert_eq!(slot_change(&before, &after), Some(slot));
            assert_eq!(
                edit(&before, &after, None, 2, Some(slot)).unwrap().slot,
                Some(slot)
            );
            let back = edit(
                &after,
                &before,
                Some(&before),
                3,
                Some(Slot::Undo { led: 3 }),
            )
            .unwrap();
            assert_eq!(back.slot, Some(Slot::Undo { led: 3 }));
            assert_eq!(
                apply_edit(&after, Some(&before), &back)
                    .unwrap()
                    .as_report(),
                bytes
            );
            let kept = serde_json::to_string(&Snapshot::new(1025, &after, Some(&before))).unwrap();
            let restarted: Snapshot = serde_json::from_str(&kept).unwrap();
            assert_eq!(restarted.restore(&after), Some(before.clone()));
            for number in [1, 2, 4] {
                assert!(remove(&before, led(number)).is_err());
                assert!(!can_remove(&before, led(number)));
            }
            let mut middle = before.clone();
            middle.remove(led(2)).unwrap();
            assert_eq!(slot_change(&before, &middle), None);
            assert_eq!(slot_change(&middle, &before), None);
            assert!(edit(&before, &middle, None, 5, Some(Slot::Remove { led: 2 })).is_err());
            assert_eq!(
                Snapshot::new(1025, &middle, Some(&before)).restore(&middle),
                None
            );
            assert!(remove(&after, led(2)).is_ok());
            let again = duplicate(&after, led(1)).unwrap();
            assert_eq!(again.as_report()[159..229], bytes[19..89]);
            assert_eq!(
                move_controller(&again, led(3), 0, 15).unwrap() == before,
                copy
            );
        }
    }

    #[test]
    fn slots_refuse_gaps_marks_sources_extra_assignments_and_unknown_records() {
        let bytes = gapless_layout();
        let before = Settings::from_report(&bytes).unwrap();
        assert!(can_duplicate(&before, led(1)));
        assert!(can_remove(&before, led(3)));
        for (offset, value, sources) in [
            (19 + 4, 0x40, &[1][..]),
            (19 + 4, 0x01, &[1][..]),
            (19 + 6, 0x00, &[1][..]),
            (159 + 4, 0x80, &[3][..]),
            (20, 0x06, &[1][..]),
            (89 + 25, 0, &[2][..]),
            (159 + 23, 101, &[3][..]),
            (229, 0x0f, &[1, 2, 3][..]),
            (230, 0x01, &[1, 2, 3][..]),
            (299, 0x0f, &[1, 2, 3][..]),
            (19 + 70 * 19 + 1, 0x01, &[1, 2, 3][..]),
            (1421, 76, &[1, 2, 3][..]),
            (1479, 1, &[1, 2, 3][..]),
            (1598, 1, &[1, 2, 3][..]),
            (0x641, 1, &[1, 2, 3][..]),
            (0x642, 0x78, &[][..]),
        ] {
            let mut changed = bytes.clone();
            changed[offset] = value;
            seal_report(&mut changed);
            let bad = Settings::from_report(&changed).unwrap();
            for number in 1..=3 {
                let refused = sources.contains(&number);
                assert_eq!(
                    duplicate(&bad, led(number)).is_err(),
                    refused,
                    "offset {offset}, from {number}"
                );
                assert_eq!(can_duplicate(&bad, led(number)), !refused);
            }
            assert_eq!(
                remove(&bad, led(3)).is_err(),
                sources.contains(&3),
                "offset {offset}"
            );
        }
        let mut gap = bytes;
        gap[19..21].fill(0);
        gap[1419..1428].copy_from_slice(&[3, 0, 15, 2, 2, 30, 0, 0, 0]);
        seal_report(&mut gap);
        let gap = Settings::from_report(&gap).unwrap();
        assert!(gap.placements().is_some());
        for number in 1..=4 {
            assert!(duplicate(&gap, led(number)).is_err());
            assert!(remove(&gap, led(number)).is_err());
        }
    }

    #[test]
    fn a_slot_edit_travels_alone_and_an_older_service_writes_nothing() {
        let before = Settings::from_report(&gapless_layout()).unwrap();
        let after = duplicate(&before, led(2)).unwrap();
        let alone = |slot| Edit {
            read: 5,
            changes: Vec::new(),
            slot: Some(slot),
            backup: None,
        };
        let json = serde_json::to_string(&alone(Slot::Duplicate { from: 2 })).unwrap();
        assert_eq!(
            json,
            r#"{"read":5,"changes":[],"slot":{"duplicate":{"from":2}}}"#
        );
        assert_eq!(
            serde_json::from_str::<Edit>(&json).unwrap(),
            alone(Slot::Duplicate { from: 2 })
        );
        for (wanted, json) in [
            (Slot::Remove { led: 3 }, r#"{"remove":{"led":3}}"#),
            (Slot::Undo { led: 4 }, r#"{"undo":{"led":4}}"#),
            (Slot::Return { led: 4 }, r#"{"return":{"led":4}}"#),
        ] {
            assert_eq!(serde_json::to_string(&wanted).unwrap(), json);
        }
        let named = Edit {
            read: 5,
            changes: vec![change("rgbpx.brightness", 99)],
            slot: None,
            backup: None,
        };
        assert_eq!(
            serde_json::to_string(&named).unwrap(),
            r#"{"read":5,"changes":[{"name":"rgbpx.brightness","value":99}]}"#
        );
        #[derive(Deserialize)]
        struct Older {
            changes: Vec<SettingChange>,
        }
        let older: Older = serde_json::from_str(&json).unwrap();
        assert!(apply(&before, &older.changes).is_err());
        let brighter = apply(&before, &named.changes).unwrap();
        let mut mixed = alone(Slot::Duplicate { from: 2 });
        mixed.changes = named.changes.clone();
        for (current, previous, edit) in [
            (&before, Some(&after), mixed),
            (&before, Some(&after), alone(Slot::Duplicate { from: 0 })),
            (&before, Some(&after), alone(Slot::Duplicate { from: 21 })),
            (&before, Some(&after), alone(Slot::Remove { led: 2 })),
            (&before, Some(&after), alone(Slot::Undo { led: 3 })),
            (&after, Some(&before), alone(Slot::Undo { led: 3 })),
            (&after, Some(&brighter), alone(Slot::Undo { led: 4 })),
            (&before, Some(&brighter), alone(Slot::Undo { led: 3 })),
        ] {
            assert!(apply_edit(current, previous, &edit).is_err(), "{edit:?}");
        }
        let removed = remove(&after, led(4)).unwrap();
        let restart = Snapshot::new(1025, &removed, Some(&after));
        let previous = restart.restore(&removed).unwrap();
        let undo = alone(Slot::Undo { led: 4 });
        assert_eq!(slot_undo(&removed, &previous), undo.slot);
        assert_eq!(
            edit(&removed, &after, Some(&previous), 5, undo.slot),
            Ok(undo.clone())
        );
        assert!(edit(&removed, &after, None, 5, undo.slot).is_err());
        assert!(apply_edit(&removed, None, &undo).is_err());
        assert_eq!(
            apply_edit(&removed, Some(&previous), &undo),
            Ok(after.clone())
        );
        let twice = apply(&after, &named.changes).unwrap();
        assert_eq!(
            Snapshot::new(1025, &twice, Some(&before)).restore(&twice),
            None
        );
    }
}
