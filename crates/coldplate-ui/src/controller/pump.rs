use coldplate_engine::readings::{Family, Source};
use coldplate_ipc::d5next::source::Inputs;
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::d5next::{SOFTWARE_SENSOR_COUNT, alarm_flags};
use slint::SharedString;

use super::Controller;
use crate::{AquastreamReadings, D5Readings, FlowMeterReadings, PoweradjustReadings, PumpChannel};

struct Readings<'a> {
    controller: &'a Controller,
    source: Source,
}

impl Readings<'_> {
    fn raw(&self, key: &str) -> Option<f64> {
        self.controller
            .reading_raw(&format!("host/{}{key}", self.source.prefix))
    }

    fn value(&self, key: &str) -> SharedString {
        let id = format!("host/{}{key}", self.source.prefix);
        match (self.controller.info(&id), self.controller.reading(&id)) {
            (Some(info), Some(number)) => self.controller.value_text(info, Some(number)),
            _ => tr("No reading"),
        }
        .into()
    }

    fn channel(&self, name: &str) -> PumpChannel {
        let number = |part: &str, factor: f64| {
            self.raw(&format!("{name}/{part}"))
                .map_or(-1.0, |value| (value * factor) as f32)
        };
        PumpChannel {
            watts: number("power", 1.0),
            volts: number("voltage", 1.0),
            amps: number("current", 0.001),
            speed: self.value(&format!("{name}/speed")),
            power: self.value(&format!("{name}/power")),
            voltage: self.value(&format!("{name}/voltage")),
            current: self.value(&format!("{name}/current")),
            fraction: -1.0,
            ..Default::default()
        }
    }

    fn channel_with_output(&self, name: &str) -> PumpChannel {
        let output = format!("{name}/output");
        PumpChannel {
            output: self.value(&output),
            fraction: self
                .raw(&output)
                .filter(|p| (0.0..=100.0).contains(p))
                .map_or(-1.0, |p| (p / 100.0) as f32),
            ..self.channel(name)
        }
    }
}

impl Controller {
    pub(super) fn farbwerk_usb_readings(&self, serial: &str) -> Option<crate::FarbwerkUsbReadings> {
        let data = Readings {
            controller: self,
            source: Family::FARBWERK_USB.source(serial),
        };
        data.raw("firmware")?;
        let temperatures = [1, 2, 3, 4].map(|n| data.value(&format!("temp{n}")));
        let outputs = [1, 2, 3, 4].map(|n| {
            let level = |channel: &str| {
                let key = format!("output{n}/{channel}");
                crate::RgbLevel {
                    text: data.value(&key),
                    fraction: data
                        .raw(&key)
                        .filter(|v| (0.0..=100.0).contains(v))
                        .map_or(-1.0, |v| (v / 100.0) as f32),
                }
            };
            let [red, green, blue] = ["red", "green", "blue"].map(level);
            let channel = |value: &crate::RgbLevel| (value.fraction * 255.0).round() as u8;
            crate::RgbOutput {
                colour: slint::Color::from_rgb_u8(channel(&red), channel(&green), channel(&blue)),
                red,
                green,
                blue,
            }
        });
        Some(crate::FarbwerkUsbReadings {
            ready: true,
            temperatures: temperatures.as_slice().into(),
            outputs: outputs.as_slice().into(),
        })
    }

    pub(super) fn farbwerk360_readings(&self, serial: &str) -> Option<crate::Farbwerk360Readings> {
        use coldplate_proto::farbwerk360::{SOFTWARE_SENSOR_COUNT, TEMP_SENSOR_COUNT};

        let data = Readings {
            controller: self,
            source: Family::FARBWERK_360.source(serial),
        };
        data.raw("firmware")?;
        let temperatures: Vec<_> = (1..=TEMP_SENSOR_COUNT)
            .map(|n| data.value(&format!("temp{n}")))
            .collect();
        let software: Vec<_> = (1..=SOFTWARE_SENSOR_COUNT)
            .map(|n| crate::DeviceReading {
                name: trf("Software sensor {0}", &[&n]).into(),
                value: data.value(&format!("soft{n}")),
                ..Default::default()
            })
            .collect();
        Some(crate::Farbwerk360Readings {
            ready: true,
            temperatures: temperatures.as_slice().into(),
            software: software.as_slice().into(),
        })
    }

    pub(super) fn high_flow_readings(&self, serial: &str) -> Option<crate::HighFlowReadings> {
        let data = Readings {
            controller: self,
            source: Family::HIGHFLOW_NEXT.source(serial),
        };
        data.raw("firmware")?;
        let reading = |key: &str| {
            let info = self.info(&format!("host/{}{key}", data.source.prefix))?;
            let value = self.reading(&info.id);
            Some(crate::DeviceReading {
                name: self.flow_reading_label(key, &info.name).into(),
                value: self.value_text(info, value).into(),
                missing: value.is_none(),
                ..Default::default()
            })
        };
        Some(crate::HighFlowReadings {
            ready: true,
            flow: reading("flow")?,
            second: reading("flow2")?,
            internal: reading("internal")?,
            external: reading("external")?,
            quality: reading("quality")?,
            conductivity: reading("conductivity")?,
            power: reading("power")?,
            supply: reading("supply")?,
            usb_supply: reading("usb-supply")?,
        })
    }

    pub(super) fn flow_meter_readings(&self, serial: &str) -> Option<FlowMeterReadings> {
        let data = Readings {
            controller: self,
            source: Family::HIGHFLOW_USB.source(serial),
        };
        data.raw("firmware")?;
        Some(FlowMeterReadings {
            ready: true,
            flow: data.value("flow"),
            external: data.value("external"),
            internal: data.value("internal"),
        })
    }

    pub(super) fn ampinel_readings(&self, serial: &str) -> Option<crate::AmpinelReadings> {
        let data = Readings {
            controller: self,
            source: Family::AMPINEL.source(serial),
        };
        data.raw("power")?;
        let keys = [1, 2, 3, 4, 5, 6].map(|n| format!("channel{n}"));
        let peak = keys
            .iter()
            .filter_map(|key| data.raw(key))
            .fold(0.0, f64::max);
        let channels = keys.map(|key| crate::AmpinelChannel {
            current: data.value(&key),
            fraction: data
                .raw(&key)
                .filter(|_| peak > 0.0)
                .map_or(0.0, |value| (value / peak) as f32),
        });
        Some(crate::AmpinelReadings {
            ready: true,
            power: data.value("power"),
            current: data.value("current"),
            voltage: data.value("voltage"),
            hotspot: data.value("hotspot"),
            channels: channels.as_slice().into(),
        })
    }

    pub(super) fn poweradjust_readings(&self, serial: &str) -> Option<PoweradjustReadings> {
        let data = Readings {
            controller: self,
            source: Family::POWERADJUST_3.source(serial),
        };
        data.raw("firmware")?;
        Some(PoweradjustReadings {
            ready: true,
            controller: data.value("controller"),
            external: data.value("external"),
            flow: data.value("flow"),
            fan: PumpChannel {
                power: SharedString::default(),
                ..data.channel("fan")
            },
            firmware: data.value("firmware"),
            output: data.value("output"),
        })
    }

    pub(super) fn aquastream_readings(&self, serial: &str, xt: bool) -> Option<AquastreamReadings> {
        let data = Readings {
            controller: self,
            source: if xt {
                Family::AQUASTREAM_XT.source(serial)
            } else {
                Family::AQUASTREAM.source(serial)
            },
        };
        data.raw("firmware")?;
        let mut pump = data.channel("pump");
        let mut pump_fraction = 0.0;
        let fan = if xt {
            if let Some(top) = data.raw("pump/max-speed").filter(|top| *top > 0.0) {
                pump.max_speed = format!("{top:.0}").into();
                pump_fraction = (data.raw("pump/speed").unwrap_or_default() / top) as f32;
            }
            pump.power = SharedString::default();
            PumpChannel {
                power: SharedString::default(),
                current: SharedString::default(),
                ..data.channel_with_output("fan")
            }
        } else {
            data.channel("fan")
        };
        Some(AquastreamReadings {
            ready: true,
            xt,
            controller: data.value("controller"),
            pump,
            fan,
            pump_fraction,
            coolant: data.value("coolant"),
            external: data.value("external"),
            flow: data.value("flow"),
            pressure: data.value("pressure"),
            firmware: data.value("firmware"),
        })
    }

    pub(super) fn d5_readings(&self, serial: &str) -> Option<D5Readings> {
        let data = Readings {
            controller: self,
            source: Family::D5_NEXT.source(serial),
        };
        data.raw("firmware")?;
        let software: Vec<_> = (1..=SOFTWARE_SENSOR_COUNT)
            .map(|i| crate::DeviceReading {
                name: trf("Software sensor {0}", &[&i]).into(),
                value: data.value(&format!("soft{i}")),
                ..Default::default()
            })
            .collect();
        let rpm = |key| data.raw(key).map_or(-1.0, |speed| speed as f32);
        let alarms = data.raw("alarms").map(|word| word as u32);
        let inputs = Inputs {
            coolant: data.raw("coolant").is_some(),
            flow: data.raw("flow").is_some(),
            software: std::array::from_fn(|i| data.raw(&format!("soft{}", i + 1)).is_some()),
        };
        let [pump_source, fan_source] = self.d5_source_notes(serial, inputs);
        let [pump_input, fan_input] = self.d5_inputs(serial, |source| match source {
            0 => data.raw("coolant"),
            n => data.raw(&format!("soft{n}")),
        });
        Some(D5Readings {
            pump_source,
            fan_source,
            pump_input,
            fan_input,
            ready: true,
            pump: data.channel_with_output("pump"),
            fan: data.channel_with_output("fan"),
            pump_rpm: rpm("pump/speed"),
            fan_rpm: rpm("fan/speed"),
            coolant: data.value("coolant"),
            flow: data.value("flow"),
            software: software.as_slice().into(),
            supply12: data.value("supply12"),
            supply5: data.value("supply5"),
            firmware: data.value("firmware"),
            starts: data.value("starts"),
            alarm_read: alarms.is_some(),
            flow_alarm: alarms.is_some_and(|word| word & 0x100 != 0),
            coolant_alarm: alarms.is_some_and(|word| word & 0x200 != 0),
            fan_alarm: alarms.is_some_and(|word| word & 0x400 != 0),
            possible: alarms
                .filter(|&word| word != 0)
                .map(alarm_flags)
                .unwrap_or_default()
                .into(),
        })
    }
}
