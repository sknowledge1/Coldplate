use coldplate_ipc::aquaero::{
    ACTION_COUNT, NO_ACTION, TIMER_COUNT, next_timer, stored_timers, timer_field, timer_removal,
};
use coldplate_ipc::i18n::trf;
use coldplate_proto::aquaero::Settings;
use slint::Model;

use super::Controller;
use super::alarms::{action, model};
use super::show::keep;
use crate::region::{clock_text, day_halves, read_clock};
use crate::{App, AquaeroTimer, AquaeroTimers};

const DAY: i32 = 86_400;

/// Adds the stored timers to those on the page, which keep their order.
fn extend(timers: &mut Vec<u8>, settings: &Settings) {
    for timer in stored_timers(settings) {
        if !timers.contains(&timer) {
            timers.push(timer);
        }
    }
}

fn known(number: i32) -> Option<u8> {
    let number = u8::try_from(number).ok()?;
    (1..=TIMER_COUNT).contains(&number).then_some(number)
}

impl Controller {
    pub(super) fn show_aquaero_timers(&self, app: &App) {
        let page = self.aquaero_alarm_settings().map(|settings| {
            let mut shown = self.aquaero.timers.borrow_mut();
            extend(&mut shown, settings);
            timers(settings, &shown)
        });
        let mut page = page.unwrap_or_default();
        let old = app.get_aquaero_timers();
        let mut timers: Vec<_> = page.timers.iter().collect();
        for (old, new) in old.timers.iter().zip(&mut timers) {
            keep(&old.actions, &mut new.actions);
        }
        page.timers = model(timers);
        keep(&old.timers, &mut page.timers);
        keep(&old.choices, &mut page.choices);
        app.set_aquaero_timers(page);
    }

    /// Puts a timer on the page. The aquaero gets it with the first setting changed there.
    pub(in crate::controller) fn add_aquaero_timer(&mut self) {
        let mut shown = self.aquaero.timers.borrow_mut();
        let number = next_timer(&shown);
        shown.extend(number);
        drop(shown);
        self.show_aquaero();
    }

    /// Takes a timer off the page and clears its days and action in one step.
    pub(in crate::controller) fn remove_aquaero_timer(&mut self, number: i32) {
        let Some(number) = known(number) else {
            return;
        };
        // One that is refused is still stored and comes back.
        (self.aquaero.timers.borrow_mut()).retain(|timer| *timer != number);
        let _ = self.change_aquaero(&timer_removal(number));
    }

    pub(in crate::controller) fn set_aquaero_clock(&mut self, number: i32, text: &str) {
        let time = read_clock(text, day_halves().as_ref())
            .and_then(|seconds| i32::try_from(seconds).ok())
            .filter(|seconds| *seconds < DAY);
        if let (Some(number), Some(time)) = (known(number), time) {
            let _ = self.change_aquaero(&[(timer_field(number, "time"), time)]);
        }
        // Also puts back what was there if the text is no time of day.
        self.show_aquaero();
    }
}

/// The Timer page.
fn timers(settings: &Settings, shown: &[u8]) -> AquaeroTimers {
    let timer = |number: u8| {
        let [days, time, place] = ["days", "time", "action"].map(|f| timer_field(number, f));
        let (seconds, code) = (settings.get(time), settings.get(place));
        let clock = match u32::try_from(seconds) {
            Ok(within) if seconds < DAY => clock_text(within, day_halves().as_ref()),
            _ => trf("Unknown ({0})", &[&seconds]),
        };
        AquaeroTimer {
            number: number.into(),
            days: settings.get(days),
            days_name: days.to_string().into(),
            time: seconds,
            clock: clock.into(),
            action_name: place.to_string().into(),
            actions: model((code != NO_ACTION).then(|| action(code, Some(place)))),
        }
    };
    AquaeroTimers {
        timers: model(shown.iter().copied().map(timer)),
        choices: model((0..ACTION_COUNT).map(|code| action(code, None))),
    }
}
