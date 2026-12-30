use std::time::Instant;

use coldplate_engine::fan_undo::FanUndo;
use coldplate_engine::fans;
use coldplate_ipc::{Request, SpeedScaleAction};
use coldplate_proto::octo::{Fan, Setting, Settings};

use super::Controller;

impl Controller {
    pub(super) fn show_settings(&mut self, after: Settings) {
        if let Some(before) = &self.shown {
            let last = self.fan_undo.take();
            self.fan_undo = FanUndo::after(last, before, &after, Instant::now());
        }
        self.shown = Some(after);
    }

    pub(super) fn set_chart_top(&mut self, fan: Fan, top: i32) {
        let Some(settings) = &self.shown else {
            return;
        };
        let changes = fans::chart_changes(settings, fan, top);
        let differs = changes.iter().any(|&(one, to)| settings.get(one) != to);
        let last = self.fan_undo.take();
        let ended: Vec<(Fan, String)> = Fan::all()
            .filter(|&fan| changes.contains(&(Setting::ChartMaximumSpeed(fan), top)))
            .filter_map(|fan| Some((fan, self.end_automatic_scale(fan)?)))
            .collect();
        self.fan_undo = last.filter(|_| differs || ended.is_empty());
        self.change_settings(&changes);
        let Some(settings) = self.shown.as_ref().filter(|_| !ended.is_empty()) else {
            return;
        };
        if self.settings_in_flight > 0 {
            self.ended_scales
                .extend(ended.iter().map(|(_, key)| key.clone()));
        }
        let step = self.fan_undo.take();
        self.fan_undo = Some(FanUndo::ended_automatic_scales(
            step,
            settings,
            Instant::now(),
            ended,
        ));
        self.refresh_static();
    }

    pub(super) fn settle_ended_scales(&mut self, refused: bool) {
        if refused {
            for key in std::mem::take(&mut self.ended_scales) {
                self.set_speed_scale(&key, SpeedScaleAction::Automatic);
            }
        } else if self.settings_in_flight == 0 {
            self.ended_scales.clear();
        }
    }

    pub(super) fn end_fan_undo(&mut self, request: &Request) {
        let newer = matches!(
            request,
            Request::SetName { .. }
                | Request::MarkPump { .. }
                | Request::SetOverride { .. }
                | Request::LinkOverride { .. }
                | Request::SetSpeedScale { .. }
                | Request::CopyFanToProfiles { .. }
                | Request::SwitchProfile { .. }
                | Request::KeepDeviceSettings { .. }
        );
        if newer && self.fan_undo.take().is_some() {
            self.refresh_static();
        }
    }

    pub(super) fn undo_fan(&mut self) {
        let (Some(undo), Some(settings)) = (&self.fan_undo, &self.shown) else {
            return;
        };
        let Some(back) = undo.back(settings) else {
            return;
        };
        let scales: Vec<String> = undo.automatic_scales().map(str::to_string).collect();
        self.change_settings(&back);
        self.fan_undo = None;
        for key in scales {
            self.set_speed_scale(&key, SpeedScaleAction::Automatic);
        }
        self.refresh_static();
    }
}
