use slint::{ComponentHandle, VecModel};

use super::{Controller, VISIBLE_SAMPLES, history_step, history_ticks, sync};
use crate::{App, AxisTick, ChartData, chart};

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

impl Controller {
    pub(super) fn show_channel_history(&self) {
        let (width, height) = self.channel_plot;
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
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
