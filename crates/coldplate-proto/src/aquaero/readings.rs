use super::{
    ALARM_OFFSET, AMPLIFIER_COUNT, AMPLIFIER_START, AQUABUS_SENSOR_COUNT, AQUABUS_SENSOR_START,
    EXPANSION_TEMPERATURE_START, FAN_COUNT, FAN_RECORD_LEN, FAN_RECORD_START, FIRMWARE_OFFSET,
    FIRST_AMPLIFIER_SOURCE, FLOW_COUNT, FLOW_START, HARDWARE_OFFSET, LED_CHANNEL_START,
    LONG_STATUS_FIRMWARE, NO_FAN, NO_PUMP_VALUE, NO_SENSOR, POWER_OUTPUT_START, PROFILE_OFFSET,
    PUMP_COUNT, PUMP_OFFLINE, PUMP_RECORD_LEN, PUMP_RECORD_START, READINGS_STATUS_LENS,
    RELAY_OFFSET, SOFTWARE_SENSOR_COUNT, SOFTWARE_SENSOR_START, SOURCE_COUNT, STRUCTURE_OFFSET,
    STRUCTURE_VERSION, SettingsError, Status, TEMPERATURE_COUNT, TEMPERATURE_START,
    VIRTUAL_SENSOR_COUNT, VIRTUAL_SENSOR_START,
};
use crate::catalogue::aquaero::STATUS_REPORT_ID;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FanReading {
    pub rpm: u16,
    pub power_centipercent: u16,
    pub voltage_centivolts: u16,
    pub current_milliamps: u16,
    pub power_centiwatts: u16,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PumpReading {
    pub rpm: Option<u16>,
    pub voltage_centivolts: Option<u16>,
    pub current_milliamps: Option<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Readings {
    pub status: Status,
    pub temperatures: [Option<i16>; TEMPERATURE_COUNT],
    pub expansion_temperatures: [Option<i16>; TEMPERATURE_COUNT],
    pub software_sensors: [Option<i16>; SOFTWARE_SENSOR_COUNT],
    pub virtual_sensors: [Option<i16>; VIRTUAL_SENSOR_COUNT],
    pub aquabus_sensors: [Option<i16>; AQUABUS_SENSOR_COUNT],
    pub amplifiers: [Option<i16>; AMPLIFIER_COUNT],
    pub flows: [Option<u16>; FLOW_COUNT],
    pub fans: [Option<FanReading>; FAN_COUNT],
    pub pumps: [PumpReading; PUMP_COUNT],
    pub led_channels: [u16; 3],
    pub relay: u16,
    pub power_outputs: [u16; 2],
    /// The active profile, counted from 0.
    pub profile: u8,
    /// The alarm level now in force. 0 is the level without an alarm.
    pub alarm: u8,
}

impl Readings {
    pub fn from_report(report: &[u8]) -> Result<Self, SettingsError> {
        let status = Status::from_report(report)?;
        if !READINGS_STATUS_LENS.contains(&report.len()) {
            return Err(SettingsError::ReadingsLength {
                found: report.len(),
            });
        }
        if status.structure != STRUCTURE_VERSION {
            return Err(SettingsError::ReadingsStructure {
                found: status.structure,
            });
        }
        let word = |offset: usize| u16::from_be_bytes([report[offset], report[offset + 1]]);
        let sensor = |offset: usize| Some(word(offset)).filter(|&raw| raw != NO_SENSOR);
        let temperature = |offset: usize| sensor(offset).map(|raw| raw as i16);
        Ok(Self {
            status,
            temperatures: std::array::from_fn(|n| temperature(TEMPERATURE_START + 2 * n)),
            expansion_temperatures: std::array::from_fn(|n| {
                temperature(EXPANSION_TEMPERATURE_START + 2 * n)
            }),
            software_sensors: std::array::from_fn(|n| temperature(SOFTWARE_SENSOR_START + 2 * n)),
            virtual_sensors: std::array::from_fn(|n| temperature(VIRTUAL_SENSOR_START + 2 * n)),
            aquabus_sensors: std::array::from_fn(|n| temperature(AQUABUS_SENSOR_START + 2 * n)),
            amplifiers: std::array::from_fn(|n| temperature(AMPLIFIER_START + 2 * n)),
            flows: std::array::from_fn(|n| sensor(FLOW_START + 2 * n)),
            fans: std::array::from_fn(|n| {
                let record = FAN_RECORD_START + FAN_RECORD_LEN * n;
                Some(word(record))
                    .filter(|&rpm| rpm != NO_FAN)
                    .map(|rpm| FanReading {
                        rpm,
                        power_centipercent: word(record + 2),
                        voltage_centivolts: word(record + 4),
                        current_milliamps: word(record + 6),
                        power_centiwatts: word(record + 8),
                    })
            }),
            pumps: std::array::from_fn(|n| {
                let record = PUMP_RECORD_START + PUMP_RECORD_LEN * n;
                if report[record + 1] == 0xFF
                    || report[record..record + PUMP_RECORD_LEN] == [0; PUMP_RECORD_LEN]
                {
                    return PumpReading::default();
                }
                let value =
                    |offset: usize| Some(word(record + offset)).filter(|&v| v != NO_PUMP_VALUE);
                PumpReading {
                    rpm: value(2),
                    voltage_centivolts: value(4),
                    current_milliamps: value(6),
                }
            }),
            led_channels: std::array::from_fn(|n| word(LED_CHANNEL_START + 2 * n)),
            relay: word(RELAY_OFFSET),
            power_outputs: std::array::from_fn(|n| word(POWER_OUTPUT_START + 2 * n)),
            profile: report[PROFILE_OFFSET],
            alarm: report[ALARM_OFFSET],
        })
    }

    pub fn sources(&self) -> [Option<i16>; SOURCE_COUNT] {
        let mut sources = [None; SOURCE_COUNT];
        let all = self
            .temperatures
            .iter()
            .chain(&self.expansion_temperatures)
            .chain(&self.software_sensors)
            .chain(&self.virtual_sensors);
        for (source, &value) in sources.iter_mut().zip(all) {
            *source = value;
        }
        for (source, &value) in sources[FIRST_AMPLIFIER_SOURCE..]
            .iter_mut()
            .zip(&self.amplifiers)
        {
            *source = value;
        }
        sources
    }

    pub fn to_report(&self, firmware: u16, hardware: u16) -> Vec<u8> {
        let long = usize::from(firmware >= LONG_STATUS_FIRMWARE);
        let mut report = vec![0u8; READINGS_STATUS_LENS[long]];
        report[0] = STATUS_REPORT_ID;
        let mut put = |offset: usize, word: u16| {
            report[offset..offset + 2].copy_from_slice(&word.to_be_bytes());
        };
        put(STRUCTURE_OFFSET, STRUCTURE_VERSION);
        put(FIRMWARE_OFFSET, firmware);
        put(HARDWARE_OFFSET, hardware);
        let sensor = |value: Option<u16>| value.unwrap_or(NO_SENSOR);
        let temperatures = [
            (TEMPERATURE_START, &self.temperatures[..]),
            (
                EXPANSION_TEMPERATURE_START,
                &self.expansion_temperatures[..],
            ),
            (SOFTWARE_SENSOR_START, &self.software_sensors[..]),
            (VIRTUAL_SENSOR_START, &self.virtual_sensors[..]),
            (AQUABUS_SENSOR_START, &self.aquabus_sensors[..]),
            (AMPLIFIER_START, &self.amplifiers[..]),
        ];
        for (start, values) in temperatures {
            for (n, value) in values.iter().enumerate() {
                put(start + 2 * n, sensor(value.map(|raw| raw as u16)));
            }
        }
        for (n, value) in self.flows.iter().enumerate() {
            put(FLOW_START + 2 * n, sensor(*value));
        }
        for (n, fan) in self.fans.iter().enumerate() {
            let record = FAN_RECORD_START + FAN_RECORD_LEN * n;
            let fan = fan.unwrap_or(FanReading {
                rpm: NO_FAN,
                power_centipercent: 10_000,
                voltage_centivolts: 0,
                current_milliamps: 0,
                power_centiwatts: 0,
            });
            put(record, fan.rpm);
            put(record + 2, fan.power_centipercent);
            put(record + 4, fan.voltage_centivolts);
            put(record + 6, fan.current_milliamps);
            put(record + 8, fan.power_centiwatts);
        }
        for (n, pump) in self.pumps.iter().enumerate() {
            let record = PUMP_RECORD_START + PUMP_RECORD_LEN * n;
            put(
                record,
                if *pump == PumpReading::default() {
                    PUMP_OFFLINE
                } else {
                    0x0100
                },
            );
            put(record + 2, pump.rpm.unwrap_or(NO_PUMP_VALUE));
            put(record + 4, pump.voltage_centivolts.unwrap_or(NO_PUMP_VALUE));
            put(record + 6, pump.current_milliamps.unwrap_or(NO_PUMP_VALUE));
        }
        for (n, &value) in self.led_channels.iter().enumerate() {
            put(LED_CHANNEL_START + 2 * n, value);
        }
        put(RELAY_OFFSET, self.relay);
        for (n, &value) in self.power_outputs.iter().enumerate() {
            put(POWER_OUTPUT_START + 2 * n, value);
        }
        report[PROFILE_OFFSET] = self.profile;
        report[ALARM_OFFSET] = self.alarm;
        report
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::hex;
    use super::super::{AMPLIFIER_COUNT, FAN_COUNT, FLOW_COUNT, Status};
    use super::*;
    use crate::catalogue::aquaero::STATUS_REPORT_ID;

    #[test]
    fn firmware_2104_status_readings_keep_the_871_byte_offsets() {
        let mut report = vec![0u8; 903];
        report[0] = STATUS_REPORT_ID;
        let mut put = |offset: usize, words: &[u16]| {
            for (n, word) in words.iter().enumerate() {
                report[offset + 2 * n..offset + 2 * n + 2].copy_from_slice(&word.to_be_bytes());
            }
        };
        put(0x05, &[1200, 0x1234, 0x5678, 2104, 0, 5600]);
        put(
            0x65,
            &[2584, 0x7FFF, 2609, 0x7FFF, 0x7FFF, 2489, 0x7FFF, 2509],
        );
        put(
            0x75,
            &[0x7FFF, 0x7FFF, 2881, 0, 0x7FFF, 0x7FFF, 0x7FFF, 0x7FFF],
        );
        put(0x85, &[5000; 8]);
        put(0x95, &[(-2881i16) as u16, 0x7FFF, 0x7FFF, 0x7FFF]);
        put(0x9D, &[0x7FFF; 16]);
        put(0xBD, &[2685, 2685, 2713, 2713]);
        put(0xC5, &[0x7FFF; 8]);
        put(0xF9, &[0, 0]);
        put(0xFD, &[0x7FFF; 12]);
        put(0x167, &[1447, 10000, 1189, 113, 134, 0]);
        put(0x173, &[0, 10000, 1197, 0, 0, 0]);
        put(0x17F, &[0, 10000, 1193, 0, 0, 0]);
        put(0x18B, &[1723, 10000, 1199, 96, 115, 0]);
        for n in 4..FAN_COUNT {
            put(0x167 + 12 * n, &[0xFFFF, 10000]);
        }
        for n in 0..6 {
            put(0x1F7 + 8 * n, &[0x02FF, 0xFFFF, 0xFFFF, 0xFFFF]);
        }
        put(0x23F, &[10000, 0, 3421, 0, 10000, 10000]);
        report[0x380] = 0x01;
        report[0x37] = 2;

        let readings = Readings::from_report(&report).unwrap();
        assert_eq!(
            readings.status,
            Status {
                structure: 1200,
                firmware: 2104,
                hardware: 5600
            }
        );
        assert_eq!(readings.alarm, 2);
        let none = None;
        assert_eq!(
            readings.temperatures,
            [
                Some(2584),
                none,
                Some(2609),
                none,
                none,
                Some(2489),
                none,
                Some(2509)
            ]
        );
        assert_eq!(
            readings.expansion_temperatures,
            [none, none, Some(2881), Some(0), none, none, none, none]
        );
        assert_eq!(readings.software_sensors, [Some(5000); 8]);
        assert_eq!(readings.virtual_sensors, [Some(-2881), none, none, none]);
        let sources = readings.sources();
        assert_eq!(sources[..8], readings.temperatures);
        assert_eq!(sources[8..16], readings.expansion_temperatures);
        assert_eq!(sources[16..24], readings.software_sensors);
        assert_eq!(sources[24..28], readings.virtual_sensors);
        assert_eq!(sources[28..0x2C], [none; 16]);
        assert_eq!(
            sources[0x2C..],
            [Some(2685), Some(2685), Some(2713), Some(2713)]
        );
        assert_eq!(readings.aquabus_sensors, [none; 16]);
        let mut amplifiers = [None; AMPLIFIER_COUNT];
        amplifiers[..4].copy_from_slice(&[Some(2685), Some(2685), Some(2713), Some(2713)]);
        assert_eq!(readings.amplifiers, amplifiers);
        let mut flows = [None; FLOW_COUNT];
        flows[..2].copy_from_slice(&[Some(0), Some(0)]);
        assert_eq!(readings.flows, flows);
        let fan =
            |rpm, power_centipercent, voltage_centivolts, current_milliamps, power_centiwatts| {
                Some(FanReading {
                    rpm,
                    power_centipercent,
                    voltage_centivolts,
                    current_milliamps,
                    power_centiwatts,
                })
            };
        let mut fans = [None; FAN_COUNT];
        fans[0] = fan(1447, 10000, 1189, 113, 134);
        fans[1] = fan(0, 10000, 1197, 0, 0);
        fans[2] = fan(0, 10000, 1193, 0, 0);
        fans[3] = fan(1723, 10000, 1199, 96, 115);
        assert_eq!(readings.fans, fans);
        assert_eq!(readings.pumps, [PumpReading::default(); 6]);
        assert_eq!(readings.led_channels, [10000, 0, 3421]);
        assert_eq!(readings.relay, 0);
        assert_eq!(readings.power_outputs, [10000; 2]);

        let written = readings.to_report(2104, 5600);
        assert_eq!(written.len(), 903);
        assert_eq!(Readings::from_report(&written), Ok(readings));
        assert_eq!(written[0x65..0x24B], report[0x65..0x24B]);
        let short = readings.to_report(2099, 5600);
        assert_eq!(short.len(), 871);
        let mut expected = readings;
        expected.status.firmware = 2099;
        assert_eq!(Readings::from_report(&short), Ok(expected));
    }

    #[test]
    fn aquaero_6_output_words_are_independent_of_the_second_led_triplet_and_presets() {
        let mut report = [0; 903];
        report[0] = 1;
        report[5..7].copy_from_slice(&1200u16.to_be_bytes());
        report[11..13].copy_from_slice(&2104u16.to_be_bytes());
        report[15..17].copy_from_slice(&6000u16.to_be_bytes());
        report[0x23F..0x24B].copy_from_slice(&hex("2710 0000 0629 0000 16FA 16FA"));
        let readings = Readings::from_report(&report).unwrap();
        assert_eq!(readings.led_channels, [10000, 0, 1577]);
        assert_eq!(readings.relay, 0);
        assert_eq!(readings.power_outputs, [5882; 2]);

        report[0x23F..0x24B].fill(0);
        report[11..13].copy_from_slice(&2009u16.to_be_bytes());
        let short = Readings::from_report(&report[..871]).unwrap();
        assert_eq!(short.led_channels, [0; 3]);
        assert_eq!(short.relay, 0);
        assert_eq!(short.power_outputs, [0; 2]);

        report[11..13].copy_from_slice(&2104u16.to_be_bytes());
        report[0x2E3..0x2E5].copy_from_slice(&3500u16.to_be_bytes());
        for triplet in ["2710 0000 2096", "020A 2710 0000"] {
            report[0x31F..0x325].copy_from_slice(&hex(triplet));
            let zero = Readings::from_report(&report).unwrap();
            assert_eq!(zero.led_channels, [0; 3]);
            assert_eq!(zero.relay, 0);
            assert_eq!(zero.power_outputs, [0; 2]);
        }

        for (len, firmware) in [(871, 2009u16), (903, 2104)] {
            report[11..13].copy_from_slice(&firmware.to_be_bytes());
            report[0x23F..0x24B].copy_from_slice(&hex("2710 2711 FFFF 0000 16FA 7FFF"));
            let mut expected = Readings::from_report(&report[..len]).unwrap();
            assert_eq!(expected.led_channels, [10000, 10001, 65535]);
            assert_eq!(expected.power_outputs, [5882, 32767]);
            for (offset, value) in [(0x23E, 0xA5), (0x24B, 0x5A)] {
                report[offset] = value;
                assert_eq!(Readings::from_report(&report[..len]), Ok(expected));
                report[offset] = 0;
            }
            report[0x245..0x247].copy_from_slice(&[0xFF, 0xFF]);
            expected.relay = 65535;
            assert_eq!(Readings::from_report(&report[..len]), Ok(expected));
            let encoded = expected.to_report(firmware, 6000);
            assert_eq!(encoded[0x23F..0x24B], report[0x23F..0x24B]);
        }

        for len in [870, 872, 902, 904] {
            let mut invalid = report.to_vec();
            invalid.resize(len, 0);
            assert!(Readings::from_report(&invalid).is_err());
        }
        report[0] = 3;
        assert!(Readings::from_report(&report).is_err());
        report[0] = 1;
        report[5..7].copy_from_slice(&1013u16.to_be_bytes());
        assert!(Readings::from_report(&report).is_err());
    }
}
