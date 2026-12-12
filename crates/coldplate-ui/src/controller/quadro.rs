use coldplate_ipc::i18n::tr;
use coldplate_ipc::{Request, hex};
use coldplate_proto::quadro::{CurvePoint, Fan, Setting, Settings};
use slint::{ComponentHandle, Model, ModelRc};

use super::{Awaiting, Controller};
use crate::{App, ChartData, DeviceView, FanConfig, FanSetup, OtherDevice, PlotPoint, chart};

#[derive(Default)]
pub(super) struct Read {
    query: u32,
    target: Option<(String, Option<u8>)>,
}

impl Controller {
    pub(super) fn clear_quadro(&mut self) {
        if self.quadro.target.take().is_some()
            && let Some(window) = self.window.upgrade()
        {
            let app = window.global::<App>();
            app.set_fan_setups(ModelRc::default());
            app.set_setup_problem("".into());
            app.set_reading_setup(false);
        }
    }

    pub(super) fn follow_quadro(&mut self, app: &App, device: Option<&OtherDevice>) {
        let Some(device) = device.filter(|d| {
            app.get_other_view() == DeviceView::Fans
                && app.get_can_read_setup()
                && app.get_service_connected()
                && d.quadro
                && d.reading.is_empty()
                && !d.serial.is_empty()
                && self.reading_raw(&format!("{}firmware", d.prefix)).is_some()
        }) else {
            self.clear_quadro();
            return;
        };
        let profile = self
            .reading_raw(&format!("{}profile", device.prefix))
            .map(|n| n as u8);
        if self
            .quadro
            .target
            .as_ref()
            .is_some_and(|(serial, last)| serial == device.serial.as_str() && *last == profile)
        {
            return;
        }
        self.clear_quadro();
        self.quadro.target = Some((device.serial.to_string(), profile));
        self.quadro.query = self.quadro.query.wrapping_add(1);
        let query = self.quadro.query;
        app.set_reading_setup(true);
        self.send(
            Request::ReadQuadroSettings {
                serial: device.serial.to_string(),
                query,
            },
            Awaiting::Quadro(query),
        );
    }

    pub(super) fn read_quadro(&mut self) {
        self.clear_quadro();
        self.refresh_other_readings();
    }

    pub(super) fn quadro_failed(&self, query: u32, message: String) {
        if self.quadro.query == query
            && self.quadro.target.is_some()
            && let Some(window) = self.window.upgrade()
        {
            let app = window.global::<App>();
            app.set_reading_setup(false);
            app.set_setup_problem(message.into());
        }
    }

    pub(super) fn quadro_arrived(&self, serial: &str, query: u32, report: Result<String, String>) {
        if self.quadro.query != query
            || self
                .quadro
                .target
                .as_ref()
                .is_none_or(|(id, _)| id != serial)
        {
            return;
        }
        let parsed = report.and_then(|text| {
            hex::decode(&text)
                .and_then(|bytes| Settings::from_report(&bytes).ok())
                .ok_or_else(|| tr("The service sent settings this version does not understand."))
        });
        match parsed {
            Err(problem) => self.quadro_failed(query, problem),
            Ok(settings) => {
                if let Some(window) = self.window.upgrade() {
                    let app = window.global::<App>();
                    app.set_reading_setup(false);
                    let fans: Vec<_> = Fan::all().map(|fan| setup(&settings, fan)).collect();
                    app.set_fan_setups(fans.as_slice().into());
                }
            }
        }
    }
}

fn setup(settings: &Settings, fan: Fan) -> FanSetup {
    let get = |setting| settings.get(setting);
    let config = FanConfig {
        mode: get(Setting::Mode(fan)),
        power: get(Setting::PowerPreset(fan)),
        source: get(Setting::Source(fan)),
        target: get(Setting::TargetTemperature(fan)),
        p: get(Setting::FactorP(fan)),
        i: get(Setting::FactorI(fan)),
        d: get(Setting::FactorD(fan)),
        reset_time: get(Setting::ResetTime(fan)),
        hysteresis: get(Setting::Hysteresis(fan)),
        startup: get(Setting::StartupTemperature(fan)),
        hold_min: get(Setting::HoldMinimumPower(fan)) != 0,
        start_boost: get(Setting::StartBoost(fan)) != 0,
        min_power: get(Setting::MinimumPower(fan)),
        max_power: get(Setting::MaximumPower(fan)),
        fallback: get(Setting::FallbackPower(fan)),
        chart_max: get(Setting::ChartMaximumSpeed(fan)),
        ..Default::default()
    };
    if config.mode != 2 {
        return FanSetup {
            fan: config,
            ..Default::default()
        };
    }
    let temperatures: Vec<_> = CurvePoint::all()
        .map(|p| get(Setting::CurveTemperature(fan, p)))
        .collect();
    let powers: Vec<_> = CurvePoint::all()
        .map(|p| get(Setting::CurvePower(fan, p)))
        .collect();
    let low = temperatures.iter().copied().min().unwrap_or_default();
    let high = temperatures.iter().copied().max().unwrap_or_default();
    let points: Vec<_> = temperatures
        .iter()
        .zip(&powers)
        .map(|(&temperature, &power)| PlotPoint {
            x: (temperature - low) as f32 / (high - low).max(1) as f32,
            y: 1.0 - power as f32 / 10_000.0,
        })
        .collect();
    FanSetup {
        fan: config,
        low,
        high,
        temperatures: temperatures.as_slice().into(),
        powers: powers.as_slice().into(),
        points: points.as_slice().into(),
    }
}

pub(super) fn plot(points: ModelRc<PlotPoint>, width: f32, height: f32) -> ChartData {
    let points: Vec<_> = points.iter().map(|p| (p.x, p.y)).collect();
    let (area, line) = chart::curve(&points, width, height);
    ChartData {
        area: area.into(),
        line: line.into(),
        width,
        height,
        ..Default::default()
    }
}
