use std::time::Instant;

use crate::firmware::{Gains, TargetController, on_curve};
use coldplate_engine::session::quadro_overrides::Held;
use coldplate_ipc::quadro::{Profile, records, sensors_of_fans, shown_as, suits_a_fan};
use coldplate_ipc::{Request, Unit, hex, i18n::tr};
use coldplate_proto::checksum::seal_report;
use coldplate_proto::quadro::{
    CurvePoint, FACTORY_FLOW_PULSES, Fan, FanStatus, NameSlot, Names, Overrides, PROFILE_COUNT,
    Setting, Settings, SoftwareSensor, Status, Temperature, TemperatureSensor,
};

fn lighting(report: &mut [u8], index: u8) {
    use coldplate_proto::octo::{Curve, Hsv, LED_RECORD_LEN, LedRecord};
    use coldplate_proto::quadro::{LedController, SingleColour};

    report[0x18a] = 204 - index * 24;
    for slot in LedController::all() {
        let start = 0x18d + slot.index() * LED_RECORD_LEN;
        report[start..start + LED_RECORD_LEN]
            .copy_from_slice(&SingleColour::empty_slot().to_bytes());
    }
    for (slot, (start, count, colour)) in [
        (0, 15, (32, 185, 209)),
        (15, 10, (196, 103, 224)),
        (25, 10, (242, 164, 80)),
    ]
    .into_iter()
    .enumerate()
    {
        let begin = 0x18d + slot * LED_RECORD_LEN;
        let bytes = &mut report[begin..begin + LED_RECORD_LEN];
        let mut led = SingleColour {
            first_led: start,
            led_count: count,
            colour: Hsv::from_rgb(colour.0, colour.1, colour.2),
        }
        .record()
        .expect("valid demo lighting");
        if slot == 0 {
            led.effect = 0x12;
            led.flags = 1;
            led.source = u16::from(index % 2);
            led.speed.from = 20;
            led.speed.to = 70;
            led.parameters[0] = 2;
            led.parameters[2] = 32 + i16::from(index);
            led.parameters[3] = 42;
            led.colours[1] = Hsv::from_rgb(250, 186, 45);
            led.colours[2] = Hsv::from_rgb(231, 71, 55);
        }
        bytes.copy_from_slice(&led.to_bytes());
    }
    let curve = Curve {
        from: 0,
        to: 1000,
        at_from: 1,
        at_to: 255,
    };
    let palette = [
        (46, 187, 211),
        (45, 108, 236),
        (185, 104, 243),
        (244, 98, 131),
        (255, 164, 75),
        (73, 214, 161),
    ]
    .map(|(r, g, b)| Hsv::from_rgb(r, g, b));
    for (slot, (effect, first, count, parameters)) in [
        (0x0b, 35, 15, &[30, 40, 1, 6, 80][..]),
        (8, 50, 15, &[25, 40, 20]),
        (4, 65, 10, &[40, 2]),
        (3, 75, 12, &[50, 100]),
    ]
    .into_iter()
    .enumerate()
    {
        let mut led = LedRecord {
            first_led: first,
            led_count: count,
            effect,
            flags: if effect == 4 { 6 } else { 0 },
            rising: 15,
            falling: 25,
            speed: curve,
            brightness: curve,
            colours: [Hsv::RED; 6],
            ..LedRecord::removed(0)
        };
        led.parameters[..parameters.len()].copy_from_slice(parameters);
        led.parameters[0] += i16::from(index);
        if effect == 0x0b {
            led.colours = palette;
        } else if effect != 3 {
            led.colours[0] = Hsv::from_rgb(12, 16, 22);
            led.colours[1] = palette[slot];
            led.colours[2] = palette[slot + 2];
        }
        let begin = 0x18d + (slot + 3) * LED_RECORD_LEN;
        report[begin..begin + LED_RECORD_LEN].copy_from_slice(&led.to_bytes());
    }
    if index > 0 {
        let breathing = LedRecord {
            first_led: 87,
            led_count: 3,
            effect: 2,
            speed: curve,
            brightness: curve,
            colours: palette,
            ..LedRecord::removed(0)
        };
        let begin = 0x18d + 7 * LED_RECORD_LEN;
        report[begin..begin + LED_RECORD_LEN].copy_from_slice(&breathing.to_bytes());
    }
}

fn initial(index: u8) -> Settings {
    use coldplate_proto::quadro::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN};

    let mut report = [0; SETTINGS_REPORT_LEN];
    report[0] = SETTINGS_REPORT_ID;
    report[1..3].copy_from_slice(&coldplate_proto::quadro::STRUCTURE_VERSION.to_be_bytes());
    report[3] = 28 + index % 2;
    lighting(&mut report, index);
    seal_report(&mut report);
    let mut settings = Settings::from_report(&report).expect("a sealed QUADRO report");
    let mut set = |setting, value| settings.set(setting, value).expect("valid QUADRO setting");
    for (field, value) in Setting::demo_defaults() {
        set(field, value);
    }
    let offset = i32::from(index) * 100;
    for fan in Fan::all() {
        set(Setting::Mode(fan), [0, 2, 1, 4][fan.index()]);
        set(Setting::PowerPreset(fan), 4500 + offset);
        set(
            Setting::Source(fan),
            [0xffff, i32::from(index % 2), 1, 0xffff][fan.index()],
        );
        set(
            Setting::MinimumPower(fan),
            [0, 1000, 1500, 500][fan.index()],
        );
        set(
            Setting::MaximumPower(fan),
            [10000, 10000, 9500, 7500][fan.index()],
        );
        set(
            Setting::FallbackPower(fan),
            [10000, 8000, 9000, 7500][fan.index()],
        );
        set(Setting::HoldMinimumPower(fan), i32::from(fan.number() == 3));
        set(Setting::StartBoost(fan), i32::from(fan.number() != 4));
        set(Setting::TargetTemperature(fan), 3000 + offset);
        let (curve, start) =
            coldplate_engine::curve::automatic(2200 + offset, 4000 + offset, 1500, 10000, 3);
        set(Setting::StartupTemperature(fan), start);
        for (point, (temperature, power)) in CurvePoint::all().zip(curve) {
            set(Setting::CurveTemperature(fan, point), temperature);
            set(Setting::CurvePower(fan, point), power);
        }
    }
    settings
}

fn initial_names(index: u8) -> Names {
    use coldplate_proto::quadro::{NAMES_REPORT_ID, NAMES_REPORT_LEN};
    let mut report = [0; NAMES_REPORT_LEN];
    report[0] = NAMES_REPORT_ID;
    report[2] = 3;
    seal_report(&mut report);
    let mut names = Names::from_report(&report).expect("a sealed QUADRO names report");
    for (slot, label) in [
        (
            NameSlot::Fan(Fan::new(0).expect("first fan")),
            if index == 0 { "Front" } else { "Rear" },
        ),
        (
            NameSlot::TemperatureSensor(TemperatureSensor::new(0).expect("first sensor")),
            if index == 0 { "Water in" } else { "Water out" },
        ),
        (NameSlot::Flow, "Loop"),
        (NameSlot::Strip, "Case"),
        (
            NameSlot::LedController(
                coldplate_proto::quadro::LedController::new(0).expect("first LED controller"),
            ),
            "Coolant",
        ),
    ] {
        names.set(slot, label).expect("valid demo name");
    }
    names
}

/// Of the values the software sensors report.
pub(super) type Units = [Unit; SoftwareSensor::COUNT];
pub(super) const UNITS: Units = [Unit::Celsius; SoftwareSensor::COUNT];

pub(super) struct Quadro {
    pub serial: String,
    index: u8,
    read: Option<u32>,
    saved: Settings,
    names: Names,
    names_read: Option<u32>,
    undo: Option<(Settings, Settings)>,
    pub saves_at: Option<Instant>,
    /// Whether the last change differed from what was there.
    pub wrote: bool,
    /// The settings before the first change of this save.
    first: Option<Settings>,
    undo_names: Option<(Names, Names)>,
    profiles: Vec<Profile>,
    targets: [TargetController; Fan::COUNT],
    running: [bool; Fan::COUNT],
    sent: Option<(u64, coldplate_proto::quadro::SoftwareValues)>,
    pub units: Units,
    pub new_units: bool,
    /// What was sent last, and what the made-up QUADRO works with.
    overrides: Option<Overrides>,
}

impl Quadro {
    pub fn new(index: u8) -> Self {
        let saved = initial(index);
        let saved = saved.with_profile(1 + index).unwrap_or(saved);
        let profile = |number| Profile {
            name: String::new(),
            saved_at: None,
            settings: saved
                .with_profile(number)
                .map(|own| hex::encode(own.as_report())),
        };
        Self {
            serial: super::quadro_serial(index),
            index,
            read: None,
            profiles: (1..=PROFILE_COUNT).map(profile).collect(),
            saved,
            names: initial_names(index),
            names_read: None,
            undo: None,
            saves_at: None,
            wrote: false,
            first: None,
            undo_names: None,
            targets: Default::default(),
            running: [true; Fan::COUNT],
            sent: None,
            units: UNITS,
            new_units: false,
            overrides: None,
        }
    }

    pub fn restart(&mut self) {
        self.overrides = None;
        self.sent = None;
        self.read = None;
        self.names_read = None;
        self.targets = Default::default();
        self.running.fill(true);
    }

    pub fn answer(&mut self, query: u32, request: &Request) -> Result<String, String> {
        let kept = self
            .undo
            .as_ref()
            .filter(|(_, after)| *after == self.saved)
            .map(|(before, _)| before);
        let change = match request {
            Request::ApplyQuadroSettings {
                read,
                changes,
                allow_low,
                aquabus_review,
                ..
            } => Some((
                read,
                coldplate_ipc::quadro::checked_against(
                    &self.saved,
                    changes,
                    *allow_low,
                    *aquabus_review,
                    kept,
                ),
            )),
            Request::SetQuadroLed {
                read,
                controller,
                before,
                after,
                ..
            } => Some((
                read,
                records::replaced(&self.saved, *controller, [before, after], kept),
            )),
            Request::SwitchQuadroProfile { read, profile, .. } => {
                Some((read, self.stored(*profile)))
            }
            _ => None,
        };
        if let Some((read, after)) = change {
            if self.read.take() != Some(*read) {
                return Err(tr(
                    "Read the QUADRO settings again before applying a change.",
                ));
            }
            let after = after?;
            let after = Settings::from_report(after.as_report()).map_err(|e| e.to_string())?;
            self.wrote = after != self.saved;
            if self.wrote {
                self.write(after);
            }
        }
        self.read = Some(query);
        Ok(hex::encode(self.saved.as_report()))
    }

    fn write(&mut self, after: Settings) {
        let before = std::mem::replace(&mut self.saved, after.clone());
        let saved = self.saves_at.take().is_none_or(|due| Instant::now() >= due);
        let first = self.first.take().filter(|_| !saved);
        let first = first.unwrap_or_else(|| before.clone());
        let back = if first == after {
            before
        } else {
            first.clone()
        };
        self.undo = Some((back, after));
        self.first = Some(first);
    }

    fn stored(&self, number: u8) -> Result<Settings, String> {
        let place = usize::from(number).wrapping_sub(1);
        self.profiles
            .get(place)
            .and_then(|profile| {
                Settings::from_report(&hex::decode(profile.settings.as_ref()?)?).ok()
            })
            .ok_or_else(|| tr("Choose a profile from 1 to 4."))
    }

    pub fn answer_profiles(&mut self, request: &Request) -> Result<Vec<Profile>, String> {
        if let Request::KeepQuadroProfile { profile, name, .. } = request {
            let choose = || tr("Choose a profile from 1 to 4.");
            let settings = self.saved.with_profile(*profile).ok_or_else(choose)?;
            let kept = &mut self.profiles[usize::from(*profile) - 1];
            match name {
                Some(name) => kept.name.clone_from(name),
                None => kept.settings = Some(hex::encode(settings.as_report())),
            }
        }
        Ok(self.profiles.clone())
    }

    pub fn answer_names(&mut self, query: u32, request: &Request) -> Result<String, String> {
        if let Request::ApplyQuadroNames { read, changes, .. } = request {
            if self.names_read.take() != Some(*read) {
                return Err(tr("Read the QUADRO names again before applying a change."));
            }
            let after = coldplate_ipc::quadro::renamed(&self.names, changes)?;
            let after = Names::from_report(after.as_report()).map_err(|e| e.to_string())?;
            let before = std::mem::replace(&mut self.names, after.clone());
            self.undo_names = Some((before, after));
        }
        self.names_read = Some(query);
        Ok(hex::encode(self.names.as_report()))
    }

    pub fn previous(&self) -> Option<String> {
        let (before, after) = self.undo.as_ref()?;
        (*after == self.saved).then(|| hex::encode(before.as_report()))
    }

    pub fn previous_names(&self) -> Option<String> {
        let (before, after) = self.undo_names.as_ref()?;
        (*after == self.names).then(|| hex::encode(before.as_report()))
    }

    fn output(&mut self, fan: Fan, status: &Status) -> Option<i32> {
        let get = |key| self.saved.get(key);
        let i = fan.index();
        let over = self.overrides.unwrap_or_default()[i];
        let source = get(Setting::Source(fan));
        let measured = || {
            match source {
                0..=3 => status.temperatures[source as usize],
                5..=12 => status.software_sensors[(source - 5) as usize],
                _ => None,
            }
            .map(|t| i32::from(t.0) + i32::from(over.input_offset))
        };
        let result = match get(Setting::Mode(fan)) {
            0 => get(Setting::PowerPreset(fan)) + i32::from(over.input_offset),
            1 => {
                let gains = Gains {
                    p: get(Setting::FactorP(fan)),
                    i: get(Setting::FactorI(fan)),
                    d: get(Setting::FactorD(fan)),
                    reset: get(Setting::ResetTime(fan)),
                    hysteresis: get(Setting::Hysteresis(fan)),
                };
                let error = measured()? - get(Setting::TargetTemperature(fan));
                for _ in 0..TargetController::LOOPS_PER_SECOND {
                    self.targets[i].run_loop(error, gains);
                }
                self.targets[i].output(error, gains)
            }
            2 => {
                let at = measured()?;
                if self.running[i] || at >= get(Setting::StartupTemperature(fan)) {
                    let points: Vec<_> = CurvePoint::all()
                        .map(|p| {
                            (
                                get(Setting::CurveTemperature(fan, p)) as f32,
                                get(Setting::CurvePower(fan, p)) as f32,
                            )
                        })
                        .collect();
                    on_curve(&points, at as f32).round() as i32
                } else {
                    0
                }
            }
            _ => return None,
        };
        let sum = (result + i32::from(over.output_offset)).clamp(0, 10000);
        let result = (sum * i32::from(over.output_scale) / 1000).clamp(0, 10000);
        self.running[i] = result > 0;
        Some(result)
    }

    pub fn target(&self) -> coldplate_ipc::quadro::Target {
        coldplate_ipc::quadro::Target {
            serial: self.serial.clone(),
            demo: true,
            firmware: 1034,
            profile: self.saved.profile(),
        }
    }

    pub fn feed(&mut self, time: u64, session: &coldplate_engine::session::Session) {
        if let Some(values) = session.quadro_values(&self.target()) {
            let mut values = *values;
            for sensor in sensors_of_fans(&self.saved) {
                let value = &mut values[sensor.index()];
                *value = value.filter(|value| suits_a_fan(value.code));
            }
            for (unit, value) in self.units.iter_mut().zip(values) {
                if let Some((new, _)) = value.and_then(|value| shown_as(value.code))
                    && new != *unit
                {
                    *unit = new;
                    self.new_units = true;
                }
            }
            self.sent = Some((time, values));
        }
    }

    pub fn override_with(&mut self, wanted: Option<&Overrides>) {
        self.overrides = wanted.copied().or(self.overrides);
    }

    pub fn held(&self) -> (String, Held) {
        let shown = self.overrides.unwrap_or_default();
        let held = Held {
            sent: self.overrides,
            reported: Some(std::array::from_fn(|fan| shown[fan])),
        };
        (self.serial.clone(), held)
    }

    pub fn status(&mut self, time: u64) -> Status {
        let target = self.target();
        let offset = u16::from(self.index) * 100;
        let drift = ((time as f64 / 8.0).sin() * 12.0) as i16;
        let mut status = Status {
            firmware: target.firmware,
            serial: (0, u16::from(self.index) + 4),
            supply_centivolts: 1205,
            flow_decilitres_per_hour: 865 + offset,
            temperatures: [
                Some(Temperature(3050 + offset as i16 + drift)),
                Some(Temperature(2840 + drift)),
                Some(Temperature(2230)),
                None,
            ],
            profile: target.profile,
            ..Status::default()
        };
        if let Some((sent, values)) = self.sent
            && time.saturating_sub(sent) < 6
        {
            status.software_sensors = values.map(|value| Some(Temperature(value?.raw)));
            status.software_units = values.map(|value| value.map_or(0, |value| value.code));
        }
        for sensor in TemperatureSensor::all() {
            if let Some(reading) = &mut status.temperatures[sensor.index()] {
                reading.0 += self.saved.get(Setting::TemperatureOffset(sensor)) as i16;
            }
        }
        let rate = f64::from(self.saved.get(Setting::FlowPulsesPerLitre));
        let correction = f64::from(self.saved.get(Setting::FlowCorrection)) / 10000.0;
        status.flow_decilitres_per_hour = (f64::from(status.flow_decilitres_per_hour)
            * f64::from(FACTORY_FLOW_PULSES)
            * (1.0 + correction)
            / rate)
            .round() as u16;
        let controllers: Vec<_> = Fan::all().map(|fan| self.output(fan, &status)).collect();
        let get = |key| self.saved.get(key);
        for fan in Fan::all() {
            let mut source = fan;
            for _ in 0..Fan::COUNT {
                let Some(next) = Fan::new((get(Setting::Mode(source)) - 3) as usize) else {
                    break;
                };
                source = next;
            }
            let min = get(Setting::MinimumPower(fan));
            let max = get(Setting::MaximumPower(fan));
            let controller = controllers[source.index()];
            let power = match controller {
                None => get(Setting::FallbackPower(fan)),
                Some(0) if get(Setting::HoldMinimumPower(fan)) == 0 => 0,
                Some(value) => min + value * (max - min) / 10000,
            };
            let current = (power / 35) as u16;
            status.fans[fan.index()] = FanStatus {
                rpm: if power == 0 {
                    0
                } else {
                    ((power / 5) as u16).saturating_add_signed(drift)
                },
                power_centipercent: power as u16,
                voltage_centivolts: 1200,
                current_milliamps: current,
                power_centiwatts: current * 12 / 10,
                controller_centipercent: controller.map(|n| n as u16),
                overridden: Some(self.overrides.unwrap_or_default()[fan.index()]),
            };
        }
        status
    }
}

pub fn on_aquabus(status: &mut Status, fans: &[Option<coldplate_proto::aquaero::FanReading>]) {
    for (fan, reading) in status.fans.iter_mut().zip(fans) {
        if let Some(reading) = reading {
            fan.rpm = reading.rpm;
            fan.power_centipercent = reading.power_centipercent;
            fan.voltage_centivolts = reading.voltage_centivolts;
            fan.current_milliamps = reading.current_milliamps;
            fan.power_centiwatts = reading.power_centiwatts;
        }
    }
}
