use std::time::Duration;

use coldplate_ipc::assistant::RemoteValue;
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{HomeAssistantSwitches, Request, Unit};
use slint::{ComponentHandle as _, SharedString};

use super::props::{
    button_row, choice_row, heading_row, note_row, number_row, switch_row, sync_props, text_row,
    value_row, with_help,
};
use super::{Awaiting, Controller};
use crate::PropRow;

const SHOWN_FOR: Duration = Duration::from_secs(60);
const LONGEST_NAME: usize = 60;
pub(super) const NOTICE_COPIED: i32 = 3;
const NOTICE_KEY_COPIED: i32 = 5;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PairingUse {
    Copy,
    CopyKey,
    Show,
}

#[derive(Default)]
pub struct HomeAssistantShown {
    pub offered: bool,
    pub controls: bool,
    editing: Option<RemoteValue>,
    water: usize,
    pub switches: HomeAssistantSwitches,
    pub confirmed: HomeAssistantSwitches,
    pub port: u16,
    pub addresses: Vec<String>,
    pub key_made: Option<u64>,
    pub heard: Option<u64>,
    pub heard_from: Option<String>,
    pub public: bool,
    pub problem: Option<String>,
    pub asked: Option<PairingUse>,
    pub hide: slint::Timer,
}

pub struct HomeAssistantArrived {
    pub settings: HomeAssistantSwitches,
    pub port: u16,
    pub addresses: Vec<String>,
    pub key_made: Option<u64>,
    pub heard: Option<u64>,
    pub heard_from: Option<String>,
    pub public: bool,
    pub problem: Option<String>,
}

fn clean_name(text: &str) -> String {
    text.trim()
        .chars()
        .filter(|letter| !letter.is_control())
        .take(LONGEST_NAME)
        .collect()
}

impl HomeAssistantShown {
    pub fn listening(&self) -> bool {
        self.offered && self.confirmed.on
    }
}

impl Controller {
    pub(super) fn home_assistant_offered(&mut self, offered: bool) {
        self.play.home_assistant.offered = offered;
        if !offered {
            self.pairing_settled();
            self.hide_pairing();
        }
        if let Some(window) = self.window.upgrade() {
            window
                .global::<crate::Play>()
                .set_home_assistant_offered(offered);
        }
        self.refresh_home_assistant();
    }

    pub(super) fn home_assistant_arrived(&mut self, arrived: HomeAssistantArrived) {
        let before = (self.listener_on(), self.play.home_assistant.listening());
        if !arrived.settings.on || arrived.key_made != self.play.home_assistant.key_made {
            self.hide_pairing();
        }
        let shown = &mut self.play.home_assistant;
        shown.confirmed.clone_from(&arrived.settings);
        shown.switches = arrived.settings;
        shown.port = arrived.port;
        shown.addresses = arrived.addresses;
        shown.key_made = arrived.key_made;
        shown.heard = arrived.heard;
        shown.heard_from = arrived.heard_from;
        shown.public = arrived.public;
        shown.problem = arrived.problem;
        self.refresh_home_assistant();
        if before != (self.listener_on(), self.play.home_assistant.listening()) {
            self.look_at_firewall(self.play.service.web.port);
        }
    }

    pub(super) fn home_assistant_refused(&mut self) {
        let shown = &mut self.play.home_assistant;
        shown.switches.clone_from(&shown.confirmed);
        self.refresh_home_assistant();
    }

    pub(super) fn set_home_assistant_setting(&mut self, key: &str, text: &str) {
        let on = text == "1";
        let mut switches = self.play.home_assistant.switches.clone();
        let access = &mut switches.access;
        let shown = &mut self.play.home_assistant;
        if let Some(id) = key
            .strip_prefix("ha-profile-")
            .and_then(|id| id.parse::<u8>().ok())
        {
            if on {
                access.profiles.insert(id);
            } else {
                access.profiles.remove(&id);
            }
        } else if let Some(id) = key.strip_prefix("ha-input-") {
            if on {
                access.inputs.insert(id.to_owned());
            } else {
                access.inputs.remove(id);
            }
        } else if let Some(id) = key.strip_prefix("ha-reset-") {
            self.send(
                Request::ResetHomeAssistantInput { id: id.into() },
                Awaiting::Other,
            );
            return;
        } else if let Some(id) = key.strip_prefix("ha-edit-") {
            shown.editing = access.sources.iter().find(|item| item.id == id).cloned();
        } else if let Some(id) = key.strip_prefix("ha-remove-") {
            access.sources.retain(|item| item.id != id);
            shown.editing = None;
        } else if let Some(room) = key.strip_prefix("ha-delta-") {
            let water = shown.water as u8 + 1;
            self.send(
                Request::MakeWaterDifference {
                    room: room.into(),
                    water,
                },
                Awaiting::Other,
            );
            return;
        } else {
            match key {
                "ha-announce" => access.announce = on,
                "ha-control" => access.control = on,
                "ha-values" => access.values = on,
                "ha-water" => shown.water = text.parse().unwrap_or_default(),
                "ha-add" => {
                    let mut id = "room".to_owned();
                    for n in 2..=65 {
                        if access.sources.iter().all(|item| item.id != id) {
                            break;
                        }
                        id = format!("value-{n}");
                    }
                    shown.editing = Some(RemoteValue {
                        id,
                        name: tr("Room temperature"),
                        unit: Unit::Celsius,
                        min_hundredths: -2000,
                        max_hundredths: 6000,
                        age: 90,
                    });
                }
                "ha-cancel" => shown.editing = None,
                "ha-save" => {
                    if let Some(item) = &shown.editing {
                        if !item.valid()
                            || !access.sources.iter().any(|source| source.id == item.id)
                                && access.sources.len() >= 64
                        {
                            self.problem(&tr("Check the value ID, name and limits. Use letters, numbers and hyphens for the ID."));
                            return;
                        }
                        access.sources.retain(|source| source.id != item.id);
                        access.sources.push(item.clone());
                        shown.editing = None;
                    }
                }
                "ha-on" => switches.on = on,
                "ha-other-networks" => switches.other_networks = on,
                "ha-name" => switches.name = clean_name(text),
                _ => {
                    let Some(item) = shown.editing.as_mut() else {
                        return;
                    };
                    match key {
                        "ha-source-id" => item.id = text.trim().to_owned(),
                        "ha-source-name" => item.name = clean_name(text),
                        "ha-source-unit" => {
                            item.unit = text
                                .parse::<usize>()
                                .ok()
                                .and_then(|i| Unit::ALL.get(i))
                                .copied()
                                .unwrap_or_default()
                        }
                        "ha-low" => {
                            item.min_hundredths = text.parse().unwrap_or(item.min_hundredths)
                        }
                        "ha-high" => {
                            item.max_hundredths = text.parse().unwrap_or(item.max_hundredths)
                        }
                        "ha-age" => item.age = text.parse().unwrap_or(item.age),
                        _ => return,
                    }
                }
            }
        }
        if switches == self.play.home_assistant.switches {
            self.refresh_home_assistant();
            return;
        }
        if !switches.on {
            self.hide_pairing();
        }
        self.play.home_assistant.switches = switches.clone();
        self.send(
            Request::SetHomeAssistant { settings: switches },
            Awaiting::HomeAssistant,
        );
        self.refresh_home_assistant();
    }

    pub(super) fn new_home_assistant_key(&mut self) {
        self.hide_pairing();
        self.send(Request::NewHomeAssistantKey, Awaiting::Other);
    }

    pub(super) fn ask_pairing(&mut self, given: PairingUse) {
        if self.play.home_assistant.asked.is_some() {
            return;
        }
        if given == PairingUse::Show
            && self
                .window
                .upgrade()
                .is_some_and(|window| window.global::<crate::Play>().get_home_assistant_shown())
        {
            self.hide_pairing();
            return;
        }
        if self.backend.is_none() {
            return;
        }
        self.play.home_assistant.asked = Some(given);
        self.set_pairing_waiting(true);
        self.send(Request::HomeAssistantPairing, Awaiting::Pairing);
    }

    pub(super) fn pairing_arrived(&mut self, pairing: &str) {
        let Some(given) = self.play.home_assistant.asked.take() else {
            return;
        };
        self.set_pairing_waiting(false);
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let play = window.global::<crate::Play>();
        // Keep the full string for Show. Only the clipboard selection changes.
        let start = if given == PairingUse::CopyKey {
            let Some((prefix, _)) = pairing.rsplit_once(':').filter(|(_, key)| {
                key.len() == 32 && key.bytes().all(|byte| byte.is_ascii_hexdigit())
            }) else {
                self.problem(&tr("Cannot find the key in the pairing string."));
                return;
            };
            prefix.len() + 1
        } else {
            0
        };
        play.set_home_assistant_pairing(pairing.into());
        if given == PairingUse::Show {
            play.set_home_assistant_shown(true);
        } else {
            play.set_home_assistant_copy_start(start as i32);
            play.set_home_assistant_copies(play.get_home_assistant_copies().wrapping_add(1));
        }
        let weak = window.as_weak();
        self.play
            .home_assistant
            .hide
            .start(slint::TimerMode::SingleShot, SHOWN_FOR, move || {
                if let Some(window) = weak.upgrade() {
                    let play = window.global::<crate::Play>();
                    play.set_home_assistant_shown(false);
                    play.set_home_assistant_pairing(SharedString::new());
                }
            });
    }

    pub(super) fn pairing_settled(&mut self) {
        self.play.home_assistant.asked = None;
        self.set_pairing_waiting(false);
    }

    pub(super) fn pairing_copied(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let play = window.global::<crate::Play>();
        if !play.get_home_assistant_shown() {
            play.set_home_assistant_pairing(SharedString::new());
            self.play.home_assistant.hide.stop();
        }
        if play.get_home_assistant_copy_start() > 0 {
            self.show_notice_text(
                NOTICE_KEY_COPIED,
                &tr("Paste the key in Home Assistant. Keep it private."),
            );
        } else {
            self.show_notice_text(
                NOTICE_COPIED,
                &tr("Paste it in Home Assistant when it adds Coldplate."),
            );
        }
    }

    pub(super) fn hide_pairing(&self) {
        self.play.home_assistant.hide.stop();
        if let Some(window) = self.window.upgrade() {
            let play = window.global::<crate::Play>();
            play.set_home_assistant_shown(false);
            play.set_home_assistant_pairing(SharedString::new());
        }
    }

    fn set_pairing_waiting(&self, waiting: bool) {
        if let Some(window) = self.window.upgrade() {
            window
                .global::<crate::Play>()
                .set_home_assistant_waiting(waiting);
        }
    }

    pub(super) fn refresh_home_assistant(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let play = window.global::<crate::Play>();
        let shown = &self.play.home_assistant;
        let switches = &shown.switches;
        let on = switches.on;
        let mut rows = vec![
            switch_row("ha-on", &tr("Answer Home Assistant in this network"), on),
            note_row(&tr("Needs the Coldplate integration in Home Assistant.")),
        ];
        if on {
            rows.push(with_help(
                switch_row(
                    "ha-other-networks",
                    &tr("Answer Home Assistant in other private networks too"),
                    switches.other_networks,
                ),
                &tr("Such as another VLAN or a VPN."),
            ));
            rows.push(with_help(
                PropRow {
                    maximum: LONGEST_NAME as i32,
                    ..text_row("ha-name", &tr("Name in Home Assistant"), &switches.name)
                },
                &tr("Left empty, Home Assistant shows \u{201c}Coldplate\u{201d}."),
            ));
        }
        if shown.controls {
            let access = &switches.access;
            if on {
                rows.push(switch_row(
                    "ha-announce",
                    &tr("Announce Coldplate on this network"),
                    access.announce,
                ));
                if access.announce {
                    rows.push(note_row(&tr(
                        "Discovery uses UDP port 5353. Open it only on the local network.",
                    )));
                }
            }
            let selecting =
                on && (access.control || !access.profiles.is_empty() || !access.inputs.is_empty());
            let granted = access.control
                || access.values
                || !access.profiles.is_empty()
                || !access.inputs.is_empty();
            if on || granted {
                rows.push(heading_row(&tr("Permissions")));
                rows.push(note_row(&tr("Anyone with the pairing key can use these permissions. Make a new key if anyone else has it.")));
            }
            if on || access.control {
                rows.push(switch_row(
                    "ha-control",
                    &tr("Allow changes to selected profiles and inputs"),
                    access.control,
                ));
            }
            if on || access.values {
                rows.push(switch_row(
                    "ha-values",
                    &tr("Accept readings from Home Assistant"),
                    access.values,
                ));
            }
            let profiles: Vec<_> = (1u8..)
                .zip(&self.play.profiles.profiles)
                .filter(|(n, _)| access.profiles.contains(n) || selecting)
                .collect();
            if !profiles.is_empty() {
                rows.push(heading_row(&tr("Global Profiles")));
                if self.play.profiles.automatic {
                    rows.push(note_row(&tr(
                        "The rules choose the global profile while they switch profiles.",
                    )));
                }
            }
            for (n, profile) in profiles {
                rows.push(switch_row(
                    &format!("ha-profile-{n}"),
                    &trf("Profile {0}  {1}", &[&n, &profile.name]),
                    access.profiles.contains(&n),
                ));
            }
            let inputs: Vec<_> = self
                .play
                .inputs
                .iter()
                .filter(|input| input.active)
                .filter(|input| access.inputs.contains(&input.id) || selecting)
                .collect();
            if !inputs.is_empty() {
                rows.push(heading_row(&tr("Input Values")));
                rows.push(note_row(&tr(
                    "Changes stay in effect until the value is changed again.",
                )));
            }
            for input in inputs {
                let marked = access.inputs.contains(&input.id);
                rows.push(switch_row(
                    &format!("ha-input-{}", input.id),
                    &input.name,
                    marked,
                ));
                if marked {
                    rows.push(button_row(
                        &format!("ha-reset-{}", input.id),
                        &trf("Return {0} to its startup value", &[&input.name]),
                    ));
                }
            }
            if access.values || !access.sources.is_empty() || shown.editing.is_some() {
                rows.push(heading_row(&tr("Values from Home Assistant")));
                rows.push(note_row(&tr("When a reading expires, Coldplate stops using it. Check the fallback power before linking a fan.")));
                for source in &access.sources {
                    let range = format!(
                        "{}\u{a0}{}",
                        source.max_hundredths as f64 / 100.0,
                        source.unit.symbol()
                    );
                    rows.push(value_row(
                        &format!("ha-edit-{}", source.id),
                        &source.name,
                        // i18n: a reading from Home Assistant: {0} is its lowest value, {1} its highest value with the unit
                        &trf(
                            "{0} to {1}, expires after {2} s",
                            &[&(source.min_hundredths as f64 / 100.0), &range, &source.age],
                        ),
                    ));
                }
                if let Some(item) = &shown.editing {
                    if !access.sources.iter().any(|s| s.id == item.id) {
                        rows.push(text_row("ha-source-id", &tr("Value ID"), &item.id));
                    } else {
                        rows.push(note_row(&trf("Value ID: {0}", &[&item.id])));
                    }
                    rows.push(text_row("ha-source-name", &tr("Name"), &item.name));
                    let units: Vec<_> = Unit::ALL.iter().map(|u| u.name()).collect();
                    rows.push(choice_row(
                        "ha-source-unit",
                        &tr("Unit"),
                        &units,
                        Unit::ALL
                            .iter()
                            .position(|u| *u == item.unit)
                            .unwrap_or_default(),
                    ));
                    rows.push(number_row(
                        "ha-low",
                        &tr("Lowest value"),
                        item.min_hundredths as f64 / 100.0,
                        100,
                        2,
                        (-1e7, 1e7),
                    ));
                    rows.push(number_row(
                        "ha-high",
                        &tr("Highest value"),
                        item.max_hundredths as f64 / 100.0,
                        100,
                        2,
                        (-1e7, 1e7),
                    ));
                    rows.push(number_row(
                        "ha-age",
                        &tr("Seconds until the reading expires"),
                        f64::from(item.age),
                        1,
                        0,
                        (1.0, 600.0),
                    ));
                    rows.push(button_row("ha-save", &tr("Save")));
                    rows.push(button_row("ha-cancel", &tr("Cancel")));
                    if access.sources.iter().any(|s| s.id == item.id) {
                        rows.push(button_row(
                            &format!("ha-remove-{}", item.id),
                            &trf("Remove {0}", &[&item.name]),
                        ));
                    }
                } else if access.sources.len() < 64 {
                    rows.push(button_row("ha-add", &tr("Add a Reading")));
                }
                if access.sources.iter().any(|s| s.unit == Unit::Celsius)
                    && !self.play.sensors.iter().any(|s| s.id == "water-minus-room")
                {
                    rows.push(choice_row(
                        "ha-water",
                        &tr("Water temperature sensor on the OCTO"),
                        &["1", "2", "3", "4"],
                        shown.water,
                    ));
                    for source in access.sources.iter().filter(|s| s.unit == Unit::Celsius) {
                        rows.push(button_row(
                            &format!("ha-delta-{}", source.id),
                            &trf("Make Water minus room using {0}", &[&source.name]),
                        ));
                    }
                }
            }
            for message in &switches.activity {
                rows.push(note_row(message));
            }
        }
        sync_props(&self.play.home_assistant_settings, rows);
        let heard = match (shown.heard, &shown.heard_from) {
            // i18n: {0} is a date and time, {1} the network address Home Assistant asked from
            (Some(time), Some(from)) => trf("{0}, from {1}", &[&super::time_text(time), from]),
            (Some(time), None) => super::time_text(time),
            // i18n: Home Assistant has not asked Coldplate for anything yet
            (None, _) => tr("not yet"),
        };
        let problem = shown
            .problem
            .as_ref()
            // i18n: {0} is what went wrong
            .map(|problem| trf("Coldplate cannot answer Home Assistant: {0}", &[problem]));
        play.set_home_assistant_on(shown.listening());
        play.set_home_assistant_addresses(shown.addresses.join(", ").into());
        let port = match shown.port {
            0 => self.play.service.web.port,
            port => port,
        };
        play.set_home_assistant_port(port.to_string().into());
        play.set_home_assistant_problem(problem.unwrap_or_default().into());
        play.set_home_assistant_public(shown.public);
        play.set_home_assistant_heard(heard.into());
    }
}
