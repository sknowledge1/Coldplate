use std::collections::HashMap;

use coldplate_engine::fans::{USER_DEFINED, speed_factors};
use coldplate_engine::readings::Family;
use coldplate_ipc::SettingChange;
use coldplate_ipc::curve;
use coldplate_ipc::d5next::{
    Snapshot, accept_control, changes_factors, fan_changes, lowest_cause, pump_changes,
    with_curve_temperature,
};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::d5next::{Channel, FanField, Mode, Settings};
use slint::{ComponentHandle, SharedString};

use super::super::Controller;
use super::profile::speed_name;
use super::{output, reviews, update_for_pages};
use crate::{App, D5FanChange, D5Setup, DeviceView};

pub(super) struct Draft {
    firmware: u16,
    before: Settings,
    after: Settings,
}

impl Draft {
    fn on(&self, channel: Channel, firmware: u16, now: &Settings) -> Option<Settings> {
        let page = |s: &Settings| (s.profile(), s.control(channel), s.setup(channel));
        if self.firmware != firmware || page(&self.before) != page(now) {
            return None;
        }
        let mut after = now.clone();
        for field in FanField::all(channel) {
            let value = field.get_on(channel, &self.after);
            if value != field.get_on(channel, &self.before) {
                after.set_control(channel, field, value).ok()?;
            }
        }
        Some(after)
    }
}

pub(super) type Kept = HashMap<(String, bool), Draft>;

fn page_channel(view: Option<DeviceView>) -> Option<Channel> {
    match view? {
        DeviceView::Fans => Some(Channel::Fan),
        DeviceView::Pump => Some(Channel::Pump),
        _ => None,
    }
}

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

pub(super) fn label(channel: Channel, field: FanField) -> String {
    match field {
        FanField::Mode => tr("Mode"),
        FanField::Power => tr("Power preset"),
        FanField::Minimum => tr("Minimum power"),
        FanField::Maximum => tr("Maximum power"),
        FanField::Fallback => tr("Fallback power"),
        FanField::ChartMaximum if channel == Channel::Fan => {
            tr("Maximum fan speed for bar graph and chart")
        }
        FanField::ChartMaximum => tr("Top of the speed scale"),
        FanField::StartBoost => tr("Use start boost"),
        FanField::HoldMinimum => tr("Never go below the minimum"),
        FanField::Target => tr("Target temperature"),
        FanField::FactorP
        | FanField::FactorI
        | FanField::FactorD
        | FanField::ResetTime
        | FanField::Hysteresis => tr("Controller speed"),
        FanField::Flow => tr("Target flow"),
        FanField::Startup => tr("Startup temperature"),
        FanField::Temperature(p) => trf("Point {0} temperature", &[&p.number()]),
        FanField::Output(p) => trf("Point {0} power", &[&p.number()]),
    }
}

pub(super) fn setup_value(field: FanField, value: i32) -> Option<String> {
    match (field, value) {
        (FanField::ChartMaximum, rpm) => Some(trf("{0} rpm", &[&rpm])),
        (FanField::StartBoost | FanField::HoldMinimum, 0) => Some(tr("Off")),
        (FanField::StartBoost | FanField::HoldMinimum, _) => Some(tr("On")),
        _ => None,
    }
}

pub(super) fn limits_differ(channel: Channel, before: &Settings, after: &Settings) -> bool {
    [FanField::Minimum, FanField::Maximum, FanField::Fallback]
        .into_iter()
        .any(|field| field.get_on(channel, before) != field.get_on(channel, after))
}

pub(super) fn differences(
    channel: Channel,
    before: &Settings,
    after: &Settings,
) -> Vec<D5FanChange> {
    let mut rows: Vec<_> = FanField::all(channel)
        .filter(|f| !f.factor() && f.get_on(channel, before) != f.get_on(channel, after))
        .map(|key| {
            let (from, to) = (key.get_on(channel, before), key.get_on(channel, after));
            let text = |value| setup_value(key, value).unwrap_or_default().into();
            D5FanChange {
                label: label(channel, key).into(),
                mode: key == FanField::Mode,
                temperature: key.temperature(),
                flow: key == FanField::Flow,
                before: from,
                after: to,
                before_text: text(from),
                after_text: text(to),
            }
        })
        .collect();
    if changes_factors(channel, before, after) {
        rows.push(D5FanChange {
            label: tr("Controller speed").into(),
            before_text: speed_name(before.control(channel).factors).into(),
            after_text: speed_name(after.control(channel).factors).into(),
            ..Default::default()
        });
    }
    rows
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
    pub(super) fn keep_d5_control(&mut self) {
        let (Some(window), Some(channel), Some(serial), Some(snapshot), Some(after)) = (
            self.window.upgrade(),
            page_channel(self.d5.view),
            &self.d5.serial,
            &self.d5.snapshot,
            &self.d5.draft,
        ) else {
            return;
        };
        if let Some(before) = snapshot.current()
            && before != *after
            && !window.global::<App>().get_d5_setup().saving
        {
            let draft = Draft {
                firmware: snapshot.firmware,
                before,
                after: after.clone(),
            };
            let key = (serial.clone(), channel == Channel::Pump);
            self.d5.kept.insert(key, draft);
        }
    }

    pub(super) fn return_d5_control(&mut self, serial: &str) {
        let (Some(channel), Some(snapshot)) = (page_channel(self.d5.view), &self.d5.snapshot)
        else {
            return;
        };
        let key = (serial.to_owned(), channel == Channel::Pump);
        let (Some(now), Some(kept)) = (snapshot.current(), self.d5.kept.remove(&key)) else {
            return;
        };
        match kept.on(channel, snapshot.firmware, &now) {
            Some(after) => {
                self.d5.draft = Some(after);
                self.edit_d5_control(channel, "back", 0);
            }
            None => self.dropped_edit(&Family::D5_NEXT.source(serial).name),
        }
    }

    pub(in crate::controller) fn edit_d5_fan(&mut self, field: &str, value: i32) {
        self.edit_d5_control(Channel::Fan, field, value);
    }

    pub(in crate::controller) fn edit_d5_pump(&mut self, field: &str, value: i32) {
        self.edit_d5_control(Channel::Pump, field, value);
    }

    pub(in crate::controller) fn make_d5_curve(
        &mut self,
        pump: bool,
        (from, to): (i32, i32),
        (low, high): (i32, i32),
        shape: i32,
    ) {
        let channel = if pump { Channel::Pump } else { Channel::Fan };
        self.change_d5_control(channel, "make", |draft| {
            if draft.control(channel).mode != Mode::Curve {
                return Ok(());
            }
            let (points, startup) = curve::made(from, to, low, high, shape)?;
            let mut after = draft.clone();
            for field in FanField::all(channel) {
                let value = match field {
                    FanField::Temperature(p) => points[p.number() - 1].0,
                    FanField::Output(p) => points[p.number() - 1].1,
                    FanField::Startup => startup,
                    _ => continue,
                };
                after.set_control(channel, field, value)?;
            }
            *draft = after;
            Ok(())
        });
    }

    fn edit_d5_control(&mut self, channel: Channel, field: &str, value: i32) {
        self.change_d5_control(channel, field, |draft| {
            if field == "controller-speed" {
                for (key, value) in FanField::FACTORS.into_iter().zip(speed_factors(value)) {
                    draft.set_control(channel, key, value)?;
                }
                return Ok(());
            }
            let key = FanField::named_on(channel, field)?;
            if let FanField::Temperature(point) = key {
                *draft = with_curve_temperature(draft, channel, point, value)?;
                return Ok(());
            }
            draft.set_control(channel, key, value)
        });
    }

    fn change_d5_control(
        &mut self,
        channel: Channel,
        field: &str,
        change: impl FnOnce(&mut Settings) -> Result<(), String>,
    ) {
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
        setup.user_defined = match field {
            "user-defined" => true,
            "controller-speed" | "discard" | "previous" | "original" => false,
            _ => setup.user_defined,
        };
        setup.speed_problem = SharedString::default();
        setup.setup_problem = SharedString::default();
        let protocol = self.protocol;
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
            "review" | "back" | "user-defined" => Ok(()),
            _ => {
                let mut next = draft.clone();
                change(&mut next).map(|()| {
                    if !accept_control(protocol, channel, &before, draft, next) {
                        let problem = if FanField::named(field).is_ok_and(FanField::setup) {
                            &mut setup.setup_problem
                        } else {
                            &mut setup.speed_problem
                        };
                        *problem = update_for_pages().into();
                    }
                })
            }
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
        setup.review = reviews(field) && setup.warning.is_empty() && !pending.is_empty();
        let mut shown = output(draft, channel);
        if setup.user_defined {
            shown.fan.speed_choice = USER_DEFINED as i32;
        }
        setup.limits_pending = limits_differ(channel, &before, draft);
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
