use slint::ComponentHandle;

use super::Controller;
use crate::{App, ChartData, chart};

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
        let line = |part: &str, maximum: f32| {
            let read = self.readings(&format!("host/{channel}/{part}"));
            chart::history(read, maximum, width, height, super::VISIBLE_SAMPLES)
        };
        let speed = line("speed", speed_top.max(1) as f32);
        let current = line("current", current_top);
        app.set_channel_history(ChartData {
            area: speed.area.into(),
            line: speed.line.into(),
            line2: current.line.into(),
            width,
            height,
            pan_max: speed.pan_max,
        });
    }
}
