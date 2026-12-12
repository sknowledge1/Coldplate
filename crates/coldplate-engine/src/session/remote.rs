use std::collections::BTreeSet;
use std::io;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{Event, HomeAssistant, HomeAssistantSwitches, hex};
use coldplate_proto::octo::{Fan, Status, TemperatureSensor};

use super::{MOST_NAME_LEN, Outcome, Session};
use crate::web::{self, ApiWanted, Followed};

const MINUTE: u64 = 60;

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

fn key_of(entry: &HomeAssistant) -> Option<[u8; 16]> {
    hex::decode(&entry.key)?.try_into().ok()
}

fn name_fits(name: &str) -> bool {
    name.chars().count() <= MOST_NAME_LEN && !name.chars().any(char::is_control)
}

fn no_mark() -> String {
    // i18n: why the Home Assistant group cannot be switched on
    tr(
        "This computer has no machine ID in /etc/machine-id, so Home Assistant cannot be switched on.",
    )
}

fn damaged_key() -> String {
    // i18n: why Home Assistant cannot connect; the key is the one Home Assistant is paired with
    tr("The Home Assistant key in the settings cannot be read. Make a new key.")
}

fn give_key(entry: &mut HomeAssistant) -> io::Result<()> {
    entry.key = hex::encode(&web::new_key()?);
    if entry.instance.is_empty() {
        entry.instance = web::new_instance()?;
    }
    entry.key_made = Some(unix_now());
    Ok(())
}

fn by_the_minute(event: &Event) -> Event {
    let mut event = event.clone();
    if let Event::HomeAssistant {
        heard: Some(heard), ..
    } = &mut event
    {
        *heard -= *heard % MINUTE;
    }
    event
}

impl Session {
    pub fn set_mark(&mut self, mark: Option<String>) {
        self.mark = mark.filter(|mark| !mark.is_empty());
        self.clear_readings();
        self.sensors_changed();
        self.home_assistant_told = None;
    }

    fn home_assistant(&self) -> Option<&HomeAssistant> {
        self.config.accounts.home_assistant.get(self.mark.as_ref()?)
    }

    pub fn home_assistant_wanted(&self) -> ApiWanted {
        let Some(entry) = self.home_assistant() else {
            return ApiWanted::default();
        };
        let mut access = entry.access.clone();
        if self.config.service.safe_mode {
            access.control = false;
            access.values = false;
        }
        ApiWanted {
            blocked: self.assistant.problem.is_some() || !self.assistant.warnings.is_empty(),
            controls: self.catalogue_controls(&access),
            access,
            input_values: self
                .config
                .play
                .inputs
                .iter()
                .zip(&self.input_values)
                .filter(|(input, _)| {
                    !self.config.service.safe_mode
                        && entry.access.control
                        && self.running().inputs
                        && input.active
                        && entry.access.inputs.contains(&input.id)
                })
                .map(|(input, value)| {
                    (
                        format!("host/{}", input.host_id()),
                        serde_json::json!(value),
                    )
                })
                .collect(),
            on: entry.on,
            other_networks: entry.other_networks,
            key: key_of(entry),
            name: entry.name.clone(),
            instance: entry.instance.clone(),
            devices: entry.devices.clone(),
        }
    }

    pub fn home_assistant_is(&mut self, followed: &Followed) -> Vec<Event> {
        let heard = followed
            .heard
            .clone()
            .or_else(|| self.home_assistant_seen.heard.take());
        self.home_assistant_seen = Followed {
            heard,
            ..followed.clone()
        };
        let event = self.home_assistant_event();
        let compared = by_the_minute(&event);
        if self.home_assistant_told.as_ref() == Some(&compared) {
            return Vec::new();
        }
        self.home_assistant_told = Some(compared);
        vec![event]
    }

    pub(super) fn home_assistant_event(&self) -> Event {
        let entry = self.home_assistant().cloned().unwrap_or_default();
        let seen = &self.home_assistant_seen;
        let problem = if self.mark.is_none() {
            Some(no_mark())
        } else if entry.on && key_of(&entry).is_none() {
            Some(damaged_key())
        } else if entry.on {
            self.assistant
                .problem
                .clone()
                .or_else(|| seen.problem.clone())
        } else {
            None
        };
        Event::HomeAssistant {
            settings: HomeAssistantSwitches {
                access: Box::new(entry.access),
                activity: self.activity(),
                on: entry.on,
                other_networks: entry.other_networks,
                name: entry.name,
            },
            port: self.config.service.web.port,
            addresses: seen.api_addresses.clone(),
            key_made: entry.key_made,
            heard: seen.heard.as_ref().map(|(at, _)| *at),
            heard_from: seen.heard.as_ref().map(|(_, from)| from.clone()),
            public: seen.public,
            problem,
        }
    }

    fn home_assistant_told_now(&mut self) -> Event {
        let event = self.home_assistant_event();
        self.home_assistant_told = Some(by_the_minute(&event));
        event
    }

    fn give_device_id(&self, entry: &mut HomeAssistant) -> io::Result<bool> {
        let Some(device) = &self.device else {
            return Ok(false);
        };
        if entry.devices.contains_key(&device.info.serial) {
            return Ok(false);
        }
        let mut id = web::new_device_id()?;
        while entry.devices.values().any(|taken| *taken == id) {
            id = web::new_device_id()?;
        }
        entry.devices.insert(device.info.serial.clone(), id);
        Ok(true)
    }

    pub(super) fn set_home_assistant(&mut self, settings: HomeAssistantSwitches) -> Outcome {
        if !name_fits(&settings.name) {
            // i18n: {0} is a number of characters
            return Outcome::failed(trf(
                "The name has at most {0} characters and no control characters.",
                &[&MOST_NAME_LEN],
            ));
        }
        let Some(mark) = self.mark.clone() else {
            if settings != HomeAssistantSwitches::default() {
                return Outcome::failed(no_mark());
            }
            return Outcome::done(vec![self.home_assistant_told_now()]);
        };
        let before = self.home_assistant().cloned();
        let mut entry = before.clone().unwrap_or_default();
        if ((settings.on && !entry.on)
            || settings.access.control && !entry.access.control
            || settings.access.values && !entry.access.values
            || !settings.access.inputs.is_subset(&entry.access.inputs)
            || !settings.access.profiles.is_subset(&entry.access.profiles)
            || settings
                .access
                .sources
                .iter()
                .any(|s| !entry.access.sources.contains(s)))
            && let Err(message) = self.check_access(&settings.access)
        {
            return Outcome::failed(message);
        }
        let sources_changed = entry.access.sources != settings.access.sources;
        let widening = (!entry.access.control && settings.access.control)
            || (!entry.access.values && settings.access.values);
        entry.access = *settings.access;
        entry.on = settings.on;
        entry.other_networks = settings.other_networks;
        entry.name = settings.name;
        if entry.on {
            let keyed = if entry.key.is_empty() {
                give_key(&mut entry)
            } else {
                Ok(())
            };
            if let Err(error) = keyed.and_then(|()| self.give_device_id(&mut entry)) {
                // i18n: {0} is what the system said went wrong
                return Outcome::failed(trf("Cannot make a key: {0}", &[&error]));
            }
        }
        let same = match &before {
            Some(before) => *before == entry,
            None => entry == HomeAssistant::default(),
        };
        if !same {
            let mut changed = self.config.clone();
            changed.accounts.home_assistant.insert(mark, entry);
            if let Err(message) = self.commit(changed) {
                return Outcome::failed(message);
            }
            let was_on = before.is_some_and(|before| before.on);
            if settings.on && !was_on {
                // i18n: a line of the event log
                self.events.note(&tr("Home Assistant switched on."));
            } else if !settings.on && was_on {
                // i18n: a line of the event log
                self.events.note(&tr("Home Assistant switched off."));
            }
        }
        if widening {
            self.events.note(&tr("Anyone with the pairing key can use the new permissions. Make a new key if anyone else has it."));
        }
        let mut events = vec![self.home_assistant_told_now()];
        if sources_changed {
            events.extend(self.sensors_changed());
        }
        Outcome::done(events)
    }

    pub(super) fn new_home_assistant_key(&mut self) -> Outcome {
        let Some(mark) = self.mark.clone() else {
            return Outcome::failed(no_mark());
        };
        let mut entry = self.home_assistant().cloned().unwrap_or_default();
        if let Err(error) = give_key(&mut entry) {
            // i18n: {0} is what the system said went wrong
            return Outcome::failed(trf("Cannot make a key: {0}", &[&error]));
        }
        let mut changed = self.config.clone();
        changed.accounts.home_assistant.insert(mark, entry);
        if let Err(message) = self.commit(changed) {
            return Outcome::failed(message);
        }
        // i18n: a line of the event log
        self.events.note(&tr(
            "A new Home Assistant key was made. Home Assistant has to be paired again.",
        ));
        Outcome::done(vec![self.home_assistant_told_now()])
    }

    pub(super) fn home_assistant_pairing(&self) -> Outcome {
        if self.mark.is_none() {
            return Outcome::failed(no_mark());
        }
        let Some(entry) = self.home_assistant().filter(|entry| entry.on) else {
            // i18n: why no pairing string is given
            return Outcome::failed(tr("Home Assistant is switched off."));
        };
        let Some(key) = key_of(entry) else {
            return Outcome::failed(damaged_key());
        };
        let Some(address) = self.home_assistant_seen.api_addresses.first() else {
            // i18n: why no pairing string is given
            return Outcome::failed(tr(
                "No address of this computer in its own network is known.",
            ));
        };
        let pairing = web::pairing(address, self.config.service.web.port, &key);
        Outcome {
            broadcast: Vec::new(),
            reply: vec![Event::HomeAssistantPairing { pairing }, Event::Done],
        }
    }

    pub(super) fn home_assistant_connected(&mut self) {
        let Some(mark) = self.mark.clone() else {
            return;
        };
        let Some(mut entry) = self.home_assistant().filter(|entry| entry.on).cloned() else {
            return;
        };
        match self.give_device_id(&mut entry) {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => {
                eprintln!("cannot make a Home Assistant device ID: {error}");
                return;
            }
        }
        let mut changed = self.config.clone();
        changed.accounts.home_assistant.insert(mark, entry);
        if let Err(message) = self.commit(changed) {
            eprintln!("cannot keep the Home Assistant device ID: {message}");
        }
    }

    pub(super) fn mark_read(&mut self, status: Option<&Status>, now: Instant) -> Option<Event> {
        let status = status?;
        let serial = self.device.as_ref()?.info.serial.clone();
        let mut read = Vec::new();
        for sensor in TemperatureSensor::all() {
            if status.temperatures[sensor.index()].is_some() {
                read.push(format!("octo/sensor{}", sensor.number()));
            }
        }
        if status.flow_decilitres_per_hour > 0 {
            read.push("octo/flow".to_string());
        }
        for fan in Fan::all() {
            if status.fans[fan.index()].rpm > 0 {
                read.push(format!("octo/fan{}/speed", fan.number()));
            }
        }
        let marks = self.state.stored.read.get(&serial);
        read.retain(|id| marks.is_none_or(|marks| !marks.contains(id)));
        if read.is_empty() {
            return None;
        }
        self.state
            .stored
            .read
            .entry(serial.clone())
            .or_default()
            .extend(read);
        self.state.touch(now);
        Some(self.has_read_event(&serial))
    }

    pub(super) fn has_read_event(&self, serial: &str) -> Event {
        Event::HasRead {
            ids: self
                .state
                .stored
                .read
                .get(serial)
                .map(BTreeSet::iter)
                .into_iter()
                .flatten()
                .cloned()
                .collect(),
        }
    }
}
