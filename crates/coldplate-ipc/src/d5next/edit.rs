use coldplate_proto::d5next::{
    AlarmField, COOLANT_RATED_HIGHEST, Channel, FanField, LED_EFFECT_LEN, LED_PLACE_LEN, Mode,
    SensorField, Settings,
};
use coldplate_proto::octo::{CurvePoint as Point, Effect, Hsv, LedRecord};
use serde::{Deserialize, Serialize};

use super::{ProfileEdit, Snapshot, changes_fan};
use crate::curve;
use crate::i18n::tr;
use crate::{
    D5_NEXT_ALARM_RANGE_SINCE, D5_NEXT_EFFECTS_SINCE, D5_NEXT_FACTORS_SINCE, D5_NEXT_SETUP_SINCE,
    Request, SettingChange, hex,
};

pub fn changes_factors(channel: Channel, before: &Settings, after: &Settings) -> bool {
    before.control(channel).factors != after.control(channel).factors
}

pub fn needs_newer(protocol: u32, channel: Channel, before: &Settings, after: &Settings) -> bool {
    let setup = || {
        FanField::SETUP
            .into_iter()
            .any(|field| field.get_on(channel, before) != field.get_on(channel, after))
    };
    (protocol < D5_NEXT_FACTORS_SINCE && changes_factors(channel, before, after))
        || (protocol < D5_NEXT_SETUP_SINCE && setup())
}

pub fn needs_newer_limit(protocol: u32, before: &Settings, after: &Settings) -> bool {
    let limit = after.alarm_coolant_limit_centidegrees();
    protocol < D5_NEXT_ALARM_RANGE_SINCE
        && limit > COOLANT_RATED_HIGHEST
        && limit != before.alarm_coolant_limit_centidegrees()
}

pub fn accept_control(
    protocol: u32,
    channel: Channel,
    before: &Settings,
    draft: &mut Settings,
    next: Settings,
) -> bool {
    let accepted = !needs_newer(protocol, channel, before, &next);
    if accepted {
        *draft = next;
    }
    accepted
}

pub fn with_curve_temperature(
    settings: &Settings,
    channel: Channel,
    point: Point,
    temperature: i32,
) -> Result<Settings, String> {
    let get = |field: FanField| field.get_on(channel, settings);
    let points: Vec<_> = Point::all()
        .map(|p| (get(FanField::Temperature(p)), get(FanField::Output(p))))
        .collect();
    let moved = curve::with_point(
        &points,
        point.index(),
        (temperature, points[point.index()].1),
    );
    let mut after = settings.clone();
    for (p, (temperature, power)) in Point::all().zip(moved) {
        after.set_control(channel, FanField::Temperature(p), temperature)?;
        after.set_control(channel, FanField::Output(p), power)?;
    }
    Ok(after)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Calibration {
    pub read: u32,
    pub offset: i16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlarmLimit {
    pub read: u32,
    pub limit: i16,
    #[serde(default)]
    pub source: LimitSource,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LimitSource {
    #[default]
    New,
    Previous,
    Original,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageEdit {
    pub read: u32,
    pub changes: Vec<SettingChange>,
}

impl PageEdit {
    pub fn only_alarm_limit(&self, known: &Snapshot) -> Option<AlarmLimit> {
        let [change] = self.changes.as_slice() else {
            return None;
        };
        let limit = i16::try_from(change.value).ok()?;
        (change.name == AlarmField::CoolantLimit.name()).then(|| AlarmLimit {
            read: self.read,
            limit,
            source: if known.previous_alarm_limit == Some(limit) {
                LimitSource::Previous
            } else if known.original_alarm_limit == Some(limit) {
                LimitSource::Original
            } else {
                LimitSource::New
            },
        })
    }
}

impl From<AlarmLimit> for PageEdit {
    fn from(edit: AlarmLimit) -> Self {
        Self {
            read: edit.read,
            changes: vec![SettingChange {
                name: AlarmField::CoolantLimit.name().to_owned(),
                value: edit.limit.into(),
            }],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FanEdit {
    pub read: u32,
    pub changes: Vec<SettingChange>,
    pub confirm_fan: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PumpEdit {
    pub read: u32,
    pub changes: Vec<SettingChange>,
    pub confirm_pump: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lighting {
    pub enabled: bool,
    pub brightness: u8,
    pub effect: u8,
    pub hue: u16,
    pub saturation: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightingField {
    Enabled,
    Brightness,
    Effect,
    Colour,
}

impl From<&Settings> for Lighting {
    fn from(settings: &Settings) -> Self {
        let record = settings.led_record();
        Self {
            enabled: settings.leds_enabled(),
            brightness: settings.led_brightness(),
            effect: record.effect,
            hue: record.colours[0].hue,
            saturation: record.colours[0].saturation,
            record: Some(hex::encode(&record.to_bytes()[LED_PLACE_LEN..])),
        }
    }
}

impl Lighting {
    fn record_on(&self, before: &Settings) -> Result<LedRecord, String> {
        let mut record = before.led_record();
        let Some(stored) = &self.record else {
            if self.effect != record.effect {
                return Err(tr(
                    "Update Coldplate, then open its window again to change this D5 NEXT effect.",
                ));
            }
            record.colours[0].hue = self.hue;
            record.colours[0].saturation = self.saturation;
            return Ok(record);
        };
        let mut bytes = record.to_bytes();
        hex::decode(stored)
            .filter(|stored| stored.len() == LED_EFFECT_LEN)
            .and_then(|stored| {
                bytes[LED_PLACE_LEN..].copy_from_slice(&stored);
                LedRecord::parse(&bytes)
            })
            .ok_or_else(|| tr("Read the D5 NEXT settings again."))
    }

    pub fn apply_to(&self, before: &Settings) -> Result<Settings, String> {
        before.with_lighting(self.enabled, self.brightness, &self.record_on(before)?)
    }

    pub fn with_effect(
        before: &Settings,
        stored: &Settings,
        effect: Effect,
    ) -> Result<Settings, String> {
        let (now, stored) = (before.led_record(), stored.led_record());
        let record = if effect.code() == now.effect {
            now
        } else if effect.code() == stored.effect {
            stored
        } else {
            effect.defaults(now.strip, now.first_led, now.led_count)
        };
        before.with_lighting(before.leds_enabled(), before.led_brightness(), &record)
    }

    pub fn base_colour(settings: &Settings, protocol: u32) -> Hsv {
        let mut colour = settings.led_record().colours[0];
        if protocol < D5_NEXT_EFFECTS_SINCE {
            colour.value = settings.led_brightness();
        }
        colour
    }

    pub fn with_base_colour(
        before: &Settings,
        protocol: u32,
        colour: Hsv,
    ) -> Result<Settings, String> {
        let mut record = before.led_record();
        let mut brightness = before.led_brightness();
        let first = &mut record.colours[0];
        if colour.value != 0 {
            first.hue = colour.hue;
            first.saturation = colour.saturation;
        }
        if protocol < D5_NEXT_EFFECTS_SINCE {
            brightness = colour.value;
        } else {
            first.value = colour.value;
        }
        before.with_lighting(before.leds_enabled(), brightness, &record)
    }

    pub fn changes(before: &Settings, after: &Settings) -> Vec<LightingField> {
        let (old, new) = (before.led_record(), after.led_record());
        [
            (
                LightingField::Enabled,
                before.leds_enabled() != after.leds_enabled(),
            ),
            (
                LightingField::Brightness,
                before.led_brightness() != after.led_brightness(),
            ),
            (LightingField::Effect, old.effect != new.effect),
            (LightingField::Colour, old.colours[0] != new.colours[0]),
        ]
        .into_iter()
        .filter_map(|(field, changed)| changed.then_some(field))
        .collect()
    }

    pub fn changes_effect(before: &Settings, after: &Settings) -> bool {
        let mut old = before.led_record();
        let new = after.led_record();
        old.colours[0] = new.colours[0];
        old.to_bytes()[LED_PLACE_LEN..] != new.to_bytes()[LED_PLACE_LEN..]
    }

    pub fn needs_record(before: &Settings, after: &Settings) -> bool {
        before.led_record().colours[0].value != after.led_record().colours[0].value
            || Self::changes_effect(before, after)
    }

    pub fn recovery(before: &Settings, saved: &Settings) -> Option<Self> {
        let lighting = Self::from(saved);
        let after = lighting.apply_to(before).ok()?;
        (before != &after).then_some(lighting)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LightingEdit {
    pub read: u32,
    pub lighting: Lighting,
}

pub fn sensor_changes(before: &Settings, after: &Settings) -> Vec<SettingChange> {
    SensorField::ALL
        .into_iter()
        .filter(|field| field.get(before) != field.get(after))
        .map(|field| SettingChange {
            name: field.name().to_owned(),
            value: field.get(after),
        })
        .collect()
}

pub fn changes_flow_sensor(before: &Settings, after: &Settings) -> bool {
    [SensorField::FlowPulses, SensorField::FlowCorrection]
        .into_iter()
        .any(|field| field.get(before) != field.get(after))
}

pub fn changes_pump_flow(before: &Settings, after: &Settings) -> bool {
    after.control(Channel::Pump).mode == Mode::Flow && changes_flow_sensor(before, after)
}

impl Snapshot {
    pub fn use_offsets_only(&mut self) {
        let Some(current) = self.current() else {
            return;
        };
        let undo = |offset: Option<i16>| {
            offset
                .filter(|offset| *offset != current.coolant_correction_centidegrees())
                .map(|offset| SettingChange {
                    name: SensorField::Offset.name().to_owned(),
                    value: offset.into(),
                })
                .into_iter()
                .collect()
        };
        self.previous_sensors = undo(self.previous);
        self.original_sensors = undo(self.original);
    }

    pub fn calibrated(&self, offset: i16) -> Result<Settings, String> {
        let settings = self.running()?;
        let before = settings.coolant_correction_centidegrees();
        let after = settings.with_offset(offset)?;
        if before == offset {
            return Err(tr("The D5 NEXT already has this offset."));
        }
        self.check_offset(&settings, &after)?;
        Ok(after)
    }

    fn check_offset(&self, before: &Settings, after: &Settings) -> Result<(), String> {
        let coolant = self.check_coolant(before)?;
        let limit = before.alarm_coolant_limit_centidegrees();
        let predicted = i32::from(coolant) + i32::from(after.coolant_correction_centidegrees())
            - i32::from(before.coolant_correction_centidegrees());
        if before.alarm_enable() & 4 != 0 && predicted >= i32::from(limit) {
            return Err(tr(
                "This offset could trigger the D5 NEXT coolant alarm. Choose a smaller offset.",
            ));
        }
        Ok(())
    }

    pub fn sensors(&self, changes: &[SettingChange]) -> Result<Settings, String> {
        let before = self.running()?;
        let mut after = before.clone();
        let mut seen = std::collections::HashSet::new();
        for change in changes {
            let field = SensorField::named(&change.name)?;
            if !seen.insert(field) {
                return Err(tr("A D5 NEXT sensor setting appears twice."));
            }
            let stored = [&self.previous_sensors, &self.original_sensors]
                .into_iter()
                .any(|known| known.contains(change));
            after = if stored {
                after.restoring_sensor(field, change.value)?
            } else {
                after.with_sensor(field, change.value)?
            };
        }
        if before == after {
            return Err(tr("The D5 NEXT already has these sensor settings."));
        }
        self.check_offset(&before, &after)?;
        Ok(after)
    }
}

pub enum Edit {
    Lighting(LightingEdit),
    Calibration(Calibration),
    Sensors(PumpEdit),
    Alarms(PageEdit),
    Display(PageEdit),
    Fan(FanEdit),
    Pump(PumpEdit),
    Profile(ProfileEdit),
}

impl Edit {
    pub fn read(&self) -> u32 {
        match self {
            Self::Calibration(edit) => edit.read,
            Self::Alarms(edit) | Self::Display(edit) => edit.read,
            Self::Lighting(edit) => edit.read,
            Self::Fan(edit) => edit.read,
            Self::Sensors(edit) | Self::Pump(edit) => edit.read,
            Self::Profile(edit) => edit.read,
        }
    }

    pub fn request(self, serial: String, query: u32) -> Request {
        match self {
            Self::Calibration(edit) => Request::CalibrateD5Next {
                serial,
                query,
                edit,
            },
            Self::Sensors(edit) => Request::SetD5NextSensors {
                serial,
                query,
                edit,
            },
            Self::Alarms(edit) => Request::SetD5NextAlarms {
                serial,
                query,
                edit,
            },
            Self::Display(edit) => Request::SetD5NextDisplay {
                serial,
                query,
                edit,
            },
            Self::Lighting(edit) => Request::SetD5NextLighting {
                serial,
                query,
                edit,
            },
            Self::Fan(edit) => Request::SetD5NextFan {
                serial,
                query,
                edit,
            },
            Self::Pump(edit) => Request::SetD5NextPump {
                serial,
                query,
                edit,
            },
            Self::Profile(edit) => Request::SwitchD5NextProfile {
                serial,
                query,
                edit,
            },
        }
    }

    pub fn apply(&self, snapshot: &Snapshot) -> Result<Settings, String> {
        let unconfirmed = || {
            Err(tr(
                "Confirm the pump change and the lowest output it allows.",
            ))
        };
        match self {
            Self::Calibration(edit) => snapshot.calibrated(edit.offset),
            Self::Sensors(edit) => {
                let after = snapshot.sensors(&edit.changes)?;
                if !edit.confirm_pump
                    && snapshot
                        .current()
                        .is_none_or(|before| changes_pump_flow(&before, &after))
                {
                    return unconfirmed();
                }
                Ok(after)
            }
            Self::Alarms(edit) => snapshot.alarms(&edit.changes),
            Self::Display(edit) => snapshot.display(&edit.changes),
            Self::Lighting(edit) => snapshot.lighting(&edit.lighting),
            Self::Fan(edit) if edit.confirm_fan => snapshot.fan(&edit.changes),
            Self::Fan(_) => Err(tr("Confirm that the D5 NEXT connector drives only a fan.")),
            Self::Pump(edit) if edit.confirm_pump => snapshot.pump(&edit.changes),
            Self::Profile(edit) if edit.confirm_pump => {
                let after = snapshot.switched(edit.profile)?;
                if !edit.confirm_fan
                    && snapshot
                        .current()
                        .is_none_or(|before| changes_fan(&before, &after))
                {
                    return Err(tr("Confirm that the D5 NEXT connector drives only a fan."));
                }
                Ok(after)
            }
            Self::Pump(_) | Self::Profile(_) => unconfirmed(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{fan_changes, pump_changes};
    use super::*;
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::d5next::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, Status};

    #[test]
    fn a_speed_a_switch_and_a_chart_maximum_need_a_newer_service() {
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        for at in [0x36, 0x3f] {
            bytes[at..at + 2].copy_from_slice(&2000_u16.to_be_bytes());
        }
        seal_report(&mut bytes);
        let before = Settings::from_report(&bytes).unwrap();
        for channel in Channel::ALL {
            for field in FanField::all(channel) {
                let mut after = before.clone();
                let value = match field {
                    FanField::Flow | FanField::ChartMaximum => 500,
                    _ => 1,
                };
                after.set_control(channel, field, value).unwrap();
                let since = if field.factor() {
                    D5_NEXT_FACTORS_SINCE
                } else if field.setup() {
                    D5_NEXT_SETUP_SINCE
                } else {
                    0
                };
                let older = needs_newer(since.saturating_sub(1), channel, &before, &after);
                assert_eq!(older, since > 0);
                assert!(!needs_newer(since, channel, &before, &after));
            }
        }
    }

    #[test]
    fn a_curve_temperature_past_its_neighbours_moves_the_point_there() {
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        seal_report(&mut bytes);
        for channel in Channel::ALL {
            let mut before = Settings::from_report(&bytes).unwrap();
            for p in Point::all() {
                let at = p.index() as i32;
                for (field, value) in [
                    (FanField::Temperature(p), 2000 + 100 * at),
                    (FanField::Output(p), 1000 + 500 * at),
                ] {
                    before.set_control(channel, field, value).unwrap();
                }
            }
            let point = |number| Point::from_number(number).unwrap();
            let after = with_curve_temperature(&before, channel, point(3), 2450).unwrap();
            let shown: Vec<_> = (2..=6)
                .map(|n| {
                    (
                        FanField::Temperature(point(n)).get_on(channel, &after),
                        FanField::Output(point(n)).get_on(channel, &after),
                    )
                })
                .collect();
            assert_eq!(
                shown,
                [
                    (2100, 1500),
                    (2300, 2500),
                    (2400, 3000),
                    (2450, 2000),
                    (2500, 3500)
                ]
            );
            before.set_control(channel, FanField::Mode, 2).unwrap();
            let equal = with_curve_temperature(&before, channel, point(3), 2300).unwrap();
            assert_eq!(
                [3, 4].map(|n| (
                    FanField::Temperature(point(n)).get_on(channel, &equal),
                    FanField::Output(point(n)).get_on(channel, &equal),
                )),
                [(2300, 2000), (2300, 2500)]
            );
            assert!(equal.check_control(channel).is_err());
            let fixed = with_curve_temperature(&equal, channel, point(3), 2250).unwrap();
            assert!(fixed.check_control(channel).is_ok());
            assert_eq!(
                with_curve_temperature(&before, channel, point(3), 2200).unwrap(),
                before
            );
        }
    }

    #[test]
    fn a_target_can_still_be_saved_after_an_older_service_refused_a_speed() {
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        seal_report(&mut bytes);
        let before = Settings::from_report(&bytes).unwrap();
        let older = D5_NEXT_FACTORS_SINCE - 1;
        for channel in Channel::ALL {
            let with = |settings: &Settings, field, value| {
                let mut next = settings.clone();
                next.set_control(channel, field, value).unwrap();
                next
            };
            let mut draft = before.clone();
            let target = with(&draft, FanField::Target, 3300);
            assert!(accept_control(older, channel, &before, &mut draft, target));
            let faster = with(&draft, FanField::FactorP, 2500);
            assert!(!accept_control(older, channel, &before, &mut draft, faster));
            let changes = match channel {
                Channel::Fan => fan_changes(&before, &draft),
                Channel::Pump => pump_changes(&before, &draft),
            };
            let changes: Vec<_> = changes.iter().map(|c| (&*c.name, c.value)).collect();
            assert_eq!(changes, [(&*FanField::Target.name(), 3300)]);
        }
    }

    #[test]
    fn a_brightness_change_is_listed_for_an_effect_that_is_almost_black() {
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[0x297] = 1;
        seal_report(&mut bytes);
        let settings = Settings::from_report(&bytes).unwrap();
        let rain = Effect::Rain.defaults(0, 0, 0);
        assert_eq!(rain.colours[0].value, 1);
        let bright = settings.with_lighting(true, 204, &rain).unwrap();
        let dim = settings.with_lighting(true, 51, &rain).unwrap();
        for (before, after) in [(&bright, &dim), (&dim, &bright)] {
            assert_eq!(
                Lighting::changes(before, after),
                [LightingField::Brightness]
            );
        }
        assert_eq!(Lighting::changes(&dim, &dim), []);
    }

    #[test]
    fn choosing_the_chosen_effect_again_keeps_the_unsaved_settings() {
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        let rainbow = Effect::RotatingRainbow;
        bytes[0x294..0x2da].copy_from_slice(&rainbow.defaults(1, 0, 6).to_bytes());
        seal_report(&mut bytes);
        let stored = Settings::from_report(&bytes).unwrap();
        let mut record = stored.led_record();
        record.parameters[0] = 77;
        record.parameters[1] = 12;
        record.flags |= 2;
        record.colours[0] = Hsv {
            hue: 0x2ff,
            saturation: 204,
            value: 90,
        };
        let draft = stored.with_lighting(true, 51, &record).unwrap();
        let again = Lighting::with_effect(&draft, &stored, rainbow).unwrap();
        assert_eq!(again, draft);

        let rain = Lighting::with_effect(&draft, &stored, Effect::Rain).unwrap();
        assert_eq!(rain.led_record(), Effect::Rain.defaults(1, 0, 6));
        assert_eq!(rain.led_brightness(), 51);
        let back = Lighting::with_effect(&rain, &stored, rainbow).unwrap();
        assert_eq!(back.led_record(), stored.led_record());
        assert_eq!(back.led_brightness(), 51);
    }

    #[test]
    fn a_base_colour_leaves_the_brightness_of_all_leds_alone() {
        let current = D5_NEXT_EFFECTS_SINCE;
        for effect in [Effect::Breathing, Effect::Blinking, Effect::Scanner] {
            let mut bytes = [0; SETTINGS_REPORT_LEN];
            bytes[0] = SETTINGS_REPORT_ID;
            bytes[0xed] = 204;
            bytes[0x294..0x2da].copy_from_slice(&effect.defaults(1, 0, 6).to_bytes());
            seal_report(&mut bytes);
            let before = Settings::from_report(&bytes).unwrap();
            let dark = Hsv {
                hue: 0x2ff,
                saturation: 204,
                value: 15,
            };
            let after = Lighting::with_base_colour(&before, current, dark).unwrap();
            bytes[0x2c2..0x2c6].copy_from_slice(&[2, 0xff, 204, 15]);
            seal_report(&mut bytes);
            assert_eq!(after.as_report(), bytes);
            assert_eq!(Lighting::base_colour(&after, current), dark);
            assert_eq!(
                Lighting::base_colour(&before, current),
                before.led_record().colours[0]
            );
            assert_eq!(Lighting::changes(&before, &after), [LightingField::Colour]);

            let black = Hsv::from_rgb(0, 0, 0);
            let off = Lighting::with_base_colour(&after, current, black).unwrap();
            bytes[0x2c5] = 0;
            seal_report(&mut bytes);
            assert_eq!(off.as_report(), bytes);
        }
    }

    #[test]
    fn an_older_service_still_takes_a_base_colour_for_a_dark_effect() {
        let older = crate::D5_NEXT_EFFECTS_SINCE - 1;
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[0xed] = 204;
        bytes[0x294..0x2da].copy_from_slice(&Effect::Blinking.defaults(1, 0, 6).to_bytes());
        seal_report(&mut bytes);
        let before = Settings::from_report(&bytes).unwrap();
        let red = Hsv {
            hue: 0,
            saturation: 255,
            value: 230,
        };
        let after = Lighting::with_base_colour(&before, older, red).unwrap();
        assert!(!Lighting::needs_record(&before, &after));
        bytes[0xed] = 230;
        bytes[0x2c2..0x2c5].copy_from_slice(&[0, 0, 255]);
        seal_report(&mut bytes);
        assert_eq!(after.as_report(), bytes);
        assert_eq!(Lighting::base_colour(&after, older), red);
        let black = Hsv { value: 0, ..red };
        let off = Lighting::with_base_colour(&before, older, black).unwrap();
        assert_eq!(off.led_record(), before.led_record());

        let current = crate::D5_NEXT_EFFECTS_SINCE;
        let after = Lighting::with_base_colour(&before, current, red).unwrap();
        assert_eq!(after.led_record().colours[0], red);
        assert_eq!(Lighting::base_colour(&after, current), red);
        let mut faster = before.led_record();
        faster.parameters[0] += 1;
        for record in [Effect::Rain.defaults(1, 0, 6), faster] {
            let after = before.with_lighting(true, 204, &record).unwrap();
            assert!(Lighting::needs_record(&before, &after));
        }
    }

    fn sensor_state(words: [u8; 6]) -> (Vec<u8>, Snapshot) {
        let mut bytes = vec![0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[0x29..0x2f].copy_from_slice(&words);
        bytes[0x321] = 4;
        bytes[0x324..0x326].copy_from_slice(&4500_i16.to_be_bytes());
        seal_report(&mut bytes);
        let status = Status {
            firmware: 1019,
            coolant_centidegrees: Some(3800),
            alarm_word: Some(0),
            ..Default::default()
        };
        let state = Snapshot::new(&status, &Settings::from_report(&bytes).unwrap());
        (bytes, state)
    }

    fn change(name: &str, value: i32) -> SettingChange {
        SettingChange {
            name: name.to_owned(),
            value,
        }
    }

    #[test]
    fn calibration_needs_a_running_pump_and_a_reading_and_checks_the_coolant_limit() {
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[0x2d..0x2f].copy_from_slice(&(-10_i16).to_be_bytes());
        bytes[0x321] = 4;
        bytes[0x324..0x326].copy_from_slice(&3500_i16.to_be_bytes());
        seal_report(&mut bytes);
        let settings = Settings::from_report(&bytes).unwrap();
        let mut snapshot = Snapshot::new(&Status::default(), &settings);
        snapshot.firmware = 1019;
        assert!(snapshot.calibrated(0).is_err());
        snapshot.coolant = Some(3440);
        assert!(snapshot.calibrated(50).is_err());
        assert_eq!(snapshot.calibrated(49), settings.with_offset(49));
        assert!(snapshot.calibrated(-10).is_err());
        snapshot.alarms = Some(0x200);
        assert!(snapshot.calibrated(0).is_err());
        snapshot.alarms = Some(0);
        snapshot.coolant = Some(3500);
        assert!(snapshot.calibrated(-25).is_err());
        snapshot.coolant = Some(3440);
        snapshot.firmware = 1;
        assert!(snapshot.calibrated(49).is_err());
        snapshot.firmware = 1019;
        snapshot.settings.replace_range(..2, "00");
        assert!(snapshot.calibrated(49).is_err());
    }

    #[test]
    fn a_flow_sensor_edit_keeps_the_offset_and_only_history_brings_an_unknown_count_back() {
        let (mut bytes, mut state) = sensor_state([0x01, 0x4d, 0, 0, 0xff, 0xe7]);
        let unknown = state.current().unwrap();
        let after = state
            .sensors(&[change("flow-pulses", 147), change("flow-correction", -7)])
            .unwrap();
        bytes[0x29..0x2f].copy_from_slice(&[0, 0x93, 0xff, 0xf9, 0xff, 0xe7]);
        seal_report(&mut bytes);
        assert_eq!(after.as_report(), bytes);
        assert_eq!(
            sensor_changes(&unknown, &state.sensors(&[change("offset", 50)]).unwrap()),
            [change("offset", 50)]
        );
        for refused in [
            vec![],
            vec![change("flow-pulses", 333)],
            vec![change("flow-pulses", 151)],
            vec![change("offset", 1), change("offset", 1)],
            vec![change("flow-pulses", 147), change("offset", 675)],
            vec![change("buzzer", 1)],
        ] {
            assert!(state.sensors(&refused).is_err(), "{refused:?}");
        }
        state.settings = hex::encode(after.as_report());
        let undo = sensor_changes(&after, &unknown);
        assert!(state.sensors(&undo).is_err());
        state.previous_sensors = undo.clone();
        assert_eq!(state.sensors(&undo), Ok(unknown));
        state.alarms = Some(0x100);
        assert!(state.sensors(&undo).is_err());
    }

    #[test]
    fn a_flow_change_that_steers_the_pump_needs_its_confirmation_also_in_a_restore() {
        let (mut bytes, mut state) = sensor_state([0, 0x93, 0, 0, 0xff, 0xe7]);
        let edit = |changes: &[SettingChange], confirm_pump| {
            Edit::Sensors(PumpEdit {
                read: 1,
                changes: changes.to_vec(),
                confirm_pump,
            })
        };
        let virtual_flow = [change("flow-pulses", 0)];
        assert!(edit(&virtual_flow, false).apply(&state).is_ok());
        bytes[0x96] = 3;
        seal_report(&mut bytes);
        state.settings = hex::encode(&bytes);
        state.previous_sensors = vec![change("flow-pulses", 333)];
        state.original_sensors = vec![change("flow-pulses", 173), change("offset", 0)];
        for changes in [
            &virtual_flow[..],
            &[change("flow-correction", 1000)],
            &state.previous_sensors,
            &state.original_sensors,
        ] {
            assert!(edit(changes, false).apply(&state).is_err(), "{changes:?}");
            assert_eq!(edit(changes, true).apply(&state), state.sensors(changes));
            assert!(state.sensors(changes).is_ok());
        }
        assert!(edit(&[change("offset", 50)], false).apply(&state).is_ok());
    }

    #[test]
    fn an_older_service_still_restores_an_offset_on_its_own() {
        let (_, mut state) = sensor_state([0; 6]);
        state.previous = Some(-25);
        state.original = Some(0);
        state.use_offsets_only();
        assert_eq!(state.previous_sensors, [change("offset", -25)]);
        assert!(state.original_sensors.is_empty());
        assert_eq!(
            state.sensors(&state.previous_sensors),
            state.calibrated(-25)
        );
    }
}
