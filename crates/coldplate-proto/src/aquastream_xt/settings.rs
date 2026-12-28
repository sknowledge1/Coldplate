use coldplate_i18n::{tr, tr_later, trf};

use crate::report::{ReportError, check};

pub use crate::catalogue::aquastream_xt::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LENS};
pub const SETTINGS_REQUEST_LEN: usize = 67;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Pump,
    FanMode,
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
    tr_later("Manual"),
    tr_later("Automatic"),
    tr_later("never go below the minimum"),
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
    pub fn parse(report: &[u8]) -> Result<Self, ReportError> {
        check(report, SETTINGS_REPORT_ID, &SETTINGS_REPORT_LENS)?;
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

    pub fn pump_mode_bits(&self) -> u8 {
        self.report[0x03]
    }

    fn rpm(&self, offset: usize) -> Option<u32> {
        let period = u32::from(self.word(offset));
        (45_000_000 + period / 2).checked_div(period)
    }

    pub fn fan_mode_bits(&self) -> u8 {
        self.report[0x1A]
    }

    pub fn fan_power_byte(&self) -> u8 {
        self.report[0x1B]
    }

    pub fn rows(&self, fahrenheit: bool) -> Vec<Row> {
        let row = |section, name: String, value: String| Row {
            section,
            name,
            value,
        };
        let rpm = |offset| {
            let value = self.rpm(offset);
            value.map_or_else(|| tr("no value"), |v| format!("{v} rpm"))
        };
        let degrees = |offset| {
            let celsius = f64::from(self.word(offset) as i16) / 100.0;
            if fahrenheit {
                format!("{:.2} °F", celsius * 1.8 + 32.0)
            } else {
                format!("{celsius:.2} °C")
            }
        };
        let power = |byte: u8| format!("{} %", (u32::from(byte) * 100 + 127) / 255);
        let [p, i, d] = [0x21, 0x23, 0x25].map(|at| self.word(at));
        let mut rows = vec![
            row(Section::Pump, tr("Speed setting"), rpm(0x08)),
            row(Section::Pump, tr("Minimum speed"), rpm(0x2F)),
            row(Section::Pump, tr("Maximum speed"), rpm(0x31)),
            row(
                Section::FanMode,
                tr("Mode"),
                bits(self.fan_mode_bits(), &FAN_MODE_BITS),
            ),
            row(Section::Fan, tr("Minimum power"), power(self.report[0x2B])),
            row(Section::Fan, tr("Maximum power"), power(self.report[0x2C])),
            row(
                Section::Alarms,
                tr("Alarm sources"),
                bits(self.report[0x0E], &ALARM_BITS),
            ),
            row(
                Section::Alarms,
                tr("Speed signal output"),
                bits(self.report[0x0F], &SPEED_SIGNAL_BITS),
            ),
            row(
                Section::Alarms,
                tr("External temperature limit"),
                degrees(0x16),
            ),
            row(
                Section::Alarms,
                tr("Coolant temperature limit"),
                degrees(0x18),
            ),
            row(
                Section::Alarms,
                tr("Flow limit (unit unknown)"),
                self.word(0x12).to_string(),
            ),
            row(
                Section::System,
                tr("Aquabus address"),
                self.report[0x01].to_string(),
            ),
            row(
                Section::System,
                tr("Connector use (unverified)"),
                match self.report[0x02] {
                    // i18n: what the aquabus or flow connector of an aquastream XT is used for
                    0 => tr("Flow sensor"),
                    1 => "Aquabus".into(),
                    other => trf("Unknown ({0})", &[&format!("{other:#04x}")]),
                },
            ),
        ];
        rows.extend([
            row(
                Section::FanMode,
                tr("Controller source (unverified)"),
                // i18n: an input of the pump, by its number
                trf("Input {0}", &[&self.report[0x1E]]),
            ),
            row(Section::FanMode, tr("Target temperature"), degrees(0x1F)),
            row(
                Section::FanMode,
                tr("Controller temperature range"),
                // i18n: a range of two temperatures, such as 24.00 °C to 41.00 °C
                trf("{0} to {1}", &[&degrees(0x27), &degrees(0x29)]),
            ),
            row(
                Section::FanMode,
                tr("Controller P, I and D"),
                format!("{p}, {i}, {d}"),
            ),
            row(
                Section::FanMode,
                tr("Controller hysteresis (unit unknown)"),
                self.word(0x1C).to_string(),
            ),
        ]);
        if !self.fan_manual() {
            rows.push(row(
                Section::FanMode,
                tr("Manual power"),
                power(self.fan_power_byte()),
            ));
        }
        rows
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
        // i18n: a value of a device setting that has no known meaning; {0} is a byte such as 0x40
        parts.push(trf("Unknown ({0})", &[&format!("{unnamed:#04x}")]));
    }
    if parts.is_empty() {
        parts.push(tr("None"));
    }
    let text = parts.join(", ");
    let mut letters = text.chars();
    letters
        .next()
        .into_iter()
        .flat_map(char::to_uppercase)
        .chain(letters)
        .collect()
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
        assert_eq!(settings.pump_mode_bits(), 0x04);
        assert_eq!(settings.fan_mode_bits(), 0x01);
        assert_eq!(settings.fan_power_byte(), 0xFF);
        let rows = settings.rows(false);
        let rows: Vec<_> = rows.iter().map(|r| (&*r.name, &*r.value)).collect();
        assert_eq!(
            rows,
            [
                ("Speed setting", "4200 rpm"),
                ("Minimum speed", "3480 rpm"),
                ("Maximum speed", "6000 rpm"),
                ("Mode", "Manual"),
                ("Minimum power", "30 %"),
                ("Maximum power", "100 %"),
                ("Alarm sources", "Flow"),
                ("Speed signal output", "Pump speed"),
                ("External temperature limit", "48.00 °C"),
                ("Coolant temperature limit", "48.00 °C"),
                ("Flow limit (unit unknown)", "0"),
                ("Aquabus address", "10"),
                ("Connector use (unverified)", "Flow sensor"),
                ("Controller source (unverified)", "Input 2"),
                ("Target temperature", "35.00 °C"),
                ("Controller temperature range", "24.00 °C to 41.00 °C"),
                ("Controller P, I and D", "100, 100, 100"),
                ("Controller hysteresis (unit unknown)", "100"),
            ]
        );
    }

    #[test]
    fn only_the_known_lengths_with_the_settings_id_are_accepted() {
        let mut long = CAPTURE.to_vec();
        long.resize(66, 0);
        assert_eq!(Settings::parse(&long).unwrap().report().len(), 66);
        let short = Settings::parse(&CAPTURE[..51]).unwrap();
        assert_eq!(short.rows(false)[2].value, "6000 rpm");
        for len in [50, 53, 65, 67] {
            let mut report = CAPTURE.to_vec();
            report.resize(len, 0);
            assert!(
                matches!(Settings::parse(&report), Err(ReportError::WrongLength { found, .. }) if found == len)
            );
        }
        assert!(matches!(
            Settings::parse(&[]),
            Err(ReportError::WrongLength { found: 0, .. })
        ));
        let mut wrong = CAPTURE;
        wrong[0] = 0x04;
        assert!(matches!(
            Settings::parse(&wrong),
            Err(ReportError::WrongReportId { found: 0x04, .. })
        ));
    }
}
