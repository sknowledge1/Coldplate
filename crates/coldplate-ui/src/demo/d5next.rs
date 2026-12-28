use coldplate_ipc::d5next::{Edit, Profile, ProfileKeep, names};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{Event, Request};
use coldplate_proto::checksum::seal_report;
use coldplate_proto::d5next::{NAMES_REPORT_ID, NAMES_REPORT_LEN, Names};

use super::{Device, LINUX_DEVICES};

const LOWEST_VIRTUAL_FLOW: u16 = 800;
const LOWEST_VIRTUAL_SPEED: u16 = 3000;

#[derive(Default)]
pub(super) struct Read {
    settings: Option<u32>,
    names: Option<u32>,
    held: Option<Names>,
    previous: Option<Names>,
}

fn demo_names() -> Names {
    let mut report = [0; NAMES_REPORT_LEN];
    report[0] = NAMES_REPORT_ID;
    report[2] = 3;
    seal_report(&mut report);
    Names::from_report(&report).expect("sealed demo report")
}

fn demo_flow(rpm: u16, correction: i32) -> u16 {
    (i32::from(rpm) * 4 * (10_000 + correction) / 150_000) as u16
}

pub(super) fn demo_pump() -> coldplate_proto::d5next::Status {
    use coldplate_proto::d5next::{ChannelStatus, Status};
    Status {
        firmware: 1019,
        power_cycles: 273,
        supply_12v_centivolts: 1208,
        supply_5v_centivolts: 504,
        coolant_centidegrees: Some(2820),
        flow_decilitres_per_hour: None,
        software_sensors: [
            Some(4100),
            Some(3800),
            Some(2250),
            None,
            None,
            None,
            None,
            None,
        ],
        pump: ChannelStatus {
            rpm: 2840,
            power_centipercent: 6050,
            power_centiwatts: 714,
            voltage_centivolts: 1202,
            current_milliamps: 594,
        },
        fan: ChannelStatus {
            rpm: 1120,
            power_centipercent: 4250,
            power_centiwatts: 154,
            voltage_centivolts: 1200,
            current_milliamps: 128,
        },
        alarm_word: Some(0),
    }
}

pub(super) fn demo_pump_settings() -> coldplate_ipc::d5next::Snapshot {
    use coldplate_proto::d5next::{
        CURVE_POINTS, PROFILE_COUNT, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, Settings,
    };
    use coldplate_proto::octo::Effect;
    let mut bytes = [0; SETTINGS_REPORT_LEN];
    bytes[0] = SETTINGS_REPORT_ID;
    bytes[0xed] = 204;
    bytes[0x294..0x2da].copy_from_slice(&Effect::Breathing.defaults(1, 0, 6).to_bytes());
    bytes[0x2c2..=0x2c4].copy_from_slice(&[0x03, 0x43, 0xd0]);
    bytes[0x2f] = 3;
    bytes[0x09..0x0e].copy_from_slice(&[10, 0xc0, 0, 0x7f, 0xff]);
    bytes[0x12..0x14].fill(2);
    bytes[0x41] = 2;
    let mut put = |at: usize, value: u16| bytes[at..at + 2].copy_from_slice(&value.to_be_bytes());
    put(0x2d, (-25_i16) as u16);
    put(0x326, 0x0100);
    put(0x320, 0x8004);
    put(0x322, 450);
    put(0xeb, 1000);
    for (at, source) in [(0x19, 0), (0x1d, 1), (0x21, 6), (0x25, 12)] {
        put(at, source);
        put(at + 2, 10);
    }
    put(0x324, 4500);
    put(0x30, 2000);
    put(0x44, 4);
    for (setup, control, rpm, power, start) in [
        (0x38, 0x96, 5000, 6050, 5500),
        (0x2f, 0x41, 2000, 4250, 2500),
    ] {
        put(setup + 3, 10000);
        put(setup + 5, 8000);
        put(setup + 7, rpm);
        put(control + 1, power);
        put(control + 5, 3200);
        for (i, factor) in [1400, 1200, 0, 40, 20, 1].into_iter().enumerate() {
            put(control + 7 + 2 * i, factor);
        }
        put(control + 0x13, 2200);
        for i in 0..CURVE_POINTS {
            put(control + 0x15 + 2 * i, 2200 + 150 * i as u16);
            put(
                control + 0x35 + 2 * i,
                (start + (10000 - start) * (i as u32).pow(2) / 225) as u16,
            );
        }
    }
    seal_report(&mut bytes);
    let settings = Settings::from_report(&bytes).expect("sealed demo report");
    let mut quiet = bytes;
    quiet[0x97..0x99].copy_from_slice(&4500_u16.to_be_bytes());
    quiet[0x42..0x44].copy_from_slice(&3000_u16.to_be_bytes());
    for (i, factor) in [1000_u16, 800, 0, 80, 30].into_iter().enumerate() {
        quiet[0x48 + 2 * i..0x4a + 2 * i].copy_from_slice(&factor.to_be_bytes());
    }
    quiet[0xed] = 60;
    seal_report(&mut quiet);
    let quiet = Settings::from_report(&quiet).expect("sealed demo report");
    let mut snapshot = coldplate_ipc::d5next::Snapshot::new(&demo_pump(), &settings);
    snapshot.profiles = (1..=PROFILE_COUNT)
        .map(|number| {
            let kept = if number == 2 { &quiet } else { &settings };
            Profile {
                name: if number == 2 { "Quiet" } else { "" }.to_owned(),
                saved_at: Some(1_766_000_000),
                settings: kept
                    .with_profile(number)
                    .map(|kept| coldplate_ipc::hex::encode(kept.as_report())),
            }
        })
        .collect();
    snapshot
}

pub(super) struct Asked {
    serial: String,
    query: u32,
    edit: Option<Edit>,
    keep: Option<ProfileKeep>,
    names: Option<Option<names::Edit>>,
}

pub(super) fn asked(request: Request) -> Result<Asked, Box<Request>> {
    let mut keep = None;
    let mut names = None;
    let (serial, query, edit) = match request {
        Request::ReadD5NextSettings { serial, query } => (serial, query, None),
        Request::ReadD5NextNames { serial, query } => {
            names = Some(None);
            (serial, query, None)
        }
        Request::SetD5NextNames {
            serial,
            query,
            edit,
        } => {
            names = Some(Some(edit));
            (serial, query, None)
        }
        Request::CalibrateD5Next {
            serial,
            query,
            edit,
        } => (serial, query, Some(Edit::Calibration(edit))),
        Request::SetD5NextSensors {
            serial,
            query,
            edit,
        } => (serial, query, Some(Edit::Sensors(edit))),
        Request::SetD5NextAlarmLimit {
            serial,
            query,
            edit,
        } => (serial, query, Some(Edit::Alarms(edit.into()))),
        Request::SetD5NextAlarms {
            serial,
            query,
            edit,
        } => (serial, query, Some(Edit::Alarms(edit))),
        Request::SetD5NextDisplay {
            serial,
            query,
            edit,
        } => (serial, query, Some(Edit::Display(edit))),
        Request::SetD5NextLighting {
            serial,
            query,
            edit,
        } => (serial, query, Some(Edit::Lighting(edit))),
        Request::SetD5NextFan {
            serial,
            query,
            edit,
        } => (serial, query, Some(Edit::Fan(edit))),
        Request::SetD5NextPump {
            serial,
            query,
            edit,
        } => (serial, query, Some(Edit::Pump(edit))),
        Request::SwitchD5NextProfile {
            serial,
            query,
            edit,
        } => (serial, query, Some(Edit::Profile(edit))),
        Request::KeepD5NextProfile {
            serial,
            query,
            edit,
        } => {
            keep = Some(edit);
            (serial, query, None)
        }
        other => return Err(Box::new(other)),
    };
    Ok(Asked {
        serial,
        query,
        edit,
        keep,
        names,
    })
}

impl Device {
    pub(super) fn answer_pump(&mut self, asked: Asked) -> Vec<Event> {
        let Asked {
            serial,
            query,
            edit,
            keep,
            names,
        } = asked;
        let live = self.live_pump();
        self.pump.follow(&live);
        let known = serial == LINUX_DEVICES[1].1;
        let unknown = || trf("No matching {0} is connected.", &[&"D5 NEXT"]);
        if let Some(edit) = names {
            let result = if known {
                self.pump_names(edit)
            } else {
                Err(unknown())
            };
            self.pump_read.names = result.is_ok().then_some(query);
            return vec![
                Event::Done,
                Event::D5NextNames {
                    serial,
                    query,
                    no_write: result.is_err(),
                    result: result.map(Box::new),
                },
            ];
        }
        let result = if !known {
            Err(unknown())
        } else if let Some(edit) = edit {
            self.change_pump(edit)
        } else if let Some(keep) = keep {
            self.keep_pump_profile(keep)
        } else {
            Ok(self.pump.clone())
        };
        self.pump_read.settings = result.is_ok().then_some(query);
        vec![
            Event::Done,
            Event::D5NextSettings {
                serial,
                query,
                no_write: result.is_err(),
                result: result.map(Box::new),
            },
        ]
    }

    fn pump_names(&mut self, edit: Option<names::Edit>) -> Result<names::Snapshot, String> {
        let read_again = || tr("Read the D5 NEXT names again.");
        let settings = self.pump.current().ok_or_else(read_again)?;
        let before = self.pump_read.held.clone().unwrap_or_else(demo_names);
        if let Some(edit) = edit {
            if self.pump_read.names != Some(edit.read) {
                return Err(read_again());
            }
            self.pump.check_coolant(&settings)?;
            let after = names::renamed(&before, &edit.names)?;
            self.pump_read.held = Some(after);
            self.pump_read.previous = Some(before);
        }
        let current = self.pump_read.held.clone().unwrap_or_else(demo_names);
        let mut snapshot = names::Snapshot::new(&demo_pump(), &settings, &current);
        if let Some(previous) = &self.pump_read.previous {
            snapshot.previous = names::changes(&current, previous);
            snapshot.original = names::changes(&current, &demo_names());
        }
        Ok(snapshot)
    }

    fn keep_pump_profile(
        &mut self,
        keep: ProfileKeep,
    ) -> Result<coldplate_ipc::d5next::Snapshot, String> {
        let kept = usize::from(keep.profile)
            .checked_sub(1)
            .filter(|_| self.pump_read.settings == Some(keep.read))
            .and_then(|index| self.pump.profiles.get_mut(index))
            .ok_or_else(|| tr("Read the D5 NEXT settings again."))?;
        match keep.name {
            Some(name) => kept.name = name.trim().to_owned(),
            None => self.store_pump(keep.profile),
        }
        Ok(self.pump.clone())
    }

    fn store_pump(&mut self, number: u8) {
        let settings = self
            .pump
            .current()
            .and_then(|current| current.with_profile(number))
            .map(|kept| coldplate_ipc::hex::encode(kept.as_report()));
        if let Some(kept) = usize::from(number)
            .checked_sub(1)
            .and_then(|index| self.pump.profiles.get_mut(index))
        {
            kept.settings = settings;
            kept.saved_at = u64::try_from(chrono::Local::now().timestamp()).ok();
        }
    }

    fn change_pump(&mut self, edit: Edit) -> Result<coldplate_ipc::d5next::Snapshot, String> {
        use coldplate_ipc::d5next::{
            Lighting, alarm_changes, display_changes, fan_changes, pump_changes, sensor_changes,
        };
        if self.pump_read.settings != Some(edit.read()) {
            return Err(tr("Read the D5 NEXT settings again."));
        }
        let next = edit.apply(&self.pump)?;
        let followed = !self.pump.differs_from_profile();
        let before = self
            .pump
            .current()
            .ok_or_else(|| tr("Read the D5 NEXT settings again."))?;
        if let Some(original) = demo_pump_settings().current() {
            self.pump
                .original
                .get_or_insert(original.coolant_correction_centidegrees());
        }
        match edit {
            Edit::Calibration(_) | Edit::Sensors(_) => {
                let offset = before.coolant_correction_centidegrees();
                let change = next.coolant_correction_centidegrees() - offset;
                self.pump.previous = (change != 0).then_some(offset);
                self.pump.coolant = self.pump.coolant.map(|c| c + change);
                self.pump.previous_sensors = sensor_changes(&next, &before);
                if let Some(original) = demo_pump_settings().current() {
                    self.pump.original_sensors = sensor_changes(&next, &original);
                }
            }
            Edit::Alarms(_) => {
                self.pump.previous_alarms = alarm_changes(&next, &before);
                if let Some(original) = demo_pump_settings().current() {
                    self.pump.original_alarms = alarm_changes(&next, &original);
                }
            }
            Edit::Display(_) => {
                self.pump.previous_display = display_changes(&next, &before);
                if let Some(original) = demo_pump_settings().current() {
                    self.pump.original_display = display_changes(&next, &original);
                }
            }
            Edit::Lighting(_) => {
                self.pump.previous_lighting = Lighting::recovery(&next, &before);
                if let Some(original) = demo_pump_settings().current() {
                    self.pump.original_lighting = Lighting::recovery(&next, &original);
                }
            }
            Edit::Fan(_) => {
                self.pump.previous_fan = fan_changes(&next, &before);
                if let Some(original) = demo_pump_settings().current() {
                    self.pump.original_fan = fan_changes(&next, &original);
                }
            }
            Edit::Profile(_) => {
                let offset = next.coolant_correction_centidegrees()
                    - before.coolant_correction_centidegrees();
                self.pump.coolant = self.pump.coolant.map(|c| c + offset);
                let fresh = coldplate_ipc::d5next::Snapshot::new(&demo_pump(), &next);
                self.pump = coldplate_ipc::d5next::Snapshot {
                    coolant: self.pump.coolant,
                    original: self.pump.original,
                    profiles: std::mem::take(&mut self.pump.profiles),
                    ..fresh
                };
                if let Some(original) = demo_pump_settings().current() {
                    self.pump.original_sensors = sensor_changes(&next, &original);
                    self.pump.original_alarms = alarm_changes(&next, &original);
                    self.pump.original_display = display_changes(&next, &original);
                    self.pump.original_fan = fan_changes(&next, &original);
                    self.pump.original_pump = pump_changes(&next, &original);
                    self.pump.original_lighting = Lighting::recovery(&next, &original);
                }
            }
            Edit::Pump(_) => {
                self.pump.previous_pump = pump_changes(&next, &before);
                if let Some(original) = demo_pump_settings().current() {
                    self.pump.original_pump = pump_changes(&next, &original);
                }
            }
        }
        self.pump.settings = coldplate_ipc::hex::encode(next.as_report());
        if let Some(number) = next.profile().filter(|_| followed) {
            self.store_pump(number);
        }
        let live = self.live_pump();
        self.pump.follow(&live);
        Ok(self.pump.clone())
    }

    pub(super) fn live_pump(&self) -> coldplate_proto::d5next::Status {
        let mut pump = demo_pump();
        pump.coolant_centidegrees = self.pump.coolant;
        let mut lowest = LOWEST_VIRTUAL_FLOW;
        let mut slowest = LOWEST_VIRTUAL_SPEED;
        let mut correction = 0;
        if let Some(settings) = self.pump.current() {
            use coldplate_ipc::d5next::source::{Inputs, source_missing};
            use coldplate_proto::d5next::{Channel, Mode, SensorField};
            if !settings.measures_flow_without_a_sensor() {
                lowest = 0;
                slowest = 0;
            }
            correction = SensorField::FlowCorrection.get(&settings).max(-9_999);
            let inputs = Inputs::from(&pump);
            for channel in Channel::ALL {
                let control = settings.control(channel);
                let limits = settings.setup(channel);
                let output = match (control.mode, channel) {
                    (Mode::PowerPreset, Channel::Fan) => control
                        .power_centipercent
                        .clamp(limits.minimum_centipercent, limits.maximum_centipercent),
                    (Mode::PowerPreset, Channel::Pump) => {
                        let Some(lowest) = settings.lowest_output(channel) else {
                            continue;
                        };
                        lowest.centipercent
                    }
                    _ if source_missing(&settings, channel, inputs).is_some() => {
                        limits.fallback_centipercent
                    }
                    (Mode::Curve, Channel::Pump) => {
                        let Some(temperature) = std::iter::once(pump.coolant_centidegrees)
                            .chain(pump.software_sensors)
                            .nth(usize::from(control.source.0))
                            .flatten()
                        else {
                            continue;
                        };
                        let points = control.curve.map(|point| {
                            (f32::from(point.centidegrees), f32::from(point.centipercent))
                        });
                        let power = crate::firmware::on_curve(&points, f32::from(temperature));
                        (power.round() as u16).min(limits.maximum_centipercent)
                    }
                    (Mode::Flow, Channel::Pump) => {
                        let target = control.flow_decilitres.unwrap_or_default();
                        let speed = f32::from(target) * 37_500.0 / (10_000 + correction) as f32;
                        let wanted = if target < lowest || speed < f32::from(slowest) {
                            0
                        } else {
                            (speed * 100.0 / 47.0 + 5.0) as u16
                        };
                        wanted
                            .max(limits.minimum_centipercent)
                            .min(limits.maximum_centipercent)
                    }
                    (Mode::TargetTemperature, Channel::Pump)
                        if limits.maximum_centipercent < pump.pump.power_centipercent =>
                    {
                        limits.maximum_centipercent
                    }
                    (Mode::TargetTemperature, Channel::Pump)
                        if pump.pump.power_centipercent != 0
                            && pump.pump.power_centipercent < limits.minimum_centipercent =>
                    {
                        limits.minimum_centipercent.min(limits.maximum_centipercent)
                    }
                    _ => continue,
                };
                match channel {
                    Channel::Fan => {
                        pump.fan.power_centipercent = output;
                        pump.fan.rpm = output / 5;
                        pump.fan.current_milliamps = output / 33;
                        pump.fan.power_centiwatts = output / 28;
                    }
                    Channel::Pump => {
                        pump.pump.power_centipercent = output;
                        pump.pump.rpm = (u32::from(output) * 47 / 100) as u16;
                        pump.pump.current_milliamps = output / 10;
                        pump.pump.power_centiwatts = (u32::from(output) * 2 / 17) as u16;
                    }
                }
            }
        }
        pump.flow_decilitres_per_hour = Some(demo_flow(pump.pump.rpm, correction))
            .filter(|flow| pump.pump.rpm >= slowest && *flow >= lowest);
        pump
    }
}
