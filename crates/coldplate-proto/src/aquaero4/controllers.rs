use coldplate_i18n::{tr, trc, trf};

use super::{Controller, FLOW_INPUT_FAN, MISSING, TEMPERATURES};

const FIXED_POWER: u16 = 1;
const MANUAL: u16 = 1 << 1;
const SPEED_TEST: u16 = 1 << 3;
const PROGRESSIVE: u16 = 1 << 4;
const TARGET: u16 = 1 << 5;
const IGNORES_SPEED_SIGNAL: u16 = 1 << 6;
const KEEPS_LEAST_POWER: u16 = 1 << 7;
const STARTS_WITHOUT_TEST: u16 = 1 << 8;
const NAMED: u16 = FIXED_POWER
    | MANUAL
    | SPEED_TEST
    | PROGRESSIVE
    | TARGET
    | IGNORES_SPEED_SIGNAL
    | KEEPS_LEAST_POWER
    | STARTS_WITHOUT_TEST;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Control {
    FixedPower,
    FixedSpeed,
    Linear,
    Progressive,
    Target,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Mode(u16);

impl Mode {
    fn has(self, bits: u16) -> bool {
        self.0 & bits != 0
    }

    fn control(self) -> Control {
        if self.has(MANUAL) {
            return if self.has(FIXED_POWER) {
                Control::FixedPower
            } else {
                Control::FixedSpeed
            };
        }
        match (self.has(PROGRESSIVE), self.has(TARGET)) {
            (false, false) => Control::Linear,
            (true, false) => Control::Progressive,
            (false, true) => Control::Target,
            (true, true) => Control::Unknown,
        }
    }

    fn tests_speed(self) -> bool {
        self.has(SPEED_TEST)
    }

    fn keeps_least_power(self) -> bool {
        self.has(KEEPS_LEAST_POWER)
    }

    fn has_unknown_setting(self) -> bool {
        self.has(!NAMED)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Followed {
    Sensor(usize),
    Unknown(u8),
}

fn followed([first, second]: [Option<u8>; 2]) -> Vec<Followed> {
    let named = |number: u8| {
        if usize::from(number) < TEMPERATURES {
            Followed::Sensor(usize::from(number))
        } else {
            Followed::Unknown(number)
        }
    };
    first
        .into_iter()
        .chain(second.filter(|_| second != first))
        .map(named)
        .collect()
}

const NONE: &str = "—";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FanSettings {
    pub name: String,
    pub mode: u16,
    pub sensors: [Option<u8>; 2],
    pub fixed_rpm: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SensorSettings {
    pub name: String,
    pub connected: bool,
    pub controller: Controller,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FanRow {
    pub name: String,
    pub speed: String,
    pub control: String,
    pub follows: String,
    pub note: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SensorRow {
    pub name: String,
    pub reading: String,
    pub start: String,
    pub full_power: String,
    pub target: String,
    pub hysteresis: String,
    pub fans: String,
    pub note: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rows {
    pub fans: Vec<FanRow>,
    pub sensors: Vec<SensorRow>,
    pub two_sensors: bool,
    pub uses_start: bool,
    pub unclear: bool,
}

fn named(name: &str, other: String) -> String {
    if name.is_empty() {
        other
    } else {
        name.to_owned()
    }
}

fn unknown(raw: u16) -> String {
    // i18n: a setting stored on the device whose meaning Coldplate does not know; {0} is its number
    trf("Unknown (raw value {0})", &[&raw])
}

fn temperature(decidegrees: u16, fahrenheit: bool) -> String {
    let celsius = f64::from(decidegrees) / 10.0;
    match (decidegrees, fahrenheit) {
        (MISSING, _) => NONE.to_owned(),
        (_, true) => format!("{:.1} °F", celsius * 1.8 + 32.0),
        (_, false) => format!("{celsius:.1} °C"),
    }
}

fn temperature_gap(tenths: u8, fahrenheit: bool) -> String {
    let kelvin = f64::from(tenths) / 10.0;
    if fahrenheit {
        format!("{:.1} °F", kelvin * 1.8)
    } else {
        format!("{kelvin:.1} K")
    }
}

struct Fan<'a> {
    name: String,
    stored: &'a FanSettings,
    mode: Mode,
    control: Control,
    sensors: Vec<usize>,
    unknown: Vec<u8>,
}

impl<'a> Fan<'a> {
    fn new(name: String, stored: &'a FanSettings) -> Self {
        let mode = Mode(stored.mode);
        let control = mode.control();
        let (mut sensors, mut unknown) = (Vec::new(), Vec::new());
        if matches!(
            control,
            Control::Linear | Control::Progressive | Control::Target
        ) {
            for one in followed(stored.sensors) {
                match one {
                    Followed::Sensor(sensor) => sensors.push(sensor),
                    Followed::Unknown(number) => unknown.push(number),
                }
            }
        }
        Self {
            name,
            stored,
            mode,
            control,
            sensors,
            unknown,
        }
    }

    fn uses_start(&self) -> bool {
        matches!(self.control, Control::Linear | Control::Progressive)
    }

    fn follows(&self, sensor_name: &dyn Fn(usize) -> String) -> String {
        match self.control {
            Control::FixedPower | Control::FixedSpeed => return NONE.to_owned(),
            Control::Unknown => return tr("Unknown"),
            Control::Linear | Control::Progressive | Control::Target => {}
        }
        let names: Vec<_> = self
            .sensors
            .iter()
            .map(|&sensor| sensor_name(sensor))
            .chain(
                self.unknown
                    .iter()
                    .map(|&number| unknown(u16::from(number))),
            )
            .collect();
        match names.as_slice() {
            [] => tr("No sensor chosen"),
            [one] => one.clone(),
            // i18n: the two temperature sensors a fan follows; {0} and {1} are their names
            [one, other, ..] => trf("{0} or {1}", &[one, other]),
        }
    }

    fn below_start(&self) -> Option<String> {
        if !self.unknown.is_empty() {
            return None;
        }
        let keeps = self.mode.keeps_least_power();
        match (self.control, self.sensors.len()) {
            (Control::Linear | Control::Progressive, 1) => Some(if keeps {
                // i18n: said of a fan; "Start" is the temperature in the column of that name
                tr("Keeps its minimum power below Start")
            } else {
                // i18n: said of a fan; "Start" is the temperature in the column of that name
                tr("Off below Start")
            }),
            (Control::Linear | Control::Progressive, 2) => Some(if keeps {
                // i18n: said of a fan that follows two sensors; "Start" is the temperature in the column of that name
                tr("Keeps its minimum power when both are below Start")
            } else {
                // i18n: said of a fan that follows two sensors; "Start" is the temperature in the column of that name
                tr("Off when both sensors are below Start")
            }),
            (Control::Target, 1 | 2) if keeps => {
                // i18n: said of a fan; "target" is its target temperature
                Some(tr("Keeps its minimum power below the target"))
            }
            _ => None,
        }
    }

    fn notes(&self) -> String {
        let automatic = self.uses_start() || self.control == Control::Target;
        let mut notes: Vec<_> = self.below_start().into_iter().collect();
        if automatic && self.sensors.is_empty() && self.unknown.is_empty() {
            notes.push(tr(
                "Coldplate does not know what this fan does without a sensor.",
            ));
        }
        if self.mode.tests_speed() {
            // i18n: said of a fan whose highest speed the device measures
            notes.push(tr("Speed test requested or running"));
        }
        if self.mode.has_unknown_setting() {
            // i18n: said of a fan; the device stores a setting for it that Coldplate cannot name
            notes.push(tr("Unknown setting"));
        }
        notes.join("\n")
    }
}

pub struct Shown<'a> {
    pub fahrenheit: bool,
    pub live: &'a dyn Fn(&str) -> Option<String>,
}

impl Shown<'_> {
    fn reading(&self, key: &str) -> String {
        (self.live)(key).unwrap_or_else(|| tr("No reading"))
    }

    fn control(&self, number: usize, fan: &Fan<'_>) -> String {
        match fan.control {
            Control::FixedPower => match (self.live)(&format!("set-power/fan{number}")) {
                // i18n: how a fan is controlled; {0} is its power, such as 50.2 %
                Some(power) => trf("Fixed power, {0}", &[&power]),
                None => tr("Fixed power"),
            },
            // i18n: how a fan is controlled; {0} is its speed, such as 1200 rpm
            Control::FixedSpeed => trf(
                "Fixed speed, {0}",
                &[&format!("{} rpm", fan.stored.fixed_rpm)],
            ),
            // i18n: how a fan is controlled: its power rises in a straight line with the temperature
            Control::Linear => trc("aquaero 4 fan", "Linear"),
            // i18n: how a fan is controlled: its power rises with the temperature, but later than with Linear
            Control::Progressive => trc("aquaero 4 fan", "Progressive"),
            Control::Target => tr("Target temperature"),
            Control::Unknown => unknown(fan.stored.mode),
        }
    }

    pub fn rows(
        &self,
        fans: &[FanSettings],
        sensors: &[SensorSettings],
        fan_4_measures_flow: bool,
    ) -> Rows {
        let sensor_name = |index: usize| {
            let stored = sensors.get(index).map_or("", |sensor| &sensor.name);
            named(stored, trf("Sensor {0}", &[&(index + 1)]))
        };
        let mut rows = Vec::new();
        let mut used = Vec::new();
        for (index, stored) in fans.iter().enumerate() {
            let number = index + 1;
            let name = named(&stored.name, trf("Fan {0}", &[&number]));
            if index == FLOW_INPUT_FAN && fan_4_measures_flow {
                rows.push(FanRow {
                    name,
                    speed: NONE.to_owned(),
                    // i18n: said of a fan input
                    control: tr("Used as a flow sensor"),
                    follows: NONE.to_owned(),
                    ..FanRow::default()
                });
                continue;
            }
            let fan = Fan::new(name, stored);
            rows.push(FanRow {
                name: fan.name.clone(),
                speed: self.reading(&format!("fan{number}/speed")),
                control: self.control(number, &fan),
                follows: fan.follows(&sensor_name),
                note: fan.notes(),
            });
            used.push(fan);
        }
        let sensor_rows: Vec<_> = sensors
            .iter()
            .enumerate()
            .filter_map(|(index, stored)| {
                let own: Vec<_> = used.iter().filter(|f| f.sensors.contains(&index)).collect();
                if own.is_empty() {
                    return None;
                }
                let controller = &stored.controller;
                let start = own.iter().any(|fan| fan.uses_start());
                let target = own.iter().any(|fan| fan.control == Control::Target);
                let shown = |used: bool, decidegrees: u16| {
                    if used {
                        temperature(decidegrees, self.fahrenheit)
                    } else {
                        NONE.to_owned()
                    }
                };
                let live = (self.live)(&format!("temp{}", index + 1));
                let mut notes = Vec::new();
                if target {
                    // i18n: how a fan is kept at a target temperature; {0} is a time in seconds, {1} a number without a unit
                    notes.push(trf(
                        "Recalculated at most every {0} s, factor {1}",
                        &[&controller.delay, &controller.factor],
                    ));
                }
                if live.is_none() {
                    notes.push(tr(
                        "Coldplate does not know what the fans do without this reading.",
                    ));
                }
                Some(SensorRow {
                    name: sensor_name(index),
                    reading: live.unwrap_or_else(|| {
                        if stored.connected {
                            tr("No reading")
                        } else {
                            // i18n: said of a temperature sensor
                            tr("Not connected")
                        }
                    }),
                    start: shown(start, controller.start_decidegrees),
                    full_power: shown(start, controller.full_power_decidegrees),
                    target: shown(target, controller.target_decidegrees),
                    hysteresis: temperature_gap(controller.hysteresis, self.fahrenheit),
                    fans: own
                        .iter()
                        .map(|fan| fan.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                    note: notes.join("\n"),
                })
            })
            .collect();
        Rows {
            two_sensors: used.iter().any(|fan| fan.sensors.len() == 2),
            uses_start: used
                .iter()
                .any(|fan| fan.uses_start() && fan.below_start().is_some()),
            unclear: used
                .iter()
                .any(|fan| fan.control == Control::Unknown || !fan.unknown.is_empty()),
            fans: rows,
            sensors: sensor_rows,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Status, Temperature, made_up};
    use super::*;

    const AUTOMATIC: [u16; 3] = [0, 1 << 4, 1 << 5];
    const KEEPS_POWER: u16 = 1 << 7;
    const NO_SENSOR: u8 = 0xFF;

    fn page(fans: [(u16, u8); 4], change: impl Fn(&mut [u8])) -> Rows {
        page_in(false, fans, change)
    }

    fn page_in(fahrenheit: bool, fans: [(u16, u8); 4], change: impl Fn(&mut [u8])) -> Rows {
        let mut report = made_up(12345 << 16 | 1);
        for (n, (mode, sensors)) in fans.into_iter().enumerate() {
            report[0x0CA + 2 * n..][..2].copy_from_slice(&mode.to_be_bytes());
            report[0x0BA + n] = sensors;
        }
        for n in 0..6 {
            report[0x0DE + 2 * n..][..2].copy_from_slice(&300u16.to_be_bytes());
            report[0x0EA + 2 * n..][..2].copy_from_slice(&450u16.to_be_bytes());
            report[0x0FC + 2 * n..][..2].copy_from_slice(&350u16.to_be_bytes());
            report[0x0F6 + n] = 15;
            report[0x108 + n] = 3;
            report[0x10E + n] = 2;
        }
        change(&mut report);
        let status = Status::parse(&report).unwrap();
        let live = |key: &str| {
            let number = usize::from(key.bytes().find(u8::is_ascii_digit)? - b'1');
            if key.starts_with("temp") {
                let celsius = status.sensors[number].temperature.celsius()?;
                Some(temperature((celsius * 10.0).round() as u16, fahrenheit))
            } else if key.starts_with("fan") {
                Some(format!("{} rpm", status.fan_rpm(number)?))
            } else {
                let number = usize::from(key.bytes().last()? - b'1');
                Some(format!("{:.1} %", status.fans[number].set_power_percent()))
            }
        };
        let fans = status.fans.each_ref().map(|fan| FanSettings {
            name: fan.name.clone(),
            mode: fan.mode,
            sensors: fan.sensors,
            fixed_rpm: fan.fixed_rpm,
        });
        let sensors = status.sensors.each_ref().map(|sensor| SensorSettings {
            name: sensor.name.clone(),
            connected: sensor.temperature != Temperature::NotConnected,
            controller: sensor.controller.clone(),
        });
        Shown {
            fahrenheit,
            live: &live,
        }
        .rows(&fans, &sensors, status.fan_4_measures_flow())
    }

    fn fan(page: &Rows, number: usize) -> [String; 4] {
        let row = page.fans[number - 1].clone();
        [row.speed, row.control, row.follows, row.note]
    }

    fn sensors(page: &Rows) -> Vec<[String; 8]> {
        page.sensors
            .iter()
            .cloned()
            .map(|row| {
                [
                    row.name,
                    row.reading,
                    row.start,
                    row.full_power,
                    row.target,
                    row.hysteresis,
                    row.fans,
                    row.note,
                ]
            })
            .collect()
    }

    #[test]
    fn each_mode_shows_its_control_and_the_sensors_it_follows() {
        let shown = page(
            [(3, 0x10), (2, 0x10), (KEEPS_POWER, 0x10), (1 << 4, 0xF3)],
            |report| report[0x0C0..0x0C2].copy_from_slice(&1200u16.to_be_bytes()),
        );
        assert_eq!(fan(&shown, 1), ["842 rpm", "Fixed power, 50.2 %", "—", ""]);
        assert_eq!(
            fan(&shown, 2),
            ["655 rpm", "Fixed speed, 1200 rpm", "—", ""]
        );
        assert_eq!(
            fan(&shown, 3),
            [
                "0 rpm",
                "Linear",
                "Water cold or Water warm",
                "Keeps its minimum power when both are below Start"
            ]
        );
        assert_eq!(
            fan(&shown, 4),
            ["1480 rpm", "Progressive", "Air", "Off below Start"]
        );
        let names: Vec<_> = shown.fans.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, ["Radiator", "Case", "Fan 3", "Pump"]);
        assert!(shown.two_sensors && shown.uses_start && !shown.unclear);
        assert_eq!(
            sensors(&shown),
            [
                [
                    "Water cold",
                    "28.7 °C",
                    "30.0 °C",
                    "45.0 °C",
                    "—",
                    "1.5 K",
                    "Fan 3",
                    ""
                ],
                [
                    "Water warm",
                    "31.2 °C",
                    "30.0 °C",
                    "45.0 °C",
                    "—",
                    "1.5 K",
                    "Fan 3",
                    ""
                ],
                [
                    "Air", "23.8 °C", "30.0 °C", "45.0 °C", "—", "1.5 K", "Pump", ""
                ],
            ]
        );
    }

    #[test]
    fn a_target_shows_its_pace_and_the_minimum_power_only_when_held() {
        let shown = page(
            [
                (1 << 5, 0xF0),
                (1 << 5 | KEEPS_POWER, 0xF0),
                (0, 0x10),
                (1 << 4 | KEEPS_POWER, 0xF2),
            ],
            |_| {},
        );
        assert_eq!(
            fan(&shown, 1),
            ["842 rpm", "Target temperature", "Water cold", ""]
        );
        assert_eq!(
            fan(&shown, 2)[3],
            "Keeps its minimum power below the target"
        );
        assert_eq!(fan(&shown, 3)[3], "Off when both sensors are below Start");
        assert_eq!(fan(&shown, 4)[3], "Keeps its minimum power below Start");
        assert_eq!(
            sensors(&shown)[0],
            [
                "Water cold",
                "28.7 °C",
                "30.0 °C",
                "45.0 °C",
                "35.0 °C",
                "1.5 K",
                "Radiator, Case, Fan 3",
                "Recalculated at most every 3 s, factor 2",
            ]
        );
    }

    #[test]
    fn what_has_no_meaning_stays_unknown_and_changes_no_mode() {
        let both = 1 << 4 | 1 << 5;
        let shown = page(
            [(both, 0xF0), (1 << 2, 0x00), (0, 0x60), (1 | 1 << 3, 0xF0)],
            |_| {},
        );
        assert_eq!(
            fan(&shown, 1),
            ["842 rpm", "Unknown (raw value 48)", "Unknown", ""]
        );
        assert_eq!(
            fan(&shown, 2),
            [
                "655 rpm",
                "Linear",
                "Water cold",
                "Off below Start\nUnknown setting"
            ]
        );
        assert_eq!(
            fan(&shown, 3),
            ["0 rpm", "Linear", "Water cold or Unknown (raw value 6)", ""]
        );
        assert_eq!(
            fan(&shown, 4),
            [
                "1480 rpm",
                "Linear",
                "Water cold",
                "Off below Start\nSpeed test requested or running"
            ]
        );
        assert!(shown.unclear && !shown.two_sensors);
        assert_eq!(sensors(&shown).len(), 1);
        for mode in AUTOMATIC {
            let fans = |mode| page([(mode, 0x10), (3, 0), (3, 0), (3, 0)], |_| {});
            let (without, with) = (fans(mode), fans(mode | 1));
            assert_eq!(fan(&without, 1), fan(&with, 1));
            assert_eq!(sensors(&without), sensors(&with));
        }
    }

    #[test]
    fn an_empty_list_says_whether_a_fan_may_still_follow_a_temperature() {
        let fixed = (3, NO_SENSOR);
        let manual = page([fixed; 4], |_| {});
        assert!(sensors(&manual).is_empty() && !manual.unclear);
        let without = page([(0, NO_SENSOR), fixed, fixed, fixed], |_| {});
        assert_eq!(
            fan(&without, 1)[1..],
            [
                "Linear",
                "No sensor chosen",
                "Coldplate does not know what this fan does without a sensor."
            ]
        );
        assert!(sensors(&without).is_empty() && !without.unclear && !without.uses_start);
        for unknown in [(1 << 4 | 1 << 5, 0xF0), (0, 0xF6)] {
            let shown = page([unknown, fixed, fixed, fixed], |_| {});
            assert!(sensors(&shown).is_empty() && shown.unclear);
        }
    }

    #[test]
    fn missing_values_show_a_dash_and_an_unplugged_sensor_keeps_its_own() {
        let fixed = (3, NO_SENSOR);
        let shown = page([(0, 0xF4), (1 << 5, 0xF0), fixed, fixed], |report| {
            report[0x0DE + 8..][..2].copy_from_slice(&20_000u16.to_be_bytes());
            report[0x0FC..][..2].copy_from_slice(&20_000u16.to_be_bytes());
        });
        let rows = sensors(&shown);
        assert_eq!(rows[0][2..5], ["—", "—", "—"]);
        assert_eq!(
            rows[1],
            [
                "Sensor 5",
                "Not connected",
                "—",
                "45.0 °C",
                "—",
                "1.5 K",
                "Radiator",
                "Coldplate does not know what the fans do without this reading.",
            ]
        );
    }

    #[test]
    fn fan_4_as_a_flow_sensor_shows_nothing_else() {
        let fixed = (3, NO_SENSOR);
        let shown = page([fixed, fixed, fixed, (1 << 4 | 1 << 5, 0x10)], |report| {
            report[0x0D3] = 2;
        });
        assert_eq!(fan(&shown, 4), ["—", "Used as a flow sensor", "—", ""]);
        assert!(sensors(&shown).is_empty() && !shown.unclear);
    }

    #[test]
    fn fahrenheit_moves_the_temperatures_and_only_scales_the_hysteresis() {
        let fixed = (3, NO_SENSOR);
        let fans = [(0, 0xF0), (1 << 5, 0xF0), fixed, fixed];
        let shown = page_in(true, fans, |_| {});
        assert_eq!(
            sensors(&shown)[0][1..6],
            ["83.7 °F", "86.0 °F", "113.0 °F", "95.0 °F", "2.7 °F"]
        );
    }
}
