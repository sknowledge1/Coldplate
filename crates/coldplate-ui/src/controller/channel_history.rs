use slint::{ComponentHandle, Model, SharedString, VecModel};

use super::{Controller, VISIBLE_SAMPLES, history_step, history_ticks, sync};
use crate::{App, AxisTick, ChartData, DeviceView, chart};

const POWER_SAMPLES: usize = 5 * 60 + 1;

type Readings = Vec<Option<f32>>;

pub(super) fn fan_chart(
    ticks: &VecModel<AxisTick>,
    (width, height): (f32, f32),
    lines: [(Readings, f32); 2],
) -> ChartData {
    let [(speed, _), (current, _)] = &lines;
    let first = speed
        .iter()
        .zip(current)
        .position(|(speed, current)| speed.or(*current).is_some())
        .unwrap_or(speed.len());
    let visible = (speed.len() - first).min(VISIBLE_SAMPLES);
    let span = visible.saturating_sub(1);
    sync(ticks, history_ticks(span, history_step(span)));
    let [speed, current] = lines.map(|(readings, maximum)| {
        let read = readings.into_iter().skip(first);
        chart::history(read, maximum, width, height, visible)
    });
    ChartData {
        area: speed.area.into(),
        line: (speed.line + &speed.lone).into(),
        line2: (current.line + &current.lone).into(),
        width,
        height,
        pan_max: speed.pan_max,
    }
}

fn power_chart(
    ticks: &VecModel<AxisTick>,
    (width, height): (f32, f32),
    mut readings: Readings,
) -> ChartData {
    let count = readings.len();
    let first = readings.iter().position(Option::is_some).unwrap_or(count);
    let power = readings.split_off(first.max(count.saturating_sub(POWER_SAMPLES)));
    let visible = power.len();
    let span = visible.saturating_sub(1);
    sync(ticks, history_ticks(span, history_step(span)));
    let above_axis = 100.0 / height;
    let power = power.into_iter().map(|p| p.map(|p| p.max(above_axis)));
    let drawn = chart::history(power, 100.0, width, height, visible);
    ChartData {
        area: drawn.area.into(),
        line: (drawn.line + &drawn.lone).into(),
        line2: SharedString::new(),
        width,
        height,
        pan_max: drawn.pan_max,
    }
}

impl Controller {
    fn aquaero_power(&self, app: &App) -> Option<Readings> {
        let device = app
            .get_other_devices()
            .row_data(app.get_other_selected() as usize)
            .filter(|d| d.aquaero && app.get_other_view() == DeviceView::Fans)?;
        let output = app
            .get_other_fans()
            .row_data(app.get_aquaero_output() as usize)
            .map(|fan| format!("fan{}/output", fan.number));
        let shown = self
            .aquaero_readings(&device.serial, &device.prefix)
            .into_iter()
            .find(|(slot, _)| output.as_deref() == Some(*slot));
        Some(shown.map_or_else(Vec::new, |(_, info)| self.readings(&info.id)))
    }

    pub(super) fn show_channel_history(&self) {
        let (width, height) = self.channel_plot;
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        if width >= 2.0
            && height >= 2.0
            && let Some(power) = self.aquaero_power(&app)
        {
            app.set_aquaero_history(power_chart(
                &self.models.history_ticks,
                self.channel_plot,
                power,
            ));
            return;
        }
        let shown = self.quadro_channel(&app).or_else(|| self.d5_channel(&app));
        let Some((channel, speed_top, current_top)) =
            shown.filter(|_| width >= 2.0 && height >= 2.0)
        else {
            return;
        };
        let read = |part: &str| self.readings(&format!("host/{channel}/{part}"));
        app.set_channel_history(fan_chart(
            &self.models.history_ticks,
            self.channel_plot,
            [
                (read("speed"), speed_top.max(1) as f32),
                (read("current"), current_top),
            ],
        ));
    }
}
