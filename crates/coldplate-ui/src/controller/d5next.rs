use coldplate_engine::readings::Source;
use coldplate_ipc::Request;
use coldplate_ipc::d5next::Snapshot;
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::d5next::{Channel, Mode, SOFTWARE_SENSOR_COUNT, Settings, alarm_flags};
use slint::{ComponentHandle, SharedString};

use super::{Awaiting, Controller, quadro};
use crate::{App, D5Output, D5Readings, D5Setup, DeviceView, FanConfig, FanSetup, OtherDevice};

#[derive(Default)]
pub(super) struct State {
    serial: Option<String>,
    query: u32,
}

fn output(settings: &Settings, channel: Channel) -> FanSetup {
    let control = settings.control(channel);
    let setup = settings.setup(channel);
    let source = control.source.0;
    let config = FanConfig {
        pump: channel == Channel::Pump,
        mode: match control.mode {
            Mode::PowerPreset => 0,
            Mode::TargetTemperature => 1,
            Mode::Curve => 2,
            Mode::Other(n) => i32::from(n),
        },
        power: control.power_centipercent.into(),
        source: source.into(),
        source_name: match source {
            0 => tr("Coolant"),
            n @ 1..=8 => trf("Software sensor {0}", &[&n]),
            65535 => tr("None"),
            _ => tr("Unknown"),
        }
        .into(),
        target: control.target_centidegrees.into(),
        startup: control.curve_start_centidegrees.into(),
        hold_min: setup.hold_minimum.unwrap_or_default(),
        start_boost: setup.start_boost.unwrap_or_default(),
        min_power: setup.minimum_centipercent.into(),
        max_power: setup.maximum_centipercent.into(),
        fallback: setup.fallback_centipercent.into(),
        chart_max: setup.chart_maximum_rpm.into(),
        ..Default::default()
    };
    let mut curve = quadro::with_curve(
        config,
        control
            .curve
            .iter()
            .map(|p| p.centidegrees.into())
            .collect(),
        control
            .curve
            .iter()
            .map(|p| p.centipercent.into())
            .collect(),
    );
    if control
        .curve
        .windows(2)
        .any(|pair| pair[0].centidegrees >= pair[1].centidegrees)
        || control.curve.iter().any(|p| p.centipercent > 10_000)
    {
        curve.points = Default::default();
    }
    curve
}

impl Controller {
    pub(super) fn d5_readings(&self, serial: &str) -> Option<D5Readings> {
        let source = Source::d5next(serial);
        let id = |key: &str| format!("host/{}{key}", source.prefix);
        let raw = |key: &str| self.reading_raw(&id(key));
        raw("firmware")?;
        let value = |key: &str| -> SharedString {
            let id = id(key);
            match (self.info(&id), self.reading(&id)) {
                (Some(info), Some(number)) => self.value_text(info, Some(number)),
                _ => tr("No reading"),
            }
            .into()
        };
        let channel = |name: &str| {
            let output = format!("{name}/output");
            D5Output {
                speed: value(&format!("{name}/speed")),
                output: value(&output),
                fraction: raw(&output)
                    .filter(|p| (0.0..=100.0).contains(p))
                    .map_or(-1.0, |p| (p / 100.0) as f32),
                power: value(&format!("{name}/power")),
                voltage: value(&format!("{name}/voltage")),
                current: value(&format!("{name}/current")),
            }
        };
        let software: Vec<_> = (1..=SOFTWARE_SENSOR_COUNT)
            .map(|i| value(&format!("soft{i}")))
            .collect();
        let alarms = raw("alarms").map(|word| word as u32);
        Some(D5Readings {
            ready: true,
            pump: channel("pump"),
            fan: channel("fan"),
            coolant: value("coolant"),
            flow: value("flow"),
            software: software.as_slice().into(),
            supply12: value("supply12"),
            supply5: value("supply5"),
            firmware: value("firmware"),
            starts: value("starts"),
            alarms: alarms.map_or_else(|| tr("No reading"), |word| format!("{word:#010x}")).into(),
            possible: alarms.filter(|&word| word != 0).map(alarm_flags).unwrap_or_default().into(),
            // i18n: {0} is a folder of readings in the list of values.
            location: trf("Find these USB readings under “{0}” to add them to a page, a log or an automation.", &[&format!("{} › {}", tr("This computer"), source.folder)]).into(),
        })
    }
}

impl Controller {
    pub(super) fn clear_d5(&mut self) {
        if self.d5.serial.take().is_some()
            && let Some(window) = self.window.upgrade()
        {
            window.global::<App>().set_d5_setup(D5Setup::default());
        }
    }

    pub(super) fn follow_d5(&mut self, app: &App, selected: Option<&OtherDevice>) {
        let Some(device) = selected.filter(|d| {
            d.d5next
                && app.get_service_connected()
                && app.get_can_read_d5()
                && matches!(
                    app.get_other_view(),
                    DeviceView::Pump | DeviceView::Fans | DeviceView::Alarms
                )
        }) else {
            self.clear_d5();
            return;
        };
        if self.d5.serial.as_deref() != Some(device.serial.as_str()) {
            self.d5.serial = Some(device.serial.to_string());
            self.read_d5();
        }
    }

    pub(super) fn read_d5(&mut self) {
        if let (Some(window), Some(serial)) = (self.window.upgrade(), self.d5.serial.clone()) {
            self.d5.query = self.d5.query.wrapping_add(1);
            let query = self.d5.query;
            window.global::<App>().set_d5_setup(D5Setup {
                reading: true,
                ..Default::default()
            });
            self.send(
                Request::ReadD5NextSettings { serial, query },
                Awaiting::D5Settings(query),
            );
        }
    }

    pub(super) fn d5_failure(&self, query: u32, message: String) {
        if self.d5.serial.is_some()
            && self.d5.query == query
            && let Some(window) = self.window.upgrade()
        {
            window.global::<App>().set_d5_setup(D5Setup {
                problem: message.into(),
                ..Default::default()
            });
        }
    }

    pub(super) fn d5_answer(&self, serial: &str, query: u32, result: Result<Snapshot, String>) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        if self.d5.serial.as_deref() != Some(serial)
            || self.d5.query != query
            || !app.get_d5_setup().reading
        {
            return;
        }
        let snapshot = match result {
            Err(message) => return self.d5_failure(query, message),
            Ok(value) => value,
        };
        let Some(settings) = snapshot.current() else {
            return self.d5_failure(
                query,
                tr("Coldplate could not verify the D5 NEXT settings. Read them again."),
            );
        };
        let mask = settings.alarm_enable();
        let bits: Vec<_> = (0..u16::BITS).map(|bit| mask & (1 << bit) != 0).collect();
        app.set_d5_setup(D5Setup {
            firmware: snapshot.firmware.into(),
            offset: settings.coolant_correction_centidegrees().into(),
            limit: settings.alarm_coolant_limit_centidegrees().into(),
            mask: format!("{mask:#06x}").into(),
            bits: bits.as_slice().into(),
            pump: output(&settings, Channel::Pump),
            fan: output(&settings, Channel::Fan),
            ..Default::default()
        });
    }
}
