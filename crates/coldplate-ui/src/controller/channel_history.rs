use slint::{ComponentHandle, Model, SharedString, VecModel};

use super::{
    Controller, HISTORY_LEN, LONGEST_HISTORY, VISIBLE_SAMPLES, history_step, history_ticks, sync,
};
use crate::{App, AxisTick, ChartData, DeviceView, chart};

const POWER_SECONDS: usize = 5 * 60;

type Readings = Vec<Option<f32>>;

pub(super) fn fan_chart(
    ticks: &VecModel<AxisTick>,
    (width, height): (f32, f32),
    newest_first: impl Iterator<Item = (u64, [Option<f32>; 2])>,
    maximums: [f32; 2],
) -> ChartData {
    let read = newest_first.map(|(time, read)| {
        let either = read.iter().any(Option::is_some);
        (time, either.then_some(read))
    });
    let seconds = last_seconds(HISTORY_LEN - 1, read);
    let visible = seconds.len().min(VISIBLE_SAMPLES);
    let span = visible.saturating_sub(1);
    sync(ticks, history_ticks(span, history_step(span)));
    let [speed, current] = [0, 1].map(|line| {
        let read = seconds.iter().map(|read| read.and_then(|read| read[line]));
        chart::history(read, maximums[line], width, height, visible)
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
    power: Readings,
) -> ChartData {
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

fn last_seconds<T: Copy>(
    longest: usize,
    newest_first: impl Iterator<Item = (u64, Option<T>)>,
) -> Vec<Option<T>> {
    let mut seconds = vec![None; longest + 1];
    let mut span = None;
    let mut ago = 0;
    let mut newer = None;
    for (time, reading) in newest_first {
        let between = newer.map(|newer: u64| {
            let clock_set_back = time > newer;
            if clock_set_back { 1 } else { newer - time }
        });
        newer = Some(time);
        if between == Some(0) {
            continue;
        }
        let between = usize::try_from(between.unwrap_or(0)).unwrap_or(usize::MAX);
        ago = between.saturating_add(ago);
        let timer_skipped_a_second = between == 2;
        if timer_skipped_a_second && let Some(second) = seconds.get_mut(ago - 1) {
            *second = reading;
        }
        if let Some(second) = seconds.get_mut(ago) {
            *second = reading;
        }
        if reading.is_some() {
            span = Some(ago.min(longest));
        }
    }
    seconds.truncate(span.map_or(0, |span| span + 1));
    seconds.reverse();
    seconds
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
        let times = self.history.iter().map(|moment| moment.time);
        Some(shown.map_or_else(Vec::new, |(_, info)| {
            last_seconds(POWER_SECONDS, times.zip(self.readings(&info.id)).rev())
        }))
    }

    pub(super) fn trim_history(&mut self) {
        let kept = self.longest_look_back().clamp(HISTORY_LEN, LONGEST_HISTORY);
        while self.history.len() > kept {
            self.history.pop_front();
        }
    }

    pub(super) fn last_readings(&self, id: &str, seconds: usize) -> Readings {
        let times = self.history.iter().map(|moment| moment.time);
        last_seconds(seconds, times.zip(self.readings(id)).rev())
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
        let lines = read("speed").into_iter().zip(read("current"));
        let times = self.history.iter().map(|moment| moment.time);
        app.set_channel_history(fan_chart(
            &self.models.history_ticks,
            self.channel_plot,
            times
                .zip(lines)
                .map(|(time, (speed, current))| (time, [speed, current]))
                .rev(),
            [speed_top.max(1) as f32, current_top],
        ));
    }
}
