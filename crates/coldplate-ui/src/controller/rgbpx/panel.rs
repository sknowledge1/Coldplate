use coldplate_proto::octo::{Hsv, LedController, LedField, Setting};

use super::super::Controller;

pub(super) struct PanelEdit {
    controller: LedController,
    slot: u8,
    original: Hsv,
    sent: Hsv,
}

pub(super) fn colour_fields(slot: u8, colour: Hsv) -> [(LedField, i32); 3] {
    [
        (LedField::Hue(slot), i32::from(colour.hue)),
        (LedField::Saturation(slot), i32::from(colour.saturation)),
        (LedField::Value(slot), i32::from(colour.value)),
    ]
}

impl Controller {
    pub(super) fn set_panel_colour(&mut self, controller: LedController, key: &str, text: &str) {
        match key {
            "open" => self.rgbpx.panel = None,
            "cancel" => self.restore_panel_colour(controller),
            _ => {
                if let Some(slot) = key
                    .strip_prefix("colour")
                    .and_then(|slot| slot.parse::<u8>().ok())
                {
                    self.edit_in_panel(controller, slot, text);
                }
            }
        }
    }

    fn panel_colour(&self, controller: LedController, slot: u8) -> Option<Hsv> {
        let record = self.rgbpx_record(controller)?;
        record.colours.get(usize::from(slot)).copied()
    }

    fn restore_panel_colour(&mut self, controller: LedController) {
        let Some(edit) = self.rgbpx.panel.take() else {
            return;
        };
        if edit.controller != controller
            || self.panel_colour(controller, edit.slot) != Some(edit.sent)
        {
            return;
        }
        self.change_settings(
            &colour_fields(edit.slot, edit.original)
                .map(|(field, value)| (Setting::Led(controller, field), value)),
        );
        self.refresh_rgbpx();
    }

    fn edit_in_panel(&mut self, controller: LedController, slot: u8, text: &str) {
        let Some(before) = self.panel_colour(controller, slot) else {
            return;
        };
        self.set_led_setting(&format!("colour{slot}"), text);
        let Some(sent) = self
            .panel_colour(controller, slot)
            .filter(|sent| *sent != before)
        else {
            return;
        };
        let original = match &self.rgbpx.panel {
            Some(edit)
                if edit.controller == controller && edit.slot == slot && edit.sent == before =>
            {
                edit.original
            }
            _ => before,
        };
        self.rgbpx.panel = Some(PanelEdit {
            controller,
            slot,
            original,
            sent,
        });
    }
}
