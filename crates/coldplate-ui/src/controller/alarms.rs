use std::time::{Duration, Instant};

use coldplate_engine::fans::{self, Turn};
use coldplate_engine::guard::least_output;
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::octo::EditReview;
use coldplate_ipc::{CopyFloor, Request, SettingChange};
use coldplate_proto::octo::{
    AlarmRisk, Fan, NameSlot, Names, Setting, Settings, alarms_raised_at_once,
};
use slint::ComponentHandle;

use super::{Awaiting, Controller};
use crate::{Octo, Press};

const READING_PAUSE: Duration = Duration::from_millis(700);

pub enum EditQuestion {
    Pump,
    Alarm,
}

pub enum AlarmWait {
    Change {
        review: Box<EditReview>,
        question: EditQuestion,
        changes: Vec<(Setting, i32)>,
        flow_before: Option<(bool, bool)>,
        later: Vec<(Setting, i32)>,
    },
    Profile(u8, Option<(String, coldplate_ipc::ChangedNotice)>),
    Global(u8, bool),
    Forget(u16),
    Resolve(coldplate_ipc::AlarmRecovery, bool),
    State(coldplate_ipc::state::Recovery),
    CopyFan(u8),
    PumpMark(coldplate_ipc::pumps::Question),
    Override {
        fan: usize,
        over: coldplate_ipc::FanOverride,
        links: Option<[bool; 3]>,
    },
    Feed(Request),
}

pub fn risk_lines(risks: &[AlarmRisk]) -> String {
    risks
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

fn pump_lines(pumps: &[usize], before: &Settings, after: &Settings, names: &Names) -> String {
    let mut lines = Vec::new();
    for fan in pumps.iter().copied().filter_map(Fan::from_number) {
        let name = names.get(NameSlot::Fan(fan));
        let percent =
            |settings: &Settings| format!("{:.2}", f64::from(least_output(settings, fan)) / 100.0);
        let old = percent(before);
        let new = percent(after);
        lines.push(if old == new {
            // i18n: {0} is a pump output number, {1} its name and {2} its lowest configured power
            trf(
                "Pump output {0} ({1}) can still run as low as {2} %.",
                &[&fan.number(), &name, &new],
            )
        } else {
            // i18n: {0} is a pump output number, {1} its name and {2} and {3} the lowest configured powers before and after a change
            trf(
                "Pump output {0} ({1}) could run as low as {3} % instead of {2} %.",
                &[&fan.number(), &name, &old, &new],
            )
        });
    }
    lines.push(tr(
        "Check that each pump will keep running. A pump can stop at low power.",
    ));
    lines.join("\n")
}

impl Controller {
    pub(super) fn alarm_risks(&self, before: &Settings, after: &Settings) -> Vec<AlarmRisk> {
        alarms_raised_at_once(before, after, self.latest())
    }

    pub(super) fn edit_settings(
        &mut self,
        changes: &[(Setting, i32)],
        flow_before: Option<(bool, bool)>,
        answer: Option<(Box<EditReview>, EditQuestion)>,
    ) {
        if answer.is_none() && self.waits_its_turn(changes) {
            return;
        }
        let (Some(device), Some(before), Some(names)) = (&self.device, &self.shown, &self.names)
        else {
            return;
        };
        let mut after = before.clone();
        let mut edits = Vec::new();
        for &(setting, value) in changes {
            if after.get(setting) == value {
                continue;
            }
            if let Err(error) = after.set(setting, value) {
                self.refuse_edit(flow_before, &error.to_string());
                return;
            }
            edits.push(SettingChange {
                name: setting.to_string(),
                value,
            });
        }
        let review = EditReview::new(
            device,
            before,
            &after,
            names,
            &self.pump_marks,
            self.latest(),
        );
        if let Some((shown, _)) = &answer
            && **shown != review
        {
            self.refuse_edit(
                flow_before,
                &tr("The OCTO or its readings have changed. Check the settings and try again."),
            );
            return;
        }
        if edits.is_empty() {
            return;
        }
        if !review.needed() {
            self.queue_settings(after, edits);
            return;
        }
        if self.protocol < review.since(before, &after) {
            self.refuse_edit(flow_before, &tr("Update and restart the Coldplate service so it can check this pump or alarm change."));
            return;
        }
        let question = if !review.pumps.is_empty() && answer.is_none() {
            Some(EditQuestion::Pump)
        } else if !review.alarms.is_empty() && !matches!(answer, Some((_, EditQuestion::Alarm))) {
            Some(EditQuestion::Alarm)
        } else {
            None
        };
        if let Some(question) = question {
            let lines = match question {
                EditQuestion::Pump => pump_lines(&review.pumps, before, &after, names),
                EditQuestion::Alarm => risk_lines(&self.alarm_risks(before, &after)),
            };
            let wait = AlarmWait::Change {
                changes: changes.to_vec(),
                review: Box::new(review),
                question,
                flow_before,
                later: Vec::new(),
            };
            self.ask_about_alarms(wait, &lines);
            self.refresh_static();
            return;
        }
        self.send_pending();
        self.show_settings(after);
        self.settings_in_flight += 1;
        self.send(
            Request::EditOcto {
                changes: edits,
                review: Box::new(review),
            },
            Awaiting::Settings,
        );
        self.refresh_static();
    }

    fn waits_its_turn(&mut self, changes: &[(Setting, i32)]) -> bool {
        let held = |window: crate::AppWindow| window.global::<Press>().get_held();
        let held = self.window.upgrade().is_some_and(held);
        let (Some(shown), Some(AlarmWait::Change { changes: asked, .. })) =
            (&self.shown, &self.alarm_wait)
        else {
            return false;
        };
        let asked = asked.clone();
        match fans::turn(shown, &asked, changes, held) {
            Turn::Again => return false,
            Turn::Never => {}
            Turn::After => self.follow_with(changes.to_vec()),
            Turn::Before => {
                let fits = fans::turn(shown, changes, &asked, false) == Turn::After;
                self.alarm_wait = None;
                self.close_alarm_question();
                self.change_settings(changes);
                if fits {
                    self.follow_with(asked);
                }
            }
        }
        true
    }

    fn follow_with(&mut self, changes: Vec<(Setting, i32)>) {
        if let Some(AlarmWait::Change { later, .. }) = &mut self.alarm_wait {
            *later = changes;
        } else {
            self.change_settings(&changes);
        }
    }

    fn refuse_edit(&mut self, flow_before: Option<(bool, bool)>, message: &str) {
        if let Some((small_fittings, other)) = flow_before {
            self.flow_small_fittings = small_fittings;
            self.flow_other = other;
        }
        self.refresh_static();
        self.problem(message);
    }

    pub(super) fn ask_about_alarms(&mut self, wait: AlarmWait, lines: &str) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let octo = window.global::<Octo>();
        octo.set_alarm_question_kind(match wait {
            AlarmWait::Change {
                question: EditQuestion::Pump,
                ..
            }
            | AlarmWait::Override { .. }
            | AlarmWait::Feed(_) => 9,
            AlarmWait::Change { .. } => 0,
            AlarmWait::Profile(..) | AlarmWait::Global(..) => 1,
            AlarmWait::Forget(_) => 2,
            AlarmWait::CopyFan(_) => 3,
            AlarmWait::Resolve(_, true) => 4,
            AlarmWait::Resolve(_, false) => 5,
            AlarmWait::State(coldplate_ipc::state::Recovery::Alarms { .. }) => 7,
            AlarmWait::State(_) => 6,
            AlarmWait::PumpMark(_) => 8,
        });
        let mut lines = lines.to_owned();
        let second = self
            .asked_again
            .is_some_and(|last| last.elapsed() < READING_PAUSE);
        window.global::<Press>().set_second(second);
        if second {
            self.asked_again = Some(Instant::now());
            if matches!(wait, AlarmWait::Change { .. } | AlarmWait::PumpMark(_)) {
                lines = [
                    // i18n: comes first in the question about a second change, after the question about a typed number was confirmed
                    tr("The number you typed is confirmed. Now confirm what you changed next."),
                    lines,
                ]
                .join("\n");
            }
        }
        octo.set_alarm_question(lines.into());
        self.let_go_of_curve();
        self.asked_profile = self.shown_profile();
        self.alarm_wait = Some(wait);
    }

    fn shown_profile(&self) -> Option<i32> {
        let shown = self.shown.as_ref()?;
        Some(shown.get(Setting::ActiveProfile))
    }

    pub(super) fn confirm_alarm_change(&mut self) {
        if let Some(last) = &mut self.asked_again
            && last.elapsed() < READING_PAUSE
        {
            *last = Instant::now();
            return;
        }
        if matches!(
            self.alarm_wait,
            Some(AlarmWait::CopyFan(_) | AlarmWait::PumpMark(_))
        ) && self.asked_profile != self.shown_profile()
        {
            self.cancel_alarm_change();
            self.problem(&tr(
                "The OCTO or its readings have changed. Check the settings and try again.",
            ));
            return;
        }
        let click = self
            .window
            .upgrade()
            .map(|w| w.global::<Press>().get_waiting());
        self.close_alarm_question();
        let mut done = true;
        match self.alarm_wait.take() {
            Some(AlarmWait::Change {
                changes,
                flow_before,
                review,
                question,
                later,
            }) => {
                let sent = self.settings_in_flight;
                self.edit_settings(&changes, flow_before, Some((review, question)));
                if self.alarm_wait.is_some() {
                    self.follow_with(later);
                } else if self.settings_in_flight == sent {
                    done = false;
                } else if !later.is_empty() {
                    self.asked_again = Some(Instant::now());
                    self.change_settings(&later);
                }
            }
            Some(AlarmWait::Profile(profile, put_back)) => {
                let request = match &put_back {
                    Some((serial, notice)) => {
                        coldplate_ipc::octo::put_profile_back(self.protocol, serial, notice, true)
                    }
                    None => Request::SwitchProfile {
                        profile,
                        alarm_now: true,
                        put_back: None,
                    },
                };
                self.send_pending();
                self.send(request, Awaiting::Other);
            }
            Some(AlarmWait::Global(profile, again)) => {
                let ask = false;
                self.send(
                    Request::SwitchGlobalProfile {
                        profile,
                        again,
                        ask,
                    },
                    Awaiting::Other,
                );
            }
            Some(AlarmWait::Forget(alarms)) => self.forget_alarms(alarms, true),
            Some(AlarmWait::State(recovery)) => {
                self.send(Request::ConfirmState { recovery }, Awaiting::Other)
            }
            Some(AlarmWait::Resolve(recovery, switch_on)) => self.send(
                Request::ResolveAlarm {
                    recovery,
                    switch_on,
                },
                Awaiting::Other,
            ),
            Some(AlarmWait::CopyFan(fan)) => self.copy_fan(fan, true),
            Some(AlarmWait::PumpMark(question)) => {
                self.send(question.confirm(), Awaiting::Other);
            }
            Some(AlarmWait::Override { fan, over, links }) => {
                self.send_override(fan, over, links, true);
            }
            Some(AlarmWait::Feed(request)) => self.send_feed(request, true),
            None => {}
        }
        let asked = self.alarm_wait.is_some();
        let click = click.filter(|click| *click != 0 && (asked || done));
        self.asked_again = (asked || click.is_some()).then(Instant::now);
        if let (Some(window), Some(click)) = (self.window.upgrade(), click) {
            let press = window.global::<Press>();
            if asked {
                press.set_waiting(click);
            } else {
                press.set_follow(click);
            }
        }
    }

    pub(super) fn copy_fan(&mut self, fan: u8, confirmed: bool) {
        self.send_pending();
        self.send(
            Request::CopyFanToProfiles { fan, confirmed },
            Awaiting::OctoQuestion,
        );
    }

    pub(super) fn ask_about_copy(
        &mut self,
        fan: u8,
        profiles: &[u8],
        lowered: &[CopyFloor],
        skipped: &[u8],
    ) {
        let name = |fan: u8| match (&self.names, Fan::from_number(usize::from(fan))) {
            (Some(names), Some(fan)) => names.get(NameSlot::Fan(fan)),
            // i18n: {0} is the number of a fan output, when its name is not known
            _ => trf("output {0}", &[&fan]),
        };
        let listed: Vec<String> = profiles.iter().map(ToString::to_string).collect();
        // i18n: the first line of the question before a copy; {0} numbers of device profiles such as "2, 3, 4", {1} the name of a fan output
        let mut lines = vec![trf(
            "Device profiles {0} get the settings of {1}. Nothing is written to the device until one of them is loaded.",
            &[&listed.join(", "), &name(fan)],
        )];
        for row in lowered {
            let percent = |hundredths: i32| format!("{:.1}", f64::from(hundredths) / 100.0);
            let names: [&dyn std::fmt::Display; 4] = [
                &row.profile,
                &name(row.fan),
                &percent(row.lowest),
                &percent(row.kept),
            ];
            lines.push(if row.pump {
                // i18n: a line of the question before a copy; {0} a device profile's number, {1} the name of an output taken for a pump, {2} and {3} percentages
                trf(
                    "Profile {0}: the pump {1} could then run at {2} % instead of {3} %.",
                    &names,
                )
            } else {
                // i18n: a line of the question before a copy; {0} a device profile's number, {1} the name of a fan output, {2} and {3} percentages
                trf(
                    "Profile {0}: {1} could then run at {2} % instead of {3} %.",
                    &names,
                )
            });
        }
        for profile in skipped {
            // i18n: a line of the question before a copy; {0} a device profile's number
            lines.push(trf(
                "Profile {0} has no stored copy and is left as it is.",
                &[profile],
            ));
        }
        self.ask_about_alarms(AlarmWait::CopyFan(fan), &lines.join("\n"));
    }

    pub(super) fn ask_about_pump(&mut self, question: coldplate_ipc::pumps::Question) {
        let Some(names) = &self.names else {
            return;
        };
        let lines = question.lost().lines(names).join("\n");
        self.ask_about_alarms(AlarmWait::PumpMark(question), &lines);
    }

    pub(super) fn forget_alarms(&mut self, alarms: u16, confirmed: bool) {
        self.send_pending();
        self.send(
            Request::ForgetAlarms { alarms, confirmed },
            Awaiting::OctoQuestion,
        );
    }

    pub(super) fn cancel_alarm_change(&mut self) {
        if let Some(AlarmWait::Change {
            flow_before: Some((small_fittings, other)),
            ..
        }) = self.alarm_wait.take()
        {
            self.flow_small_fittings = small_fittings;
            self.flow_other = other;
        }
        self.asked_again = None;
        self.close_alarm_question();
        self.refresh_static();
    }

    pub(super) fn close_alarm_question(&self) {
        if let Some(window) = self.window.upgrade() {
            window.global::<Octo>().set_alarm_question("".into());
            window.global::<Press>().set_waiting(0);
        }
    }
}
