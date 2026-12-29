use std::time::Instant;

use coldplate_engine::fan_undo::FanUndo;
use coldplate_ipc::{Request, SpeedScaleAction};
use coldplate_proto::octo::Settings;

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
        let scale = undo.automatic_scale().map(str::to_string);
        self.change_settings(&back);
        if let Some(key) = scale {
            self.set_speed_scale(&key, SpeedScaleAction::Automatic);
        }
    }
}
