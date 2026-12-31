use coldplate_engine::readings::Source;
use coldplate_ipc::SpeedScaleAction;
use coldplate_ipc::quadro::{made_curve, with_curve_temperature};
use coldplate_proto::quadro::{CurvePoint, Fan, Setting, Settings};
use slint::{ComponentHandle, Model, ModelRc};

use super::super::{CURRENT_TOP, Controller, fan_controls};
use super::Edit;
use crate::{App, ChartData, DeviceView, FanConfig, FanSetup, PlotPoint, chart};

impl Controller {
    pub(in crate::controller) fn quadro_chart_max(&self, id: &str) -> Option<i32> {
        let (target, maximum) = self.quadro.chart_maxima.get(id)?;
        let (prefix, _) = id.rsplit_once("/fan")?;
        let firmware = self.reading_raw(&format!("{prefix}/firmware"))?;
        let profile = self
            .reading_raw(&format!("{prefix}/profile"))
            .map(|n| n as u8);
        (firmware as u16 == target.firmware && profile == target.profile && *maximum > 0)
            .then_some(*maximum)
    }

    pub(in crate::controller) fn quadro_channel(&self, app: &App) -> Option<(String, i32, f32)> {
        let target = self.quadro.target.as_ref()?;
        if self.quadro.view != Some(DeviceView::Fans) {
            return None;
        }
        let fan = app.get_other_fan();
        let readings = app.get_other_fans().row_data(fan as usize)?;
        let prefix = Source::quadro(&target.serial).prefix;
        let top = readings.speed_scale.top;
        Some((format!("{prefix}fan{}", fan + 1), top, CURRENT_TOP / 1000.0))
    }

    pub(in crate::controller) fn edit_setup(&mut self, fan: i32, field: &str, value: i32) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        if !app.get_can_edit_setup()
            || app.get_naming()
            || app.get_other_fan() != fan
            || self.quadro.view != Some(DeviceView::Fans)
        {
            return;
        }
        let Some(fan) = Fan::new(fan as usize) else {
            return;
        };
        let Ok(setting) = format!("fan{}.{field}", fan.number()).parse::<Setting>() else {
            return;
        };
        if let Setting::ChartMaximumSpeed(fan) = setting
            && let Some(readings) = app.get_other_fans().row_data(fan.index())
            && readings.speed_scale.automatic
        {
            self.set_speed_scale(&readings.speed_scale.key, SpeedScaleAction::Manual);
        }
        let Setting::CurveTemperature(fan, point) = setting else {
            return self.set_setup(&app, setting, value);
        };
        let Some(edit) = &mut self.quadro.edit else {
            return;
        };
        match with_curve_temperature(&edit.after, fan, point, value) {
            Ok(after) => edit.after = after,
            Err(problem) => return app.set_setup_error(problem.into()),
        }
        self.show_setup(&app);
    }

    pub(in crate::controller) fn make_quadro_curve(
        &mut self,
        fan: i32,
        from: i32,
        to: i32,
        low: i32,
        high: i32,
        shape: i32,
    ) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        if !app.get_can_edit_setup()
            || app.get_naming()
            || app.get_other_fan() != fan
            || self.quadro.view != Some(DeviceView::Fans)
        {
            return;
        }
        let (Some(fan), Some(edit)) = (Fan::new(fan as usize), &mut self.quadro.edit) else {
            return;
        };
        if edit.after.get(Setting::Mode(fan)) != 2 {
            return;
        }
        let made = made_curve(fan, from, to, low, high, shape).and_then(|curve| {
            let mut after = edit.after.clone();
            for (setting, value) in curve {
                after.set(setting, value).map_err(|e| e.to_string())?;
            }
            Ok(after)
        });
        match made {
            Ok(after) => edit.after = after,
            Err(problem) => {
                app.set_setup_error(problem.into());
                return;
            }
        }
        self.show_setup(&app);
    }
}

pub(super) fn kept_fans(edit: &Edit, now: &Settings) -> Option<Settings> {
    let changes = edit.before.differences(&edit.after);
    if edit.before.differences(now).iter().any(|d| {
        d.setting.controller_output().is_some() || changes.iter().any(|c| c.setting == d.setting)
    }) {
        return None;
    }
    let mut after = now.clone();
    for change in changes {
        after.set(change.setting, change.to).ok()?;
    }
    Some(after)
}

pub(super) fn setup(settings: &Settings, fan: Fan) -> FanSetup {
    let get = |setting| settings.get(setting);
    let config = fan_controls::quadro(settings, fan);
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
    with_curve(config, temperatures, powers)
}

pub(in crate::controller) fn with_curve(
    config: FanConfig,
    temperatures: Vec<i32>,
    powers: Vec<i32>,
) -> FanSetup {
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
        ..Default::default()
    }
}

pub(in crate::controller) fn plot(
    points: ModelRc<PlotPoint>,
    width: f32,
    height: f32,
) -> ChartData {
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

pub(in crate::controller) fn point_with(
    temperatures: ModelRc<i32>,
    powers: ModelRc<i32>,
    from: i32,
    temperature: i32,
    power: i32,
) -> i32 {
    temperatures
        .iter()
        .zip(powers.iter())
        .zip(0..)
        .filter(|&(point, _)| point == (temperature, power))
        .map(|(_, at): (_, i32)| at)
        .min_by_key(|at| at.abs_diff(from))
        .unwrap_or(-1)
}

pub(in crate::controller) fn nearest(points: ModelRc<PlotPoint>, x: f32, y: f32) -> i32 {
    let distance = |point: &PlotPoint| (point.x - x).powi(2) + (point.y - y).powi(2);
    points
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| distance(a).total_cmp(&distance(b)))
        .map_or(0, |(i, _)| i as i32)
}
