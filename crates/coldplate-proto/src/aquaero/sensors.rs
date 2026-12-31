use super::{
    Controller, Controls, Model, NO_SENSOR, NO_SOURCE, SOFTWARE_REPORT_ID, SOFTWARE_REPORT_LEN,
    SOFTWARE_SENSOR_COUNT, SettingsError, VIRTUAL_SENSOR_COUNT,
};
use crate::hid_descriptor::{self, ReportKind};

pub type SoftwareValues = [Option<i16>; SOFTWARE_SENSOR_COUNT];

pub fn software_sensor_report(values: &SoftwareValues) -> [u8; SOFTWARE_REPORT_LEN] {
    let mut report = [0; SOFTWARE_REPORT_LEN];
    report[0] = SOFTWARE_REPORT_ID;
    for (word, value) in report[1..].as_chunks_mut::<2>().0.iter_mut().zip(values) {
        let raw = value.map_or(NO_SENSOR, |v| v.clamp(-32766, 32766) as u16);
        *word = raw.to_be_bytes();
    }
    report
}

pub fn takes_software_sensors(descriptor: &[u8]) -> bool {
    hid_descriptor::report_len(descriptor, ReportKind::Output, SOFTWARE_REPORT_ID)
        == Some(SOFTWARE_REPORT_LEN)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Software {
    pub state: u8,
    pub fallback: Option<i16>,
    pub timeout: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct VirtualSensor {
    pub(super) sources: [u16; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LedController {
    pub(super) source: u16,
    pub(super) mode: u8,
}

const LED_BY_SENSOR: u8 = 0;
const LED_LAST_MODE: u8 = 3;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SoftwareUsers {
    pub virtual_sensors: Vec<usize>,
    pub controllers: Vec<Controller>,
    pub slots: Vec<usize>,
    pub unclear: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemperatureSource {
    Input(u16),
    Expansion(u16),
    Software(u16),
    Virtual(u16),
    Amplifier(u16),
}

impl TemperatureSource {
    pub fn from_raw(raw: u16) -> Option<Self> {
        match raw {
            0x00..=0x07 => Some(Self::Input(raw + 1)),
            0x08..=0x0F => Some(Self::Expansion(raw + 1)),
            0x10..=0x17 => Some(Self::Software(raw - 0x10 + 1)),
            0x18..=0x1B => Some(Self::Virtual(raw - 0x18 + 1)),
            0x2C..=0x2F => Some(Self::Amplifier(raw - 0x2C + 1)),
            _ => None,
        }
    }

    pub fn refuse_virtual(raw: u16) -> Result<(), SettingsError> {
        match Self::from_raw(raw) {
            Some(Self::Virtual(_)) => Err(SettingsError::VirtualSource),
            _ => Ok(()),
        }
    }
}

impl Controls {
    pub fn software_users(&self, model: Model) -> [SoftwareUsers; SOFTWARE_SENSOR_COUNT] {
        let six = model == Model::Aquaero6;
        let known = |raw: u16| {
            TemperatureSource::from_raw(raw)
                .filter(|source| six || !matches!(source, TemperatureSource::Amplifier(_)))
        };
        let followed = if six { 3 } else { 2 };
        let slots: Vec<Controller> = self
            .outputs
            .iter()
            .map(|output| output.controller)
            .chain(self.aquabus)
            .collect();
        let readers: Vec<Controller> = (1..)
            .zip(self.targets)
            .map(|(number, pid)| Controller::Pid {
                number,
                source: pid.source,
                target: pid.target,
            })
            .chain(
                (1..)
                    .zip(self.two_point)
                    .map(|(number, source)| Controller::TwoPoint { number, source }),
            )
            .chain(
                (1..)
                    .zip(self.curves)
                    .map(|(number, curve)| Controller::Curve {
                        number,
                        source: curve.source,
                        start: curve.start,
                    }),
            )
            .collect();
        let unknown = |raw| raw != NO_SOURCE && known(raw).is_none();
        let on_led = |c: &Controller| matches!(*c, Controller::Unknown(id) if model.led_colour(id).is_some());
        let unclear = self.virtual_sensors.iter().any(|setup| {
            let (read, rest) = setup.sources.split_at(followed);
            read.iter().any(|&raw| unknown(raw)) || rest.iter().any(|&raw| raw != NO_SOURCE)
        }) || readers.iter().any(|c| c.source().is_some_and(unknown))
            || slots
                .iter()
                .any(|c| matches!(*c, Controller::Unknown(id) if !model.knows_controller(id)))
            || (slots.iter().any(on_led)
                && (self.led.mode > LED_LAST_MODE
                    || (self.led.mode == LED_BY_SENSOR && unknown(self.led.source))));
        std::array::from_fn(|sensor| {
            let mut sources = vec![TemperatureSource::Software(sensor as u16 + 1)];
            let uses_source = |raw, sources: &[TemperatureSource]| {
                known(raw).is_some_and(|s| sources.contains(&s))
            };
            let mut virtual_sensors = Vec::new();
            for _ in 0..VIRTUAL_SENSOR_COUNT {
                let previous = sources.len();
                for (n, setup) in self.virtual_sensors.iter().enumerate() {
                    let source = TemperatureSource::Virtual(n as u16 + 1);
                    if !sources.contains(&source)
                        && setup.sources[..followed]
                            .iter()
                            .any(|&s| uses_source(s, &sources))
                    {
                        sources.push(source);
                        virtual_sensors.push(n + 1);
                    }
                }
                if previous == sources.len() {
                    break;
                }
            }
            virtual_sensors.sort_unstable();
            let led = self.led.mode == LED_BY_SENSOR && uses_source(self.led.source, &sources);
            let reads = |c: &Controller| {
                c.source().is_some_and(|s| uses_source(s, &sources)) || (led && on_led(c))
            };
            let mut controllers: Vec<_> = readers.iter().copied().filter(reads).collect();
            for controller in slots.iter().filter(|c| led && on_led(c)) {
                if !controllers.contains(controller) {
                    controllers.push(*controller);
                }
            }
            SoftwareUsers {
                virtual_sensors,
                controllers,
                slots: (1..)
                    .zip(&slots)
                    .filter(|&(_, controller)| reads(controller))
                    .map(|(slot, _)| slot)
                    .collect(),
                unclear,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{descriptor, hex, put_word};
    use super::super::{
        CONTROLLER_OFFSET, CURVE_LEN, CURVE_START, Controller, FAN_BLOCK_LEN, FAN_BLOCK_START,
        PID_LEN, PID_START, Settings, TWO_POINT_LEN, TWO_POINT_START, VIRTUAL_SENSOR_COUNT,
        VIRTUAL_SETTINGS_LEN, VIRTUAL_SETTINGS_START,
    };
    use super::*;
    use crate::catalogue::aquaero::SETTINGS_REPORT_LEN;

    #[test]
    fn a_software_sensor_report_holds_eight_signed_temperatures_and_marks_missing_ones() {
        let mut values = SoftwareValues::default();
        values[0] = Some(383);
        values[1] = Some(-250);
        values[2] = Some(i16::MAX);
        values[3] = Some(i16::MIN);
        values[5] = Some(1639);
        assert_eq!(
            software_sensor_report(&values),
            [
                0x07, 0x01, 0x7F, 0xFF, 0x06, 0x7F, 0xFE, 0x80, 0x02, 0x7F, 0xFF, 0x06, 0x67, 0x7F,
                0xFF, 0x7F, 0xFF
            ]
        );
    }

    #[test]
    fn software_sensors_need_output_report_0x07_as_17_bytes() {
        let bytes = descriptor(0x0a92, 0x0006);
        assert!(takes_software_sensors(&bytes));
        assert!(!takes_software_sensors(&[]));
        let mut longer = bytes;
        let report = [0x85, 0x07, 0x15, 0x00, 0x26, 0xff, 0x00, 0x75, 0x08, 0x96];
        let at = longer
            .windows(report.len())
            .position(|w| w == report)
            .unwrap();
        longer[at + report.len()] = 0x11;
        assert!(!takes_software_sensors(&longer));
    }

    fn issue_144_software_settings() -> Vec<u8> {
        let mut report = vec![0; SETTINGS_REPORT_LEN];
        report[..3].copy_from_slice(&[0x0B, 0x04, 0xB0]);
        for n in 0..VIRTUAL_SENSOR_COUNT {
            let block = VIRTUAL_SETTINGS_START + n * VIRTUAL_SETTINGS_LEN;
            report[block..block + 6].fill(0xFF);
        }
        for n in 0..8 {
            put_word(&mut report, PID_START + PID_LEN * n, 0xFFFF);
        }
        for n in 0..16 {
            put_word(&mut report, TWO_POINT_START + TWO_POINT_LEN * n, 0xFFFF);
        }
        for n in 0..4 {
            put_word(&mut report, CURVE_START + CURVE_LEN * n, 0xFFFF);
        }
        let slots = [
            0x5C, 0x5D, 0x40, 0xFFFF, 0x59, 0x59, 0x59, 0x41, 0xFFFF, 0xFFFF, 0xFFFF, 0xFFFF,
        ];
        for (n, id) in slots.into_iter().enumerate() {
            let block = FAN_BLOCK_START + FAN_BLOCK_LEN * n;
            put_word(&mut report, block + CONTROLLER_OFFSET, id);
        }
        report[0x15B..0x162].copy_from_slice(&hex("00 00 00 10 ff ff 03"));
        report[0x59C..0x5A0].copy_from_slice(&hex("00 10 03 20"));
        report[0x5AC..0x5B0].copy_from_slice(&hex("00 11 05 14"));
        report[0x5BC..0x5C0].copy_from_slice(&hex("00 10 03 20"));
        report[0x660..0x664].copy_from_slice(&hex("00 15 22 f1"));
        report
    }

    #[test]
    fn issue_144_software_sensors_reach_fan_3_and_aquabus_slots_5_to_8() {
        let controls = Settings::from_report(&issue_144_software_settings())
            .unwrap()
            .controls()
            .unwrap();
        let users = controls.software_users(Model::Aquaero6);
        let pid = |number| Controller::Pid {
            number,
            source: 0x10,
            target: Some(800),
        };
        assert_eq!(
            users[0],
            SoftwareUsers {
                virtual_sensors: vec![1],
                controllers: vec![pid(1), pid(3)],
                slots: vec![3],
                unclear: false,
            }
        );
        assert_eq!(
            users[1],
            SoftwareUsers {
                controllers: vec![Controller::Pid {
                    number: 2,
                    source: 0x11,
                    target: Some(1300),
                }],
                slots: vec![8],
                ..SoftwareUsers::default()
            }
        );
        assert_eq!(
            users[5],
            SoftwareUsers {
                controllers: vec![Controller::Curve {
                    number: 2,
                    source: 0x15,
                    start: Some(8945),
                }],
                slots: vec![5, 6, 7],
                ..SoftwareUsers::default()
            }
        );
        for sensor in [2, 3, 4, 6, 7] {
            assert_eq!(users[sensor], SoftwareUsers::default());
        }
    }

    fn users(report: &[u8], model: Model) -> [SoftwareUsers; SOFTWARE_SENSOR_COUNT] {
        Settings::from_report(report)
            .unwrap()
            .controls()
            .unwrap()
            .software_users(model)
    }

    #[test]
    fn a_sensor_read_only_as_third_source_reaches_the_fans_behind_it() {
        let mut report = issue_144_software_settings();
        report[0x169..0x170].copy_from_slice(&hex("ff ff ff ff 00 12 00"));
        put_word(&mut report, CURVE_START + CURVE_LEN, 0x1A);
        let six = users(&report, Model::Aquaero6);
        assert!(six.iter().all(|sensor| !sensor.unclear));
        assert_eq!(six[2].virtual_sensors, [3]);
        assert_eq!(six[2].slots, [5, 6, 7]);
        let five = users(&report, Model::Aquaero5);
        assert!(five.iter().all(|sensor| sensor.unclear));
        assert_eq!(five[2].slots, []);
        put_word(&mut report, 0x16D, 0x40);
        assert!(users(&report, Model::Aquaero6)[2].unclear);
    }

    #[test]
    fn a_fan_on_led_controller_1_follows_the_sensor_of_that_controller() {
        let mut report = issue_144_software_settings();
        put_word(&mut report, 0x21C, 0x7D);
        put_word(&mut report, 0x72C, 0x13);
        report[0x732] = 0;
        let six = users(&report, Model::Aquaero6);
        assert_eq!(six[3].controllers, [Controller::Unknown(0x7D)]);
        assert_eq!(six[3].slots, [1]);
        assert!(!six[3].unclear);
        assert!(users(&report, Model::Aquaero5)[3].unclear);
        report[0x732] = 2;
        assert_eq!(users(&report, Model::Aquaero6)[3], SoftwareUsers::default());
        report[0x732] = 4;
        assert!(users(&report, Model::Aquaero6)[3].unclear);
        put_word(&mut report, 0x21C, 0x7F);
        report[0x732] = 0;
        assert!(users(&report, Model::Aquaero6)[3].unclear);
    }

    #[test]
    fn an_amplifier_temperature_is_a_known_source_of_an_aquaero_6() {
        let mut report = issue_144_software_settings();
        put_word(&mut report, CURVE_START, 0x2F);
        assert!(!users(&report, Model::Aquaero6)[0].unclear);
        assert!(users(&report, Model::Aquaero5)[0].unclear);
        put_word(&mut report, CURVE_START, 0x30);
        assert!(users(&report, Model::Aquaero6)[0].unclear);
    }
}
