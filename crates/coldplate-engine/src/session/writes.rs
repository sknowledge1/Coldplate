use std::path::Path;

use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::octo::EditReview;
use coldplate_ipc::{Deed, Event, PumpFloor, Request, SettingChange, ShownNotice, hex, is_pump};
use coldplate_proto::octo::{AlarmRisk, Fan, NameSlot, Setting, Settings};

use super::{Device, Port, Session, WRITTEN_KEPT};
use crate::effects::{Note, Shown};
use crate::events::EventLog;
use crate::guard;
use crate::profiles::{self, PROFILE_COUNT};

#[derive(Clone, Copy)]
pub(super) enum Keeping<'a> {
    Needed,
    TemporaryAlarm,
    Tried(&'a EventLog),
}

pub(super) fn keep_before(
    root: &Path,
    serial: &str,
    report: &[u8],
    names: bool,
    keeping: Keeping<'_>,
) -> Result<(), String> {
    let folder = root.join(format!(
        "octo-{:08x}",
        coldplate_ipc::short_hash(serial.trim())
    ));
    let automatic = matches!(keeping, Keeping::Tried(_));
    let kept = profiles::keep_octo(&folder, report, names, automatic);
    let Err(error) = kept else {
        return Ok(());
    };
    match keeping {
        // i18n: why an OCTO write is refused; {0} says what went wrong
        Keeping::Needed | Keeping::TemporaryAlarm => Err(trf(
            "Could not keep a copy of what the OCTO holds now. Nothing was written. {0}",
            &[&error],
        )),
        Keeping::Tried(events) => {
            // i18n: a line of the event log before an automatic OCTO change, such as a scheduled profile switch; {0} says what went wrong
            let line = trf(
                "Could not keep a copy of what the OCTO held before an automatic change. The change was made. {0}",
                &[&error],
            );
            events.note_as(coldplate_ipc::Category::Warning.name(), &line);
            Ok(())
        }
    }
}

pub(super) const NOT_FOR_A_DEVICE: &str = "That is not something a device is asked.";

pub(super) enum WriteFailure {
    Rejected(String),
    Unconfirmed(String),
}

impl WriteFailure {
    pub(super) fn recover(
        self,
        session: &mut Session,
        port: &mut dyn Port,
        passed: Option<[u8; 32]>,
        events: &mut Vec<Event>,
    ) -> String {
        let Some(device) = session.device.as_mut() else {
            return tr("No OCTO is connected.");
        };
        match self {
            Self::Rejected(message) => {
                if let Some(names) = passed {
                    device.hold_for_change(&mut session.held_saves, names, &session.events);
                    events.push(Event::OctoSaveHeld { held: true });
                }
                message
            }
            Self::Unconfirmed(message) => {
                if passed.is_some() {
                    device.save_held = true;
                }
                let before = (device.settings.clone(), device.names.clone());
                session.check_failed_transfer(port, before, message, events)
            }
        }
    }
}

impl Session {
    fn checked_write(
        &mut self,
        port: &mut dyn Port,
        settings: Settings,
        review: Option<&EditReview>,
        events: &mut Vec<Event>,
    ) -> Result<Vec<Event>, String> {
        let device = self
            .device
            .as_ref()
            .ok_or_else(|| tr("No OCTO is connected."))?;
        let current = EditReview::new(
            &device.info,
            &device.settings,
            &settings,
            &device.names,
            &self.pump_mark_list(),
            self.reading.0.as_ref(),
        );
        match review {
            Some(shown) if *shown != current => {
                return Err(tr(
                    "The OCTO or its alarm risks changed. Check the settings and review the change again.",
                ));
            }
            None if current.needed() => {
                return Err(tr(
                    "This change needs confirmation for a pump or the signal output. Update and restart the window or coldplatectl, then review the change again.",
                ));
            }
            _ => {}
        }
        self.remote_settings(Some(&settings), None)?;
        self.raise_before_write(&settings, port);
        let device = self
            .device
            .as_mut()
            .ok_or_else(|| tr("No OCTO is connected."))?;
        Self::write_settings(device, port, settings, Keeping::Needed)
            .map_err(|error| error.recover(self, port, None, events))?;
        self.keep_last();
        let device = self
            .device
            .as_ref()
            .ok_or_else(|| tr("No OCTO is connected."))?;
        Ok(Self::settings_events(device))
    }

    pub(super) fn edited_settings(
        before: &Settings,
        changes: &[SettingChange],
    ) -> Result<Settings, String> {
        let mut settings = before.clone();
        for change in changes {
            let setting = change
                .name
                .parse::<Setting>()
                .map_err(|error| error.to_string())?;
            settings
                .set(setting, change.value)
                .map_err(|error| error.to_string())?;
        }
        Ok(settings)
    }

    pub(super) fn handle_device_request(
        &mut self,
        request: Request,
        port: &mut dyn Port,
        events: &mut Vec<Event>,
    ) -> Result<Vec<Event>, String> {
        let device = self
            .device
            .as_ref()
            .ok_or_else(|| tr("No OCTO is connected."))?;
        let review = match &request {
            Request::EditOcto { review, .. } => Some(review.as_ref()),
            _ => None,
        };
        match request {
            Request::SetSettings { ref changes } | Request::EditOcto { ref changes, .. } => {
                let settings = Self::edited_settings(&device.settings, changes)?;
                self.checked_write(port, settings, review, events)
            }
            Request::WriteSettings { report } => {
                let settings = Self::checked_settings(device, &report)?;
                self.checked_write(port, settings, None, events)
            }
            Request::SaveProfile { profile } => {
                self.remote_settings(None, None)?;
                Self::check_profile(profile)?;
                device
                    .profiles
                    .save(
                        profile,
                        Self::as_profile(&device.settings, profile).as_report(),
                    )
                    .map_err(|error| trf("Cannot save the profile: {0}", &[&error]))?;
                Ok(vec![Self::profiles_event(device)])
            }
            _ => Err(NOT_FOR_A_DEVICE.to_string()),
        }
    }

    pub(super) fn look_before_switching(
        &mut self,
        port: &mut dyn Port,
        manual: bool,
        events: &mut Vec<Event>,
    ) -> Result<(), String> {
        port.query().map_err(|error| error.to_string())?;
        let Some(device) = &self.device else {
            return Err(tr("No OCTO is connected."));
        };
        if device.save_at.is_none()
            && device.held_by_change.is_none()
            && self.unresolved_profile().is_none()
        {
            if !manual {
                return Ok(());
            }
            let names = port.read_names();
            if names.as_ref().is_ok_and(|names| *names == device.names) {
                return Ok(());
            }
            self.listening
                .reports
                .get_or_insert(super::connection::Readback::Status);
            return Err(match names {
                Ok(_) => super::octo_changed_message(),
                Err(error) => error.to_string(),
            });
        }
        let (settings, names) = self
            .listening
            .read_pair(port, super::connection::Readback::Status)
            .map_err(|error| error.to_string())?;
        if settings == device.settings && names == device.names {
            return Ok(());
        }
        events.extend(self.changed_before_write(settings, names));
        Err(super::octo_changed_message())
    }

    pub(super) fn warn_profile_alarms(&mut self, profile: u8, risks: &[AlarmRisk]) {
        if risks.is_empty() {
            return;
        }
        let said: Vec<String> = risks.iter().map(ToString::to_string).collect();
        // i18n: a line of the event log and a notification; {0} is the number of a device profile, {1} whole sentences on the alarms
        let line = trf(
            "Profile {0} was written to the OCTO and acts on its signal output at once. {1}",
            &[&profile, &said.join(" ")],
        );
        self.events
            .note_as(coldplate_ipc::Category::Warning.name(), &line);
        self.doer.notify(&Note {
            source: "profile-alarms",
            // i18n: the title of a notification
            title: &tr("A profile acts on the signal output"),
            text: &line,
            category: coldplate_ipc::Category::Warning,
            marked: false,
            shown: Shown::Stays,
        });
    }

    pub(super) fn pumps_slowed(&self, device: &Device, next: &Settings) -> Vec<PumpFloor> {
        let marks = self.config.pump_marks.get(&device.info.serial);
        let mut floors = Vec::<PumpFloor>::new();
        for held in self.overrides_at_work(device) {
            for floor in guard::import_floors(&device.settings, next, &held) {
                match floors.iter_mut().find(|known| known.fan == floor.fan) {
                    Some(known) if known.lowest <= floor.lowest => {}
                    Some(known) => *known = floor,
                    None => floors.push(floor),
                }
            }
        }
        floors.sort_by_key(|floor| floor.fan);
        floors.retain(|floor| {
            let mark = marks.and_then(|marks| marks.get(&floor.fan).copied());
            Fan::from_number(usize::from(floor.fan))
                .is_some_and(|fan| is_pump(mark, &device.names.get(NameSlot::Fan(fan))))
        });
        floors
    }

    pub(super) fn slowed_by_global(&self, global: u8, again: bool) -> Vec<String> {
        let profiles = &self.config.play.profiles;
        let loads = self.running().profiles
            && !profiles.automatic
            && (again || self.active_profile != global);
        let index = usize::from(global).wrapping_sub(1);
        let chosen = profiles.profiles.get(index).filter(|_| loads);
        let (Some(device), Some(chosen)) = (self.device.as_ref(), chosen) else {
            return Vec::new();
        };
        let mut active = device.settings.get(Setting::ActiveProfile);
        let loaded = chosen.actions.iter().filter_map(|deed| match deed {
            Deed::DeviceProfile { profile, serial }
                if serial.is_empty() || *serial == device.info.serial =>
            {
                let next = i32::from(*profile);
                (std::mem::replace(&mut active, next) != next)
                    .then(|| Self::stored_profile(device, *profile).ok())
                    .flatten()
            }
            _ => None,
        });
        loaded
            .flat_map(|next| guard::lowered_power(&self.pumps_slowed(device, &next), &device.names))
            .collect()
    }

    pub(super) fn note_pumps_slowed(&self, profile: u8, slowed: &[PumpFloor]) {
        for floor in slowed {
            // i18n: a line of the event log; {0} is the number of a device profile, {1} the number of a pump output, {2} and {3} are powers in percent
            let line = trf(
                "Profile {0} was loaded. Pump output {1} can now go down to {2} %, before it was {3} %.",
                &[
                    &profile,
                    &floor.fan,
                    &(floor.lowest / 100),
                    &(floor.kept / 100),
                ],
            );
            self.events
                .note_as(coldplate_ipc::Category::Warning.name(), &line);
        }
    }

    pub(super) fn switch_settings(
        &self,
        device: &Device,
        profile: u8,
        shown: Option<&ShownNotice>,
    ) -> Result<Option<Settings>, String> {
        if shown.is_none() && device.settings.get(Setting::ActiveProfile) == i32::from(profile) {
            Self::check_profile(profile)?;
            return Ok(None);
        }
        let next = match (shown, self.unresolved_profile()) {
            (Some(_), Some(notice)) => self.wanted_back(device, notice)?,
            _ => Self::stored_profile(device, profile)?,
        };
        if shown.is_some() {
            self.check_recovery_sources(&next)?;
        } else {
            self.remote_settings(Some(&next), None)?;
        }
        Ok(Some(next))
    }

    pub(super) fn stored_profile(device: &Device, profile: u8) -> Result<Settings, String> {
        Self::check_profile(profile)?;
        let stored = device
            .profiles
            .load(profile)
            .map_err(|error| trf("Cannot read the profile: {0}", &[&error]))?;
        let mut settings = match stored {
            Some(report) => Settings::from_report(&report)
                .map_err(|error| trf("The stored profile is damaged: {0}", &[&error]))?,
            None => device.settings.clone(),
        };
        settings
            .set(Setting::ActiveProfile, i32::from(profile))
            .map_err(|error| error.to_string())?;
        Ok(settings)
    }

    pub(super) fn as_profile(settings: &Settings, profile: u8) -> Settings {
        let mut kept = settings.clone();
        let _ = kept.set(Setting::ActiveProfile, i32::from(profile));
        kept
    }

    pub(super) fn check_profile(profile: u8) -> Result<(), String> {
        if (1..=PROFILE_COUNT).contains(&profile) {
            Ok(())
        } else {
            Err(trf("There is no profile {0}.", &[&profile]))
        }
    }

    pub(super) fn write_settings(
        device: &mut Device,
        port: &mut dyn Port,
        settings: Settings,
        keeping: Keeping<'_>,
    ) -> Result<Vec<Event>, WriteFailure> {
        if device.pending_mismatch() {
            return Err(WriteFailure::Rejected(super::octo_changed_message()));
        }
        if device.save_held {
            return Err(WriteFailure::Rejected(Self::save_held_message()));
        }
        if settings != device.settings {
            keep_before(
                &device.kept,
                &device.info.serial,
                device.settings.as_report(),
                false,
                keeping,
            )
            .map_err(WriteFailure::Rejected)?;
            if !matches!(keeping, Keeping::TemporaryAlarm) {
                device
                    .stage_save(Some(&settings))
                    .map_err(WriteFailure::Rejected)?;
            }
            #[expect(
                clippy::disallowed_methods,
                reason = "a settings change the session accepted"
            )]
            port.write_settings(&settings).map_err(|error| {
                if error.sent_nothing() {
                    WriteFailure::Rejected(error.to_string())
                } else {
                    WriteFailure::Unconfirmed(error.to_string())
                }
            })?;
            device.written.push_back(settings.checksum());
            if device.written.len() > WRITTEN_KEPT {
                device.written.pop_front();
            }
            device.settings = settings;
            device.told = None;
        }
        Ok(Self::settings_events(device))
    }

    pub(super) fn settings_events(device: &Device) -> Vec<Event> {
        vec![
            Event::Settings {
                report: hex::encode(device.settings.as_report()),
            },
            Self::profiles_event(device),
        ]
    }
}
