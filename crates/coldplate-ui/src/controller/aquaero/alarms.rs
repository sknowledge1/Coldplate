use coldplate_ipc::aquaero::{
    ACTION_COUNT, ALARM_LEVEL_COUNT, Snapshot, action_text, alarm_delay, free_place, level_led,
    stored_actions,
};
use coldplate_proto::aquaero::{Setting, Settings, USB_PRODUCT_ID};
use slint::{Model, ModelRc, SharedString};

use super::Controller;
use super::show::keep;
use crate::{App, AquaeroAction, AquaeroAlarmActions, AquaeroAlarmLevel};

pub(super) fn model<T: Clone + 'static>(rows: impl IntoIterator<Item = T>) -> ModelRc<T> {
    rows.into_iter().collect::<Vec<_>>().as_slice().into()
}

pub(super) fn action(code: i32, place: Option<Setting>) -> AquaeroAction {
    let (name, effect) = action_text(code);
    AquaeroAction {
        name: name.into(),
        effect: effect.into(),
        place: place.map_or_else(SharedString::new, |place| place.to_string().into()),
    }
}

impl Controller {
    /// The settings if this aquaero has alarms and timers that Coldplate knows.
    pub(super) fn aquaero_alarm_settings(&self) -> Option<&Settings> {
        let model = self.aquaero.shown().and_then(Snapshot::model)?;
        (self.aquaero.settings()).filter(|_| alarm_delay().on_model(model))
    }

    pub(super) fn show_aquaero_alarms(&self, app: &App) {
        let settings = self.aquaero_alarm_settings();
        let mut page = settings.map(alarm_actions).unwrap_or_default();
        let old = app.get_aquaero_alarm_actions();
        let mut levels: Vec<_> = page.levels.iter().collect();
        for (old, new) in old.levels.iter().zip(&mut levels) {
            keep(&old.actions, &mut new.actions);
        }
        page.levels = model(levels);
        keep(&old.levels, &mut page.levels);
        keep(&old.choices, &mut page.choices);
        app.set_aquaero_alarm_actions(page);
    }

    /// Follows the live readings, not the settings.
    pub(super) fn show_aquaero_alarm_state(&self, app: &App) {
        let chosen = self.aquaero.selected.as_ref();
        let alarm = chosen.and_then(|unit| {
            let mut seen = self.seen.iter();
            seen.find(|s| s.product == USB_PRODUCT_ID && s.serial == unit.serial)?
                .aquaero_alarm
        });
        app.set_aquaero_alarm_state(alarm.map_or(-1, i32::from));
    }
}

/// The Alarm Actions page.
pub(super) fn alarm_actions(settings: &Settings) -> AquaeroAlarmActions {
    let level = |number: u8| AquaeroAlarmLevel {
        number: number.into(),
        led: settings.get(level_led(number)) != 0,
        led_name: level_led(number).to_string().into(),
        actions: model(
            stored_actions(settings, number)
                .into_iter()
                .map(|(place, code)| action(code, Some(place))),
        ),
        free: free_place(settings, number)
            .map_or_else(SharedString::new, |place| place.to_string().into()),
    };
    AquaeroAlarmActions {
        delay: settings.get(alarm_delay()),
        levels: model((0..ALARM_LEVEL_COUNT).map(level)),
        choices: model((0..ACTION_COUNT).map(|code| action(code, None))),
    }
}
