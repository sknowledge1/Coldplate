// Parts of this file are derived from aqdctl (https://github.com/detrophy/aqdctl,
// commit 7283d18), Copyright (C) 2026 detrophy, licensed GPL-3.0-or-later.

use std::fmt;

use super::setting::{
    ALARM_ACTIONS, Alarm, Layout, SIGNAL_OUTPUT, STANDBY, Setting, SignalOutput, USB_SPEC_LIMIT,
    strip_leds,
};
use super::{
    CalibrationPoint, LedController, Page, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, Status,
};
use crate::checksum::{report_checksum_is_valid, seal_report};
use crate::octo::LedField;

const STRUCTURE_VERSION: u16 = 1;
const STRUCTURE_VERSION_OFFSET: usize = 0x01;
const IN_STANDBY_SWITCHES: u8 = 0xF0;
const STANDBY_FOR_ALARMS: [Setting; 3] = [
    Setting::StandbyWhenUsbDisconnected,
    Setting::StandbyOnUsbSuspend,
    Setting::StandbyAlarmsOff,
];
const ALARM_STANDBY_SWITCHES: [Setting; 4] = [
    Setting::StandbyWhenUsbDisconnected,
    Setting::StandbyOnUsbSuspend,
    Setting::StandbyWithoutAquabus,
    Setting::StandbyAlarmsOff,
];

#[derive(Clone, PartialEq, Eq)]
pub struct Settings {
    report: Vec<u8>,
}

impl fmt::Debug for Settings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Settings").finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsError {
    WrongLength { expected: usize, found: usize },
    WrongReportId { expected: u8, found: u8 },
    WrongChecksum,
    UnknownStructure { found: u16 },
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongLength { expected, found } => write!(
                f,
                "expected a high flow NEXT settings report of {expected} bytes, found {found}"
            ),
            Self::WrongReportId { expected, found } => {
                write!(f, "expected report ID {expected:#04x}, found {found:#04x}")
            }
            Self::WrongChecksum => f.write_str("the settings report has a wrong checksum"),
            Self::UnknownStructure { found } => write!(
                f,
                "the settings report starts with {found:#06x} where {STRUCTURE_VERSION:#06x} \
                 was expected, so its layout may differ from the one Coldplate knows"
            ),
        }
    }
}

impl std::error::Error for SettingsError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValueError {
    pub setting: Setting,
    pub value: i32,
}

impl fmt::Display for ValueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} cannot be set to {}", self.setting, self.value)
    }
}

impl std::error::Error for ValueError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Difference {
    pub setting: Setting,
    pub from: i32,
    pub to: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    NoPage,
    UsbCurrentWithoutPermission,
    WaterQualityPoints,
    CalibrationRatesNotRising,
    LedsBeyondStrip(LedController),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoPage => f.write_str("the display needs at least one page"),
            Self::UsbCurrentWithoutPermission => {
                f.write_str("a USB current above 500 mA needs system.usb-over-limit=on")
            }
            Self::WaterQualityPoints => {
                f.write_str("water-quality.full-at must be below water-quality.zero-at")
            }
            Self::CalibrationRatesNotRising => {
                f.write_str("the flow rates of flow.point1 to flow.point10 must rise")
            }
            Self::LedsBeyondStrip(controller) => write!(
                f,
                "the LEDs of rgbpx.led{} reach beyond the end of their strip",
                controller.number()
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Risk {
    SignalOutput { from: i32, to: i32 },
    AlarmInPowerMode(SignalOutput),
    UsbCurrent(i32),
    FlowAlarmWithComputerOff,
    StandbyWithoutAquabus { in_standby: u8 },
}

fn mode_name(code: i32) -> String {
    SignalOutput::from_code(code).map_or_else(|| format!("mode {code}"), |mode| mode.key().into())
}

impl fmt::Display for Risk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::SignalOutput { from, to } => {
                write!(
                    f,
                    "The signal output changes from {} to {}",
                    mode_name(from),
                    mode_name(to)
                )?;
                if let Some(mode) = SignalOutput::from_code(to) {
                    write!(f, ": {}", mode.description())?;
                }
                f.write_str(".")?;
                match SignalOutput::from_code(from) {
                    Some(SignalOutput::OffDuringAlarm)
                        if matches!(
                            SignalOutput::from_code(to),
                            Some(SignalOutput::PowerSwitch | SignalOutput::OnDuringAlarm)
                        ) =>
                    {
                        f.write_str(
                            " Leaving off-during-alarm switches the output off outside alarms, \
                             so an add-on that cuts the power when the signal goes away cuts it \
                             at once.",
                        )?;
                    }
                    Some(SignalOutput::OffDuringAlarm) => f.write_str(
                        " Leaving off-during-alarm replaces the steady signal with a pulse \
                         signal; how an add-on that cuts the power answers that is not known.",
                    )?,
                    Some(mode) if mode.can_cut_power() => write!(
                        f,
                        " Leaving {} changes what an add-on on the output receives.",
                        mode.key()
                    )?,
                    _ => {}
                }
                f.write_str(" The device cannot tell what is connected to its signal output.")
            }
            Self::AlarmInPowerMode(mode) => write!(
                f,
                "The signal output is in {} mode: {}. Changing an alarm setting changes when \
                 the output acts on the computer's power.",
                mode.key(),
                mode.description()
            ),
            Self::UsbCurrent(milliamps) => write!(
                f,
                "A USB current limit of {milliamps} mA goes beyond the 500 mA of USB 2.0 and \
                 can damage the USB header of the mainboard. An external power supply for the \
                 LEDs is the safer way."
            ),
            Self::FlowAlarmWithComputerOff => f.write_str(
                "The flow alarm is on, while standby is not allowed when USB is disconnected or \
                 suspended, or alarms are watched in standby. With the computer off and its pump \
                 stopped, the flow is 0, so the device may then raise the flow alarm: buzzer, LED \
                 or signal output. Allowing standby has its own risk: whether the device goes to \
                 standby while Linux runs, and stops watching alarms, is not known.",
            ),
            Self::StandbyWithoutAquabus { in_standby } => {
                f.write_str(
                    "system.standby.without-aquabus allows standby whenever no aquabus is \
                     connected, and the device cannot tell Coldplate whether one is.",
                )?;
                let switches: Vec<&str> = [
                    (0x10, "alarms are not watched"),
                    (0x20, "the display is off"),
                    (0x40, "the LEDs are off"),
                    (0x80, "the volume counter stops"),
                ]
                .into_iter()
                .filter_map(|(bit, text)| (in_standby & bit != 0).then_some(text))
                .collect();
                if switches.is_empty() {
                    Ok(())
                } else {
                    write!(f, " In standby, as set: {}.", switches.join(", "))
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlarmRisk {
    NoReading(Alarm),
    Crossed {
        alarm: Alarm,
        reading: i32,
        limit: i32,
    },
}

impl fmt::Display for AlarmRisk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::NoReading(alarm) => write!(
                f,
                "The {} alarm would be raised at once: its sensor reads nothing.",
                alarm.key()
            ),
            Self::Crossed {
                alarm,
                reading,
                limit,
            } => {
                let setting = Setting::AlarmLimit(alarm);
                let unit = setting.unit();
                write!(
                    f,
                    "The {} alarm would be raised at once: it will read {} {unit}, {} its limit \
                     of {} {unit}.",
                    alarm.key(),
                    setting.format(reading),
                    if alarm.fires_below() {
                        "below"
                    } else {
                        "above"
                    },
                    setting.format(limit)
                )
            }
        }
    }
}

impl Settings {
    pub fn from_report(report: &[u8]) -> Result<Self, SettingsError> {
        if report.len() != SETTINGS_REPORT_LEN {
            return Err(SettingsError::WrongLength {
                expected: SETTINGS_REPORT_LEN,
                found: report.len(),
            });
        }
        if report[0] != SETTINGS_REPORT_ID {
            return Err(SettingsError::WrongReportId {
                expected: SETTINGS_REPORT_ID,
                found: report[0],
            });
        }
        if !report_checksum_is_valid(report) {
            return Err(SettingsError::WrongChecksum);
        }
        let structure = u16::from_be_bytes([
            report[STRUCTURE_VERSION_OFFSET],
            report[STRUCTURE_VERSION_OFFSET + 1],
        ]);
        if structure != STRUCTURE_VERSION {
            return Err(SettingsError::UnknownStructure { found: structure });
        }
        Ok(Self {
            report: report.to_vec(),
        })
    }

    pub fn as_report(&self) -> &[u8] {
        &self.report
    }

    pub fn get(&self, setting: Setting) -> i32 {
        let report = &self.report;
        let word = |offset: usize| u16::from_be_bytes([report[offset], report[offset + 1]]);
        match setting.layout() {
            Layout::U8(offset) => i32::from(report[offset]),
            Layout::U16(offset) => i32::from(word(offset)),
            Layout::I16(offset) => i32::from(word(offset) as i16),
            Layout::Bit8 {
                offset,
                mask,
                inverted,
            } => i32::from((report[offset] & mask != 0) != inverted),
        }
    }

    pub fn set(&mut self, setting: Setting, value: i32) -> Result<(), ValueError> {
        if !setting.accepts(value) {
            return Err(ValueError { setting, value });
        }
        let report = &mut self.report;
        match setting.layout() {
            Layout::U8(offset) => report[offset] = value as u8,
            Layout::U16(offset) => {
                report[offset..offset + 2].copy_from_slice(&(value as u16).to_be_bytes());
            }
            Layout::I16(offset) => {
                report[offset..offset + 2].copy_from_slice(&(value as i16).to_be_bytes());
            }
            Layout::Bit8 {
                offset,
                mask,
                inverted,
            } => {
                if (value != 0) != inverted {
                    report[offset] |= mask;
                } else {
                    report[offset] &= !mask;
                }
            }
        }
        seal_report(report);
        Ok(())
    }

    pub fn differences(&self, other: &Self) -> Vec<Difference> {
        Setting::all()
            .into_iter()
            .filter_map(|setting| {
                let (from, to) = (self.get(setting), other.get(setting));
                (from != to).then_some(Difference { setting, from, to })
            })
            .collect()
    }

    pub fn unexplained_differences(&self, other: &Self) -> Vec<usize> {
        let mut known = vec![0u8; SETTINGS_REPORT_LEN];
        for setting in Setting::all() {
            match setting.layout() {
                Layout::Bit8 { offset, mask, .. } => known[offset] |= mask,
                layout => {
                    let (start, len) = layout.span();
                    known[start..start + len].fill(0xFF);
                }
            }
        }
        (0..SETTINGS_REPORT_LEN - 2)
            .filter(|&offset| (self.report[offset] ^ other.report[offset]) & !known[offset] != 0)
            .collect()
    }

    pub fn problems(&self) -> Vec<Problem> {
        let mut problems = Vec::new();
        if Page::all().all(|page| self.get(Setting::Page(page)) == 0) {
            problems.push(Problem::NoPage);
        }
        if self.get(Setting::UsbCurrent) > USB_SPEC_LIMIT && self.get(Setting::UsbOverLimit) == 0 {
            problems.push(Problem::UsbCurrentWithoutPermission);
        }
        if self.get(Setting::WaterQualityFullAt) >= self.get(Setting::WaterQualityZeroAt) {
            problems.push(Problem::WaterQualityPoints);
        }
        let rates: Vec<i32> = CalibrationPoint::all()
            .map(|point| self.get(Setting::CalibrationRate(point)))
            .collect();
        if rates.windows(2).any(|pair| pair[1] <= pair[0]) {
            problems.push(Problem::CalibrationRatesNotRising);
        }
        for controller in LedController::all() {
            let first = self.get(Setting::Led(controller, LedField::FirstLed));
            let count = self.get(Setting::Led(controller, LedField::LedCount));
            if count > 0 && first + count > strip_leds(controller) {
                problems.push(Problem::LedsBeyondStrip(controller));
            }
        }
        problems
    }

    pub fn new_problems(&self, after: &Self) -> Vec<Problem> {
        let before = self.problems();
        after
            .problems()
            .into_iter()
            .filter(|problem| !before.contains(problem))
            .collect()
    }

    pub fn risks(&self, after: &Self) -> Vec<Risk> {
        let mut risks = Vec::new();
        let (from, to) = (
            self.get(Setting::SignalOutput),
            after.get(Setting::SignalOutput),
        );
        if from != to {
            risks.push(Risk::SignalOutput { from, to });
        } else if let Some(mode) = SignalOutput::from_code(from).filter(|mode| mode.can_cut_power())
            && (self.report[ALARM_ACTIONS..SIGNAL_OUTPUT]
                != after.report[ALARM_ACTIONS..SIGNAL_OUTPUT]
                || ALARM_STANDBY_SWITCHES
                    .iter()
                    .any(|&setting| self.get(setting) != after.get(setting)))
        {
            risks.push(Risk::AlarmInPowerMode(mode));
        }
        let flow_alarm = Setting::Alarm(Alarm::Flow);
        if after.flow_alarm_without_standby()
            && ((self.get(flow_alarm) == 0 && after.get(flow_alarm) != 0)
                || STANDBY_FOR_ALARMS
                    .iter()
                    .any(|&setting| self.get(setting) != 0 && after.get(setting) == 0))
        {
            risks.push(Risk::FlowAlarmWithComputerOff);
        }
        if self.get(Setting::StandbyWithoutAquabus) == 0
            && after.get(Setting::StandbyWithoutAquabus) != 0
        {
            risks.push(Risk::StandbyWithoutAquabus {
                in_standby: after.report[STANDBY] & IN_STANDBY_SWITCHES,
            });
        }
        let current = after.get(Setting::UsbCurrent);
        if current > USB_SPEC_LIMIT
            && (self.get(Setting::UsbCurrent) != current
                || self.get(Setting::UsbOverLimit) != after.get(Setting::UsbOverLimit))
        {
            risks.push(Risk::UsbCurrent(current));
        }
        risks
    }

    fn flow_alarm_without_standby(&self) -> bool {
        self.get(Setting::Alarm(Alarm::Flow)) != 0
            && STANDBY_FOR_ALARMS
                .iter()
                .any(|&setting| self.get(setting) == 0)
    }

    fn alarm_reading(&self, after: &Self, alarm: Alarm, status: &Status) -> Option<i32> {
        let moved_by = |setting: Setting| after.get(setting) - self.get(setting);
        match alarm {
            Alarm::Flow => status.flow_decilitres_per_hour.map(i32::from),
            Alarm::Internal => status
                .internal
                .map(|t| i32::from(t.0) + moved_by(Setting::InternalOffset)),
            Alarm::External => status
                .external
                .map(|t| i32::from(t.0) + moved_by(Setting::ExternalOffset)),
            Alarm::WaterQuality => {
                let (full, zero) = (
                    after.get(Setting::WaterQualityFullAt),
                    after.get(Setting::WaterQualityZeroAt),
                );
                let moved = moved_by(Setting::WaterQualityFullAt) != 0
                    || moved_by(Setting::WaterQualityZeroAt) != 0;
                match status.conductivity_deci_microsiemens {
                    Some(conductivity) if moved && zero > full => Some(
                        ((zero - i32::from(conductivity)) * 10_000 / (zero - full))
                            .clamp(0, 10_000),
                    ),
                    _ => status.water_quality_centipercent.map(i32::from),
                }
            }
        }
    }
}

pub fn alarms_firing_at_once(
    before: &Settings,
    after: &Settings,
    status: &Status,
) -> Vec<AlarmRisk> {
    let mut risks = Vec::new();
    for alarm in Alarm::ALL {
        if after.get(Setting::Alarm(alarm)) == 0 {
            continue;
        }
        let changed = |setting: Setting| before.get(setting) != after.get(setting);
        let touched = changed(Setting::Alarm(alarm))
            || changed(Setting::AlarmLimit(alarm))
            || match alarm {
                Alarm::Flow => false,
                Alarm::Internal => changed(Setting::InternalOffset),
                Alarm::External => changed(Setting::ExternalOffset),
                Alarm::WaterQuality => {
                    changed(Setting::WaterQualityFullAt) || changed(Setting::WaterQualityZeroAt)
                }
            };
        if !touched {
            continue;
        }
        let limit = after.get(Setting::AlarmLimit(alarm));
        match before.alarm_reading(after, alarm, status) {
            None => risks.push(AlarmRisk::NoReading(alarm)),
            Some(reading)
                if (alarm.fires_below() && reading < limit)
                    || (!alarm.fires_below() && reading > limit) =>
            {
                risks.push(AlarmRisk::Crossed {
                    alarm,
                    reading,
                    limit,
                });
            }
            Some(_) => {}
        }
    }
    risks
}

#[cfg(test)]
mod tests {
    use super::super::Chart;
    use super::*;
    use crate::octo::Temperature;

    fn blank() -> Settings {
        let mut report = vec![0u8; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[STRUCTURE_VERSION_OFFSET + 1] = STRUCTURE_VERSION as u8;
        seal_report(&mut report);
        Settings::from_report(&report).unwrap()
    }

    #[track_caller]
    fn assert_writes(setting: Setting, value: i32, offset: usize, bytes: &[u8]) {
        let mut settings = blank();
        settings.set(setting, value).unwrap();
        assert_eq!(
            &settings.as_report()[offset..offset + bytes.len()],
            bytes,
            "{setting} = {value}"
        );
    }

    fn led(number: usize, field: LedField) -> Setting {
        Setting::Led(LedController::from_number(number).unwrap(), field)
    }

    #[test]
    fn writes_the_bytes_recorded_for_the_display() {
        assert_writes(Setting::TemperatureUnit, 1, 0x003, &[0x01]);
        assert_writes(Setting::FlowUnit, 2, 0x004, &[0x02]);
        assert_writes(Setting::PageChange, 10, 0x006, &[0x0A]);
        assert_writes(Setting::PageChange, 61, 0x006, &[0x3D]);
        let page = |number| Setting::Page(Page::from_number(number).unwrap());
        assert_writes(page(1), 1, 0x009, &[0x00, 0x01]);
        assert_writes(page(8), 1, 0x009, &[0x00, 0x80]);
        assert_writes(page(9), 1, 0x009, &[0x01, 0x00]);
        assert_writes(page(16), 1, 0x009, &[0x80, 0x00]);
        assert_writes(Setting::Brightness, 2, 0x00F, &[0x02]);
        assert_writes(Setting::IdleBrightness, 3, 0x010, &[0x03]);
        assert_writes(Setting::Rotate, 1, 0x015, &[0x01]);
        assert_writes(Setting::Invert, 1, 0x015, &[0x04]);
        assert_writes(Setting::AutoInvert, 1, 0x015, &[0x08]);
        assert_writes(Setting::DeviceKeys, 0, 0x015, &[0x10]);
        assert_writes(Setting::MenuLock, 1, 0x015, &[0x20]);
        let chart = |number| Chart::from_number(number).unwrap();
        assert_writes(Setting::ChartSource(chart(1)), 6, 0x016, &[0x00, 0x06]);
        assert_writes(Setting::ChartInterval(chart(1)), 1, 0x018, &[0x00, 0x01]);
        assert_writes(Setting::ChartSource(chart(3)), 5, 0x01E, &[0x00, 0x05]);
        assert_writes(Setting::ChartInterval(chart(3)), 6000, 0x020, &[0x17, 0x70]);
        assert_writes(Setting::ChartInterval(chart(4)), 3000, 0x024, &[0x0B, 0xB8]);
    }

    #[test]
    fn writes_the_bytes_recorded_for_system_sensors_and_flow() {
        assert_writes(Setting::UsbOverLimit, 1, 0x027, &[0x01]);
        assert_writes(Setting::UsbCurrent, 600, 0x028, &[0x02, 0x58]);
        assert_writes(Setting::UsbCurrent, 2000, 0x028, &[0x07, 0xD0]);
        assert_writes(Setting::AquabusAddress, 59, 0x02A, &[0x3B]);
        assert_writes(Setting::StandbyWhenUsbDisconnected, 1, 0x28D, &[0x01]);
        assert_writes(Setting::StandbyOnUsbSuspend, 1, 0x28D, &[0x02]);
        assert_writes(Setting::StandbyWithoutAquabus, 1, 0x28D, &[0x04]);
        assert_writes(Setting::StandbyAlarmsOff, 1, 0x28D, &[0x10]);
        assert_writes(Setting::StandbyDisplayOff, 1, 0x28D, &[0x20]);
        assert_writes(Setting::StandbyLedsOff, 1, 0x28D, &[0x40]);
        assert_writes(Setting::StandbyVolumeStops, 1, 0x28D, &[0x80]);
        assert_writes(Setting::InternalOffset, -50, 0x02B, &[0xFF, 0xCE]);
        assert_writes(Setting::ExternalOffset, -130, 0x02D, &[0xFF, 0x7E]);
        assert_writes(Setting::Coolant, 1, 0x02F, &[0x01]);
        assert_writes(Setting::Connector, 1, 0x030, &[0x01]);
        let point = |number| CalibrationPoint::from_number(number).unwrap();
        assert_writes(
            Setting::CalibrationCorrection(point(1)),
            -100,
            0x031,
            &[0xFF, 0x9C],
        );
        assert_writes(
            Setting::CalibrationCorrection(point(3)),
            100,
            0x035,
            &[0x00, 0x64],
        );
        assert_writes(
            Setting::CalibrationRate(point(1)),
            200,
            0x045,
            &[0x00, 0xC8],
        );
        assert_writes(
            Setting::CalibrationRate(point(2)),
            310,
            0x047,
            &[0x01, 0x36],
        );
        assert_writes(
            Setting::CalibrationRate(point(10)),
            3000,
            0x057,
            &[0x0B, 0xB8],
        );
        assert_writes(Setting::WaterQualityFullAt, 133, 0x292, &[0x00, 0x85]);
        assert_writes(Setting::WaterQualityZeroAt, 505, 0x294, &[0x01, 0xF9]);
    }

    #[test]
    fn writes_the_bytes_recorded_for_rgbpx_and_alarms() {
        assert_writes(Setting::LedBrightness, 115, 0x059, &[0x73]);
        assert_writes(Setting::LedStripsEnabled, 0, 0x05B, &[0x02]);
        assert_writes(led(1, LedField::Effect), 0x21, 0x05C + 3, &[0x21]);
        assert_writes(
            led(8, LedField::Value(5)),
            0xFF,
            0x05C + 7 * 70 + 69,
            &[0xFF],
        );
        assert_eq!(0x05C + 8 * 70, 0x28C, "the standby flags follow them");

        assert_writes(Setting::AlarmBuzzer, 1, 0x29A, &[0x80]);
        assert_writes(Setting::AlarmBlinkLed, 1, 0x29A, &[0x40]);
        assert_writes(Setting::AlarmStopSignal, 1, 0x29A, &[0x20]);
        assert_writes(Setting::Alarm(Alarm::Flow), 1, 0x29B, &[0x01]);
        assert_writes(Setting::Alarm(Alarm::Internal), 1, 0x29B, &[0x02]);
        assert_writes(Setting::Alarm(Alarm::External), 1, 0x29B, &[0x04]);
        assert_writes(Setting::Alarm(Alarm::WaterQuality), 1, 0x29B, &[0x08]);
        assert_writes(Setting::AlarmStartupDelay, 10, 0x29D, &[0x0A]);
        assert_writes(Setting::AlarmLimit(Alarm::Flow), 450, 0x29E, &[0x01, 0xC2]);
        assert_writes(
            Setting::AlarmLimit(Alarm::Internal),
            4000,
            0x2A0,
            &[0x0F, 0xA0],
        );
        assert_writes(
            Setting::AlarmLimit(Alarm::External),
            4500,
            0x2A2,
            &[0x11, 0x94],
        );
        assert_writes(
            Setting::AlarmLimit(Alarm::WaterQuality),
            3000,
            0x2A4,
            &[0x0B, 0xB8],
        );
        for mode in 0..=5 {
            assert_writes(Setting::SignalOutput, mode, 0x2A6, &[mode as u8]);
        }
    }

    #[test]
    fn refuses_values_outside_the_known_limits() {
        let mut settings = blank();
        for (setting, value) in [
            (Setting::FlowUnit, 1),
            (Setting::PageChange, 2),
            (Setting::PageChange, 62),
            (Setting::ChartInterval(Chart::from_number(1).unwrap()), 5),
            (Setting::ChartSource(Chart::from_number(1).unwrap()), 7),
            (Setting::UsbCurrent, 400),
            (Setting::UsbCurrent, 650),
            (Setting::UsbCurrent, 2100),
            (Setting::AquabusAddress, 57),
            (Setting::AquabusAddress, 62),
            (Setting::InternalOffset, 1501),
            (Setting::ExternalOffset, -1501),
            (
                Setting::CalibrationCorrection(CalibrationPoint::from_number(1).unwrap()),
                5001,
            ),
            (
                Setting::CalibrationRate(CalibrationPoint::from_number(1).unwrap()),
                7501,
            ),
            (Setting::WaterQualityFullAt, 0),
            (Setting::AlarmLimit(Alarm::Flow), 10_001),
            (Setting::AlarmLimit(Alarm::Internal), 499),
            (Setting::AlarmLimit(Alarm::WaterQuality), 10_001),
            (Setting::AlarmStartupDelay, 4),
            (Setting::AlarmStartupDelay, 101),
            (Setting::SignalOutput, 6),
            (Setting::LedBrightness, 256),
            (led(1, LedField::LedCount), 91),
            (led(7, LedField::LedCount), 11),
            (led(7, LedField::FirstLed), 10),
            (led(7, LedField::Strip), 0),
            (led(1, LedField::Source), 3),
            (led(1, LedField::Effect), 6),
        ] {
            assert!(settings.set(setting, value).is_err(), "{setting} = {value}");
        }
        assert_eq!(settings, blank());
    }

    #[test]
    fn changing_a_setting_touches_only_its_own_bytes_and_the_checksum() {
        let before = blank();
        for setting in Setting::all() {
            assert_eq!(setting.to_string().parse(), Ok(setting));
            let Some(value) = [1, 0, 2, 100, 500, 600, 3000, 58, 0xFFFF]
                .into_iter()
                .find(|&v| setting.accepts(v) && before.get(setting) != v)
            else {
                assert!(
                    matches!(setting, Setting::Led(_, LedField::Strip)),
                    "{setting}"
                );
                continue;
            };
            let mut after = before.clone();
            after.set(setting, value).unwrap();

            assert_eq!(after.get(setting), value, "{setting}");
            assert_eq!(
                setting.parse(&setting.format(value)),
                Ok(value),
                "{setting}"
            );
            assert!(report_checksum_is_valid(after.as_report()), "{setting}");
            assert!(
                before.unexplained_differences(&after).is_empty(),
                "{setting}"
            );
            let (start, len) = setting.layout().span();
            for offset in 0..SETTINGS_REPORT_LEN - 2 {
                if !(start..start + len).contains(&offset) {
                    assert_eq!(
                        after.as_report()[offset],
                        before.as_report()[offset],
                        "{setting} changed byte {offset:#05x}"
                    );
                }
            }
        }

        let mut file = before.as_report().to_vec();
        file[STANDBY] |= 0x08;
        seal_report(&mut file);
        let file = Settings::from_report(&file).unwrap();
        assert!(before.differences(&file).is_empty());
        assert_eq!(before.unexplained_differences(&file), [STANDBY]);
    }

    #[test]
    fn refuses_changes_that_break_the_rules_and_asks_for_force_where_power_is_at_stake() {
        let mut before = blank();
        before
            .set(Setting::Page(Page::from_number(2).unwrap()), 1)
            .unwrap();
        before.set(Setting::UsbCurrent, 500).unwrap();

        let mut after = before.clone();
        after.set(Setting::UsbCurrent, 600).unwrap();
        assert_eq!(
            before.new_problems(&after),
            [Problem::UsbCurrentWithoutPermission]
        );
        after.set(Setting::UsbOverLimit, 1).unwrap();
        assert!(before.new_problems(&after).is_empty());
        assert_eq!(before.risks(&after), [Risk::UsbCurrent(600)]);

        let mut after = before.clone();
        after
            .set(Setting::Page(Page::from_number(2).unwrap()), 0)
            .unwrap();
        assert_eq!(before.new_problems(&after), [Problem::NoPage]);

        let mut after = before.clone();
        after.set(Setting::SignalOutput, 1).unwrap();
        assert_eq!(
            before.risks(&after),
            [Risk::SignalOutput { from: 0, to: 1 }]
        );

        before.set(Setting::SignalOutput, 5).unwrap();
        let mut after = before.clone();
        after.set(Setting::AlarmBuzzer, 1).unwrap();
        assert_eq!(
            before.risks(&after),
            [Risk::AlarmInPowerMode(SignalOutput::OffDuringAlarm)]
        );
        let mut after = before.clone();
        after.set(Setting::Brightness, 1).unwrap();
        assert!(before.risks(&after).is_empty());
        let mut after = before.clone();
        after.set(Setting::StandbyWhenUsbDisconnected, 1).unwrap();
        assert_eq!(
            before.risks(&after),
            [Risk::AlarmInPowerMode(SignalOutput::OffDuringAlarm)]
        );
    }

    #[test]
    fn asks_for_force_before_the_flow_alarm_may_be_watched_with_the_computer_off() {
        let mut factory = blank();
        for setting in [
            Setting::StandbyWhenUsbDisconnected,
            Setting::StandbyOnUsbSuspend,
            Setting::StandbyAlarmsOff,
            Setting::StandbyDisplayOff,
            Setting::StandbyLedsOff,
            Setting::StandbyVolumeStops,
        ] {
            factory.set(setting, 1).unwrap();
        }
        assert_eq!(factory.as_report()[0x28D], 0xF3);

        let mut watched = factory.clone();
        watched.set(Setting::Alarm(Alarm::Flow), 1).unwrap();
        assert!(factory.risks(&watched).is_empty());

        let mut after = watched.clone();
        after.set(Setting::StandbyOnUsbSuspend, 0).unwrap();
        assert_eq!(watched.risks(&after), [Risk::FlowAlarmWithComputerOff]);

        let mut after = factory.clone();
        after.set(Setting::StandbyOnUsbSuspend, 0).unwrap();
        assert!(factory.risks(&after).is_empty());

        let before = blank();
        let mut after = before.clone();
        after.set(Setting::Alarm(Alarm::Flow), 1).unwrap();
        assert_eq!(before.risks(&after), [Risk::FlowAlarmWithComputerOff]);

        let before = after;
        let mut after = before.clone();
        after.set(Setting::Brightness, 1).unwrap();
        assert!(before.risks(&after).is_empty());
    }

    #[test]
    fn asks_for_force_before_standby_without_aquabus_is_allowed() {
        let mut before = blank();
        before.set(Setting::StandbyAlarmsOff, 1).unwrap();
        before.set(Setting::StandbyLedsOff, 1).unwrap();
        let mut after = before.clone();
        after.set(Setting::StandbyWithoutAquabus, 1).unwrap();
        assert_eq!(
            before.risks(&after),
            [Risk::StandbyWithoutAquabus { in_standby: 0x50 }]
        );
        assert!(after.risks(&before).is_empty());
    }

    #[test]
    fn an_alarm_that_would_be_raised_at_once_is_found() {
        let mut before = blank();
        before
            .set(Setting::AlarmLimit(Alarm::Internal), 4000)
            .unwrap();
        before.set(Setting::AlarmLimit(Alarm::Flow), 450).unwrap();
        let status = Status {
            flow_decilitres_per_hour: Some(2065),
            internal: Some(Temperature(2616)),
            ..Status::default()
        };

        let mut after = before.clone();
        after.set(Setting::Alarm(Alarm::Flow), 1).unwrap();
        after.set(Setting::Alarm(Alarm::Internal), 1).unwrap();
        assert!(alarms_firing_at_once(&before, &after, &status).is_empty());

        after.set(Setting::Alarm(Alarm::External), 1).unwrap();
        after.set(Setting::InternalOffset, 1500).unwrap();
        assert_eq!(
            alarms_firing_at_once(&before, &after, &status),
            [
                AlarmRisk::Crossed {
                    alarm: Alarm::Internal,
                    reading: 4116,
                    limit: 4000
                },
                AlarmRisk::NoReading(Alarm::External),
            ]
        );
    }
}
