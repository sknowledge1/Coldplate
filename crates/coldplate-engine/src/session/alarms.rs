use std::time::Instant;

use coldplate_ipc::i18n::tr;
use coldplate_ipc::{AlarmRecovery, Event, hex};
use coldplate_proto::octo::{Settings, Status};

use super::{
    Outcome, Port, SaveOwed, Session, WRITTEN_KEPT, alarm_switch, alarms_switched_on,
    switched_alarms,
};

impl Session {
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

    pub(super) fn park_save(&mut self) {
        if let (Some(device), Some(due)) = (&self.device, self.save_at.take()) {
            self.save_owed = Some(SaveOwed {
                serial: device.info.serial.clone(),
                settings: device.settings.clone(),
                names: device.names.clone(),
                due,
            });
        }
    }

    pub(super) fn resume_save(&mut self) {
        if let Some(device) = &self.device
            && !self.alarms_pending()
            && let Some(owed) = self
                .save_owed
                .take_if(|owed| owed.serial == device.info.serial)
            && owed.settings == device.settings
            && owed.names == device.names
        {
            self.save_at = Some(owed.due);
        }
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
        port: &mut dyn Port,
        choice: Option<bool>,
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
        if let Err(error) = port.write_settings(&back) {
            *settings = port.read_settings().map_err(|read| read.to_string())?;
            if *settings != back {
                return Err(error.to_string());
            }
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
        if !off.failed && (gone || due) {
            self.alarms_back(port)
        } else {
            Vec::new()
        }
    }

    pub(super) fn alarms_back(&mut self, port: &mut dyn Port) -> Vec<Event> {
        if self.state.holds_settings() || !self.alarms_pending() || self.alarm_recovery().is_some()
        {
            return Vec::new();
        }
        self.finish_alarm(port, None).broadcast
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
                events.extend(read);
                if choice
                    .as_ref()
                    .is_some_and(|(reviewed, _)| self.alarm_recovery().as_ref() != Some(reviewed))
                {
                    Err(tr("The alarm has changed. Check the current settings."))
                } else if let Some(device) = &self.device {
                    let mut settings = device.settings.clone();
                    let result = self.reconcile_alarm(
                        &serial,
                        &mut settings,
                        port,
                        choice.map(|(_, on)| on),
                    );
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
        events.push(self.alarm_event());
        match result {
            Ok(_) => {
                self.resume_save();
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
        if let Some(recovery) = self.alarm_recovery() {
            if self
                .device
                .as_ref()
                .is_some_and(|device| switched_alarms(&device.settings) & recovery.alarms != 0)
                && self.clear_alarm(&recovery.serial).is_ok()
            {
                self.resume_save();
            }
            events.push(self.alarm_event());
        }
    }
}
