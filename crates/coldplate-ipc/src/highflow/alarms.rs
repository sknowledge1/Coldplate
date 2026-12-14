use coldplate_proto::highflow::{
    Alarm, AlarmRisk, Risk, Setting, Settings, Status, alarms_firing_at_once,
};
use serde::{Deserialize, Serialize};

use super::{Section, section};
use crate::i18n::{tr, trf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlarmSample {
    pub value: Option<i32>,
    pub reported: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_flow: Option<i32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub second_flow_missing: bool,
}

pub fn samples(status: &Status) -> [AlarmSample; 4] {
    Alarm::ALL.map(|alarm| {
        let (value, reported) = match alarm {
            Alarm::Flow => (
                status.flow_decilitres_per_hour.map(i32::from),
                status.alarms.flow(),
            ),
            Alarm::Internal => (
                status.internal.map(|t| i32::from(t.0)),
                status.alarms.internal(),
            ),
            Alarm::External => (
                status.external.map(|t| i32::from(t.0)),
                status.alarms.external(),
            ),
            Alarm::WaterQuality => (
                status.water_quality_centipercent.map(i32::from),
                status.alarms.water_quality(),
            ),
        };
        let second_flow = status
            .second_flow_decilitres_per_hour
            .map(i32::from)
            .filter(|&second| alarm == Alarm::Flow && Some(second) != value);
        AlarmSample {
            value,
            reported,
            second_flow,
            second_flow_missing: alarm == Alarm::Flow
                && value.is_some()
                && status.second_flow_decilitres_per_hour.is_none(),
        }
    })
}

pub fn alarm_name(alarm: Alarm) -> String {
    match alarm {
        Alarm::Flow => tr("Flow"),
        Alarm::Internal => tr("Coolant temperature"),
        Alarm::External => tr("External temperature"),
        Alarm::WaterQuality => tr("Water quality"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AlarmReview {
    OutputChecked,
    SignalDisconnected,
}

pub fn alarm_review(before: &Settings, after: &Settings) -> Option<AlarmReview> {
    if !before.standby_affects_alarms(after)
        && !before
            .differences(after)
            .iter()
            .any(|d| section(d.setting) == Some(Section::Alarms))
    {
        return None;
    }
    let output = before
        .risks(after)
        .iter()
        .any(|risk| matches!(risk, Risk::SignalOutput { .. } | Risk::AlarmInPowerMode(_)))
        || before.get(Setting::AlarmStopSignal) != 0
        || after.get(Setting::AlarmStopSignal) != 0;
    Some(if output {
        AlarmReview::SignalDisconnected
    } else {
        AlarmReview::OutputChecked
    })
}

fn check_reading(before: &Settings, after: &Settings, alarm: Alarm) -> bool {
    let enabled = Setting::Alarm(alarm);
    let changed = |s| before.get(s) != after.get(s);
    after.get(enabled) != 0
        && (before.standby_affects_alarms(after)
            || changed(enabled)
            || changed(Setting::AlarmLimit(alarm))
            || changed(Setting::SignalOutput)
            || changed(Setting::AlarmStartupDelay)
            || [
                Setting::AlarmBuzzer,
                Setting::AlarmBlinkLed,
                Setting::AlarmStopSignal,
            ]
            .into_iter()
            .any(|s| changed(s) && after.get(s) != 0))
}

pub fn check_flow_calibration(before: &Settings, after: &Settings) -> Result<(), String> {
    let alarm = Setting::Alarm(Alarm::Flow);
    if (before.get(alarm) != 0 || after.get(alarm) != 0)
        && before.differences(after).iter().any(|d| {
            matches!(
                d.setting,
                Setting::Coolant
                    | Setting::Connector
                    | Setting::CalibrationRate(_)
                    | Setting::CalibrationCorrection(_)
            )
        })
    {
        if before.get(alarm) != after.get(alarm) {
            // i18n: coldplatectl highflow set or a raw restore changes the flow alarm switch and the calibration together
            return Err(tr(
                "Change the flow alarm separately. It must be off before and after calibrating the flow.",
            ));
        }
        return Err(tr(
            "The flow alarm is on. Coldplate cannot predict the flow after calibration or whether the alarm would trip.",
        ));
    }
    Ok(())
}

pub fn check_limits(before: &Settings, after: &Settings) -> Result<(), String> {
    if !Setting::SignalOutput.accepts(before.get(Setting::SignalOutput))
        || !Setting::SignalOutput.accepts(after.get(Setting::SignalOutput))
    {
        return Err(tr(
            "Coldplate cannot tell what this signal output does. Alarm changes are unavailable.",
        ));
    }
    for alarm in Alarm::ALL {
        let limit = Setting::AlarmLimit(alarm);
        if check_reading(before, after, alarm) && !limit.accepts(after.get(limit)) {
            return Err(trf(
                "The {0} limit is outside the range Coldplate knows.",
                &[&alarm_name(alarm)],
            ));
        }
    }
    Ok(())
}

pub fn check_alarms(
    before: &Settings,
    after: &Settings,
    readings: &[AlarmSample; 4],
) -> Result<(), String> {
    for (alarm, sample) in Alarm::ALL.into_iter().zip(readings) {
        if !check_reading(before, after, alarm) {
            continue;
        }
        let Some(value) = sample.value else {
            return Err(trf(
                "{0} has no reading. This change could trigger an alarm immediately.",
                &[&alarm_name(alarm)],
            ));
        };
        let setting = Setting::AlarmLimit(alarm);
        let limit = after.get(setting);
        if alarm == Alarm::Flow {
            if sample.second_flow_missing {
                return Err(AlarmRisk::NoSecondFlow.to_string());
            }
            if let Some(second) = sample.second_flow
                && let Some(conflict) = AlarmRisk::flow_conflict(value, second, limit)
            {
                return Err(conflict.to_string());
            }
        }
        let crossed = if alarm.fires_below() {
            value < limit
        } else {
            value > limit
        };
        if crossed {
            return Err(trf(
                "{0} would trigger an alarm immediately. The reading is {1} {2} and the limit is {3} {2}.",
                &[
                    &alarm_name(alarm),
                    &setting.format(value),
                    &setting.unit(),
                    &setting.format(limit),
                ],
            ));
        }
    }
    Ok(())
}

pub fn check_status(before: &Settings, after: &Settings, status: &Status) -> Result<(), String> {
    check_alarms(before, after, &samples(status))?;
    if !alarms_firing_at_once(before, after, status).is_empty() {
        return Err(tr(
            "The new calibration could trigger an alarm or the reading is missing. Nothing was written.",
        ));
    }
    Ok(())
}
