use std::time::Duration;

use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{HomeAssistantSwitches, Request};
use slint::{ComponentHandle as _, SharedString};

use super::props::{note_row, switch_row, sync_props, text_row};
use super::{Awaiting, Controller};
use crate::PropRow;

const SHOWN_FOR: Duration = Duration::from_secs(60);
const LONGEST_NAME: usize = 60;
pub(super) const NOTICE_COPIED: i32 = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PairingUse {
    Copy,
    Show,
}

#[derive(Default)]
pub struct HomeAssistantShown {
    pub offered: bool,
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
        match key {
            "ha-on" => switches.on = on,
            "ha-other-networks" => switches.other_networks = on,
            "ha-name" => switches.name = clean_name(text),
            _ => return,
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
        play.set_home_assistant_pairing(pairing.into());
        if given == PairingUse::Show {
            play.set_home_assistant_shown(true);
        } else {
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
        self.show_notice_text(
            NOTICE_COPIED,
            &tr("Paste it in Home Assistant when it adds Coldplate."),
        );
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
        let rows = vec![
            switch_row(
                "ha-on",
                &tr("Answer Home Assistant in this network"),
                switches.on,
            ),
            switch_row(
                "ha-other-networks",
                &tr("Answer Home Assistant in other private networks too"),
                switches.other_networks,
            ),
            note_row(&tr(
                "Off, Home Assistant is answered only from the networks this computer is in. On, from \
                 every private address too, such as another VLAN or a VPN.",
            )),
            PropRow {
                maximum: LONGEST_NAME as i32,
                ..text_row("ha-name", &tr("Name in Home Assistant"), &switches.name)
            },
            note_row(&tr(
                "Left empty, Home Assistant shows \u{201c}Coldplate\u{201d}.",
            )),
        ];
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
        play.set_home_assistant_made(
            shown
                .key_made
                .map(super::time_text)
                .unwrap_or_default()
                .into(),
        );
        play.set_home_assistant_heard(heard.into());
    }
}
