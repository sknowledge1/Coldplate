use std::time::Duration;

use coldplate_device::octo::parse_serial;
use coldplate_ipc::{Deed, Event, OctoChoice};
use coldplate_proto::octo::USB_PRODUCT_ID;

use super::{Config, Instant, OctoBinding, Outcome, Session, State, tr};

fn untargeted(config: &Config) -> bool {
    config.software_sensors.iter().any(Option::is_some)
        || !config.play.overrides.is_empty()
        || config
            .play
            .profiles
            .profiles
            .iter()
            .flat_map(|p| &p.actions)
            .chain(config.play.hotkeys.iter().flat_map(|h| &h.actions))
            .any(|action| matches!(action, Deed::DeviceProfile { serial, .. } if serial.is_empty()))
}

pub(super) fn initial(config: &Config, state: &State) -> OctoChoice {
    let history = &state.stored.devices;
    let selected = match &config.service.octo {
        Some(serial) => parse_serial(serial).ok(),
        None if history.len() == 1 => history.keys().next().and_then(|s| parse_serial(s).ok()),
        None => None,
    };
    OctoChoice {
        needs_choice: selected.is_none()
            && (config.service.octo.is_some()
                || !history.is_empty()
                || state.holds_settings()
                || !state.stored.alarms_off.is_empty()
                || untargeted(config)),
        selected,
        ..OctoChoice::default()
    }
}

impl Session {
    pub fn fix_octo(&mut self, serial: String) -> Result<(), String> {
        let serial = parse_serial(&serial)?;
        let choice = &mut self.octo_choice;
        choice.needs_choice = self
            .config
            .service
            .octo
            .as_ref()
            .or(choice.selected.as_ref())
            .is_some_and(|saved| *saved != serial);
        choice.selected = Some(serial);
        choice.fixed = true;
        Ok(())
    }

    pub(crate) fn octo_choice(&self) -> &OctoChoice {
        &self.octo_choice
    }

    pub(super) fn reviewed_choice(&self) -> OctoChoice {
        let mut choice = self.octo_choice.clone();
        choice.unsaved = self.octo_retry.is_some();
        if choice.fixed || !untargeted(&self.config) {
            return choice;
        }
        let play = &self.config.play;
        choice.fan_overrides = play
            .overrides
            .iter()
            .take(super::FIRST_STRIP_CHANNEL)
            .enumerate()
            .filter(|(_, rule)| !rule.is_none())
            .map(|(index, _)| (index + 1) as u8)
            .collect();
        let data = (
            &play.overrides,
            &self.config.software_sensors,
            &self.config.software_scaling,
            &play.profiles,
            &play.hotkeys,
        );
        if let Ok(bytes) = serde_json::to_vec(&data) {
            let hash = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, &bytes);
            choice.review = Some(coldplate_ipc::hex::encode(&hash.as_ref()[..16]));
        }
        choice
    }

    fn store_octo(&mut self, serial: String) -> Result<Event, String> {
        if let Some(path) = self.config_path.as_deref() {
            Config::save_octo(path, self.config.service.octo.as_deref(), &serial).map_err(
                |error| {
                    // i18n: {0} is a file, {1} what the system said went wrong
                    coldplate_ipc::i18n::trf("Cannot save {0}: {1}", &[&path.display(), &error])
                },
            )?;
        }
        self.config.service.octo = Some(serial.clone());
        self.octo_choice.selected = Some(serial);
        self.octo_choice.needs_choice = false;
        self.octo_retry = None;
        Ok(self.service_event())
    }

    pub(super) fn retry_octo(&mut self, now: Instant) -> Option<Event> {
        if now < self.octo_retry? {
            return None;
        }
        self.octo_retry = Some(now + Duration::from_secs(30));
        self.store_octo(self.octo_choice.selected.clone()?).ok()
    }

    pub(crate) fn claim_octo(&mut self, serial: &str) -> Result<Option<Event>, String> {
        let serial = parse_serial(serial)?;
        if self.octo_choice.needs_choice
            || self
                .octo_choice
                .selected
                .as_ref()
                .is_some_and(|s| *s != serial)
        {
            return Err(Self::other_octo());
        }
        if self.octo_choice.fixed || self.config.service.octo.as_ref() == Some(&serial) {
            return Ok(None);
        }
        self.octo_choice.selected = Some(serial.clone());
        match self.store_octo(serial) {
            Ok(event) => Ok(Some(event)),
            Err(message) => {
                if self.octo_retry.is_none() {
                    self.note(&message);
                }
                self.octo_retry = Some(Instant::now() + Duration::from_secs(30));
                Ok(Some(self.service_event()))
            }
        }
    }

    pub(super) fn remember_octo(
        &mut self,
        serial: String,
        replacing: Option<&str>,
        connection: u64,
        review: Option<&str>,
        now: Instant,
    ) -> Outcome {
        if self.octo_choice.fixed {
            return Outcome::failed(tr(
                "Start the service without --octo to choose another OCTO.",
            ));
        }
        if self.has_device() {
            return Outcome::failed(tr("Disconnect the open OCTO before choosing another one."));
        }
        if connection != self.octo_connection || replacing != self.octo_choice.selected.as_deref() {
            return Outcome::failed(Self::other_octo());
        }
        if Some(serial.as_str()) == replacing {
            return Outcome::failed(tr("That OCTO is already selected."));
        }
        if review != self.reviewed_choice().review.as_deref()
            || (review.is_none() && untargeted(&self.config))
        {
            return Outcome::failed(tr(
                "The computer settings need a new review. Check the OCTO choice again.",
            ));
        }
        if let Err(message) = parse_serial(&serial) {
            return Outcome::failed(message);
        }
        if self
            .seen
            .iter()
            .filter(|d| d.product == USB_PRODUCT_ID && d.serial == serial)
            .count()
            != 1
        {
            return Outcome::failed(tr("Connect the chosen OCTO and try again."));
        }
        if self.state.blocked() {
            return Outcome::failed(self.alarm_blocked());
        }
        let event = match self.store_octo(serial) {
            Ok(event) => event,
            Err(message) => return Outcome::failed(message),
        };
        self.note(&tr(
            "The service will use the OCTO chosen for this computer.",
        ));
        self.pending_profiles.remove("");
        self.clear_readings();
        self.octo_connection += 1;
        self.octo_changed = Some(now);
        self.octo_clients
            .values_mut()
            .for_each(|binding| *binding = OctoBinding::Refused);
        self.device_problem = None;
        Outcome::done(vec![
            event,
            Event::Device {
                device: None,
                connection: self.octo_connection,
            },
        ])
    }
}
