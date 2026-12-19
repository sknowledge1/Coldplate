use coldplate_ipc::SettingChange;
use coldplate_ipc::d5next::{Snapshot, fan_changes, lowest_cause, pump_changes};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::d5next::{Channel, FanField, Settings};
use slint::{ComponentHandle, SharedString};

use super::super::Controller;
use super::output;
use crate::{App, D5FanChange, D5Setup, DeviceView};

pub(super) fn changes(channel: Channel, before: &Settings, after: &Settings) -> Vec<SettingChange> {
    match channel {
        Channel::Fan => fan_changes(before, after),
        Channel::Pump => pump_changes(before, after),
    }
}

fn apply(
    channel: Channel,
    snapshot: &Snapshot,
    changes: &[SettingChange],
) -> Result<Settings, String> {
    match channel {
        Channel::Fan => snapshot.fan(changes),
        Channel::Pump => snapshot.pump(changes),
    }
}

fn differences(channel: Channel, before: &Settings, after: &Settings) -> Vec<D5FanChange> {
    FanField::all()
        .filter(|f| f.get_on(channel, before) != f.get_on(channel, after))
        .map(|key| {
            let label = match key {
                FanField::Mode => tr("Controller"),
                FanField::Power => tr("Power preset"),
                FanField::Minimum => tr("Minimum power"),
                FanField::Maximum => tr("Maximum power"),
                FanField::Fallback => tr("Fallback power"),
                FanField::Target => tr("Target temperature"),
                FanField::Startup => tr("Curve start temperature"),
                FanField::Temperature(p) => trf("Point {0} temperature", &[&p.number()]),
                FanField::Output(p) => trf("Point {0} power", &[&p.number()]),
            };
            D5FanChange {
                label: label.into(),
                mode: key == FanField::Mode,
                temperature: key.temperature(),
                before: key.get_on(channel, before),
                after: key.get_on(channel, after),
            }
        })
        .collect()
}

pub(super) fn show_lowest(setup: &mut D5Setup, before: &Settings, after: &Settings) {
    let now = before.lowest_output(Channel::Pump);
    let next = after.lowest_output(Channel::Pump);
    setup.pump_lowest = next.map_or(-1, |low| low.centipercent.into());
    setup.pump_lowest_cause = next
        .map(|low| lowest_cause(low.cause))
        .unwrap_or_default()
        .into();
    setup.pump_lowest_before = now.map_or(-1, |low| low.centipercent.into());
    setup.pump_lowest_before_cause = now
        .map(|low| lowest_cause(low.cause))
        .unwrap_or_default()
        .into();
    setup.pump_can_stop = next.is_some_and(|low| low.can_stop);
    setup.pump_lower = match (next, now) {
        (Some(next), Some(now)) => next.lower_than(now),
        (Some(_), None) => true,
        _ => false,
    };
}

impl Controller {
    pub(in crate::controller) fn edit_d5_fan(&mut self, field: &str, value: i32) {
        self.edit_d5_control(Channel::Fan, field, value);
    }

    pub(in crate::controller) fn edit_d5_pump(&mut self, field: &str, value: i32) {
        self.edit_d5_control(Channel::Pump, field, value);
    }

    fn edit_d5_control(&mut self, channel: Channel, field: &str, value: i32) {
        let (Some(window), Some(snapshot), Some(draft)) =
            (self.window.upgrade(), &self.d5.snapshot, &mut self.d5.draft)
        else {
            return;
        };
        let app = window.global::<App>();
        let mut setup = app.get_d5_setup();
        let (allowed, view, problem) = match channel {
            Channel::Fan => (
                app.get_can_edit_d5_fan(),
                DeviceView::Fans,
                &setup.fan_problem,
            ),
            Channel::Pump => (
                app.get_can_edit_d5_pump(),
                DeviceView::Pump,
                &setup.pump_problem,
            ),
        };
        if setup.reading
            || !allowed
            || app.get_other_view() != view
            || self.d5.view != Some(view)
            || !problem.is_empty()
            || (setup.review && field != "back")
        {
            return;
        }
        let Some(before) = snapshot.current() else {
            return;
        };
        setup.saved = false;
        setup.review = false;
        let update = match field {
            "discard" => {
                *draft = before.clone();
                Ok(())
            }
            "previous" | "original" => {
                let undo = match (channel, field == "previous") {
                    (Channel::Fan, true) => &snapshot.previous_fan,
                    (Channel::Fan, false) => &snapshot.original_fan,
                    (Channel::Pump, true) => &snapshot.previous_pump,
                    (Channel::Pump, false) => &snapshot.original_pump,
                };
                apply(channel, snapshot, undo).map(|after| *draft = after)
            }
            "review" | "back" => Ok(()),
            _ => FanField::named_on(channel, field)
                .and_then(|key| draft.set_control(channel, key, value)),
        };
        let pending = changes(channel, &before, draft);
        setup.warning = update
            .and_then(|_| {
                if pending.is_empty() {
                    Ok(())
                } else {
                    apply(channel, snapshot, &pending).map(|_| ())
                }
            })
            .err()
            .unwrap_or_default()
            .into();
        setup.review = field == "review" && setup.warning.is_empty() && !pending.is_empty();
        let shown = output(draft, channel);
        let listed: Vec<_> = differences(channel, &before, draft);
        match channel {
            Channel::Fan => {
                setup.fan = shown;
                setup.fan_changes = listed.as_slice().into();
            }
            Channel::Pump => {
                setup.pump = shown;
                setup.pump_changes = listed.as_slice().into();
                show_lowest(&mut setup, &before, draft);
            }
        }
        app.set_d5_setup(setup);
        self.refresh_other_readings();
    }
}

pub(super) fn problem(page: bool, settings: &Settings, channel: Channel) -> SharedString {
    if page {
        settings
            .check_control(channel)
            .err()
            .unwrap_or_default()
            .into()
    } else {
        SharedString::default()
    }
}
