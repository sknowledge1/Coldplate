use std::path::Path;

use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{Event, Request, hex};
use coldplate_proto::octo::{AlarmRisk, Setting, Settings, Status, alarms_raised_at_once};

use super::{Device, Port, Session, WRITTEN_KEPT};
use crate::effects::{Note, Shown};
use crate::events::EventLog;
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
    let folder = format!("octo-{:08x}", coldplate_ipc::short_hash(serial.trim()));
    let kept = match keeping {
        Keeping::Tried(_) => profiles::keep_unasked(root, &folder, report, names),
        Keeping::Needed | Keeping::TemporaryAlarm if names => {
            profiles::keep_names(root, &folder, report)
        }
        Keeping::Needed | Keeping::TemporaryAlarm => profiles::keep_found(root, &folder, report),
    };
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

impl Session {
    fn checked_write(
        &mut self,
        port: &mut dyn Port,
        settings: Settings,
    ) -> Result<Vec<Event>, String> {
        self.remote_settings(Some(&settings), None)?;
        let device = self
            .device
            .as_mut()
            .ok_or_else(|| tr("No OCTO is connected."))?;
        let kept = Self::kept_profile(device, &settings);
        Self::write_settings(device, port, settings, Keeping::Needed)?;
        self.keep_in_profile(kept);
        let device = self
            .device
            .as_ref()
            .ok_or_else(|| tr("No OCTO is connected."))?;
        Ok(Self::settings_events(device))
    }

    pub(super) fn kept_profile(device: &Device, next: &Settings) -> Option<u8> {
        let active = device.settings.get(Setting::ActiveProfile);
        if next.get(Setting::ActiveProfile) != active || *next == device.settings {
            return None;
        }
        let profile = u8::try_from(active)
            .ok()
            .filter(|profile| (1..=PROFILE_COUNT).contains(profile))?;
        let stored = Settings::from_report(&device.profiles.load(profile).ok()??).ok()?;
        (Self::as_profile(&stored, profile) == device.settings).then_some(profile)
    }

    pub(super) fn keep_in_profile(&mut self, kept: Option<u8>) {
        let (Some(profile), Some(device)) = (kept, self.device.as_ref()) else {
            return;
        };
        if device.settings.get(Setting::ActiveProfile) != i32::from(profile) {
            return;
        }
        if let Err(error) = device.profiles.save(profile, device.settings.as_report()) {
            let line = trf("Cannot save the profile: {0}", &[&error]);
            self.events.note(&line);
        }
    }

    pub(super) fn handle_device_request(
        &mut self,
        request: Request,
        port: &mut dyn Port,
    ) -> Result<Vec<Event>, String> {
        let device = self
            .device
            .as_ref()
            .ok_or_else(|| tr("No OCTO is connected."))?;
        match request {
            Request::SetSettings { changes } => {
                let mut settings = device.settings.clone();
                for change in &changes {
                    let setting: Setting = change.name.parse().map_err(
                        |error: coldplate_proto::octo::ParseSettingError| error.to_string(),
                    )?;
                    settings
                        .set(setting, change.value)
                        .map_err(|error| error.to_string())?;
                }
                self.checked_write(port, settings)
            }
            Request::WriteSettings { report } => {
                let settings = Self::checked_settings(device, &report)?;
                self.checked_write(port, settings)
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
            Request::SwitchProfile { profile, .. } => {
                Self::check_profile(profile)?;
                if device.settings.get(Setting::ActiveProfile) == i32::from(profile) {
                    return Ok(Self::settings_events(device));
                }
                self.checked_write(port, Self::stored_profile(device, profile)?)
            }
            _ => Err(NOT_FOR_A_DEVICE.to_string()),
        }
    }

    pub(super) fn look_before_switching(port: &mut dyn Port, names: bool) -> Result<(), String> {
        port.query().map_err(|error| error.to_string())?;
        if names && let Err(error) = port.read_names() {
            eprintln!("reading the names before a profile switch failed: {error}");
        }
        Ok(())
    }

    pub(super) fn load_profile(
        device: &mut Device,
        port: &mut dyn Port,
        profile: u8,
        keeping: Keeping<'_>,
    ) -> Result<Vec<Event>, String> {
        let settings = Self::stored_profile(device, profile)?;
        Self::write_settings(device, port, settings, keeping)
    }

    pub(super) fn profile_alarms(
        device: &Device,
        profile: u8,
        status: Option<&Status>,
    ) -> Vec<AlarmRisk> {
        Self::stored_profile(device, profile).map_or_else(
            |_| Vec::new(),
            |stored| alarms_raised_at_once(&device.settings, &stored, status),
        )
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
    ) -> Result<Vec<Event>, String> {
        if device.save_held {
            return Err(Self::save_held_message());
        }
        if settings != device.settings {
            keep_before(
                &device.kept,
                &device.info.serial,
                device.settings.as_report(),
                false,
                keeping,
            )?;
            if !matches!(keeping, Keeping::TemporaryAlarm) {
                device.save_marker.stage()?;
            }
            #[expect(
                clippy::disallowed_methods,
                reason = "a settings change the session accepted"
            )]
            port.write_settings(&settings)
                .map_err(|error| error.to_string())?;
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
