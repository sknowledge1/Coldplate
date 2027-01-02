use std::time::Instant;

use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::play::{quadro_of, quadro_target};
use coldplate_ipc::{Deed, Event};
use coldplate_proto::octo::{Setting, alarms_raised_at_once};

use super::writes::Keeping;
use super::{Outcome, Port, Session, in_quotes, lend};
use crate::guard;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Chosen {
    Hand,
    Again,
    Rule,
    Start,
}

impl Session {
    pub(super) fn press_hotkey(
        &mut self,
        hotkey: &str,
        port: Option<&mut dyn Port>,
        now: Instant,
    ) -> Outcome {
        let Some(position) = crate::hotkeys::answering(&self.config.play.hotkeys, hotkey) else {
            return Outcome::failed(trf("There is no hotkey {0}.", &[&in_quotes(hotkey)]));
        };
        if !self.running().hotkeys {
            return Outcome::failed(tr("The hotkeys are switched off."));
        }
        let pressed = self.config.play.hotkeys[position].clone();
        self.hotkeys_pressed.insert(pressed.reading.clone(), now);
        self.events
            // i18n: a line of the event log; {0} is the name of the hotkey
            .note(&trf("Hotkey {0} was pressed", &[&in_quotes(&pressed.name)]));
        let (events, missed) = self.do_deeds(&pressed.actions, &pressed.name, false, port, now);
        if missed.is_empty() {
            return Outcome::done(events);
        }
        let mut why: Vec<&str> = Vec::new();
        for message in &missed {
            if !why.contains(&message.as_str()) {
                why.push(message);
            }
        }
        let why = why.join(" ");
        let name = in_quotes(&pressed.name);
        let message = if missed.len() == pressed.actions.len() {
            // i18n: the answer to a hotkey's test button, coldplate --hotkey or coldplatectl hotkey; {0} is the name of the hotkey, {1} says why its actions did not run
            trf(
                "No actions were confirmed for hotkey {0}. {1}",
                &[&name, &why],
            )
        } else {
            // i18n: the answer to a hotkey's test button, coldplate --hotkey or coldplatectl hotkey, when its other actions ran; {0} is the name of the hotkey, {1} says why some did not run
            trf(
                "Only some actions were confirmed for hotkey {0}. {1}",
                &[&name, &why],
            )
        };
        Outcome {
            broadcast: events,
            ..Outcome::failed(message)
        }
    }

    fn do_deeds(
        &mut self,
        deeds: &[Deed],
        whose: &str,
        global: bool,
        mut port: Option<&mut dyn Port>,
        now: Instant,
    ) -> (Vec<Event>, Vec<String>) {
        let mut events = Vec::new();
        let mut missed = Vec::new();
        for deed in deeds {
            let done = match deed {
                Deed::GlobalProfile { profile } => self
                    .switch_global(*profile, Chosen::Hand, lend(&mut port), now)
                    .map(|changed| events.extend(changed)),
                Deed::DeviceProfile { serial, .. } if quadro_of(serial).is_some() => {
                    if global {
                        self.load_on_quadro(serial)
                    } else {
                        // i18n: why a hotkey did nothing; global profiles are sets of actions, and one can load a profile of a QUADRO
                        Err(tr(
                            "A hotkey cannot load a QUADRO's profile itself. Let it choose a global profile that does.",
                        ))
                    }
                }
                Deed::DeviceProfile { profile, serial } => {
                    let ready = self.ready_for_profile()
                        && self.device.as_ref().is_some_and(|device| {
                            serial.is_empty() || *serial == device.info.serial
                        });
                    if let Some(port) = lend(&mut port).filter(|_| ready) {
                        if !global {
                            self.cancel_device_profile();
                        }
                        self.apply_device_profile(*profile, port, now, &mut events)
                            .map(|changed| events.extend(changed))
                    } else if global && !self.state.holds_settings() {
                        if self.pending_profiles.insert(serial.clone()) {
                            // i18n: {0} is the global profile number
                            self.events.note(&trf(
                                "Global profile {0} is waiting for its OCTO before loading a device profile.",
                                &[&self.active_profile],
                            ));
                        }
                        Ok(())
                    } else {
                        Err(tr("Device profile skipped. The OCTO is not ready."))
                    }
                }
                Deed::Press { input, control } => self.press_control(input, control, now),
                Deed::DesktopPage { page } => {
                    events.push(Event::ShowPage {
                        page: page.clone(),
                        desktop: true,
                    });
                    Ok(())
                }
                Deed::ShowPage { page } => {
                    events.push(Event::ShowPage {
                        page: page.clone(),
                        desktop: false,
                    });
                    Ok(())
                }
            };
            if let Err(message) = done {
                self.events
                    // i18n: {0} is the name of a thing, {1} what is wrong with it
                    .note(&trf("{0}: {1}", &[&in_quotes(whose), &message]));
                missed.push(message);
            }
        }
        (events, missed)
    }

    pub(super) fn ready_for_profile(&self) -> bool {
        self.restart_pending.is_some_and(guard::Held::settled)
            && !self.reopen
            && !self.listening.pending()
            && self.unresolved_profile().is_none()
            && !self.alarms_pending()
            && self
                .device
                .as_ref()
                .is_some_and(|device| !device.save_held && !device.pending_mismatch())
    }

    /// A QUADRO's load waits here until the QUADRO can take it.
    pub(super) fn load_on_quadro(&mut self, target: &str) -> Result<(), String> {
        if !self.config.service.monitor.quadro {
            return Err(crate::quadro::off());
        }
        if self.state.holds_settings() {
            return Err(tr("Device profile skipped. The QUADRO is not ready."));
        }
        self.pending_profiles.insert(target.to_owned());
        Ok(())
    }

    /// The QUADROs the active global profile still has to load a profile on.
    pub(crate) fn quadros_to_load(&self) -> Vec<String> {
        if !self.running().profiles
            || self.state.holds_settings()
            || self.config.service.safe_mode
            || !self.config.service.monitor.quadro
        {
            return Vec::new();
        }
        let waiting = self.pending_profiles.iter();
        let mut serials: Vec<_> = waiting
            .filter_map(|target| quadro_of(target).map(str::to_owned))
            .collect();
        serials.sort();
        serials
    }

    pub(crate) fn quadro_profile(&self, serial: &str) -> Option<u8> {
        if !self
            .quadros_to_load()
            .iter()
            .any(|waiting| waiting == serial)
        {
            return None;
        }
        let index = usize::from(self.active_profile).checked_sub(1)?;
        let active = self.config.play.profiles.profiles.get(index)?;
        active.actions.iter().rev().find_map(|deed| match deed {
            Deed::DeviceProfile {
                profile,
                serial: target,
            } if quadro_of(target) == Some(serial) => Some(*profile),
            _ => None,
        })
    }

    /// A load has started, or someone chose a profile by hand.
    pub(crate) fn quadro_profile_chosen(&mut self, serial: &str) {
        self.pending_profiles.remove(&quadro_target(serial));
    }

    pub(super) fn cancel_device_profile(&mut self) {
        if let Some(device) = &self.device {
            self.pending_profiles.remove(&device.info.serial);
            self.pending_profiles.remove("");
        }
    }

    pub(super) fn pending_device_profiles(
        &mut self,
        port: &mut dyn Port,
        now: Instant,
    ) -> Vec<Event> {
        if self.pending_profiles.is_empty() || !self.ready_for_profile() {
            return Vec::new();
        }
        let profiles = &self.config.play.profiles;
        let Some(device) = &self.device else {
            return Vec::new();
        };
        if !profiles.has(self.active_profile) {
            return Vec::new();
        }
        let specific = self.pending_profiles.remove(&device.info.serial);
        let any = self.pending_profiles.remove("");
        if !specific && !any {
            return Vec::new();
        }
        let active = &profiles.profiles[usize::from(self.active_profile) - 1];
        let wanted: Vec<u8> = active
            .actions
            .iter()
            .filter_map(|deed| match deed {
                Deed::DeviceProfile { profile, serial }
                    if (any && serial.is_empty())
                        || (specific && *serial == device.info.serial) =>
                {
                    Some(*profile)
                }
                _ => None,
            })
            .collect();
        let mut events = Vec::new();
        for profile in wanted {
            match self.apply_device_profile(profile, port, now, &mut events) {
                Ok(changed) => {
                    events.extend(changed);
                    self.events
                        // i18n: {0} is the device profile number
                        .note(&trf("The OCTO is on profile {0}.", &[&profile]));
                }
                Err(message) => {
                    // i18n: {0} is the device profile number, {1} is the error
                    self.events.note(&trf(
                        "Could not confirm profile {0} on the OCTO. Check the device before loading it again. {1}",
                        &[&profile, &message],
                    ));
                    break;
                }
            }
        }
        events
    }

    pub(super) fn apply_device_profile(
        &mut self,
        profile: u8,
        port: &mut dyn Port,
        now: Instant,
        recovery: &mut Vec<Event>,
    ) -> Result<Vec<Event>, String> {
        let Some(device) = self.device.as_mut() else {
            return Err(tr("No OCTO is connected."));
        };
        if device.settings.get(Setting::ActiveProfile) == i32::from(profile) {
            return Ok(Vec::new());
        }
        let next = Self::stored_profile(device, profile)?;
        let risks = alarms_raised_at_once(&device.settings, &next, self.reading.0.as_ref());
        self.remote_settings(Some(&next), None)?;
        self.look_before_switching(port, false, recovery)?;
        let device = self.device.as_ref();
        let slowed = device.map(|device| self.pumps_slowed(device, &next));
        self.raise_before_write(&next, port);
        let device = self
            .device
            .as_mut()
            .ok_or_else(|| tr("No OCTO is connected."))?;
        let unsaved = Self::unsaved_before(device, &next);
        let mut events =
            match Self::write_settings(device, port, next, Keeping::Tried(&self.events)) {
                Ok(events) => events,
                Err(error) => return Err(error.recover(self, port, None, recovery)),
            };
        device.owe_save(now);
        self.keep_last();
        events.extend(self.note_replaced(unsaved));
        self.note_pumps_slowed(profile, &slowed.unwrap_or_default());
        self.warn_profile_alarms(profile, &risks);
        Ok(events)
    }

    pub(super) fn switch_global(
        &mut self,
        profile: u8,
        chosen: Chosen,
        port: Option<&mut dyn Port>,
        now: Instant,
    ) -> Result<Vec<Event>, String> {
        if !self.running().profiles {
            return Err(tr("The global profiles are switched off."));
        }
        let profiles = &self.config.play.profiles;
        if !profiles.has(profile) {
            return Err(trf("There is no global profile {0}.", &[&profile]));
        }
        let by_hand = matches!(chosen, Chosen::Hand | Chosen::Again);
        if by_hand && profiles.automatic {
            return Err(tr(
                "The rules choose the global profile while they switch profiles.",
            ));
        }
        let loaded = profiles.profiles[usize::from(profile) - 1].clone();
        self.start_profile = None;
        if by_hand && self.state.stored.profile != profile {
            self.state.stored.profile = profile;
            self.state.touch(now);
        }
        if self.active_profile == profile && chosen != Chosen::Again {
            return Ok(Vec::new());
        }
        let line = match chosen {
            Chosen::Again if self.active_profile == profile => {
                // i18n: a line of the event log; {0} is the number of the global profile, loaded once more with "Load It Again"
                trf("Global profile {0} was loaded again", &[&profile])
            }
            Chosen::Hand | Chosen::Again => {
                // i18n: a line of the event log; {0} is the number of the global profile, chosen in the window, the tray, by a hotkey, an output action or the command line
                trf("Global profile {0} is active, chosen by hand", &[&profile])
            }
            // i18n: a line of the event log; {0} is the number of the global profile that the rules switched to
            Chosen::Rule => trf(
                "Global profile {0} is active, chosen by the rules",
                &[&profile],
            ),
            // i18n: a line of the event log; {0} is the number of the global profile loaded when the service starts
            Chosen::Start => trf("Global profile {0} is active from the start", &[&profile]),
        };
        self.events.note(&line);
        self.active_profile = profile;
        self.pending_profiles.clear();
        let (mut events, _) = self.do_deeds(&loaded.actions, &loaded.name, true, port, now);
        events.insert(0, self.global_profiles_event());
        Ok(events)
    }
}
