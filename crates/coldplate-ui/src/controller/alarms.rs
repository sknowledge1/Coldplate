use coldplate_ipc::i18n::trf;
use coldplate_ipc::{CopyFloor, Request};
use coldplate_proto::octo::{AlarmRisk, Fan, NameSlot, Setting, Settings, alarms_raised_at_once};
use slint::ComponentHandle;

use super::{Awaiting, Controller};
use crate::Octo;

pub enum AlarmWait {
    Change {
        changes: Vec<(Setting, i32)>,
        flow_before: Option<(bool, bool)>,
    },
    Profile(u8, Option<(String, coldplate_ipc::ChangedNotice)>),
    Forget(u16),
    Resolve(coldplate_ipc::AlarmRecovery, bool),
    State(coldplate_ipc::state::Recovery),
    CopyFan(u8),
    PumpMark(coldplate_ipc::pumps::Question),
}

pub fn risk_lines(risks: &[AlarmRisk]) -> String {
    risks
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

impl Controller {
    pub(super) fn alarm_risks(&self, before: &Settings, after: &Settings) -> Vec<AlarmRisk> {
        alarms_raised_at_once(before, after, self.latest())
    }

    pub(super) fn change_alarm(
        &mut self,
        changes: &[(Setting, i32)],
        flow_before: Option<(bool, bool)>,
    ) {
        let Some(shown) = &self.shown else {
            return;
        };
        let before = self.confirmed.as_ref().unwrap_or(shown);
        let mut after = shown.clone();
        let risks = if changes
            .iter()
            .all(|&(setting, value)| after.set(setting, value).is_ok())
        {
            self.alarm_risks(before, &after)
        } else {
            Vec::new()
        };
        if risks.is_empty() {
            self.change_settings(changes);
            return;
        }
        let lines = risk_lines(&risks);
        let wait = AlarmWait::Change {
            changes: changes.to_vec(),
            flow_before,
        };
        self.ask_about_alarms(wait, &lines);
        self.refresh_static();
    }

    pub(super) fn ask_about_alarms(&mut self, wait: AlarmWait, lines: &str) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let octo = window.global::<Octo>();
        octo.set_alarm_question_kind(match wait {
            AlarmWait::Change { .. } => 0,
            AlarmWait::Profile(..) => 1,
            AlarmWait::Forget(_) => 2,
            AlarmWait::CopyFan(_) => 3,
            AlarmWait::Resolve(_, true) => 4,
            AlarmWait::Resolve(_, false) => 5,
            AlarmWait::State(coldplate_ipc::state::Recovery::Alarms { .. }) => 7,
            AlarmWait::State(_) => 6,
            AlarmWait::PumpMark(_) => 8,
        });
        octo.set_alarm_question(lines.into());
        self.alarm_wait = Some(wait);
    }

    pub(super) fn confirm_alarm_change(&mut self) {
        self.close_alarm_question();
        match self.alarm_wait.take() {
            Some(AlarmWait::Change { changes, .. }) => self.change_settings(&changes),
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
            None => {}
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
        let name = |fan: Fan| match &self.names {
            Some(names) => names.get(NameSlot::Fan(fan)),
            // i18n: {0} is the number of a fan output, when its name is not known
            None => trf("output {0}", &[&fan.number()]),
        };
        let lost = question.lost();
        let mut lines = vec![match lost.kept_by {
            // i18n: a line of the question before an output stops being taken for a pump; {0} and {1} are names of fan outputs
            Some(pump) => trf(
                "{0} would no longer be taken for a pump, so Coldplate would stop protecting it as one. The pump {1} still uses its settings.",
                &[&name(lost.fan), &name(pump)],
            ),
            // i18n: a line of the question before an output stops being taken for a pump; {0} is the name of a fan output
            None => trf(
                "{0} would no longer be taken for a pump, so Coldplate would stop protecting it as one.",
                &[&name(lost.fan)],
            ),
        }];
        for &(led, pump) in &lost.led {
            // i18n: a line of the question before an output stops being taken for a pump; {0} and {1} are names of fan outputs
            lines.push(trf(
                "{0} gives its settings to the pump {1}, so it would lose that protection too.",
                &[&name(led), &name(pump)],
            ));
        }
        self.ask_about_alarms(AlarmWait::PumpMark(question), &lines.join("\n"));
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
        self.close_alarm_question();
        self.refresh_static();
    }

    pub(super) fn close_alarm_question(&self) {
        if let Some(window) = self.window.upgrade() {
            window.global::<Octo>().set_alarm_question("".into());
        }
    }
}
