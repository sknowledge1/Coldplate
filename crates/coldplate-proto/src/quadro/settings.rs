use std::fmt;

use coldplate_i18n::{tr, trf, trn};

use super::setting::{KNOWN_SETUP_BITS, Layout, Setting, setup};
use super::{
    Fan, LedController, Lighting, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, SingleColour,
    TemperatureSensor,
};
use crate::checksum::{report_checksum_is_valid, seal_report};
use crate::octo::LedRecord;

pub(crate) const STRUCTURE_VERSION: u16 = 3;
pub(crate) const STRUCTURE_VERSION_OFFSET: usize = 0x01;
const AQUABUS_ADDRESS_OFFSET: usize = 0x03;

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
            Self::WrongLength { expected, found } => f.write_str(&trn(
                "expected a settings report of {n} byte, found {0}",
                "expected a settings report of {n} bytes, found {0}",
                *expected,
                &[found],
            )),
            Self::WrongReportId { expected, found } => f.write_str(&trf(
                "expected report ID {0}, found {1}",
                &[&format!("{expected:#04x}"), &format!("{found:#04x}")],
            )),
            Self::WrongChecksum => f.write_str(&tr("the settings report has a wrong checksum")),
            Self::UnknownStructure { found } => f.write_str(&trf(
                "the settings use structure version {0}, but only version \
                 {1} is understood",
                &[found, &STRUCTURE_VERSION],
            )),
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
            Layout::Bit8 { offset, mask } => {
                i32::from((report[offset] & mask != 0) != (setting == Setting::LedStripsEnabled))
            }
        }
    }

    pub fn unknown_setup_bits(&self, fan: Fan) -> u8 {
        self.report[setup(fan)] & !KNOWN_SETUP_BITS
    }

    pub fn set(&mut self, setting: Setting, value: i32) -> Result<(), ValueError> {
        if !setting.accepts(value) || !self.can_set(setting, value) {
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
            Layout::Bit8 { offset, mask } => {
                if (value != 0) != (setting == Setting::LedStripsEnabled) {
                    report[offset] |= mask;
                } else {
                    report[offset] &= !mask;
                }
            }
        }
        seal_report(report);
        Ok(())
    }

    pub fn with_single_colour(
        &self,
        led: LedController,
        single: Option<SingleColour>,
    ) -> Option<Self> {
        let current = self.led(led);
        let replacement = match single {
            Some(single) if current == SingleColour::empty_slot() => single.record()?,
            None if SingleColour::from_record(&current).is_some() => SingleColour::empty_slot(),
            _ => return None,
        };
        Some(self.with_led(led, &replacement))
    }

    pub fn with_copy(
        &self,
        led: LedController,
        from: LedController,
        first_led: u8,
        led_count: u8,
    ) -> Option<Self> {
        let source = self.led(from);
        let effect = Lighting::for_copy(&source)?;
        let copy = LedRecord {
            first_led,
            led_count,
            ..source
        };
        if led == from
            || self.led(led) != SingleColour::empty_slot()
            || Lighting::for_copy(&copy) != Some(effect)
        {
            return None;
        }
        Some(self.with_led(led, &copy))
    }

    pub fn without_copy(&self, led: LedController) -> Option<Self> {
        self.twin(led)?;
        Some(self.with_led(led, &SingleColour::empty_slot()))
    }

    pub(super) fn with_led(&self, led: LedController, record: &LedRecord) -> Self {
        let mut after = self.clone();
        let start = super::rgbpx::base(led);
        let bytes = record.to_bytes();
        after.report[start..start + bytes.len()].copy_from_slice(&bytes);
        seal_report(&mut after.report);
        after
    }

    pub fn aquabus_address(&self) -> u8 {
        self.report[AQUABUS_ADDRESS_OFFSET]
    }

    pub fn with_aquabus_address(&self, address: u8) -> Option<Self> {
        if !matches!((self.aquabus_address(), address), (28, 29) | (29, 28)) {
            return None;
        }
        let mut after = self.clone();
        after.report[AQUABUS_ADDRESS_OFFSET] = address;
        seal_report(&mut after.report);
        Some(after)
    }

    pub fn keep_aquabus_address(&mut self, device: &Self) {
        self.report[AQUABUS_ADDRESS_OFFSET] = device.aquabus_address();
        seal_report(&mut self.report);
    }

    pub fn refused_changes(&self, current: &Self) -> Vec<ValueError> {
        let mut limited = vec![Setting::FlowPulsesPerLitre, Setting::FlowCorrection];
        limited.extend(TemperatureSensor::all().map(Setting::TemperatureOffset));
        limited
            .into_iter()
            .map(|setting| ValueError {
                setting,
                value: self.get(setting),
            })
            .filter(|error| {
                error.value != current.get(error.setting) && !error.setting.accepts(error.value)
            })
            .collect()
    }

    pub fn differences(&self, other: &Self) -> Vec<Difference> {
        self.shared_settings(other)
            .filter_map(|setting| {
                let (from, to) = (self.get(setting), other.get(setting));
                (from != to).then_some(Difference { setting, from, to })
            })
            .collect()
    }

    pub fn unexplained_differences(&self, other: &Self) -> Vec<usize> {
        let mut known = vec![0u8; SETTINGS_REPORT_LEN];
        for setting in self.shared_settings(other) {
            match setting.layout() {
                Layout::Bit8 { offset, mask } => known[offset] |= mask,
                layout => {
                    let (start, len) = layout.span();
                    known[start..start + len].fill(0xFF);
                }
            }
        }
        known[AQUABUS_ADDRESS_OFFSET] = 0xFF;
        (0..SETTINGS_REPORT_LEN - 2)
            .filter(|&offset| (self.report[offset] ^ other.report[offset]) & !known[offset] != 0)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::{CurvePoint, Fan, TemperatureSensor};
    use super::*;

    fn blank() -> Settings {
        let mut report = vec![0u8; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[1..3].copy_from_slice(&[0x00, 0x03]);
        seal_report(&mut report);
        Settings::from_report(&report).unwrap()
    }

    fn fan(number: usize) -> Fan {
        Fan::from_number(number).unwrap()
    }

    fn point(number: usize) -> CurvePoint {
        CurvePoint::from_number(number).unwrap()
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

    #[test]
    fn writes_each_fan_where_open_aqua_puts_it() {
        assert_writes(Setting::Mode(fan(1)), 0, 0x36, &[0x00]);
        assert_writes(Setting::PowerPreset(fan(1)), 10_000, 0x37, &[0x27, 0x10]);
        assert_writes(Setting::Source(fan(2)), 5, 0x8E, &[0x00, 0x05]);
        assert_writes(
            Setting::TargetTemperature(fan(3)),
            -150,
            0xE5,
            &[0xFF, 0x6A],
        );
        assert_writes(Setting::Mode(fan(4)), 3, 0x135, &[0x03]);
        assert_writes(
            Setting::StartupTemperature(fan(4)),
            2_500,
            0x148,
            &[0x09, 0xC4],
        );
        assert_writes(
            Setting::CurveTemperature(fan(4), point(1)),
            2_000,
            0x14A,
            &[0x07, 0xD0],
        );
        assert_writes(
            Setting::CurvePower(fan(4), point(16)),
            9_900,
            0x188,
            &[0x26, 0xAC],
        );
        assert_writes(Setting::FactorP(fan(1)), 1_400, 0x3D, &[0x05, 0x78]);
        assert_writes(Setting::Hysteresis(fan(1)), 20, 0x45, &[0x00, 0x14]);
    }

    #[test]
    fn writes_fan_setup_sensors_and_flow_where_open_aqua_puts_them() {
        assert_writes(Setting::HoldMinimumPower(fan(1)), 1, 0x12, &[0x01]);
        assert_writes(Setting::StartBoost(fan(1)), 1, 0x12, &[0x02]);
        assert_writes(Setting::MinimumPower(fan(1)), 2_000, 0x13, &[0x07, 0xD0]);
        assert_writes(Setting::MaximumPower(fan(2)), 10_000, 0x1E, &[0x27, 0x10]);
        assert_writes(Setting::FallbackPower(fan(4)), 5_000, 0x32, &[0x13, 0x88]);
    }

    #[test]
    fn refuses_values_outside_the_limits() {
        let mut settings = blank();
        for (setting, bad) in [
            (Setting::PowerPreset(fan(1)), 10_001),
            (Setting::CurvePower(fan(1), point(1)), -1),
            (Setting::Source(fan(1)), 21),
            (Setting::Mode(fan(1)), 7),
            (Setting::Mode(fan(1)), 3),
            (Setting::Mode(fan(4)), 6),
            (Setting::HoldMinimumPower(fan(1)), 2),
            (Setting::FlowPulsesPerLitre, 1_001),
        ] {
            assert!(settings.set(setting, bad).is_err(), "{setting} = {bad}");
        }
        assert_eq!(settings, blank());
        assert!(settings.set(Setting::Mode(fan(1)), 6).is_ok());
    }

    #[test]
    fn changing_a_setting_touches_only_its_own_bytes_and_the_checksum() {
        let mut before = blank().as_report().to_vec();
        for (offset, byte) in before.iter_mut().enumerate().skip(3) {
            *byte = (offset * 7 % 251) as u8;
        }
        seal_report(&mut before);
        let before = Settings::from_report(&before).unwrap();
        for setting in before.shared_settings(&before) {
            let value = [1, 0, 2, 100, 4]
                .into_iter()
                .find(|&v| setting.accepts(v) && before.get(setting) != v)
                .unwrap();
            let mut after = before.clone();
            after.set(setting, value).unwrap();
            assert_eq!(after.get(setting), value, "{setting}");
            assert!(report_checksum_is_valid(after.as_report()), "{setting}");
            assert_eq!(before.differences(&after).len(), 1, "{setting}");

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
    }

    fn with_bytes(offset: usize, bytes: &[u8]) -> Settings {
        let mut report = blank().as_report().to_vec();
        report[offset..offset + bytes.len()].copy_from_slice(bytes);
        seal_report(&mut report);
        Settings::from_report(&report).unwrap()
    }

    fn recorded_lighting() -> Settings {
        let hex = concat!(
            "00000f030000ffff0f19000003e801ff000003e801ff0032006400000000000000000000",
            "000000000000000000000000ffff0000ffff0000ffff0000ffff0000ffff0000ffff",
            "000f0f080000ffff0f19000003e801ff000003e801ff0019002800140000000000000000",
            "000000000000000000000000000f03e7ffff00feffff0000ffff0000ffff0000ffff",
            "001e0f0b0000ffff0f19000003e801ff000003e801ff001e002800010006005000000000",
            "0000000000000000000002ff02ff01fbffff0525ffff00c5ffff03f5ffff05f3ffff",
            "002d0f040006ffff0f19000003e801ff000003e801ff0028000500000000000000000000",
            "000000000000000000000000000f0000ffff01fdffff03ffffff00faffff01ce10ff",
            "003c0f040006ffff0f19000003e801ff000003e801ff0028000200000000000000000000",
            "000000000000000000000000000f03ffffff07d0ffff0000ffff0000ffff0000ffff",
            "004b0f040006ffff0f19000003e801ff000003e801ff0028000200000000000000000000",
            "000000000000000000000000000f01ceffff03ffffff0000ffff0000ffff0000ffff",
            "002d0f000006ffff0f19000003e801ff000003e801ff0028000200000000000000000000",
            "000000000000000000000000000f00faffff01ce10ff0000ffff0000ffff0000ffff",
            "002d0f000006ffff0f19000003e801ff000003e801ff0028000500000000000000000000",
            "000000000000000000000000000f0000ffff01fdffff03ffffff00faffff01ce10ff",
        );
        let bytes: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
            .collect();
        with_bytes(0x18d, &bytes)
    }

    #[test]
    fn changes_only_the_recorded_effect_parameter_or_colour_and_checksum() {
        let before = recorded_lighting();
        for (name, at, min, max) in [
            ("led1.speed", 0x18d + 22, 0, 100),
            ("led1.rainbow-range", 0x18d + 24, 0, 100),
            ("led2.speed", 0x1d3 + 22, 0, 100),
            ("led2.smoothing", 0x1d3 + 24, 0, 100),
            ("led2.width", 0x1d3 + 26, 1, 100),
            ("led2.colour1.hue", 0x1d3 + 46, 0, 1535),
            ("led3.speed", 0x219 + 22, 1, 100),
            ("led3.smoothing", 0x219 + 24, 0, 100),
            ("led3.change-speed", 0x219 + 30, 1, 100),
            ("led3.colour6.hue", 0x219 + 66, 0, 1535),
            ("led4.speed", 0x25f + 22, 1, 100),
            ("led4.colour6.hue", 0x25f + 66, 0, 1535),
            ("led6.colour3.hue", 0x2eb + 54, 0, 1535),
        ] {
            let setting: Setting = format!("rgbpx.{name}").parse().unwrap();
            let from = before.get(setting);
            let mut after = before.clone();
            for bad in [min - 1, max + 1] {
                assert!(after.set(setting, bad).is_err(), "{name} = {bad}");
                assert_eq!(after, before);
            }
            for to in [min, max].into_iter().filter(|&v| v != from) {
                after.set(setting, to).unwrap();
                let mut expected = before.as_report().to_vec();
                expected[at..at + 2].copy_from_slice(&(to as i16).to_be_bytes());
                seal_report(&mut expected);
                assert_eq!(after.as_report(), expected, "{name}");
                assert_eq!(
                    before.differences(&after),
                    [Difference { setting, from, to }]
                );
                assert!(before.unexplained_differences(&after).is_empty());
                after.set(setting, from).unwrap();
                assert_eq!(after, before);
            }
        }
    }

    #[test]
    fn refuses_aliases_hidden_colours_bad_hues_and_dormant_slots() {
        let mut settings = recorded_lighting();
        for name in [
            "led1.colour1.value",
            "led1.smoothing",
            "led2.rainbow-range",
            "led2.threshold1",
            "led2.colour4.hue",
            "led3.blink",
            "led3.width",
            "led3.threshold3",
            "led4.source",
            "led4.fade",
            "led4.smoothing",
            "led4.brightness-by-source",
            "led5.speed",
            "led5.colour3.hue",
            "led6.colour4.saturation",
            "led7.speed",
            "led8.led-count",
        ] {
            let setting: Setting = format!("rgbpx.{name}").parse().unwrap();
            assert!(!settings.supports(setting), "{name}");
            assert!(settings.set(setting, 1).is_err(), "{name}");
        }
        assert_eq!(settings, recorded_lighting());
    }

    #[test]
    fn only_a_complete_move_within_the_strip_can_be_restored() {
        let before = recorded_lighting();
        let mut after = before.clone();
        let speed = "rgbpx.led1.speed".parse().unwrap();
        after
            .set("rgbpx.led1.first-led".parse().unwrap(), 88)
            .unwrap();
        after.set(speed, 40).unwrap();
        assert!(!after.supports(speed));
        assert!(before.differences(&after).is_empty());
        after
            .set("rgbpx.led1.led-count".parse().unwrap(), 2)
            .unwrap();
        assert!(after.supports(speed));
        assert_eq!(before.differences(&after).len(), 3);
        assert!(before.unexplained_differences(&after).is_empty());
    }

    #[test]
    fn restores_parameters_only_between_matching_recorded_layouts() {
        let before = recorded_lighting();
        let speed: Setting = "rgbpx.led3.speed".parse().unwrap();
        let slot = 0x219;
        for (offset, value) in [
            (0, 1),
            (1, 88),
            (2, 0),
            (5, 8),
            (6, 0),
            (8, 1),
            (15, 100),
            (21, 100),
            (25, 101),
            (27, 2),
            (29, 5),
            (31, 0),
            (45, 1),
            (66, 6),
        ] {
            let mut bytes = before.as_report().to_vec();
            bytes[slot + 23] = 21;
            bytes[slot + offset] = value;
            seal_report(&mut bytes);
            let saved = Settings::from_report(&bytes).unwrap();
            assert!(!saved.supports(speed), "{offset}");
            assert!(before.differences(&saved).is_empty());
            assert!(
                before
                    .unexplained_differences(&saved)
                    .contains(&(slot + 23))
            );
        }
        let mut configured = before.as_report().to_vec();
        for (offset, value) in [(5, 8), (15, 100), (23, 21), (25, 100), (31, 100)] {
            configured[slot + offset] = value;
        }
        seal_report(&mut configured);
        let mut configured = Settings::from_report(&configured).unwrap();
        assert!(configured.supports(speed));
        assert!(before.differences(&configured).is_empty());
        configured.set(speed, 1).unwrap();
        assert_eq!(configured.get(speed), 1);
    }

    #[test]
    fn only_a_move_between_quadro_addresses_changes_the_address_and_checksum() {
        for (from, to) in [(28, 29), (29, 28)] {
            let before = with_bytes(3, &[from, 0x7f, 0xa5]);
            let after = before.with_aquabus_address(to).unwrap();
            assert_eq!(after, with_bytes(3, &[to, 0x7f, 0xa5]));
            assert_eq!(after.with_aquabus_address(from).unwrap(), before);
            assert!(before.with_aquabus_address(from).is_none());
            for other in [0, 27, 30, 255] {
                assert!(before.with_aquabus_address(other).is_none());
                assert!(with_bytes(3, &[other]).with_aquabus_address(to).is_none());
            }
        }
    }

    #[test]
    fn a_restore_keeps_the_devices_aquabus_address() {
        let mut device = with_bytes(0x03, &[28]).as_report().to_vec();
        device[0x200] = 0x11;
        seal_report(&mut device);
        let device = Settings::from_report(&device).unwrap();
        let mut file = with_bytes(0x03, &[29]).as_report().to_vec();
        file[0x06..0x08].copy_from_slice(&[0x00, 0xA9]);
        file[0x200] = 0x22;
        seal_report(&mut file);
        let file = Settings::from_report(&file).unwrap();

        let mut written = file.clone();
        written.keep_aquabus_address(&device);
        let report = written.as_report();
        assert_eq!(report[0x03], 28);
        assert!(report_checksum_is_valid(report));
        for offset in (0..SETTINGS_REPORT_LEN - 2).filter(|&offset| offset != 0x03) {
            assert_eq!(
                report[offset],
                file.as_report()[offset],
                "byte {offset:#05x}"
            );
        }
        assert_eq!(device.unexplained_differences(&file), [0x200]);

        let Layout::Bit8 { offset: setup, .. } = Setting::StartBoost(fan(1)).layout() else {
            unreachable!()
        };
        let mut other_bit = device.as_report().to_vec();
        other_bit[setup] ^= 0x04;
        seal_report(&mut other_bit);
        let other_bit = Settings::from_report(&other_bit).unwrap();
        assert_eq!(device.unexplained_differences(&other_bit), [setup]);
    }

    #[test]
    fn a_restored_report_may_keep_an_out_of_range_value_but_not_bring_one() {
        let current = with_bytes(0x06, &[0x00, 0xA9]);
        let five_pulses = with_bytes(0x06, &[0x00, 0x05]);
        assert_eq!(
            five_pulses.refused_changes(&current),
            [ValueError {
                setting: Setting::FlowPulsesPerLitre,
                value: 5
            }]
        );
        assert!(five_pulses.refused_changes(&five_pulses).is_empty());
        assert!(current.refused_changes(&five_pulses).is_empty());
        let far_offset = with_bytes(0x10, &[0x07, 0xD0]);
        assert_eq!(
            far_offset.refused_changes(&blank()),
            [ValueError {
                setting: Setting::TemperatureOffset(TemperatureSensor::from_number(4).unwrap()),
                value: 2_000
            }]
        );
    }

    #[test]
    fn rejects_reports_it_must_not_trust() {
        let good = blank().as_report().to_vec();
        let mut corrupted = good.clone();
        corrupted[0x100] ^= 0x01;
        assert_eq!(
            Settings::from_report(&corrupted),
            Err(SettingsError::WrongChecksum)
        );
        let mut older = good;
        older[2] = 0x02;
        seal_report(&mut older);
        assert_eq!(
            Settings::from_report(&older),
            Err(SettingsError::UnknownStructure { found: 2 })
        );
    }
}
