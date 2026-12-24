pub mod backup;
mod edit;
mod profile;
pub mod source;

use coldplate_proto::d5next::{
    ALARM_LIMIT_HIGHEST, AlarmField, Channel, DisplayField, FanField, Lowest, Mode,
    SETTINGS_REPORT_LEN, SWITCHABLE_ALARMS, Settings, Status,
};
use coldplate_proto::versions::FIRST_RUNNING;
use serde::{Deserialize, Serialize};

use crate::i18n::{tr, trf};
use crate::{SettingChange, hex};
pub use edit::*;
pub use profile::*;

pub const ALARM_LIMIT_MARGIN: i16 = 200;

pub fn alarm_changes(before: &Settings, after: &Settings) -> Vec<SettingChange> {
    AlarmField::ALL
        .into_iter()
        .filter(|field| field.get(before) != field.get(after))
        .map(|field| SettingChange {
            name: field.name().to_owned(),
            value: field.get(after),
        })
        .collect()
}

pub fn display_changes(before: &Settings, after: &Settings) -> Vec<SettingChange> {
    DisplayField::all()
        .filter(|field| field.get(before) != field.get(after))
        .map(|field| SettingChange {
            name: field.name(),
            value: field.get(after),
        })
        .collect()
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
    let changes: Vec<_> = FanField::all(channel)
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
        || matches!(saved.mode, Mode::PowerPreset | Mode::Flow)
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

fn no_alarm_state() -> String {
    tr(
        "The D5 NEXT did not report its alarm state. Read the pump again before changing the alarms.",
    )
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub firmware: u16,
    pub settings: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coolant: Option<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow: Option<u16>,
    #[serde(default)]
    pub fan_rpm: u16,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub previous_alarms: Vec<SettingChange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub original_alarms: Vec<SettingChange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub previous_display: Vec<SettingChange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub original_display: Vec<SettingChange>,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<Profile>,
}

impl Snapshot {
    pub fn new(status: &Status, settings: &Settings) -> Self {
        Self {
            firmware: status.firmware,
            settings: hex::encode(settings.as_report()),
            coolant: status.coolant_centidegrees,
            flow: status.flow_decilitres_per_hour,
            fan_rpm: status.fan.rpm,
            power_cycles: status.power_cycles,
            alarms: status.alarm_word,
            previous: None,
            original: None,
            previous_alarm_limit: None,
            original_alarm_limit: None,
            previous_alarms: Vec::new(),
            original_alarms: Vec::new(),
            previous_display: Vec::new(),
            original_display: Vec::new(),
            control_sources_checked: true,
            previous_fan: Vec::new(),
            original_fan: Vec::new(),
            previous_pump: Vec::new(),
            original_pump: Vec::new(),
            previous_lighting: None,
            original_lighting: None,
            profiles: Vec::new(),
        }
    }

    pub fn follow(&mut self, live: &Status) {
        self.coolant = live.coolant_centidegrees;
        self.flow = live.flow_decilitres_per_hour;
        self.fan_rpm = live.fan.rpm;
        self.alarms = live.alarm_word;
    }

    pub fn use_alarm_limits_only(&mut self) {
        let Some(current) = self.current() else {
            return;
        };
        let undo = |limit: Option<i16>| {
            limit
                .filter(|limit| *limit != current.alarm_coolant_limit_centidegrees())
                .map(|limit| SettingChange {
                    name: AlarmField::CoolantLimit.name().to_owned(),
                    value: limit.into(),
                })
                .into_iter()
                .collect()
        };
        self.previous_alarms = undo(self.previous_alarm_limit);
        self.original_alarms = undo(self.original_alarm_limit);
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

    pub fn lighting(&self, lighting: &Lighting) -> Result<Settings, String> {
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

    pub fn display(&self, changes: &[SettingChange]) -> Result<Settings, String> {
        let before = self.running()?;
        self.check_coolant(&before)?;
        let mut after = before.clone();
        let mut seen = std::collections::HashSet::new();
        for change in changes {
            let field = DisplayField::named(&change.name)?;
            if !seen.insert(field) {
                return Err(tr("A D5 NEXT display setting appears twice."));
            }
            after = after.with_display(field, change.value)?;
        }
        if before == after {
            return Err(tr("The D5 NEXT already has these display settings."));
        }
        Ok(after)
    }

    pub fn alarms(&self, changes: &[SettingChange]) -> Result<Settings, String> {
        let before = self.running()?;
        let mut after = before.clone();
        let mut seen = std::collections::HashSet::new();
        for change in changes {
            let field = AlarmField::named(&change.name)?;
            if !seen.insert(field) {
                return Err(tr("A D5 NEXT alarm setting appears twice."));
            }
            let stored = [&self.previous_alarms, &self.original_alarms]
                .into_iter()
                .any(|known| known.contains(change));
            after = if stored {
                after.restoring_alarm(field, change.value)?
            } else {
                after.with_alarm(field, change.value)?
            };
        }
        if before == after {
            return Err(tr("The D5 NEXT already has these alarm settings."));
        }
        self.check_alarms(&before, &after)?;
        Ok(after)
    }

    fn check_alarms(&self, before: &Settings, after: &Settings) -> Result<(), String> {
        let word = self.alarms.ok_or_else(no_alarm_state)?;
        if word & !SWITCHABLE_ALARMS != 0 {
            return Err(tr("Check the D5 NEXT alarms before changing settings."));
        }
        let starts = |field| !before.alarm_on(field) && after.alarm_on(field);
        let limit = after.alarm_coolant_limit_centidegrees();
        let stored = before.alarm_coolant_limit_centidegrees();
        if limit != stored {
            Self::check_alarm_margin(self.check_alarm_state(before)?, stored, limit)?;
        }
        if starts(AlarmField::Coolant) {
            let coolant = self.coolant.ok_or_else(|| {
                tr("Wait for a coolant temperature before changing the D5 NEXT settings.")
            })?;
            Self::check_alarm_margin(coolant, stored.max(limit), limit)?;
        }
        self.check_signal_alarms(before, after)
    }

    fn check_signal_alarms(&self, before: &Settings, after: &Settings) -> Result<(), String> {
        let starts = |field| !before.alarm_on(field) && after.alarm_on(field);
        let flow_limit = after.alarm_flow_limit_decilitres();
        let raised = flow_limit > before.alarm_flow_limit_decilitres();
        if (starts(AlarmField::Flow) || (after.alarm_on(AlarmField::Flow) && raised))
            && self.flow.is_none_or(|flow| flow < flow_limit)
        {
            return Err(match self.flow {
                None => tr("The D5 NEXT reports no flow, so the flow alarm would go off at once."),
                Some(_) => tr(
                    "The flow is below this limit, so the alarm would go off at once. Choose a lower limit.",
                ),
            });
        }
        if starts(AlarmField::Fan) && self.fan_rpm == 0 {
            return Err(tr(
                "The fan reports no speed, so the fan alarm would go off at once.",
            ));
        }
        Ok(())
    }

    pub fn check_written_alarms(
        &self,
        before: &Settings,
        after: &Settings,
        known: u32,
        before_save: bool,
    ) -> Result<(), String> {
        if self.alarms.ok_or_else(no_alarm_state)? & !known != 0 {
            return Err(tr("Check the D5 NEXT alarms before changing settings."));
        }
        let limit = after.alarm_coolant_limit_centidegrees();
        let stored = before.alarm_coolant_limit_centidegrees();
        if limit != stored {
            let coolant = self.check_alarm_state(after)?;
            if before_save {
                Self::check_alarm_margin(coolant, stored, limit)?;
            }
        }
        Ok(())
    }

    pub fn check_alarm_state(&self, active: &Settings) -> Result<i16, String> {
        self.alarms.ok_or_else(no_alarm_state)?;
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
    use coldplate_proto::octo::{Effect, Hsv};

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
        let rain = Effect::Rain.defaults(0, 0, 0);
        let lighting = Lighting::from(&before.with_lighting(true, 255, &rain).unwrap());
        let edit = Edit::Lighting(LightingEdit {
            read: 7,
            lighting: lighting.clone(),
        });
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
        assert!(state.lighting(&Lighting::from(&before)).is_err());
        state.firmware = 1;
        assert!(edit.apply(&state).is_err());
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
        assert_eq!(after.led_record().colours[0].value, 255);
        assert_eq!(Lighting::base_colour(&after, current), red);
        let mut faster = before.led_record();
        faster.parameters[0] += 1;
        for record in [Effect::Rain.defaults(1, 0, 6), faster] {
            let after = before.with_lighting(true, 204, &record).unwrap();
            assert!(Lighting::needs_record(&before, &after));
        }
    }

    #[test]
    fn an_older_window_changes_the_colour_but_not_the_effect() {
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[0x297] = 3;
        bytes[0x2ab] = 30;
        seal_report(&mut bytes);
        let before = Settings::from_report(&bytes).unwrap();
        let colour = r#"{"enabled":true,"brightness":90,"effect":3,"hue":1024,"saturation":200}"#;
        let after = serde_json::from_str::<Lighting>(colour)
            .unwrap()
            .apply_to(&before)
            .unwrap();
        bytes[0xed] = 90;
        bytes[0x2c2..0x2c5].copy_from_slice(&[4, 0, 200]);
        seal_report(&mut bytes);
        assert_eq!(after.as_report(), bytes);
        assert!(!Lighting::needs_record(&before, &after));
        let effect = serde_json::from_str::<Lighting>(&colour.replace("3,", "5,")).unwrap();
        assert!(effect.apply_to(&before).is_err());
        let short = Lighting {
            record: Some("05".to_owned()),
            ..Lighting::from(&before)
        };
        assert!(short.apply_to(&before).is_err());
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
        bytes[0xeb..0xed].copy_from_slice(&1000_u16.to_be_bytes());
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
            crate::Request::SetD5NextPump { query: 2, .. }
        ));
        for changes in [
            vec![],
            vec![change("power", 6000)],
            vec![change("mode", 4)],
            vec![change("mode", 3), change("flow", 499)],
            vec![change("flow", -1)],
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
        assert!(state.pump(&[change("mode", 3)]).is_ok());
        assert!(
            state
                .pump(&[change("mode", 3), change("flow", 1200)])
                .is_ok()
        );
        assert!(
            state
                .pump(&[change("mode", 2), change("curve1.temperature", 1900)])
                .is_ok()
        );
        bytes[0xeb..0xed].fill(0);
        seal_report(&mut bytes);
        let unset = Settings::from_report(&bytes).unwrap();
        state.settings = hex::encode(&bytes);
        let flowing = state
            .pump(&[change("mode", 3), change("flow", 1200)])
            .unwrap();
        state.settings = hex::encode(flowing.as_report());
        assert_eq!(state.pump(&pump_changes(&flowing, &unset)), Ok(unset));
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

    fn alarm_state(enable: u16, limit: i16) -> Snapshot {
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[0x320..0x322].copy_from_slice(&enable.to_be_bytes());
        bytes[0x322..0x324].copy_from_slice(&450_u16.to_be_bytes());
        bytes[0x324..0x326].copy_from_slice(&limit.to_be_bytes());
        seal_report(&mut bytes);
        let mut state = Snapshot::new(
            &Status {
                firmware: 1019,
                coolant_centidegrees: Some(3800),
                flow_decilitres_per_hour: Some(1200),
                alarm_word: Some(0),
                ..Default::default()
            },
            &Settings::from_report(&bytes).unwrap(),
        );
        state.fan_rpm = 900;
        state
    }

    fn alarm(name: &str, value: i32) -> SettingChange {
        SettingChange {
            name: name.to_owned(),
            value,
        }
    }

    #[test]
    fn a_written_alarm_page_stops_on_new_alarms_and_checks_the_margin_again() {
        let mut state = alarm_state(0, 4500);
        let before = state.current().unwrap();
        let lower = before.with_alarm_limit(4000).unwrap();
        state.settings = hex::encode(lower.as_report());
        assert!(state.check_written_alarms(&before, &lower, 0, true).is_ok());
        state.coolant = Some(3801);
        assert!(
            state
                .check_written_alarms(&before, &lower, 0, true)
                .is_err()
        );
        assert!(
            state
                .check_written_alarms(&before, &lower, 0, false)
                .is_ok()
        );
        state.coolant = Some(4000);
        assert!(
            state
                .check_written_alarms(&before, &lower, 0, false)
                .is_err()
        );
        let louder = before.with_alarm(AlarmField::Buzzer, 1).unwrap();
        assert!(
            state
                .check_written_alarms(&before, &louder, 0, true)
                .is_ok()
        );
        state.alarms = Some(0x100);
        assert!(
            state
                .check_written_alarms(&before, &louder, 0, true)
                .is_err()
        );
        assert!(
            state
                .check_written_alarms(&before, &louder, 0x100, true)
                .is_ok()
        );
        state.alarms = None;
        assert!(
            state
                .check_written_alarms(&before, &louder, 0, true)
                .is_err()
        );
    }

    #[test]
    fn a_coolant_limit_needs_a_clear_alarm_word_and_room_and_restores_only_known_values() {
        let mut state = alarm_state(0x8004, 4500);
        let settings = state.current().unwrap();
        let limit = |value| [alarm("coolant-limit", value)];
        assert_eq!(
            Edit::Alarms(
                AlarmLimit {
                    read: 3,
                    limit: 4000,
                    source: LimitSource::New,
                }
                .into()
            )
            .apply(&state),
            settings.with_alarm_limit(4000)
        );
        for refused in [3999, 4500, 499, 5001, 10_000, -1] {
            assert!(state.alarms(&limit(refused)).is_err(), "{refused}");
        }
        for (coolant, alarms) in [(None, Some(0)), (Some(3800), None), (Some(4500), Some(0))] {
            state.coolant = coolant;
            state.alarms = alarms;
            assert!(state.alarms(&limit(5000)).is_err());
        }
        state.coolant = Some(3800);
        state.alarms = Some(0x200);
        assert!(state.alarms(&limit(5000)).is_err());
        state.alarms = Some(0);
        assert!(state.alarms(&limit(6000)).is_err());
        state.previous_alarms = limit(6000).to_vec();
        state.original_alarms = limit(10_001).to_vec();
        assert_eq!(
            state.alarms(&limit(6000)),
            settings.restoring_alarm_limit(6000)
        );
        assert!(state.alarms(&limit(6100)).is_err());
        assert!(state.alarms(&limit(10_001)).is_err());
        let mut warm = alarm_state(0, 4900);
        warm.previous_alarms = limit(6000).to_vec();
        warm.coolant = Some(4801);
        assert!(warm.alarms(&limit(6000)).is_err());
        warm.coolant = Some(4800);
        assert!(warm.alarms(&limit(6000)).is_ok());
        state.firmware = 1;
        assert!(state.alarms(&limit(4000)).is_err());
        state.firmware = 1019;
        state.settings.replace_range(..2, "00");
        assert!(state.alarms(&limit(4000)).is_err());
    }

    #[test]
    fn an_alarm_that_would_go_off_at_once_stays_off_and_a_raised_one_can_be_silenced() {
        let mut state = alarm_state(0, 3900);
        let on = |name| [alarm(name, 1)];
        assert!(state.alarms(&on("coolant")).is_err());
        assert!(
            state
                .alarms(&[alarm("coolant", 1), alarm("coolant-limit", 4200)])
                .is_ok()
        );
        assert!(state.alarms(&on("flow")).is_ok());
        assert!(state.alarms(&on("fan")).is_ok());
        for flow in [None, Some(449)] {
            state.flow = flow;
            assert!(state.alarms(&on("flow")).is_err());
            assert!(state.alarms(&[alarm("flow-limit", 1500)]).is_ok());
        }
        state.flow = Some(449);
        assert!(
            state
                .alarms(&[alarm("flow", 1), alarm("flow-limit", 400)])
                .is_ok()
        );
        state.fan_rpm = 0;
        assert!(state.alarms(&on("fan")).is_err());
        for refused in [
            vec![],
            vec![alarm("flow", 0)],
            vec![alarm("buzzer", 1), alarm("buzzer", 1)],
            vec![alarm("speaker", 1)],
            vec![alarm("flow-limit", 3001)],
        ] {
            assert!(state.alarms(&refused).is_err(), "{refused:?}");
        }

        let mut raised = alarm_state(0xc00d, 4500);
        raised.alarms = Some(0x100);
        raised.flow = Some(0);
        assert!(raised.alarms(&[alarm("buzzer", 0)]).is_ok());
        assert!(raised.alarms(&[alarm("flow", 0)]).is_ok());
        assert!(raised.alarms(&[alarm("flow-limit", 300)]).is_ok());
        assert!(raised.alarms(&[alarm("flow-limit", 500)]).is_err());
        raised.alarms = Some(0x110);
        assert!(raised.alarms(&[alarm("buzzer", 0)]).is_err());
    }

    #[test]
    fn a_service_that_knows_only_the_coolant_limit_gets_and_restores_it() {
        let mut state = alarm_state(0, 4500);
        state.previous_alarm_limit = Some(6000);
        state.original_alarm_limit = Some(4500);
        state.use_alarm_limits_only();
        assert_eq!(state.previous_alarms, [alarm("coolant-limit", 6000)]);
        assert!(state.original_alarms.is_empty());
        assert!(state.alarms(&state.previous_alarms).is_ok());
        let page = |changes| PageEdit { read: 3, changes };
        for (limit, source) in [
            (6000, LimitSource::Previous),
            (4500, LimitSource::Original),
            (4000, LimitSource::New),
        ] {
            let edit = page(vec![alarm("coolant-limit", limit.into())]);
            let old = AlarmLimit {
                read: 3,
                limit,
                source,
            };
            assert_eq!(edit.only_alarm_limit(&state), Some(old));
            assert_eq!(PageEdit::from(old), edit);
        }
        for changes in [
            vec![],
            vec![alarm("buzzer", 1)],
            vec![alarm("coolant-limit", 4000), alarm("buzzer", 1)],
        ] {
            assert_eq!(page(changes).only_alarm_limit(&state), None);
        }
    }

    #[test]
    fn display_edits_can_turn_every_page_off_and_leave_everything_else_alone() {
        let mut state = alarm_state(0, 4500);
        let mut bytes = state.current().unwrap().as_report().to_vec();
        bytes[0x09] = 10;
        bytes[0x0d] = 1;
        for chart in 0..4 {
            bytes[0x1c + 4 * chart] = 10;
        }
        seal_report(&mut bytes);
        state.settings = hex::encode(&bytes);
        let before = state.current().unwrap();
        let after = state
            .display(&[alarm("page17", 1), alarm("page1", 0), alarm("rotate", 1)])
            .unwrap();
        assert_eq!(
            display_changes(&before, &after),
            [alarm("rotate", 1), alarm("page1", 0), alarm("page17", 1)]
        );
        for refused in [
            vec![],
            vec![alarm("rotate", 1), alarm("rotate", 1)],
            vec![alarm("page-time", 61)],
            vec![alarm("buzzer", 1)],
        ] {
            assert!(state.display(&refused).is_err(), "{refused:?}");
        }
        let blank = state.display(&[alarm("page1", 0)]).unwrap();
        state.settings = hex::encode(blank.as_report());
        assert_eq!(
            state.display(&display_changes(&blank, &before)).as_ref(),
            Ok(&before)
        );
        state.settings = hex::encode(after.as_report());
        assert_eq!(state.display(&display_changes(&after, &before)), Ok(before));
        state.alarms = Some(0x100);
        assert!(state.display(&[alarm("rotate", 0)]).is_err());
    }
}
