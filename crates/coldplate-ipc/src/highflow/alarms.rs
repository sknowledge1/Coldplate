use coldplate_proto::highflow::{Alarm, Risk, Setting, Settings, Status};
use serde::{Deserialize, Serialize};

use super::{Edit, Section, apply, section};
use crate::i18n::{tr, trf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlarmSample {
    pub value: Option<i32>,
    pub reported: bool,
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
        AlarmSample { value, reported }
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
    if !before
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
        && (changed(enabled)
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

pub(super) fn check_limits(before: &Settings, after: &Settings) -> Result<(), String> {
    if !Setting::SignalOutput.accepts(before.get(Setting::SignalOutput)) {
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

impl Edit {
    pub fn approved(
        &self,
        before: &Settings,
        readings: Option<&[AlarmSample; 4]>,
    ) -> Result<Settings, String> {
        let after = apply(before, &self.changes)?;
        let required = alarm_review(before, &after);
        if self.alarm_review != required {
            return Err(tr(
                "Review the alarm actions and confirm the signal output before applying this change.",
            ));
        }
        if required.is_some() {
            check_alarms(
                before,
                &after,
                readings.ok_or_else(|| tr("Read the high flow NEXT again to check its alarms."))?,
            )?;
        }
        Ok(after)
    }
}
