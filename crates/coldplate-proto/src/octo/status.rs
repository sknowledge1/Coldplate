use std::fmt;

use coldplate_i18n::trn;

use super::{
    FAN_COUNT, FIRST_STRIP_CHANNEL, OVERRIDE_CHANNELS, Override, SOFTWARE_SENSOR_COUNT,
    STATUS_FIRMWARE_OFFSET as FIRMWARE_OFFSET, STATUS_REPORT_ID, STATUS_REPORT_LEN, STRIP_COUNT,
    TEMP_SENSOR_COUNT,
};

const SERIAL_OFFSET: usize = 0x03;
const HARDWARE_OFFSET: usize = 0x07;
const SETTINGS_CHECKSUM_OFFSET: usize = 0x0F;
const UPTIME_OFFSET: usize = 0x14;
const STARTS_OFFSET: usize = 0x18;
const OPERATING_OFFSET: usize = 0x1C;
const TEMP_SENSORS_OFFSET: usize = 0x3D;
const SOFTWARE_SENSORS_OFFSET: usize = 0x45;
const SOFTWARE_UNITS_OFFSET: usize = 0x65;
const SUPPLY_VOLTAGE_OFFSET: usize = 0x75;
const TOTAL_CURRENT_OFFSET: usize = 0x77;
const TOTAL_POWER_OFFSET: usize = 0x79;
const FLOW_OFFSET: usize = 0x7B;
pub const FLOW_IN_HUNDREDTHS_FIRMWARE: u16 = 1020;
const FAN_OFFSETS: [usize; FAN_COUNT] = [0x7D, 0x8A, 0x97, 0xA4, 0xB1, 0xBE, 0xCB, 0xD8];
const FAN_TORQUE: usize = 10;
const FAN_FLAGS: usize = 12;
const FLAG_BOOSTING: u8 = 0x04;
const FLAG_NO_SPEED: u8 = 0x08;
const CONTROLLERS_OFFSET: usize = 0xE5;
const CONTROLLER_LEN: usize = 8;
const CONTROLLER_INPUT_OFFSET: usize = 0;
const CONTROLLER_OUTPUT_OFFSET: usize = 2;
const CONTROLLER_OUTPUT_SCALE: usize = 4;
const CONTROLLER_OUTPUT: usize = 6;
const ALARMS_NOW_OFFSET: usize = 0x137;
const ALARMS_SEEN_OFFSET: usize = 0x13B;

const SENSOR_ABSENT: i16 = 0x7FFF;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    WrongReportId { expected: u8, found: u8 },
    WrongLength { expected: usize, found: usize },
    TooShort { minimum: usize, found: usize },
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongReportId { expected, found } => {
                write!(f, "expected report ID {expected:#04x}, found {found:#04x}")
            }
            Self::WrongLength { expected, found } => {
                write!(f, "expected a report of {expected} bytes, found {found}")
            }
            Self::TooShort { minimum, found } => f.write_str(&trn(
                "expected a report of at least {n} byte, found {0}",
                "expected a report of at least {n} bytes, found {0}",
                *minimum,
                &[found],
            )),
        }
    }
}

impl std::error::Error for ParseError {}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FanStatus {
    pub power_centipercent: u16,
    pub voltage_centivolts: u16,
    pub current_milliamps: u16,
    pub power_centiwatts: u16,
    pub rpm: u16,
    pub torque_centinewton_cm: u16,
    pub controller_centipercent: u16,
    pub no_speed: bool,
    pub boosting: bool,
    pub input_offset: i16,
    pub output_offset: i16,
    pub output_scale: u16,
}

impl FanStatus {
    pub fn power_percent(&self) -> f32 {
        f32::from(self.power_centipercent) / 100.0
    }

    pub fn volts(&self) -> f32 {
        f32::from(self.voltage_centivolts) / 100.0
    }

    pub fn amps(&self) -> f32 {
        f32::from(self.current_milliamps) / 1000.0
    }

    pub fn watts(&self) -> f32 {
        f32::from(self.power_centiwatts) / 100.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StripStatus {
    pub output_scale: u16,
    pub output_centipercent: u16,
}

impl Default for StripStatus {
    fn default() -> Self {
        Self {
            output_scale: 1000,
            output_centipercent: 10_000,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Alarms(pub u16);

impl Alarms {
    pub fn any(self) -> bool {
        self.0 != 0
    }

    pub fn fan(self, index: usize) -> bool {
        index < FAN_COUNT && self.0 & (1 << index) != 0
    }

    pub fn temperature(self, index: usize) -> bool {
        index < TEMP_SENSOR_COUNT && self.0 & (1 << (8 + index)) != 0
    }

    pub fn flow(self) -> bool {
        self.0 & (1 << 12) != 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Temperature(pub i16);

impl Temperature {
    pub fn celsius(&self) -> f32 {
        f32::from(self.0) / 100.0
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub serial: (u16, u16),
    pub hardware: u16,
    pub firmware: u16,
    pub settings_checksum: u16,
    pub uptime_deciseconds: u32,
    pub starts: u32,
    pub operating_seconds: u32,
    pub supply_centivolts: u16,
    pub total_current_milliamps: u16,
    pub total_power_centiwatts: u16,
    pub flow_decilitres_per_hour: u16,
    pub temperatures: [Option<Temperature>; TEMP_SENSOR_COUNT],
    pub software_sensors: [Option<Temperature>; SOFTWARE_SENSOR_COUNT],
    pub software_units: [u8; SOFTWARE_SENSOR_COUNT],
    pub fans: [FanStatus; FAN_COUNT],
    pub strips: [StripStatus; STRIP_COUNT],
    pub alarms_now: Alarms,
    pub alarms_seen: Alarms,
}

impl Status {
    pub fn identity(report: &[u8]) -> Option<((u16, u16), u16)> {
        let end = (SERIAL_OFFSET + 4).max(FIRMWARE_OFFSET + 2);
        (report.first() == Some(&STATUS_REPORT_ID) && report.len() >= end).then(|| {
            (
                (
                    u16_at(report, SERIAL_OFFSET),
                    u16_at(report, SERIAL_OFFSET + 2),
                ),
                u16_at(report, FIRMWARE_OFFSET),
            )
        })
    }

    pub fn parse(report: &[u8]) -> Result<Self, ParseError> {
        if report.len() < STATUS_REPORT_LEN {
            return Err(ParseError::TooShort {
                minimum: STATUS_REPORT_LEN,
                found: report.len(),
            });
        }
        if report[0] != STATUS_REPORT_ID {
            return Err(ParseError::WrongReportId {
                expected: STATUS_REPORT_ID,
                found: report[0],
            });
        }

        let mut temperatures = [None; TEMP_SENSOR_COUNT];
        for (index, slot) in temperatures.iter_mut().enumerate() {
            *slot = sensor(report, TEMP_SENSORS_OFFSET + 2 * index);
        }

        let mut software_sensors = [None; SOFTWARE_SENSOR_COUNT];
        for (index, slot) in software_sensors.iter_mut().enumerate() {
            *slot = sensor(report, SOFTWARE_SENSORS_OFFSET + 2 * index);
        }

        let mut fans = [FanStatus::default(); FAN_COUNT];
        for (index, (fan, &base)) in fans.iter_mut().zip(&FAN_OFFSETS).enumerate() {
            let controller = CONTROLLERS_OFFSET + CONTROLLER_LEN * index;
            *fan = FanStatus {
                power_centipercent: u16_at(report, base),
                voltage_centivolts: u16_at(report, base + 2),
                current_milliamps: u16_at(report, base + 4),
                power_centiwatts: u16_at(report, base + 6),
                rpm: u16_at(report, base + 8),
                torque_centinewton_cm: u16_at(report, base + FAN_TORQUE),
                controller_centipercent: u16_at(report, controller + CONTROLLER_OUTPUT),
                no_speed: report[base + FAN_FLAGS] & FLAG_NO_SPEED != 0,
                boosting: report[base + FAN_FLAGS] & FLAG_BOOSTING != 0,
                input_offset: u16_at(report, controller + CONTROLLER_INPUT_OFFSET) as i16,
                output_offset: u16_at(report, controller + CONTROLLER_OUTPUT_OFFSET) as i16,
                output_scale: u16_at(report, controller + CONTROLLER_OUTPUT_SCALE),
            };
        }

        let mut strips = [StripStatus::default(); STRIP_COUNT];
        for (index, strip) in strips.iter_mut().enumerate() {
            let controller = CONTROLLERS_OFFSET + CONTROLLER_LEN * (FAN_COUNT + index);
            *strip = StripStatus {
                output_scale: u16_at(report, controller + CONTROLLER_OUTPUT_SCALE),
                output_centipercent: u16_at(report, controller + CONTROLLER_OUTPUT),
            };
        }

        Ok(Self {
            serial: (
                u16_at(report, SERIAL_OFFSET),
                u16_at(report, SERIAL_OFFSET + 2),
            ),
            hardware: u16_at(report, HARDWARE_OFFSET),
            firmware: u16_at(report, FIRMWARE_OFFSET),
            settings_checksum: u16_at(report, SETTINGS_CHECKSUM_OFFSET),
            uptime_deciseconds: u32_at(report, UPTIME_OFFSET),
            starts: u32_at(report, STARTS_OFFSET),
            operating_seconds: u32_at(report, OPERATING_OFFSET),
            supply_centivolts: u16_at(report, SUPPLY_VOLTAGE_OFFSET),
            total_current_milliamps: u16_at(report, TOTAL_CURRENT_OFFSET),
            total_power_centiwatts: u16_at(report, TOTAL_POWER_OFFSET),
            flow_decilitres_per_hour: flow_from_report(
                u16_at(report, FLOW_OFFSET),
                u16_at(report, FIRMWARE_OFFSET),
            ),
            temperatures,
            software_sensors,
            software_units: std::array::from_fn(|n| report[SOFTWARE_UNITS_OFFSET + n]),
            fans,
            strips,
            alarms_now: Alarms(u16_at(report, ALARMS_NOW_OFFSET)),
            alarms_seen: Alarms(u16_at(report, ALARMS_SEEN_OFFSET)),
        })
    }

    pub fn to_report(&self) -> Vec<u8> {
        let mut report = vec![0u8; STATUS_REPORT_LEN];
        report[0] = STATUS_REPORT_ID;
        let mut put = |offset: usize, value: u16| {
            report[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
        };
        put(SERIAL_OFFSET, self.serial.0);
        put(SERIAL_OFFSET + 2, self.serial.1);
        put(HARDWARE_OFFSET, self.hardware);
        put(FIRMWARE_OFFSET, self.firmware);
        put(SETTINGS_CHECKSUM_OFFSET, self.settings_checksum);
        for (offset, value) in [
            (UPTIME_OFFSET, self.uptime_deciseconds),
            (STARTS_OFFSET, self.starts),
            (OPERATING_OFFSET, self.operating_seconds),
        ] {
            put(offset, (value >> 16) as u16);
            put(offset + 2, value as u16);
        }
        put(SUPPLY_VOLTAGE_OFFSET, self.supply_centivolts);
        put(TOTAL_CURRENT_OFFSET, self.total_current_milliamps);
        put(TOTAL_POWER_OFFSET, self.total_power_centiwatts);
        let flow = self.flow_decilitres_per_hour;
        put(
            FLOW_OFFSET,
            if self.firmware == FLOW_IN_HUNDREDTHS_FIRMWARE {
                flow.saturating_mul(10)
            } else {
                flow
            },
        );
        let raw = |sensor: &Option<Temperature>| sensor.map_or(SENSOR_ABSENT, |t| t.0) as u16;
        for (index, sensor) in self.temperatures.iter().enumerate() {
            put(TEMP_SENSORS_OFFSET + 2 * index, raw(sensor));
        }
        for (index, sensor) in self.software_sensors.iter().enumerate() {
            put(SOFTWARE_SENSORS_OFFSET + 2 * index, raw(sensor));
        }
        for (index, (fan, &base)) in self.fans.iter().zip(&FAN_OFFSETS).enumerate() {
            put(base, fan.power_centipercent);
            put(base + 2, fan.voltage_centivolts);
            put(base + 4, fan.current_milliamps);
            put(base + 6, fan.power_centiwatts);
            put(base + 8, fan.rpm);
            put(base + FAN_TORQUE, fan.torque_centinewton_cm);
            let controller = CONTROLLERS_OFFSET + CONTROLLER_LEN * index;
            put(controller + CONTROLLER_OUTPUT, fan.controller_centipercent);
            put(
                controller + CONTROLLER_INPUT_OFFSET,
                fan.input_offset as u16,
            );
            put(
                controller + CONTROLLER_OUTPUT_OFFSET,
                fan.output_offset as u16,
            );
            put(controller + CONTROLLER_OUTPUT_SCALE, fan.output_scale);
        }
        for (index, strip) in self.strips.iter().enumerate() {
            let controller = CONTROLLERS_OFFSET + CONTROLLER_LEN * (FAN_COUNT + index);
            put(controller + CONTROLLER_OUTPUT_SCALE, strip.output_scale);
            put(controller + CONTROLLER_OUTPUT, strip.output_centipercent);
        }
        put(ALARMS_NOW_OFFSET, self.alarms_now.0);
        put(ALARMS_SEEN_OFFSET, self.alarms_seen.0);
        report[SOFTWARE_UNITS_OFFSET..][..SOFTWARE_SENSOR_COUNT]
            .copy_from_slice(&self.software_units);
        for (fan, &base) in self.fans.iter().zip(&FAN_OFFSETS) {
            if fan.no_speed {
                report[base + FAN_FLAGS] |= FLAG_NO_SPEED;
            }
            if fan.boosting {
                report[base + FAN_FLAGS] |= FLAG_BOOSTING;
            }
        }
        report
    }

    pub fn overrides(&self) -> [Override; OVERRIDE_CHANNELS] {
        let mut held = [Override::NONE; OVERRIDE_CHANNELS];
        for (held, fan) in held.iter_mut().zip(&self.fans) {
            *held = Override {
                input_offset: fan.input_offset,
                output_offset: fan.output_offset,
                output_scale: fan.output_scale as i16,
            };
        }
        for (held, strip) in held[FIRST_STRIP_CHANNEL..].iter_mut().zip(&self.strips) {
            held.output_scale = strip.output_scale as i16;
        }
        held
    }

    pub fn serial_text(&self) -> String {
        format!("{:05}-{:05}", self.serial.0, self.serial.1)
    }
}

pub fn blank_serial(report: &mut [u8]) {
    if let Some(serial) = report.get_mut(SERIAL_OFFSET..SERIAL_OFFSET + 4) {
        serial.fill(0);
    }
}

fn flow_from_report(raw: u16, firmware: u16) -> u16 {
    if firmware == FLOW_IN_HUNDREDTHS_FIRMWARE {
        raw / 10 + u16::from(raw % 10 >= 5)
    } else {
        raw
    }
}

fn u16_at(report: &[u8], offset: usize) -> u16 {
    u16::from_be_bytes([report[offset], report[offset + 1]])
}

fn u32_at(report: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes([
        report[offset],
        report[offset + 1],
        report[offset + 2],
        report[offset + 3],
    ])
}

fn sensor(report: &[u8], offset: usize) -> Option<Temperature> {
    let raw = u16_at(report, offset) as i16;
    (raw != SENSOR_ABSENT).then_some(Temperature(raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recorded_report() -> Vec<u8> {
        let text = include_str!("../../testdata/status-firmware-1021.hex");
        let digits: String = text.lines().filter(|line| !line.starts_with('#')).collect();
        (0..digits.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&digits[at..at + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn decodes_fan_readings_checksum_and_counters_from_the_recorded_report() {
        let status = Status::parse(&recorded_report()).unwrap();
        let torques: Vec<u16> = status
            .fans
            .iter()
            .map(|fan| fan.torque_centinewton_cm)
            .collect();
        assert_eq!(torques, [28, 7, 4, 7, 9, 4, 0, 0]);
        assert_eq!(status.fans[0].rpm, 478);
        assert_eq!(status.settings_checksum, 0x3FF8);
        assert_eq!(status.uptime_deciseconds, 1586);
        assert_eq!(status.starts, 4188);
    }

    #[test]
    fn flow_uses_the_scale_of_its_firmware() {
        for (firmware, raw, flow) in [(1019, 1198, 1198), (1020, 19119, 1912), (1021, 1198, 1198)] {
            let mut report = recorded_report();
            report[FIRMWARE_OFFSET..FIRMWARE_OFFSET + 2]
                .copy_from_slice(&u16::to_be_bytes(firmware));
            report[FLOW_OFFSET..FLOW_OFFSET + 2].copy_from_slice(&u16::to_be_bytes(raw));
            let status = Status::parse(&report).unwrap();
            assert_eq!(status.flow_decilitres_per_hour, flow);
            assert_eq!(Status::parse(&status.to_report()).unwrap(), status);
        }
    }
}
