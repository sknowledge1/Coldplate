use std::fmt;

use coldplate_i18n::{tr, tr_later, trf};

pub const SETTINGS_REPORT_ID: u8 = 0x06;
pub const SETTINGS_REPORT_LENS: [usize; 2] = [52, 66];
pub const SETTINGS_REQUEST_LEN: usize = 67;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsError {
    WrongReportId(u8),
    WrongLength(usize),
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongReportId(found) => f.write_str(&trf(
                "expected report ID {0}, found {1}",
                &[
                    &format!("{SETTINGS_REPORT_ID:#04x}"),
                    &format!("{found:#04x}"),
                ],
            )),
            Self::WrongLength(found) => f.write_str(&trf(
                "expected an aquastream XT settings report of {0} or {1} bytes, found {2}. Coldplate shows only the lengths it knows.",
                &[&SETTINGS_REPORT_LENS[0], &SETTINGS_REPORT_LENS[1], found],
            )),
        }
    }
}

impl std::error::Error for SettingsError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Pump,
    Fan,
    Alarms,
    System,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub section: Section,
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub(super) report: Vec<u8>,
}

const FAN_MODE_BITS: [&str; 3] = [
    tr_later("manual"),
    tr_later("automatic"),
    tr_later("hold minimum"),
];
const ALARM_BITS: [&str; 8] = [
    tr_later("external temperature"),
    tr_later("coolant temperature"),
    tr_later("pump"),
    tr_later("fan speed"),
    tr_later("flow"),
    tr_later("output overload"),
    tr_later("amplifier at 80 °C"),
    tr_later("amplifier at 100 °C"),
];
const SPEED_SIGNAL_BITS: [&str; 5] = [
    tr_later("fan speed"),
    tr_later("flow sensor"),
    tr_later("pump speed"),
    tr_later("static speed"),
    tr_later("off on alarm"),
];

impl Settings {
    pub fn parse(report: &[u8]) -> Result<Self, SettingsError> {
        if !SETTINGS_REPORT_LENS.contains(&report.len()) {
            return Err(SettingsError::WrongLength(report.len()));
        }
        if report[0] != SETTINGS_REPORT_ID {
            return Err(SettingsError::WrongReportId(report[0]));
        }
        Ok(Self {
            report: report.to_vec(),
        })
    }

    pub fn report(&self) -> &[u8] {
        &self.report
    }

    fn word(&self, offset: usize) -> u16 {
        u16::from_le_bytes([self.report[offset], self.report[offset + 1]])
    }

    pub fn aquabus_address(&self) -> u8 {
        self.report[0x01]
    }

    pub fn connector(&self) -> u8 {
        self.report[0x02]
    }

    pub fn pump_mode_bits(&self) -> u8 {
        self.report[0x03]
    }

    fn rpm(&self, offset: usize) -> Option<u32> {
        let period = u32::from(self.word(offset));
        (45_000_000 + period / 2).checked_div(period)
    }

    pub fn pump_rpm(&self) -> Option<u32> {
        self.rpm(0x08)
    }

    pub fn pump_min_rpm(&self) -> Option<u32> {
        self.rpm(0x2F)
    }

    pub fn pump_max_rpm(&self) -> Option<u32> {
        self.rpm(0x31)
    }

    pub fn alarm_bits(&self) -> u8 {
        self.report[0x0E]
    }

    pub fn speed_signal_bits(&self) -> u8 {
        self.report[0x0F]
    }

    pub fn flow_alarm_raw(&self) -> u16 {
        self.word(0x12)
    }

    pub fn external_alarm_centidegrees(&self) -> i16 {
        self.word(0x16) as i16
    }

    pub fn coolant_alarm_centidegrees(&self) -> i16 {
        self.word(0x18) as i16
    }

    pub fn fan_mode_bits(&self) -> u8 {
        self.report[0x1A]
    }

    pub fn fan_power_byte(&self) -> u8 {
        self.report[0x1B]
    }

    pub fn fan_hysteresis_raw(&self) -> u16 {
        self.word(0x1C)
    }

    pub fn fan_source_raw(&self) -> u8 {
        self.report[0x1E]
    }

    pub fn fan_target_centidegrees(&self) -> i16 {
        self.word(0x1F) as i16
    }

    pub fn fan_pid_raw(&self) -> [u16; 3] {
        [self.word(0x21), self.word(0x23), self.word(0x25)]
    }

    pub fn fan_range_centidegrees(&self) -> [i16; 2] {
        [self.word(0x27) as i16, self.word(0x29) as i16]
    }

    pub fn fan_power_limits(&self) -> [u8; 2] {
        [self.report[0x2B], self.report[0x2C]]
    }

    pub fn rows(&self, fahrenheit: bool) -> Vec<Row> {
        let row = |section, name: String, value: String| Row {
            section,
            name,
            value,
        };
        let rpm = |value: Option<u32>| value.map_or_else(|| tr("no value"), |v| format!("{v} rpm"));
        let degrees = |centi: i16| {
            let celsius = f64::from(centi) / 100.0;
            if fahrenheit {
                format!("{:.2} °F", celsius * 1.8 + 32.0)
            } else {
                format!("{celsius:.2} °C")
            }
        };
        let power = |byte: u8| format!("{} % ({byte:#04x})", (u32::from(byte) * 100 + 127) / 255);
        let [p, i, d] = self.fan_pid_raw();
        let [low, high] = self.fan_range_centidegrees();
        let [minimum, maximum] = self.fan_power_limits();
        vec![
            row(Section::Pump, tr("Speed setting"), rpm(self.pump_rpm())),
            row(Section::Pump, tr("Minimum speed"), rpm(self.pump_min_rpm())),
            row(Section::Pump, tr("Maximum speed"), rpm(self.pump_max_rpm())),
            row(
                Section::Pump,
                tr("Mode bits (unverified)"),
                format!("{:#04x}", self.pump_mode_bits()),
            ),
            row(
                Section::Fan,
                tr("Mode"),
                bits(self.fan_mode_bits(), &FAN_MODE_BITS),
            ),
            row(
                Section::Fan,
                tr("Manual power"),
                power(self.fan_power_byte()),
            ),
            row(Section::Fan, tr("Minimum power"), power(minimum)),
            row(Section::Fan, tr("Maximum power"), power(maximum)),
            row(
                Section::Fan,
                tr("Controller temperature source (unverified)"),
                self.fan_source_raw().to_string(),
            ),
            row(
                Section::Fan,
                tr("Controller target temperature"),
                degrees(self.fan_target_centidegrees()),
            ),
            row(
                Section::Fan,
                tr("Controller temperature range"),
                // i18n: a range of two temperatures, such as 24.00 °C to 41.00 °C
                trf("{0} to {1}", &[&degrees(low), &degrees(high)]),
            ),
            row(
                Section::Fan,
                tr("Controller P, I and D (raw)"),
                format!("{p}, {i}, {d}"),
            ),
            row(
                Section::Fan,
                tr("Controller hysteresis (raw)"),
                self.fan_hysteresis_raw().to_string(),
            ),
            row(
                Section::Alarms,
                tr("Alarm sources"),
                bits(self.alarm_bits(), &ALARM_BITS),
            ),
            row(
                Section::Alarms,
                tr("Speed signal output"),
                bits(self.speed_signal_bits(), &SPEED_SIGNAL_BITS),
            ),
            row(
                Section::Alarms,
                tr("External temperature limit"),
                degrees(self.external_alarm_centidegrees()),
            ),
            row(
                Section::Alarms,
                tr("Coolant temperature limit"),
                degrees(self.coolant_alarm_centidegrees()),
            ),
            row(
                Section::Alarms,
                tr("Flow alarm limit (raw, unverified)"),
                self.flow_alarm_raw().to_string(),
            ),
            row(
                Section::System,
                tr("Aquabus address"),
                self.aquabus_address().to_string(),
            ),
            row(
                Section::System,
                tr("Connector use (unverified)"),
                match self.connector() {
                    // i18n: the aquabus or flow connector of an aquastream XT; {0} is the raw byte
                    0 => trf("flow sensor ({0})", &[&self.connector()]),
                    // i18n: the aquabus or flow connector of an aquastream XT; {0} is the raw byte
                    1 => trf("aquabus ({0})", &[&self.connector()]),
                    other => other.to_string(),
                },
            ),
            row(
                Section::System,
                tr("Report length"),
                // i18n: the length of a USB report; {0} is a number
                trf("{0} bytes", &[&self.report.len()]),
            ),
        ]
    }
}

fn bits(value: u8, names: &[&str]) -> String {
    let mut parts: Vec<String> = names
        .iter()
        .enumerate()
        .filter(|(bit, _)| value & (1 << bit) != 0)
        .map(|(_, name)| tr(name))
        .collect();
    let unnamed = value & !((1u16 << names.len()) - 1) as u8;
    if unnamed != 0 {
        // i18n: bits of a settings byte that have no known meaning; {0} is a byte such as 0x40
        parts.push(trf("unnamed bits {0}", &[&format!("{unnamed:#04x}")]));
    }
    if parts.is_empty() {
        // i18n: no bit of a settings byte is set
        parts.push(tr("none"));
    }
    format!("{} ({value:#04x})", parts.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAPTURE: [u8; 52] = [
        0x06, 0x0a, 0x00, 0x04, 0x00, 0x02, 0x08, 0x08, 0xda, 0x29, 0x70, 0x05, 0x03, 0x00, 0x10,
        0x04, 0x96, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc0, 0x12, 0xc0, 0x12, 0x01, 0xff, 0x64, 0x00,
        0x02, 0xac, 0x0d, 0x64, 0x00, 0x64, 0x00, 0x64, 0x00, 0x60, 0x09, 0x04, 0x10, 0x4c, 0xff,
        0x00, 0x00, 0x83, 0x32, 0x4c, 0x1d, 0x00,
    ];

    #[test]
    fn the_recorded_52_byte_report_decodes_to_its_settings() {
        let settings = Settings::parse(&CAPTURE).unwrap();
        assert_eq!(settings.report(), &CAPTURE);
        assert_eq!(settings.aquabus_address(), 10);
        assert_eq!(settings.connector(), 0);
        assert_eq!(settings.pump_mode_bits(), 0x04);
        assert_eq!(settings.pump_rpm(), Some(4200));
        assert_eq!(settings.pump_min_rpm(), Some(3480));
        assert_eq!(settings.pump_max_rpm(), Some(6000));
        assert_eq!(settings.alarm_bits(), 0x10);
        assert_eq!(settings.speed_signal_bits(), 0x04);
        assert_eq!(settings.flow_alarm_raw(), 0);
        assert_eq!(settings.external_alarm_centidegrees(), 4800);
        assert_eq!(settings.coolant_alarm_centidegrees(), 4800);
        assert_eq!(settings.fan_mode_bits(), 0x01);
        assert_eq!(settings.fan_power_byte(), 0xFF);
        assert_eq!(settings.fan_hysteresis_raw(), 100);
        assert_eq!(settings.fan_source_raw(), 2);
        assert_eq!(settings.fan_target_centidegrees(), 3500);
        assert_eq!(settings.fan_pid_raw(), [100, 100, 100]);
        assert_eq!(settings.fan_range_centidegrees(), [2400, 4100]);
        assert_eq!(settings.fan_power_limits(), [76, 255]);
    }

    #[test]
    fn the_rows_show_the_pump_mode_only_as_a_raw_byte() {
        let rows = Settings::parse(&CAPTURE).unwrap().rows(false);
        let value = |name: &str| {
            rows.iter()
                .find(|row| row.name == name)
                .map(|row| row.value.as_str())
        };
        assert_eq!(value("Mode bits (unverified)"), Some("0x04"));
        assert_eq!(value("Speed setting"), Some("4200 rpm"));
        assert_eq!(value("Mode"), Some("manual (0x01)"));
        assert_eq!(value("Manual power"), Some("100 % (0xff)"));
        assert_eq!(value("Minimum power"), Some("30 % (0x4c)"));
        assert_eq!(value("Alarm sources"), Some("flow (0x10)"));
        assert_eq!(value("Speed signal output"), Some("pump speed (0x04)"));
        assert_eq!(value("Coolant temperature limit"), Some("48.00 °C"));
        assert_eq!(
            value("Controller temperature range"),
            Some("24.00 °C to 41.00 °C")
        );
        assert_eq!(value("Connector use (unverified)"), Some("flow sensor (0)"));
        assert_eq!(value("Report length"), Some("52 bytes"));
        let pump: Vec<_> = rows.iter().filter(|r| r.section == Section::Pump).collect();
        assert!(pump.iter().all(|r| !r.value.contains("automatic")));
        assert!(pump.iter().all(|r| !r.value.contains("manual")));
        let fahrenheit = Settings::parse(&CAPTURE).unwrap().rows(true);
        assert!(fahrenheit.iter().any(|r| r.value == "118.40 °F"));
    }

    #[test]
    fn unnamed_and_missing_bits_and_zero_periods_stay_visible() {
        let mut report = CAPTURE;
        report[0x1A] = 0xC6;
        report[0x0E] = 0;
        report[0x08..0x0A].fill(0);
        let rows = Settings::parse(&report).unwrap().rows(false);
        let value = |name: &str| {
            rows.iter()
                .find(|row| row.name == name)
                .map(|row| row.value.clone())
        };
        assert_eq!(
            value("Mode").as_deref(),
            Some("automatic, hold minimum, unnamed bits 0xc0 (0xc6)")
        );
        assert_eq!(value("Alarm sources").as_deref(), Some("none (0x00)"));
        assert_eq!(value("Speed setting").as_deref(), Some("no value"));
    }

    #[test]
    fn only_the_two_known_lengths_with_the_settings_id_are_accepted() {
        let mut long = CAPTURE.to_vec();
        long.resize(66, 0);
        assert_eq!(Settings::parse(&long).unwrap().report().len(), 66);
        for len in [51, 53, 65, 67] {
            let mut report = CAPTURE.to_vec();
            report.resize(len, 0);
            assert_eq!(
                Settings::parse(&report),
                Err(SettingsError::WrongLength(len))
            );
        }
        assert_eq!(Settings::parse(&[]), Err(SettingsError::WrongLength(0)));
        let mut wrong = CAPTURE;
        wrong[0] = 0x04;
        assert_eq!(
            Settings::parse(&wrong),
            Err(SettingsError::WrongReportId(0x04))
        );
    }
}
