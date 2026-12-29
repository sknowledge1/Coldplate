use std::time::Instant;

use coldplate_engine::fan_undo::FanUndo;
use coldplate_ipc::{Request, SpeedScaleAction};
use coldplate_proto::octo::{Setting, Settings};

use super::Controller;

impl Controller {
    pub(super) fn show_settings(&mut self, after: Settings) {
        if let Some(before) = &self.shown {
            let last = self.fan_undo.take();
            self.fan_undo = FanUndo::after(last, before, &after, Instant::now());
        }
        self.shown = Some(after);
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
        self.change_settings(&back);
        let scale = self.scale_before_number.take_if(|(fan, _)| {
            back.iter()
                .any(|(setting, _)| *setting == Setting::ChartMaximumSpeed(*fan))
        });
        if let Some((_, key)) = scale {
            self.set_speed_scale(&key, SpeedScaleAction::Automatic);
        }
    }
}
