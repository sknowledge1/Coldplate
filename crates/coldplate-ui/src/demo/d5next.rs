use coldplate_ipc::d5next::Edit;
use coldplate_ipc::i18n::tr;
use coldplate_ipc::{Event, Request};
use coldplate_proto::checksum::seal_report;

use super::{Device, LINUX_DEVICES};

const LOWEST_VIRTUAL_FLOW: u16 = 800;

fn demo_flow(rpm: u16) -> u16 {
    (u32::from(rpm) * 4 / 15) as u16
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
        CURVE_POINTS, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, Settings,
    };
    let mut bytes = [0; SETTINGS_REPORT_LEN];
    bytes[0] = SETTINGS_REPORT_ID;
    bytes[0xed] = 204;
    bytes[0x297] = 2;
    bytes[0x2c2..=0x2c4].copy_from_slice(&[0x03, 0x43, 0xd0]);
    bytes[0x2f] = 3;
    bytes[0x09..0x0e].copy_from_slice(&[10, 0xc0, 0, 0x7f, 0xff]);
    bytes[0x12..0x14].fill(2);
    bytes[0x41] = 2;
    let mut put = |at: usize, value: u16| bytes[at..at + 2].copy_from_slice(&value.to_be_bytes());
    put(0x2d, (-25_i16) as u16);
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
    coldplate_ipc::d5next::Snapshot::new(&demo_pump(), &settings)
}

pub(super) struct Asked {
    serial: String,
    query: u32,
    edit: Option<Edit>,
}

pub(super) fn asked(request: Request) -> Result<Asked, Box<Request>> {
    let (serial, query, edit) = match request {
        Request::ReadD5NextSettings { serial, query } => (serial, query, None),
        Request::CalibrateD5Next {
            serial,
            query,
            edit,
        } => (serial, query, Some(Edit::Calibration(edit))),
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
        other => return Err(Box::new(other)),
    };
    Ok(Asked {
        serial,
        query,
        edit,
    })
}

impl Device {
    pub(super) fn answer_pump(&mut self, asked: Asked) -> Vec<Event> {
        let Asked {
            serial,
            query,
            edit,
        } = asked;
        let live = self.live_pump();
        self.pump.follow(&live);
        let result = if serial != LINUX_DEVICES[1].1 {
            Err(tr("No matching D5 NEXT is connected."))
        } else if let Some(edit) = edit {
            self.change_pump(edit)
        } else {
            Ok(self.pump.clone())
        };
        self.pump_read = result.is_ok().then_some(query);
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

    fn change_pump(&mut self, edit: Edit) -> Result<coldplate_ipc::d5next::Snapshot, String> {
        use coldplate_ipc::d5next::{
            Lighting, alarm_changes, display_changes, fan_changes, pump_changes,
        };
        if self.pump_read != Some(edit.read()) {
            return Err(tr("Read the D5 NEXT settings again."));
        }
        let next = edit.apply(&self.pump)?;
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
            Edit::Calibration(edit) => {
                let offset = before.coolant_correction_centidegrees();
                self.pump.previous = Some(offset);
                self.pump.coolant = self.pump.coolant.map(|c| c + edit.offset - offset);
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
            Edit::Pump(_) => {
                self.pump.previous_pump = pump_changes(&next, &before);
                if let Some(original) = demo_pump_settings().current() {
                    self.pump.original_pump = pump_changes(&next, &original);
                }
            }
        }
        self.pump.settings = coldplate_ipc::hex::encode(next.as_report());
        let live = self.live_pump();
        self.pump.follow(&live);
        Ok(self.pump.clone())
    }

    pub(super) fn live_pump(&self) -> coldplate_proto::d5next::Status {
        let mut pump = demo_pump();
        pump.coolant_centidegrees = self.pump.coolant;
        if let Some(settings) = self.pump.current() {
            use coldplate_ipc::d5next::source::{Inputs, source_missing};
            use coldplate_proto::d5next::{Channel, Mode};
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
                        let wanted = if target < LOWEST_VIRTUAL_FLOW {
                            0
                        } else {
                            (u32::from(target) * 15 / 4 * 100 / 47 + 5) as u16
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
        pump.flow_decilitres_per_hour =
            Some(demo_flow(pump.pump.rpm)).filter(|flow| *flow >= LOWEST_VIRTUAL_FLOW);
        pump
    }
}
