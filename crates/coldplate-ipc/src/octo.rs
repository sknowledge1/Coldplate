use coldplate_proto::octo::{
    AlarmRisk, Fan, FanMode, Names, Setting, Settings, Status, TemperatureSensor,
    alarms_raised_at_once,
};
use serde::{Deserialize, Serialize};

use crate::{
    CHANGED_NOTICE_SINCE, ChangedNotice, DeviceInfo, OCTO_EDIT_REVIEW_SINCE,
    OCTO_OFFSET_REVIEW_SINCE, PumpFloor, Request, SettingChange, ShownNotice, hex,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Review {
    pub device: DeviceInfo,
    pub settings: String,
    pub names: String,
}

impl Review {
    pub fn new(device: &DeviceInfo, settings: &Settings, names: &Names) -> Self {
        Self {
            device: device.clone(),
            settings: hex::encode(settings.as_report()),
            names: hex::encode(names.as_report()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "kebab-case"
)]
pub enum Change {
    Import {
        settings: String,
        names: Option<String>,
        lower: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        floors: Vec<PumpFloor>,
        alarms: Vec<Alarm>,
    },
    Restore {
        settings: String,
        force: bool,
        alarm_now: bool,
    },
    Rename {
        changes: Vec<(String, String)>,
    },
    RetrySave,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Alarm {
    NoReading,
    Temperature(usize, bool),
    Flow,
    Fan(usize),
    FanStill(usize),
    Acts(i32, usize),
    OnNow,
    OnOnceClear(usize),
}

impl From<&AlarmRisk> for Alarm {
    fn from(risk: &AlarmRisk) -> Self {
        match *risk {
            AlarmRisk::NoReading => Self::NoReading,
            AlarmRisk::Temperature {
                sensor, reading, ..
            } => Self::Temperature(sensor.number(), reading.is_some()),
            AlarmRisk::Flow { .. } => Self::Flow,
            AlarmRisk::Fan(fan) => Self::Fan(fan.number()),
            AlarmRisk::FanStill(fan) => Self::FanStill(fan.number()),
            AlarmRisk::Acts { mode, raised } => Self::Acts(mode, raised),
            AlarmRisk::OnNow => Self::OnNow,
            AlarmRisk::OnOnceClear { raised } => Self::OnOnceClear(raised),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditReview {
    pub before: Review,
    pub after: String,
    pub marks: Vec<Option<bool>>,
    pub pumps: Vec<usize>,
    pub alarms: Vec<Alarm>,
}

impl EditReview {
    pub fn new(
        device: &DeviceInfo,
        before: &Settings,
        after: &Settings,
        names: &Names,
        marks: &[Option<bool>],
        status: Option<&Status>,
    ) -> Self {
        let changes = touched(before, after);
        let pumps = crate::pumps::Marks::new(before, names, marks)
            .pumps(None)
            .into_iter()
            .filter(|&pump| {
                crate::pumps::chain(before, pump)
                    .iter()
                    .any(|fan| changes.contains(fan))
            })
            .map(Fan::number)
            .collect();
        let alarms = alarms_raised_at_once(before, after, status)
            .iter()
            .map(Alarm::from)
            .collect();
        Self {
            before: Review::new(device, before, names),
            after: hex::encode(after.as_report()),
            marks: marks.to_vec(),
            pumps,
            alarms,
        }
    }

    pub fn needed(&self) -> bool {
        !self.pumps.is_empty() || !self.alarms.is_empty()
    }

    pub fn unasked(self, changes: Vec<SettingChange>) -> Request {
        if self.pumps.is_empty() || !self.alarms.is_empty() {
            return Request::SetSettings { changes };
        }
        Request::EditOcto {
            changes,
            review: Box::new(self),
        }
    }

    pub fn since(&self, before: &Settings, after: &Settings) -> u32 {
        let edited = edited(before, after);
        let by_an_edit = |pump: Fan| {
            crate::pumps::chain(before, pump)
                .iter()
                .any(|fan| edited.contains(fan))
        };
        let mut pumps = self.pumps.iter().copied().filter_map(Fan::from_number);
        if pumps.all(by_an_edit) {
            OCTO_EDIT_REVIEW_SINCE
        } else {
            OCTO_OFFSET_REVIEW_SINCE
        }
    }
}

pub fn fan_of(setting: Setting) -> Option<Fan> {
    match setting {
        Setting::HoldMinimumPower(fan)
        | Setting::StartBoost(fan)
        | Setting::MinimumPower(fan)
        | Setting::MaximumPower(fan)
        | Setting::FallbackPower(fan)
        | Setting::ChartMaximumSpeed(fan)
        | Setting::Mode(fan)
        | Setting::PowerPreset(fan)
        | Setting::Source(fan)
        | Setting::TargetTemperature(fan)
        | Setting::FactorP(fan)
        | Setting::FactorI(fan)
        | Setting::FactorD(fan)
        | Setting::ResetTime(fan)
        | Setting::Hysteresis(fan)
        | Setting::StartupTemperature(fan)
        | Setting::CurveTemperature(fan, _)
        | Setting::CurvePower(fan, _)
        | Setting::FanSpeedAlarm(fan) => Some(fan),
        _ => None,
    }
}

fn steered_by_offsets(before: &Settings, after: &Settings) -> Vec<Fan> {
    let moved = |fan: Fan| {
        let sensor = usize::try_from(after.get(Setting::Source(fan)))
            .ok()
            .and_then(TemperatureSensor::new);
        matches!(after.mode(fan), FanMode::TargetTemperature | FanMode::Curve)
            && sensor.is_some_and(|sensor| {
                let offset = Setting::TemperatureOffset(sensor);
                before.get(offset) != after.get(offset)
            })
    };
    Fan::all().filter(|&fan| moved(fan)).collect()
}

fn edited(before: &Settings, after: &Settings) -> Vec<Fan> {
    let mut fans: Vec<Fan> = before
        .differences(after)
        .iter()
        .filter_map(|difference| fan_of(difference.setting))
        .collect();
    fans.dedup();
    fans
}

pub fn touched(before: &Settings, after: &Settings) -> Vec<Fan> {
    let mut fans = edited(before, after);
    for fan in steered_by_offsets(before, after) {
        if !fans.contains(&fan) {
            fans.push(fan);
        }
    }
    fans
}

pub fn shown_notice(protocol: u32, serial: &str, notice: &ChangedNotice) -> Option<ShownNotice> {
    (protocol >= CHANGED_NOTICE_SINCE).then(|| ShownNotice {
        serial: serial.to_string(),
        notice: notice.clone(),
    })
}

pub fn keep_settings(protocol: u32, serial: &str, notice: &ChangedNotice) -> Request {
    Request::KeepDeviceSettings {
        shown: shown_notice(protocol, serial, notice),
    }
}

pub fn put_profile_back(
    protocol: u32,
    serial: &str,
    notice: &ChangedNotice,
    alarm_now: bool,
) -> Request {
    Request::SwitchProfile {
        profile: notice.profile,
        alarm_now,
        put_back: shown_notice(protocol, serial, notice),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PumpFloor;

    fn notice() -> ChangedNotice {
        ChangedNotice {
            restarted: true,
            profile: 2,
            differences: 3,
            pumps: vec![PumpFloor {
                fan: 7,
                lowest: 2000,
                kept: 3000,
            }],
            firmware: None,
            last: false,
            lowers: Vec::new(),
            tops: Vec::new(),
        }
    }

    #[test]
    fn the_answers_to_changed_settings_name_the_question_shown_from_protocol_54() {
        let shown = Some(ShownNotice {
            serial: "12345-00042".into(),
            notice: notice(),
        });
        assert_eq!(
            keep_settings(CHANGED_NOTICE_SINCE, "12345-00042", &notice()),
            Request::KeepDeviceSettings {
                shown: shown.clone()
            }
        );
        assert_eq!(
            put_profile_back(CHANGED_NOTICE_SINCE, "12345-00042", &notice(), true),
            Request::SwitchProfile {
                profile: 2,
                alarm_now: true,
                put_back: shown
            }
        );
        let older = CHANGED_NOTICE_SINCE - 1;
        for (request, bytes) in [
            (
                keep_settings(older, "12345-00042", &notice()),
                r#"{"type":"keep-device-settings"}"#,
            ),
            (
                put_profile_back(older, "12345-00042", &notice(), false),
                r#"{"type":"switch-profile","profile":2}"#,
            ),
        ] {
            assert_eq!(serde_json::to_string(&request).unwrap(), bytes);
            assert_eq!(serde_json::from_str::<Request>(bytes).unwrap(), request);
        }
    }
}
