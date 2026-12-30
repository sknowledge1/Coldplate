use std::io;
use std::time::{Duration, Instant};

use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{AlarmRecovery, Event, hex};
use coldplate_proto::octo::{
    Fan, NameSlot, Names, Setting, Settings, Status, TemperatureSensor, alarms_raised_at_once,
};

use super::connection::Readback;
use super::writes::Keeping;
use super::{Device, DeviceError, Outcome, Port, Session, WRITTEN_KEPT, in_quotes};
use crate::effects::{Note, Shown};
use crate::state::AlarmsOff;

pub(super) const FORGET_WITHIN: Duration = Duration::from_secs(5);

fn alarm_switch(alarm: u32) -> Option<Setting> {
    let index = usize::try_from(alarm).ok()?;
    match index {
        0..=7 => Fan::from_number(index + 1).map(Setting::FanSpeedAlarm),
        8..=11 => TemperatureSensor::from_number(index - 7).map(Setting::TemperatureAlarm),
        12 => Some(Setting::FlowAlarm),
        _ => None,
    }
}

pub(super) fn alarm_switches(alarms: u16) -> impl Iterator<Item = Setting> {
    (0..16)
        .filter(move |alarm| alarms & (1 << alarm) != 0)
        .filter_map(alarm_switch)
}

fn alarms_switched_on(settings: &Settings, alarms: u16) -> Result<Settings, DeviceError> {
    let mut back = settings.clone();
    for setting in alarm_switches(alarms) {
        back.set(setting, 1)
            .map_err(|error| DeviceError::Io(io::Error::other(error.to_string())))?;
    }
    Ok(back)
}

pub(super) fn switched_alarms(settings: &Settings) -> u16 {
    (0..16u32)
        .filter(|&alarm| alarm_switch(alarm).is_some_and(|setting| settings.get(setting) != 0))
        .fold(0, |all, alarm| all | 1 << alarm)
}

impl Session {
    pub(super) fn alarm_name(names: &Names, alarm: u32) -> String {
        let slot = match alarm_switch(alarm) {
            Some(Setting::FanSpeedAlarm(fan)) => NameSlot::Fan(fan),
            Some(Setting::TemperatureAlarm(sensor)) => NameSlot::TemperatureSensor(sensor),
            _ => NameSlot::Flow,
        };
        let name = names.get(slot);
        if name.trim().is_empty() {
            slot.to_string()
        } else {
            name
        }
    }

    pub(super) fn alarm_left_off(&mut self, name: &str, error: &str) {
        // i18n: a line of the event log and a notification; {0} is the name of a sensor, the flow or a fan output, {1} says what went wrong
        let line = trf(
            "Coldplate could not confirm that the alarm for {0} is back on. Open Coldplate to review it. {1}",
            &[&in_quotes(name), &error],
        );
        self.events
            .note_as(coldplate_ipc::Category::Warning.name(), &line);
        self.doer.notify(&Note {
            source: "alarm-left-off",
            // i18n: the title of a notification
            title: &tr("An alarm needs attention"),
            text: &line,
            category: coldplate_ipc::Category::Warning,
            marked: false,
            shown: Shown::Stays,
        });
    }

    fn forget_risks(
        &self,
        device: &Device,
        off: &Settings,
        status: &Status,
        alarm: u32,
    ) -> Vec<String> {
        let mut risks = Vec::new();
        if let Some(Setting::FanSpeedAlarm(fan)) = alarm_switch(alarm) {
            let mark = self
                .config
                .pump_marks
                .get(&device.info.serial)
                .and_then(|marks| marks.get(&(fan.number() as u8)))
                .copied();
            let name = device.names.get(NameSlot::Fan(fan));
            if coldplate_ipc::is_pump(mark, &name) {
                // i18n: why forgetting an alarm is asked about first; {0} is the name of a fan output
                risks.push(trf(
                    "{0} is taken for a pump. Its speed alarm would be off for up to 5 seconds.",
                    &[&in_quotes(&name)],
                ));
            }
        }
        if alarm_switch(alarm) == Some(Setting::FlowAlarm) {
            // i18n: why forgetting an alarm is asked about first
            risks.push(tr("The flow alarm would be off for up to 5 seconds."));
        }
        if device.settings.get(Setting::SignalOutput) == 1 {
            // i18n: why forgetting an alarm is asked about first
            risks.push(tr(
                "The signal output pulses when an alarm is raised. Whether it pulses when an alarm is switched back on is not known.",
            ));
        }
        for risk in alarms_raised_at_once(&device.settings, off, Some(status))
            .into_iter()
            .chain(alarms_raised_at_once(off, &device.settings, Some(status)))
        {
            let said = risk.to_string();
            if !risks.contains(&said) {
                risks.push(said);
            }
        }
        risks
    }

    pub(super) fn forget_alarms(
        &mut self,
        alarms: u16,
        confirmed: bool,
        port: Option<&mut dyn Port>,
        held: bool,
        now: Instant,
    ) -> Outcome {
        if held {
            return Outcome::failed(tr(
                "Not sent: the OCTO's last status report was short or showed firmware below 1000.",
            ));
        }
        let (Some(port), Some(device)) = (port, self.device.as_ref()) else {
            return Outcome::failed(tr("No device is connected."));
        };
        if device.pending_mismatch() {
            return Outcome::failed(super::octo_changed_message());
        }
        if device.save_held {
            return Outcome::failed(Self::save_held_message());
        }
        if alarms.count_ones() != 1 {
            // i18n: an answer to a request to forget alarms
            return Outcome::failed(tr("Forget one alarm at a time."));
        }
        if self.alarms_pending() {
            return Outcome::failed(self.alarm_blocked());
        }
        let Some(status) = self.reading.0.clone() else {
            // i18n: an answer to a request to forget an alarm
            return Outcome::failed(tr("Coldplate has no reading from the OCTO yet."));
        };
        let chosen = alarms
            & switched_alarms(&device.settings)
            & status.alarms_seen.0
            & !status.alarms_now.0;
        if chosen == 0 {
            // i18n: an answer to a request to forget an alarm
            return Outcome::failed(tr(
                "Only an alarm that is switched on, marked as raised earlier and not raised now can be forgotten.",
            ));
        }
        let alarm = chosen.trailing_zeros();
        let mut off = device.settings.clone();
        for setting in alarm_switches(chosen) {
            if let Err(error) = off.set(setting, 0) {
                return Outcome::failed(error.to_string());
            }
        }
        if !confirmed {
            let risks = self.forget_risks(device, &off, &status, alarm);
            if !risks.is_empty() {
                return Outcome {
                    broadcast: Vec::new(),
                    reply: vec![
                        Event::ForgetAlarmRisks {
                            alarms: chosen,
                            risks,
                        },
                        Event::Done,
                    ],
                };
            }
        }
        let name = Self::alarm_name(&device.names, alarm);
        let serial = device.info.serial.clone();
        let record = AlarmsOff {
            alarms: chosen,
            checksum: off.checksum(),
            expected: Some(hex::encode(off.as_report())),
            failed: false,
        };
        self.state.stored.alarms_off.insert(serial.clone(), record);
        if let Err(error) = self.state.save_durable() {
            self.state.stored.alarms_off.remove(&serial);
            // i18n: an answer to a request to forget an alarm; {0} says what went wrong
            return Outcome::failed(trf(
                "The alarm was not switched off, as the note to switch it back on cannot be kept: {0}",
                &[&error],
            ));
        }
        self.park_save();
        self.forget_until = Some(now + FORGET_WITHIN);
        let Some(device) = self.device.as_mut() else {
            return Outcome::failed(tr("No device is connected."));
        };
        match Self::write_settings(device, port, off, Keeping::TemporaryAlarm) {
            Ok(events) => {
                // i18n: a line of the event log; {0} is the name of a sensor, the flow or a fan output
                self.events.note(&trf(
                    "The alarm of {0} is off for a moment, so the OCTO forgets that it was raised earlier.",
                    &[&in_quotes(&name)],
                ));
                Outcome::done(events)
            }
            Err(super::writes::WriteFailure::Rejected(message)) => {
                self.forget_until = None;
                if let Err(error) = self.clear_alarm(&serial) {
                    return Outcome {
                        broadcast: vec![self.alarm_event()],
                        ..Outcome::failed(format!("{message} {error}"))
                    };
                }
                let mut outcome = Outcome::failed(message);
                self.resume_save(&mut outcome.broadcast);
                outcome
            }
            Err(super::writes::WriteFailure::Unconfirmed(message)) => {
                self.forget_until = Some(now);
                Outcome::failed(message)
            }
        }
    }

    pub(super) fn alarms_pending(&self) -> bool {
        self.state.holds_settings()
            || self.device.as_ref().is_some_and(|device| {
                self.state
                    .stored
                    .alarms_off
                    .contains_key(&device.info.serial)
            })
    }

    pub(super) fn alarm_recovery(&self) -> Option<AlarmRecovery> {
        let device = self.device.as_ref()?;
        let off = self.state.stored.alarms_off.get(&device.info.serial)?;
        off.failed.then(|| AlarmRecovery {
            serial: device.info.serial.clone(),
            alarms: off.alarms,
            report: hex::encode(device.settings.as_report()),
            name: Self::alarm_name(&device.names, off.alarms.trailing_zeros()),
        })
    }

    pub(super) fn alarm_event(&self) -> Event {
        Event::AlarmRecovery {
            recovery: self.alarm_recovery(),
        }
    }

    pub(super) fn alarm_blocked(&self) -> String {
        if let Some(problem) = self.state_recovery() {
            return problem.text();
        }
        self.alarm_recovery().map_or_else(
            || tr("An alarm is being switched back on. Try again in a moment."),
            |recovery| recovery.text(),
        )
    }

    fn mark_attempt(&mut self, serial: &str) -> Result<(), String> {
        if let Some(record) = self.state.stored.alarms_off.get_mut(serial) {
            record.failed = true;
            self.state
                .save_durable()
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    fn clear_alarm(&mut self, serial: &str) -> Result<(), String> {
        if let Some(mut record) = self.state.stored.alarms_off.remove(serial)
            && let Err(error) = self.state.save_durable()
        {
            record.failed = true;
            self.state
                .stored
                .alarms_off
                .insert(serial.to_string(), record);
            return Err(error.to_string());
        }
        Ok(())
    }

    pub(super) fn reconcile_alarm(
        &mut self,
        serial: &str,
        settings: &mut Settings,
        names: &Names,
        port: &mut dyn Port,
        choice: Option<bool>,
        verification: &mut Option<Readback>,
    ) -> Result<bool, String> {
        if self.state.holds_settings() {
            return Ok(false);
        }
        let Some(record) = self.state.stored.alarms_off.get(serial).cloned() else {
            return Ok(false);
        };
        self.forget_until = None;
        if record.alarms.count_ones() != 1 || alarm_switch(record.alarms.trailing_zeros()).is_none()
        {
            self.mark_attempt(serial)?;
            return Err(tr("The stored alarm number is invalid."));
        }
        if switched_alarms(settings) & record.alarms != 0 && choice.is_none() {
            if !record.failed {
                self.mark_attempt(serial)?;
            }
            return Ok(false);
        }
        if switched_alarms(settings) & record.alarms != 0 || choice == Some(false) {
            self.clear_alarm(serial)?;
            return Ok(false);
        }
        if record.failed && choice.is_none() {
            return Ok(false);
        }

        self.mark_attempt(serial)?;
        if choice.is_none()
            && (settings.checksum() != record.checksum
                || record
                    .expected
                    .is_some_and(|expected| expected != hex::encode(settings.as_report())))
        {
            return Err(tr("The settings changed while the alarm was off."));
        }
        let back =
            alarms_switched_on(settings, record.alarms).map_err(|error| error.to_string())?;
        super::writes::keep_before(
            &self.folders.before_write,
            serial,
            settings.as_report(),
            false,
            Keeping::Tried(&self.events),
        )?;
        #[expect(
            clippy::disallowed_methods,
            reason = "a forgotten alarm is switched back on"
        )]
        if let Err(error) = port.write_settings(&back) {
            if error.sent_nothing() {
                return Err(error.to_string());
            }
            *verification = Some(Readback::Status);
            let found = port.read_settings().map_err(|read| read.to_string())?;
            let current = port.read_names().map_err(|read| read.to_string())?;
            if current == *names && (found == back || found == *settings) {
                *verification = None;
            }
            if verification.is_some() || found != back {
                return Err(error.to_string());
            }
            *settings = found;
        } else {
            *settings = back;
        }
        self.clear_alarm(serial)?;
        Ok(true)
    }

    pub(super) fn watch_forgetting(
        &mut self,
        status: &Status,
        port: &mut dyn Port,
        now: Instant,
    ) -> Vec<Event> {
        let Some(off) = self
            .device
            .as_ref()
            .and_then(|device| self.state.stored.alarms_off.get(&device.info.serial))
        else {
            return Vec::new();
        };
        let gone = status.alarms_seen.0 & off.alarms == 0;
        let due = self.forget_until.is_none_or(|until| now >= until);
        if off.failed || !(gone || due) {
            return Vec::new();
        }
        let mut events = self.alarms_back(port);
        if due {
            self.report_unrestored_alarm(&mut events);
        }
        events
    }

    pub(super) fn alarms_back(&mut self, port: &mut dyn Port) -> Vec<Event> {
        if self.listening.awaiting_status() {
            return Vec::new();
        }
        self.restore_before_stop(port)
    }

    pub(super) fn restore_before_stop(&mut self, port: &mut dyn Port) -> Vec<Event> {
        if self.listening.status_pending
            || self.restart_pending.is_some_and(|held| !held.settled())
            || matches!(
                self.listening.reports,
                Some(Readback::Restart | Readback::Reopen)
            )
            || self.state.holds_settings()
            || !self.alarms_pending()
            || self.alarm_recovery().is_some()
        {
            return Vec::new();
        }
        self.finish_alarm(port, None).broadcast
    }

    pub(super) fn report_unrestored_alarm(&mut self, events: &mut Vec<Event>) {
        let Some(device) = self.device.as_ref() else {
            return;
        };
        let serial = device.info.serial.clone();
        if self
            .state
            .stored
            .alarms_off
            .get(&serial)
            .is_none_or(|record| record.failed)
        {
            return;
        }
        self.forget_until = None;
        let reason = self
            .mark_attempt(&serial)
            .err()
            .unwrap_or_else(super::octo_changed_message);
        if let Some(recovery) = self.alarm_recovery() {
            self.alarm_left_off(&recovery.name, &reason);
            events.push(self.alarm_event());
        }
    }

    pub(super) fn resolve_alarm(
        &mut self,
        port: Option<&mut dyn Port>,
        recovery: AlarmRecovery,
        switch_on: bool,
    ) -> Outcome {
        let Some(port) = port else {
            return Outcome::failed(tr("No OCTO is connected."));
        };
        if self.alarm_recovery().as_ref() != Some(&recovery) {
            return Outcome::failed(tr("The alarm has changed. Check the current settings."));
        }
        self.finish_alarm(port, Some((recovery, switch_on)))
    }

    fn finish_alarm(
        &mut self,
        port: &mut dyn Port,
        choice: Option<(AlarmRecovery, bool)>,
    ) -> Outcome {
        let Some(device) = &self.device else {
            return Outcome::failed(tr("No OCTO is connected."));
        };
        let serial = device.info.serial.clone();
        let mut events = Vec::new();
        let result = match self.read_again(port) {
            Ok(read) => {
                if choice.is_none() {
                    self.listening.reports_checked();
                }
                events.extend(read);
                if choice
                    .as_ref()
                    .is_some_and(|(reviewed, _)| self.alarm_recovery().as_ref() != Some(reviewed))
                {
                    Err(tr("The alarm has changed. Check the current settings."))
                } else if let Some(device) = &self.device {
                    let mut settings = device.settings.clone();
                    let names = device.names.clone();
                    let mut verification = None;
                    let result = self.reconcile_alarm(
                        &serial,
                        &mut settings,
                        &names,
                        port,
                        choice.map(|(_, on)| on),
                        &mut verification,
                    );
                    if let Some(reason) = verification {
                        self.listening.reports.get_or_insert(reason);
                    }
                    if let Some(device) = &mut self.device {
                        if matches!(result, Ok(true)) {
                            device.written.push_back(settings.checksum());
                            if device.written.len() > WRITTEN_KEPT {
                                device.written.pop_front();
                            }
                        }
                        if settings != device.settings {
                            device.settings = settings;
                            device.told = None;
                            events.extend(Self::settings_events(device));
                        }
                    }
                    result
                } else {
                    Err(tr("No OCTO is connected."))
                }
            }
            Err(error) => self.mark_attempt(&serial).and(Err(error.to_string())),
        };
        if result.is_ok() && self.alarm_recovery().is_some() {
            self.observe_alarm(&mut events);
        } else {
            events.push(self.alarm_event());
        }
        match result {
            Ok(_) => {
                self.resume_save(&mut events);
                self.keep_last();
                Outcome::done(events)
            }
            Err(message) => {
                if let Some(recovery) = self.alarm_recovery() {
                    self.alarm_left_off(&recovery.name, &message);
                }
                Outcome {
                    broadcast: events,
                    ..Outcome::failed(message)
                }
            }
        }
    }

    pub(super) fn observe_alarm(&mut self, events: &mut Vec<Event>) {
        if self.state.stored.check_alarms && !events.is_empty() {
            events.push(self.state_event());
        }
        let previous = self.listening.alarm_pair.take();
        if let Some(recovery) = self.alarm_recovery() {
            if let Some(device) = self.device.as_ref()
                && switched_alarms(&device.settings) & recovery.alarms != 0
            {
                let pair = (device.settings.clone(), device.names.clone());
                if previous.as_ref() == Some(&pair) {
                    if self.clear_alarm(&recovery.serial).is_ok() {
                        self.resume_save(events);
                    } else {
                        self.listening.alarm_pair = Some(pair);
                    }
                } else {
                    self.listening.alarm_pair = Some(pair);
                    self.listening
                        .reports
                        .get_or_insert(super::connection::Readback::Status);
                }
            }
            events.push(self.alarm_event());
        }
    }
}
