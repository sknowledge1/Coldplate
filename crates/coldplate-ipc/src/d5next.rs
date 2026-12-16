pub mod backup;
pub mod source;

use coldplate_proto::d5next::{
    ALARM_LIMIT_HIGHEST, Channel, FanField, Lowest, Mode, SETTINGS_REPORT_LEN, Settings, Status,
};
use coldplate_proto::octo::Hsv;
use coldplate_proto::versions::FIRST_RUNNING;
use serde::{Deserialize, Serialize};

use crate::i18n::{tr, trf};
use crate::{Request, SettingChange, hex};

pub const ALARM_LIMIT_MARGIN: i16 = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Calibration {
    pub read: u32,
    pub offset: i16,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LimitSource {
    #[default]
    New,
    Previous,
    Original,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlarmLimit {
    pub read: u32,
    pub limit: i16,
    pub source: LimitSource,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lighting {
    pub enabled: bool,
    pub brightness: u8,
    pub effect: u8,
    pub hue: u16,
    pub saturation: u8,
}

impl From<&Settings> for Lighting {
    fn from(settings: &Settings) -> Self {
        let colour = settings.led_colour();
        Self {
            enabled: settings.leds_enabled(),
            effect: settings.led_effect(),
            hue: colour.hue,
            saturation: colour.saturation,
            brightness: colour.value,
        }
    }
}

impl Lighting {
    pub fn colour(self) -> Hsv {
        Hsv {
            hue: self.hue,
            saturation: self.saturation,
            value: self.brightness,
        }
    }

    pub fn set_rgb(&mut self, red: u8, green: u8, blue: u8) {
        let colour = Hsv::from_rgb(red, green, blue);
        self.brightness = colour.value;
        if self.brightness != 0 {
            self.hue = colour.hue;
            self.saturation = colour.saturation;
        }
    }

    pub fn apply_to(self, before: &Settings) -> Result<Settings, String> {
        before.with_lighting(self.enabled, self.effect, self.colour())
    }

    pub fn recovery(before: &Settings, saved: &Settings) -> Option<Self> {
        let lighting = Self::from(saved);
        let after = lighting.apply_to(before).ok()?;
        (before != &after).then_some(lighting)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LightingEdit {
    pub read: u32,
    pub lighting: Lighting,
}

pub enum Edit {
    Lighting(LightingEdit),
    Calibration(Calibration),
    AlarmLimit(AlarmLimit),
    Fan(FanEdit),
    Pump(PumpEdit),
}

impl Edit {
    pub fn read(&self) -> u32 {
        match self {
            Self::Calibration(edit) => edit.read,
            Self::AlarmLimit(edit) => edit.read,
            Self::Lighting(edit) => edit.read,
            Self::Fan(edit) => edit.read,
            Self::Pump(edit) => edit.read,
        }
    }

    pub fn request(self, serial: String, query: u32) -> Request {
        match self {
            Self::Calibration(edit) => Request::CalibrateD5Next {
                serial,
                query,
                edit,
            },
            Self::AlarmLimit(edit) => Request::SetD5NextAlarmLimit {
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
        }
    }

    pub fn apply(&self, snapshot: &Snapshot) -> Result<Settings, String> {
        match self {
            Self::Calibration(edit) => snapshot.calibrated(edit.offset),
            Self::AlarmLimit(edit) => snapshot.alarm_limit(edit.limit, edit.source),
            Self::Lighting(edit) => snapshot.lighting(edit.lighting),
            Self::Fan(edit) if edit.confirm_fan => snapshot.fan(&edit.changes),
            Self::Fan(_) => Err(tr("Confirm that the D5 NEXT connector drives only a fan.")),
            Self::Pump(edit) if edit.confirm_pump => snapshot.pump(&edit.changes),
            Self::Pump(_) => Err(tr(
                "Confirm the pump change and the lowest output it allows.",
            )),
        }
    }
}

pub fn fan_changes(before: &Settings, after: &Settings) -> Vec<SettingChange> {
    control_changes(Channel::Fan, before, after).unwrap_or_default()
}

pub fn pump_changes(before: &Settings, after: &Settings) -> Vec<SettingChange> {
    control_changes(Channel::Pump, before, after).unwrap_or_default()
}

fn control_changes(
    channel: Channel,
    before: &Settings,
    after: &Settings,
) -> Option<Vec<SettingChange>> {
    let changes: Vec<_> = FanField::all()
        .filter_map(|field| {
            let value = field.get_on(channel, after);
            (field.get_on(channel, before) != value).then(|| SettingChange {
                name: field.name(),
                value,
            })
        })
        .collect();
    let saved = after.control(channel);
    (changes.is_empty()
        || saved.mode == Mode::PowerPreset
        || saved.source == before.control(channel).source)
        .then_some(changes)
}

pub fn lowest_cause(cause: Lowest) -> String {
    match cause {
        Lowest::Preset => tr("power preset"),
        // i18n: {0} is the number of a curve point, 1 to 16
        Lowest::Point(point) => trf("curve point {0}", &[&point.number()]),
        Lowest::Fallback => tr("fallback power"),
        Lowest::Minimum => tr("minimum power"),
        Lowest::Maximum => tr("maximum power"),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub firmware: u16,
    pub settings: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coolant: Option<i16>,
    #[serde(default)]
    pub power_cycles: u32,
    #[serde(default)]
    pub alarms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_alarm_limit: Option<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_alarm_limit: Option<i16>,
    #[serde(default)]
    pub control_sources_checked: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub previous_fan: Vec<SettingChange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub original_fan: Vec<SettingChange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub previous_pump: Vec<SettingChange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub original_pump: Vec<SettingChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_lighting: Option<Lighting>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_lighting: Option<Lighting>,
}

impl Snapshot {
    pub fn new(status: &Status, settings: &Settings) -> Self {
        Self {
            firmware: status.firmware,
            settings: hex::encode(settings.as_report()),
            coolant: status.coolant_centidegrees,
            power_cycles: status.power_cycles,
            alarms: status.alarm_word,
            previous: None,
            original: None,
            previous_alarm_limit: None,
            original_alarm_limit: None,
            control_sources_checked: true,
            previous_fan: Vec::new(),
            original_fan: Vec::new(),
            previous_pump: Vec::new(),
            original_pump: Vec::new(),
            previous_lighting: None,
            original_lighting: None,
        }
    }

    pub fn retain_verified_controls(&mut self) {
        if self.control_sources_checked {
            return;
        }
        if !self.restores_preset(Channel::Fan, &self.previous_fan) {
            self.previous_fan.clear();
        }
        if !self.restores_preset(Channel::Fan, &self.original_fan) {
            self.original_fan.clear();
        }
        if !self.restores_preset(Channel::Pump, &self.previous_pump) {
            self.previous_pump.clear();
        }
        if !self.restores_preset(Channel::Pump, &self.original_pump) {
            self.original_pump.clear();
        }
    }

    fn restores_preset(&self, channel: Channel, changes: &[SettingChange]) -> bool {
        !changes.is_empty()
            && self
                .control(channel, changes)
                .is_ok_and(|after| after.control(channel).mode == Mode::PowerPreset)
    }

    fn running(&self) -> Result<Settings, String> {
        if self.firmware < FIRST_RUNNING {
            return Err(tr("Wait for the D5 NEXT to finish starting."));
        }
        self.current()
            .ok_or_else(|| tr("Read the D5 NEXT settings again."))
    }

    pub fn lighting(&self, lighting: Lighting) -> Result<Settings, String> {
        let before = self.running()?;
        self.check_coolant(&before)?;
        let after = lighting.apply_to(&before)?;
        if before == after {
            return Err(tr("The D5 NEXT already has these lighting settings."));
        }
        Ok(after)
    }

    pub fn fan(&self, changes: &[SettingChange]) -> Result<Settings, String> {
        self.control(Channel::Fan, changes)
    }

    pub fn pump(&self, changes: &[SettingChange]) -> Result<Settings, String> {
        self.control(Channel::Pump, changes)
    }

    fn control(&self, channel: Channel, changes: &[SettingChange]) -> Result<Settings, String> {
        let mut settings = self.running()?;
        self.check_coolant(&settings)?;
        settings.check_control(channel)?;
        let mut seen = std::collections::HashSet::new();
        let mut changed = false;
        for change in changes {
            let field = FanField::named_on(channel, &change.name)?;
            if !seen.insert(field) {
                return Err(match channel {
                    Channel::Fan => tr("A D5 NEXT fan setting appears twice."),
                    Channel::Pump => tr("A D5 NEXT pump setting appears twice."),
                });
            }
            changed |= field.get_on(channel, &settings) != change.value;
            settings.set_control(channel, field, change.value)?;
        }
        if !changed {
            return Err(match channel {
                Channel::Fan => tr("The D5 NEXT fan already has these settings."),
                Channel::Pump => tr("The D5 NEXT pump already has these settings."),
            });
        }
        settings.check_control(channel)?;
        Ok(settings)
    }

    pub fn calibrated(&self, offset: i16) -> Result<Settings, String> {
        let settings = self.running()?;
        let before = settings.coolant_correction_centidegrees();
        let after = settings.with_offset(offset)?;
        if before == offset {
            return Err(tr("The D5 NEXT already has this offset."));
        }
        let coolant = self.check_coolant(&settings)?;
        let limit = settings.alarm_coolant_limit_centidegrees();
        let predicted = i32::from(coolant) + i32::from(offset) - i32::from(before);
        if settings.alarm_enable() & 4 != 0 && predicted >= i32::from(limit) {
            return Err(tr(
                "This offset could trigger the D5 NEXT coolant alarm. Choose a smaller offset.",
            ));
        }
        Ok(after)
    }

    pub fn alarm_limit(&self, limit: i16, source: LimitSource) -> Result<Settings, String> {
        let settings = self.running()?;
        let known = match source {
            LimitSource::New => None,
            LimitSource::Previous => Some(self.previous_alarm_limit),
            LimitSource::Original => Some(self.original_alarm_limit),
        };
        let after = match known {
            None => settings.with_alarm_limit(limit)?,
            Some(known) if known == Some(limit) => settings.restoring_alarm_limit(limit)?,
            Some(_) => return Err(tr("Read the D5 NEXT settings again.")),
        };
        let stored = settings.alarm_coolant_limit_centidegrees();
        if stored == limit {
            return Err(tr("The D5 NEXT already has this coolant alarm limit."));
        }
        Self::check_alarm_margin(self.check_alarm_state(&settings)?, stored, limit)?;
        Ok(after)
    }

    pub fn check_alarm_state(&self, active: &Settings) -> Result<i16, String> {
        if self.alarms.is_none() {
            return Err(tr(
                "The D5 NEXT did not report its alarm state. Read the pump again before changing the limit.",
            ));
        }
        let coolant = self.check_coolant(active)?;
        if coolant >= active.alarm_coolant_limit_centidegrees() {
            return Err(tr(
                "The coolant has reached the D5 NEXT alarm limit. Check cooling before making changes.",
            ));
        }
        Ok(coolant)
    }

    pub fn check_alarm_margin(coolant: i16, stored: i16, limit: i16) -> Result<(), String> {
        if i32::from(limit) - i32::from(coolant) < i32::from(ALARM_LIMIT_MARGIN) {
            return Err(tr(
                "Choose a D5 NEXT alarm limit at least 2 °C (3.6 °F) above the coolant temperature.",
            ));
        }
        if limit > stored
            && limit > ALARM_LIMIT_HIGHEST
            && coolant > ALARM_LIMIT_HIGHEST - ALARM_LIMIT_MARGIN
        {
            return Err(tr(
                "Wait until the coolant is at or below 48 °C (118.4 °F) before raising the limit above 50 °C (122 °F).",
            ));
        }
        Ok(())
    }

    pub fn check_coolant(&self, settings: &Settings) -> Result<i16, String> {
        let coolant = self.coolant.ok_or_else(|| {
            tr("Wait for a coolant temperature before changing the D5 NEXT settings.")
        })?;
        if self.alarms.is_some_and(|word| word != 0) {
            return Err(tr("Check the D5 NEXT alarms before changing settings."));
        }
        if settings.alarm_enable() & 4 != 0
            && coolant >= settings.alarm_coolant_limit_centidegrees()
        {
            return Err(tr(
                "The coolant has reached the D5 NEXT alarm limit. Check cooling before making changes.",
            ));
        }
        Ok(coolant)
    }

    pub fn current(&self) -> Option<Settings> {
        if self.settings.len() != 2 * SETTINGS_REPORT_LEN || self.firmware <= 1 {
            return None;
        }
        Settings::from_report(&hex::decode(&self.settings)?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::d5next::SETTINGS_REPORT_ID;

    #[test]
    fn lighting_writes_need_a_running_pump_and_a_real_change() {
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[663] = 1;
        seal_report(&mut bytes);
        let before = Settings::from_report(&bytes).unwrap();
        let mut state = Snapshot::new(
            &Status {
                firmware: 1019,
                ..Default::default()
            },
            &before,
        );
        let mut lighting = Lighting::from(&before);
        lighting.set_rgb(0, 0, 255);
        let edit = Edit::Lighting(LightingEdit { read: 7, lighting });
        assert!(edit.apply(&state).is_err());
        state.coolant = Some(3000);
        state.alarms = Some(16);
        assert!(edit.apply(&state).is_err());
        state.alarms = Some(0);
        let written = edit.apply(&state).unwrap();
        assert_eq!(Lighting::from(&written), lighting);
        assert_eq!(
            Lighting::recovery(&written, &before)
                .unwrap()
                .apply_to(&written)
                .unwrap(),
            before
        );
        assert!(state.lighting(Lighting::from(&before)).is_err());
        state.firmware = 1;
        assert!(edit.apply(&state).is_err());
    }

    #[test]
    fn earlier_services_can_offer_presets_but_cannot_verify_temperature_sources() {
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[0x96] = 1;
        bytes[0x9b..0x9d].copy_from_slice(&3200_i16.to_be_bytes());
        seal_report(&mut bytes);
        let settings = Settings::from_report(&bytes).unwrap();
        let mut state = Snapshot::new(
            &Status {
                firmware: 1019,
                coolant_centidegrees: Some(3000),
                alarm_word: Some(0),
                ..Default::default()
            },
            &settings,
        );
        let change = |name: &str, value| {
            vec![SettingChange {
                name: name.to_owned(),
                value,
            }]
        };
        state.original_fan = change("mode", 2);
        state.previous_fan = change("power", 3300);
        state.original_pump = change("mode", 0);
        state.previous_pump = change("power", 4500);
        let mut wire = serde_json::to_value(&state).unwrap();
        let mut checked: Snapshot = serde_json::from_value(wire.clone()).unwrap();
        checked.retain_verified_controls();
        assert_eq!(checked, state);

        wire.as_object_mut()
            .unwrap()
            .remove("control_sources_checked");
        let mut old: Snapshot = serde_json::from_value(wire).unwrap();
        old.retain_verified_controls();
        assert_eq!(old.previous_fan, state.previous_fan);
        assert!(old.original_fan.is_empty());
        assert_eq!(old.original_pump, state.original_pump);
        assert!(old.previous_pump.is_empty());
    }

    #[test]
    fn fan_writes_require_confirmation_and_reversible_settings() {
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[0x32..0x34].copy_from_slice(&10000_u16.to_be_bytes());
        seal_report(&mut bytes);
        let before = Settings::from_report(&bytes).unwrap();
        let mut state = Snapshot::new(
            &Status {
                firmware: 1019,
                coolant_centidegrees: Some(3000),
                ..Default::default()
            },
            &before,
        );
        let change = |name: &str, value| SettingChange {
            name: name.to_owned(),
            value,
        };
        let edit = |confirm_fan| {
            Edit::Fan(FanEdit {
                read: 1,
                confirm_fan,
                changes: vec![change("power", 4700), change("minimum-power", 2500)],
            })
        };
        assert!(edit(false).apply(&state).is_err());
        for changes in [
            vec![],
            vec![change("mode", 0)],
            vec![change("mode", 3)],
            vec![change("pump.power", 3200)],
            vec![change("source", 0)],
            vec![change("curve17.power", 42)],
            vec![change("power", 10001)],
            vec![change("fallback-power", -1)],
            vec![change("target-temperature", 15001)],
            vec![change("mode", 2)],
            vec![change("power", 1), change("power", 2)],
            vec![change("minimum-power", 6000), change("maximum-power", 5500)],
        ] {
            assert!(state.fan(&changes).is_err(), "{changes:?}");
        }
        let after = edit(true).apply(&state).unwrap();
        state.settings = hex::encode(after.as_report());
        let undo = fan_changes(&after, &before);
        assert_eq!(state.fan(&undo), Ok(before));
        state.alarms = Some(1);
        assert!(state.fan(&undo).is_err());
        state.alarms = None;
        state.coolant = None;
        assert!(state.fan(&undo).is_err());
    }

    #[test]
    fn pump_writes_require_confirmation_safe_state_and_reversible_settings() {
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[0x3b..0x3d].copy_from_slice(&10000_u16.to_be_bytes());
        bytes[0x32..0x34].copy_from_slice(&10000_u16.to_be_bytes());
        bytes[0x97..0x99].copy_from_slice(&6000_u16.to_be_bytes());
        for i in 0..16 {
            let at = 0xab + 2 * i;
            bytes[at..at + 2].copy_from_slice(&(2000 + 100 * i as u16).to_be_bytes());
        }
        bytes[0x99..0x9b].copy_from_slice(&9_u16.to_be_bytes());
        seal_report(&mut bytes);
        let before = Settings::from_report(&bytes).unwrap();
        let mut state = Snapshot::new(
            &Status {
                firmware: 1019,
                coolant_centidegrees: Some(3000),
                alarm_word: Some(0),
                ..Default::default()
            },
            &before,
        );
        let change = |name: &str, value| SettingChange {
            name: name.to_owned(),
            value,
        };
        let edit = |confirm_pump| {
            Edit::Pump(PumpEdit {
                read: 1,
                confirm_pump,
                changes: vec![change("minimum-power", 3500), change("power", 4700)],
            })
        };
        assert!(edit(false).apply(&state).is_err());
        assert!(matches!(
            edit(true).request("x".into(), 2),
            Request::SetD5NextPump { query: 2, .. }
        ));
        for changes in [
            vec![],
            vec![change("power", 6000)],
            vec![change("mode", 3)],
            vec![change("fan.power", 3200)],
            vec![change("source", 0)],
            vec![change("curve17.power", 42)],
            vec![change("power", 10001)],
            vec![change("fallback-power", -1)],
            vec![change("target-temperature", 15001)],
            vec![change("mode", 1)],
            vec![change("mode", 2)],
            vec![change("power", 1), change("power", 2)],
            vec![change("minimum-power", 6000), change("maximum-power", 5500)],
        ] {
            assert!(state.pump(&changes).is_err(), "{changes:?}");
        }
        let after = edit(true).apply(&state).unwrap();
        assert_eq!(fan_changes(&before, &after), vec![]);
        assert_eq!(
            pump_changes(&before, &after),
            vec![change("power", 4700), change("minimum-power", 3500)]
        );
        let mut expected = bytes;
        expected[0x39..0x3b].copy_from_slice(&3500_u16.to_be_bytes());
        expected[0x97..0x99].copy_from_slice(&4700_u16.to_be_bytes());
        seal_report(&mut expected);
        assert_eq!(after.as_report(), expected);
        state.settings = hex::encode(after.as_report());
        let undo = pump_changes(&after, &before);
        assert_eq!(state.pump(&undo), Ok(before));
        assert_eq!(pump_changes(&after, &state.fan(&undo).unwrap()), vec![]);
        state.alarms = Some(1);
        assert!(state.pump(&undo).is_err());
        state.alarms = Some(0);
        state.coolant = None;
        assert!(state.pump(&undo).is_err());
        state.coolant = Some(3000);
        bytes[0x99..0x9b].copy_from_slice(&0_u16.to_be_bytes());
        bytes[0xab..0xad].copy_from_slice(&3600_u16.to_be_bytes());
        seal_report(&mut bytes);
        state.settings = hex::encode(&bytes);
        assert!(state.pump(&[change("mode", 1)]).is_ok());
        assert!(state.pump(&[change("mode", 2)]).is_err());
        assert!(
            state
                .pump(&[change("mode", 2), change("curve1.temperature", 1900)])
                .is_ok()
        );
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
    fn alarm_limit_save_checks_the_margin_again_even_with_the_alarm_off() {
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[0x324..0x326].copy_from_slice(&4500_i16.to_be_bytes());
        seal_report(&mut bytes);
        let before = Settings::from_report(&bytes).unwrap();
        let lower = before.with_alarm_limit(4000).unwrap();
        let mut state = Snapshot::new(&Status::default(), &lower);
        state.coolant = Some(3800);
        assert!(state.check_alarm_state(&lower).is_err());
        state.alarms = Some(0);
        let coolant = state.check_alarm_state(&lower).unwrap();
        Snapshot::check_alarm_margin(coolant, 4500, 4000).unwrap();
        state.coolant = Some(3801);
        let coolant = state.check_alarm_state(&lower).unwrap();
        assert!(Snapshot::check_alarm_margin(coolant, 4500, 4000).is_err());
        state.coolant = Some(4000);
        assert!(state.check_alarm_state(&lower).is_err());
        let warmer = before.with_alarm_limit(5000).unwrap();
        state.coolant = Some(4500);
        assert!(state.check_alarm_state(&before).is_err());
        let coolant = state.check_alarm_state(&warmer).unwrap();
        Snapshot::check_alarm_margin(coolant, 4500, 5000).unwrap();
        assert!(Snapshot::check_alarm_margin(4801, 5000, 6000).is_err());
    }

    #[test]
    fn alarm_limit_needs_a_full_clear_alarm_word_room_above_the_coolant_and_a_known_restore() {
        let report = |enable: u16, limit: i16| {
            let mut bytes = [0; SETTINGS_REPORT_LEN];
            bytes[0] = SETTINGS_REPORT_ID;
            bytes[0x320..0x322].copy_from_slice(&enable.to_be_bytes());
            bytes[0x324..0x326].copy_from_slice(&limit.to_be_bytes());
            seal_report(&mut bytes);
            Settings::from_report(&bytes).unwrap()
        };
        let settings = report(0x8004, 4500);
        let mut snapshot = Snapshot::new(&Status::default(), &settings);
        snapshot.firmware = 1019;
        snapshot.coolant = Some(3800);
        let new = |limit| {
            Edit::AlarmLimit(AlarmLimit {
                read: 3,
                limit,
                source: LimitSource::New,
            })
        };
        assert!(new(4000).apply(&snapshot).is_err());
        snapshot.alarms = Some(0);
        assert!(new(3999).apply(&snapshot).is_err());
        assert_eq!(new(4000).apply(&snapshot), settings.with_alarm_limit(4000));
        assert_eq!(
            snapshot.alarm_limit(5000, LimitSource::New),
            settings.with_alarm_limit(5000)
        );
        for refused in [4500, 499, 5001, 10_000, -1] {
            assert!(
                snapshot.alarm_limit(refused, LimitSource::New).is_err(),
                "{refused}"
            );
        }
        snapshot.coolant = None;
        assert!(snapshot.alarm_limit(5000, LimitSource::New).is_err());
        snapshot.coolant = Some(3800);
        snapshot.alarms = Some(0x200);
        assert!(snapshot.alarm_limit(5000, LimitSource::New).is_err());
        snapshot.alarms = Some(0);
        snapshot.coolant = Some(4500);
        assert!(snapshot.alarm_limit(5000, LimitSource::New).is_err());
        let silent = report(0, 4500);
        snapshot.settings = hex::encode(silent.as_report());
        assert!(snapshot.alarm_limit(5000, LimitSource::New).is_err());
        snapshot.coolant = Some(4300);
        assert!(snapshot.alarm_limit(4499, LimitSource::New).is_err());
        assert_eq!(
            snapshot.alarm_limit(4600, LimitSource::New),
            silent.with_alarm_limit(4600)
        );
        snapshot.coolant = Some(3000);
        for source in [LimitSource::Previous, LimitSource::Original] {
            assert!(snapshot.alarm_limit(6000, source).is_err());
        }
        snapshot.previous_alarm_limit = Some(6000);
        snapshot.original_alarm_limit = Some(10_001);
        assert!(snapshot.alarm_limit(6000, LimitSource::New).is_err());
        assert!(snapshot.alarm_limit(6100, LimitSource::Previous).is_err());
        assert!(snapshot.alarm_limit(6000, LimitSource::Original).is_err());
        assert!(snapshot.alarm_limit(10_001, LimitSource::Original).is_err());
        assert_eq!(
            snapshot.alarm_limit(6000, LimitSource::Previous),
            silent.restoring_alarm_limit(6000)
        );
        snapshot.original_alarm_limit = Some(7000);
        assert_eq!(
            snapshot.alarm_limit(7000, LimitSource::Original),
            silent.restoring_alarm_limit(7000)
        );
        snapshot.alarms = None;
        assert!(snapshot.alarm_limit(6000, LimitSource::Previous).is_err());
        snapshot.alarms = Some(0);
        let warm = report(0, 4900);
        snapshot.settings = hex::encode(warm.as_report());
        snapshot.coolant = Some(4801);
        assert!(snapshot.alarm_limit(6000, LimitSource::Previous).is_err());
        snapshot.coolant = Some(4800);
        assert_eq!(
            snapshot.alarm_limit(6000, LimitSource::Previous),
            warm.restoring_alarm_limit(6000)
        );
        let high = report(0x8004, 8000);
        snapshot.settings = hex::encode(high.as_report());
        snapshot.coolant = Some(4900);
        assert_eq!(
            snapshot.alarm_limit(6000, LimitSource::Previous),
            high.restoring_alarm_limit(6000)
        );
        assert!(snapshot.alarm_limit(5000, LimitSource::New).is_err());
        snapshot.coolant = Some(3000);
        assert_eq!(
            snapshot.alarm_limit(4000, LimitSource::New),
            high.with_alarm_limit(4000)
        );
        snapshot.previous_alarm_limit = Some(3100);
        assert!(snapshot.alarm_limit(3100, LimitSource::Previous).is_err());
        snapshot.firmware = 1;
        assert!(snapshot.alarm_limit(4000, LimitSource::New).is_err());
        snapshot.firmware = 1019;
        snapshot.settings.replace_range(..2, "00");
        assert!(snapshot.alarm_limit(4000, LimitSource::New).is_err());
    }
}
