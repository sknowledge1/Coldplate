use std::time::Instant;

use coldplate_engine::fan_undo::FanUndo;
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

    pub(super) fn undo_fan(&mut self) {
        let (Some(undo), Some(settings)) = (&self.fan_undo, &self.shown) else {
            return;
        };
        if let Some(back) = undo.back(settings) {
            self.change_settings(&back);
        }
    }
}
