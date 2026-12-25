use std::path::Path;
use std::time::Instant;

use coldplate_ipc::Event;
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::state::Recovery;

use crate::play::Runtime;
use crate::state::Carried;

use super::alarms::{alarm_switches, switched_alarms};
use super::{Config, EventLog, Note, Outcome, Port, SHUTDOWN_STREAK, Session, Shown, State};

pub(super) struct StartingPoint {
    pub(super) input_values: Vec<f64>,
    pub(super) active_profile: u8,
    pub(super) start_profile: Option<u8>,
    pub(super) runtime: Runtime,
    pub(super) resumed: bool,
}

impl Session {
    pub fn warn(&self, text: &str) {
        self.events
            .note_as(coldplate_ipc::Category::Warning.name(), text);
    }

    pub(super) fn note_unexpected_end(&mut self) {
        let crash = crate::crash::take(&self.folders.state);
        let Some(boot) = crate::state::boot_id() else {
            return;
        };
        match self.state.stored.running_boot.as_deref() {
            Some(last) if last == boot => {
                // i18n: a line of the event log and a notification
                let text = tr(
                    "Coldplate's service ended unexpectedly. Fans that follow computer values may have run at their fallback power meanwhile.",
                );
                self.events
                    .note_as(coldplate_ipc::Category::Warning.name(), &text);
                self.doer.notify(&Note {
                    source: "service",
                    // i18n: the title of a notification
                    title: &tr("Coldplate's service ended unexpectedly"),
                    text: &text,
                    category: coldplate_ipc::Category::Warning,
                    marked: false,
                    shown: Shown::Stays,
                });
            }
            Some(_) => {
                let text =
                    // i18n: a line of the event log
                    tr("Coldplate's service was not stopped before the computer last went off.");
                self.events
                    .note_as(coldplate_ipc::Category::Warning.name(), &text);
            }
            None => {}
        }
        if let Some(crash) = crash.filter(|_| self.state.stored.running_boot.is_some()) {
            // i18n: a line of the event log; {0} is the program's own message about a crash, in English
            let line = trf("The service's last message: {0}", &[&crash]);
            self.events.note(&line);
        }
        self.state.stored.running_boot = Some(boot);
        self.state.touch(Instant::now());
        self.keep_state();
    }

    pub(super) fn starting_point(config: &Config, state: &State) -> StartingPoint {
        let mut start = StartingPoint {
            input_values: Self::starting_inputs(&config.play.inputs, state),
            active_profile: 0,
            start_profile: Self::startup_profile(config, state),
            runtime: Runtime::new(&config.play),
            resumed: false,
        };
        let Some(carried) = Self::carried_over(state) else {
            return start;
        };
        for (value, input) in start.input_values.iter_mut().zip(&config.play.inputs) {
            if let Some(kept) = carried.inputs.get(&input.id) {
                *value = input.fitted(*kept);
            }
        }
        if let Some(profile) = carried
            .profile
            .filter(|profile| *profile == 0 || config.play.profiles.has(*profile))
        {
            start.active_profile = profile;
            start.start_profile = None;
        }
        start.runtime.resume_rules(&carried.rules);
        start.resumed = true;
        start
    }

    fn carried_over(state: &State) -> Option<&Carried> {
        let carried = state.stored.carried.as_ref()?;
        (crate::state::boot_id()? == carried.boot).then_some(carried)
    }

    pub fn can_hand_over(&self) -> bool {
        !self.state.blocked()
            && self.pending_profiles.is_empty()
            && self.web.trim.1 == 0.0
            && !self.screen.sharing
    }

    pub fn carry_over(&mut self) {
        self.state.stored.carried = crate::state::boot_id().map(|boot| Carried {
            boot,
            profile: self.start_profile.is_none().then_some(self.active_profile),
            inputs: self
                .config
                .play
                .inputs
                .iter()
                .map(|input| input.id.clone())
                .zip(self.input_values.iter().copied())
                .collect(),
            rules: self.runtime.rule_timers(),
        });
    }

    pub fn started(&mut self) {
        // i18n: a line of the event log
        self.note(&tr("The service started"));
        self.forget_carried();
    }

    fn forget_carried(&mut self) {
        if self.state.stored.carried.take().is_some() {
            self.state.touch(Instant::now());
        }
    }

    pub(super) fn startup_profile(config: &Config, state: &State) -> Option<u8> {
        let profiles = &config.play.profiles;
        (!profiles.automatic && !state.holds_settings()).then(|| {
            Some(state.stored.profile)
                .filter(|profile| profiles.restore && profiles.has(*profile))
                .unwrap_or_else(|| profiles.default_or_first())
        })
    }

    pub(super) fn guard_start(
        config: &mut Config,
        path: Option<&Path>,
        state: &mut State,
        events: &EventLog,
    ) {
        if !config.service.guard_shutdown || state.stored.shutdowns < SHUTDOWN_STREAK {
            return;
        }
        config.service.maintenance = true;
        events.note(&tr(
            "An output action has shut the computer down three times in a row. \
             Maintenance mode is on; switch it off on the Service page.",
        ));
        if let Some(path) = path
            && let Err(error) = config.save(path)
        {
            // i18n: {0} is a file, {1} what the system said went wrong
            events.note(&trf("Cannot save {0}: {1}", &[&path.display(), &error]));
            return;
        }
        state.stored.shutdowns = 0;
        state.touch(Instant::now());
    }

    pub(super) fn state_recovery(&self) -> Option<Recovery> {
        if self.state.blocked() {
            return Some(
                self.state
                    .damaged()
                    .map_or(Recovery::Inaccessible, |digest| Recovery::Damaged {
                        digest,
                    }),
            );
        }
        let device = self.device.as_ref()?;
        self.state.stored.check_alarms.then(|| Recovery::Alarms {
            serial: device.info.serial.clone(),
            enabled: alarm_switches(switched_alarms(&device.settings))
                .map(|setting| setting.to_string())
                .collect(),
        })
    }

    pub(super) fn state_event(&self) -> Event {
        Event::StateRecovery {
            recovery: self.state_recovery(),
        }
    }

    pub(super) fn warn_state(&mut self, text: &str) {
        self.events
            .note_as(coldplate_ipc::Category::Warning.name(), text);
        self.doer.notify(&Note {
            source: "service-state",
            title: &tr("Check Coldplate’s service state"),
            text,
            category: coldplate_ipc::Category::Warning,
            marked: false,
            shown: Shown::Stays,
        });
    }

    pub(super) fn recover_state(
        &mut self,
        choice: Option<Recovery>,
        port: Option<&mut dyn Port>,
    ) -> Outcome {
        let mut events = Vec::new();
        let result = self.review_state(choice, port, &mut events);
        if result.is_ok()
            && !self.alarms_pending()
            && let Some(device) = &self.device
        {
            if let Err(error) = self.keep_profiles(
                &device.info,
                &device.settings,
                &device.names,
                &device.profiles,
            ) {
                self.events
                    // i18n: {0} is the error when opening or creating the device profiles
                    .note(&trf("Cannot prepare the OCTO profiles: {0}", &[&error]));
            }
            events.push(Self::profiles_event(device));
        }
        events.push(self.state_event());
        match result {
            Ok(()) => Outcome::done(events),
            Err(message) => Outcome {
                broadcast: events,
                ..Outcome::failed(message)
            },
        }
    }

    fn review_state(
        &mut self,
        choice: Option<Recovery>,
        port: Option<&mut dyn Port>,
        events: &mut Vec<Event>,
    ) -> Result<(), String> {
        if !self.state.holds_settings() {
            return Err(tr("There is no service state to recover this way."));
        }
        if self.device.is_some() {
            let port = port.ok_or_else(|| {
                tr("Wait for a full OCTO status report before reviewing the state.")
            })?;
            events.extend(self.read_again(port).map_err(|error| error.to_string())?);
        }
        if choice.is_some() && choice != self.state_recovery() {
            return Err(tr(
                "The service state or the alarms changed. Review them again.",
            ));
        }
        match choice {
            Some(Recovery::Alarms { serial, .. }) => {
                let previous = self.state.stored.checked_alarms_for.replace(serial);
                self.state.stored.check_alarms = false;
                if let Err(error) = self.state.save_durable() {
                    self.state.stored.checked_alarms_for = previous;
                    self.state.stored.check_alarms = true;
                    return Err(error.to_string());
                }
                return Ok(());
            }
            Some(Recovery::Damaged { digest }) => {
                self.state.reset(&digest).map_err(|error| {
                    // i18n: {0} is the error when keeping a copy or replacing the state
                    trf("Coldplate could not reset the service state. Check access and read it again. {0}", &[&error])
                })?;
            }
            None if self.state.blocked() => {
                if !self.state.retry() {
                    return Err(self.alarm_blocked());
                }
            }
            _ => return Err(tr("There is no service state to recover this way.")),
        }
        self.profile_answers.clear();
        Self::guard_start(
            &mut self.config,
            self.config_path.as_deref(),
            &mut self.state,
            &self.events,
        );
        if self.octo_choice.selected.is_none() && !self.octo_choice.fixed {
            let choice = super::selection::initial(&self.config, &self.state);
            if choice.selected.is_some() {
                self.octo_choice = choice;
            }
        }
        self.input_values = Self::starting_inputs(&self.config.play.inputs, &self.state);
        self.virtual_last = Self::starting_sensors(
            &self.config.play.sensors,
            &self.state,
            self.config.service.running().virtual_sensors,
        );
        self.start_profile = Self::startup_profile(&self.config, &self.state);
        self.active_profile = 0;
        self.pending_profiles.clear();
        self.forget_carried();
        self.restart_pending = None;
        self.fresh = true;
        if let Some(device) = &self.device
            && let Some(record) = self.state.stored.alarms_off.get_mut(&device.info.serial)
        {
            record.failed = true;
            self.observe_alarm(events);
        }
        self.remember_software_units(Instant::now());
        self.note_unexpected_end();
        self.break_speed_runs();
        self.refresh_scales();
        events.extend([
            self.scales_event(),
            self.inputs_event(),
            self.global_profiles_event(),
            self.service_event(),
            self.alarm_event(),
            Event::DeviceChanged {
                notice: self.changed_notice().cloned(),
            },
        ]);
        Ok(())
    }
}
