use std::rc::Rc;

use coldplate_ipc::i18n::tr;
use coldplate_ipc::{OctoChoice, OctoRemoval, OverrideReset, ProblemKind, Request};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use super::data::Deletion;
use super::{Awaiting, Controller, access_denied, sync};
use crate::Octo;

pub(super) struct OctoMemory {
    understood: bool,
    switch_open: bool,
    separate: bool,
    choice: Option<OctoChoice>,
    asking: Option<Asking>,
    sent: bool,
    offers: Rc<VecModel<SharedString>>,
}

struct Asking {
    serial: String,
    replacing: Option<String>,
    review: Option<String>,
    reset: Option<String>,
    connection: u64,
}

impl OctoMemory {
    pub(super) fn install(octo: &Octo<'_>) -> Self {
        let offers: Rc<VecModel<SharedString>> = Rc::default();
        octo.set_octo_offers(ModelRc::from(offers.clone()));
        Self {
            understood: false,
            switch_open: false,
            separate: false,
            choice: None,
            asking: None,
            sent: false,
            offers,
        }
    }
}

fn stale_text() -> String {
    tr(
        "The OCTO selection or connection changed. Nothing was chosen. \
         Check the Service page and choose again.",
    )
}

impl Controller {
    pub(super) fn octo_memory_understood(&mut self, protocol: u32) {
        self.octo_memory.understood = protocol >= coldplate_ipc::OCTO_MEMORY_SINCE;
        self.octo_memory.separate = protocol >= coldplate_ipc::OCTO_INSTANCE_SINCE;
        self.octo_memory.switch_open = protocol >= coldplate_ipc::OCTO_OPEN_SWITCH_SINCE;
        if !self.octo_memory.understood {
            self.octo_memory.choice = None;
        }
        self.refresh_octo_memory();
    }

    pub(super) fn octo_choice_arrived(&mut self, choice: Option<OctoChoice>) {
        self.octo_memory.choice = choice.filter(|_| self.octo_memory.understood);
        self.refresh_octo_memory();
    }

    pub(super) fn forget_octo_memory(&mut self) {
        let memory = &mut self.octo_memory;
        memory.understood = false;
        memory.switch_open = false;
        memory.choice = None;
        memory.asking = None;
        memory.sent = false;
        self.refresh_octo_memory();
    }

    pub(super) fn octo_choice_answered(&mut self) {
        self.octo_memory.sent = false;
        self.refresh_octo_memory();
    }

    fn octo_absent(&self) -> bool {
        self.got_device_event && self.device.is_none()
    }

    fn octo_reset(&self) -> Option<&OverrideReset> {
        let memory = &self.octo_memory;
        let open = self.device.as_ref()?;
        memory
            .choice
            .as_ref()?
            .reset
            .as_ref()
            .filter(|reset| memory.switch_open && reset.octo == open.serial)
    }

    fn octo_offers(&self) -> Vec<String> {
        let memory = &self.octo_memory;
        let Some(choice) = memory.choice.as_ref() else {
            return Vec::new();
        };
        if !memory.understood
            || choice.fixed
            || !(self.octo_absent() || self.octo_reset().is_some())
            || self.octo_connection.is_none()
        {
            return Vec::new();
        }
        let open = self.device.as_ref().map(|device| device.serial.as_str());
        let mut offers: Vec<String> = Vec::new();
        for device in &self.seen {
            if device.product == coldplate_proto::octo::USB_PRODUCT_ID
                && coldplate_proto::octo::valid_serial(&device.serial)
                && (choice.needs_choice
                    || choice.selected.as_deref() != Some(device.serial.as_str()))
                && open != Some(device.serial.as_str())
                && !offers.contains(&device.serial)
            {
                offers.push(device.serial.clone());
            }
        }
        offers
    }

    fn still_asked(&self, asking: &Asking, offers: &[String]) -> bool {
        let memory = &self.octo_memory;
        memory.understood
            && !memory.sent
            && memory.choice.as_ref().is_some_and(|choice| {
                !choice.fixed
                    && choice.selected == asking.replacing
                    && choice.review == asking.review
            })
            && self.octo_reset().map(|reset| &reset.code) == asking.reset.as_ref()
            && self.octo_connection == Some(asking.connection)
            && offers.contains(&asking.serial)
    }

    pub(super) fn refresh_octo_memory(&mut self) {
        let offers = self.octo_offers();
        let stale = self
            .octo_memory
            .asking
            .as_ref()
            .is_some_and(|asking| !self.still_asked(asking, &offers));
        if stale {
            self.octo_memory.asking = None;
            self.problem(&stale_text());
        }
        self.refresh_unplugged();
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let octo = window.global::<Octo>();
        let absent = self.octo_absent();
        let memory = &self.octo_memory;
        let choice = memory.choice.as_ref().filter(|_| memory.understood);
        let awaited = choice
            .filter(|choice| absent && !choice.needs_choice)
            .and_then(|choice| choice.selected.as_deref())
            .unwrap_or_default();
        octo.set_awaited_serial(awaited.into());
        octo.set_chosen_by_start(choice.is_some_and(|choice| choice.fixed));
        octo.set_choice_unsaved(choice.is_some_and(|choice| choice.unsaved));
        octo.set_choice_overrides(
            choice
                .map(OctoChoice::overrides_note)
                .unwrap_or_default()
                .into(),
        );
        octo.set_must_choose(absent && choice.is_some_and(|choice| choice.needs_choice));
        octo.set_octo_offer_sent(memory.sent);
        octo.set_can_open_separately(self.can_open_separately());
        octo.set_running_separately(
            choice
                .map(|choice| choice.separate.join(", "))
                .unwrap_or_default()
                .into(),
        );
        let asking = memory.asking.as_ref();
        octo.set_choosing(asking.map_or("", |asking| asking.serial.as_str()).into());
        let instead_of = asking
            .and_then(|asking| {
                asking
                    .replacing
                    .as_deref()
                    .filter(|old| *old != asking.serial)
            })
            .unwrap_or_default();
        octo.set_choosing_instead_of(instead_of.into());
        let reset = asking.and(self.octo_reset());
        octo.set_choosing_reset(
            reset
                .map(|reset| reset.preview().join("\n\n"))
                .unwrap_or_default()
                .into(),
        );
        octo.set_choosing_reset_pumps(reset.is_some_and(OverrideReset::warns));
        octo.set_reset_result_warning(choice.is_some_and(|choice| choice.reset_unconfirmed));
        octo.set_reset_result(
            choice
                .map(|choice| choice.reset_result.as_str())
                .unwrap_or_default()
                .into(),
        );
        sync(
            &memory.offers,
            offers.into_iter().map(SharedString::from).collect(),
        );
    }

    pub(super) fn refresh_unplugged(&mut self) {
        let is_octo = |device: &coldplate_ipc::SeenDevice| {
            device.product == coldplate_proto::octo::USB_PRODUCT_ID
        };
        if self.play.ui.device_removed && (self.device.is_some() || self.seen.iter().any(is_octo)) {
            self.play.ui.device_removed = false;
            self.save_ui();
        }
        let ui = &self.play.ui;
        let removed = ui.device_removed;
        let chosen = self
            .octo_memory
            .choice
            .as_ref()
            .and_then(|choice| choice.selected.as_ref());
        let away = self.octo_absent()
            && !removed
            && !ui.known_serial.is_empty()
            && chosen.is_none_or(|chosen| *chosen == ui.known_serial);
        let unplugged =
            away && self.device_problem.as_ref().is_some_and(|(reason, kind)| {
                *kind == ProblemKind::Other && !access_denied(reason)
            }) && !self.seen.iter().any(|device| {
                is_octo(device) && (device.serial.is_empty() || device.serial == ui.known_serial)
            });
        if let Some(window) = self.window.upgrade() {
            let octo = window.global::<Octo>();
            octo.set_unplugged(unplugged);
            octo.set_can_delete_unplugged(self.protocol >= coldplate_ipc::OCTO_REMOVE_SINCE);
            octo.set_removed(removed);
            if unplugged {
                octo.set_serial(self.play.ui.known_serial.as_str().into());
            }
        }
        if self.device.is_none() {
            let other = self
                .seen
                .iter()
                .any(|device| is_octo(device) && device.serial != self.play.ui.known_serial);
            let listed = if unplugged || (away && !other) {
                self.play.ui.known_description.clone()
            } else {
                String::new()
            };
            self.list_description(&listed);
        }
    }

    fn is_unplugged(&self) -> bool {
        self.window
            .upgrade()
            .is_some_and(|window| window.global::<Octo>().get_unplugged())
    }

    pub(super) fn remove_unplugged(&mut self) {
        if !self.is_unplugged() {
            return;
        }
        let serial = self.play.ui.known_serial.clone();
        if self.protocol < coldplate_ipc::OCTO_REMOVE_SINCE {
            self.forget_unplugged(&serial);
            self.problem(&tr(
                "The OCTO is out of the list. The running service is older than this window and cannot delete the description, device profiles and actions, so they stay stored.",
            ));
            return;
        }
        let request = Request::RemoveOcto {
            serial,
            review: None,
        };
        self.send(request, Awaiting::Other);
    }

    pub(super) fn ask_to_remove(&mut self, removal: &OctoRemoval) {
        if !self.is_unplugged() || removal.serial != self.play.ui.known_serial {
            return;
        }
        let (serial, review) = (removal.serial.clone(), removal.review.clone());
        if removal.is_empty() {
            self.delete_octo(serial, review);
        } else {
            self.ask_to_delete(Deletion::Octo { serial, review }, &removal.question());
        }
    }

    pub(super) fn delete_octo(&mut self, serial: String, review: String) {
        if !self.is_unplugged() || serial != self.play.ui.known_serial {
            return;
        }
        let request = Request::RemoveOcto {
            serial: serial.clone(),
            review: Some(review),
        };
        self.send(request, Awaiting::OctoRemoval(serial));
    }

    pub(super) fn forget_unplugged(&mut self, serial: &str) {
        if self.device.is_none() && self.play.ui.known_serial == serial {
            self.play.ui.device_removed = true;
            self.play.ui.known_serial.clear();
            self.play.ui.known_description.clear();
            self.save_ui();
            self.refresh_unplugged();
        }
    }

    pub(super) fn list_own_description(&mut self) {
        if self.device.is_some() {
            let listed = self.description.clone();
            self.list_description(&listed);
        }
    }

    pub(super) fn list_description(&mut self, text: &str) {
        if let Some(window) = self.window.upgrade() {
            window
                .global::<crate::App>()
                .set_device_description(text.trim().into());
        }
    }

    fn can_open_separately(&self) -> bool {
        self.octo_memory.separate
            && self.octo_memory.choice.as_ref().is_some_and(|choice| {
                !choice.fixed
                    && !choice.needs_choice
                    && !choice.unsaved
                    && choice.selected.is_some()
            })
    }

    pub(super) fn open_octo(&mut self, serial: &str) {
        if !self.can_open_separately()
            || self.octo_memory.sent
            || !self.octo_offers().iter().any(|offer| offer == serial)
        {
            self.problem(&stale_text());
            return;
        }
        let launched = std::env::current_exe().and_then(|exe| {
            let mut command = coldplate_ipc::package::own_program(exe);
            if self.demo_telemetry.is_some() {
                command.arg("--demo");
            }
            command
                .args(["--octo-instance", serial, "--page", "fans"])
                .spawn()
        });
        match launched {
            Ok(mut child) => {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
            }
            Err(error) => self.problem(&coldplate_ipc::i18n::trf(
                "Cannot open the other OCTO window: {0}",
                &[&error],
            )),
        }
    }

    pub(super) fn ask_octo_choice(&mut self, serial: &str) {
        let offers = self.octo_offers();
        let (Some(choice), Some(connection)) = (&self.octo_memory.choice, self.octo_connection)
        else {
            self.refresh_octo_memory();
            return;
        };
        let serial = serial.to_owned();
        if self.octo_memory.sent || !offers.contains(&serial) {
            self.refresh_octo_memory();
            return;
        }
        let reset = self.octo_reset().map(|reset| reset.code.clone());
        self.octo_memory.asking = Some(Asking {
            serial,
            replacing: choice.selected.clone(),
            review: choice.review.clone(),
            reset,
            connection,
        });
        self.refresh_octo_memory();
    }

    pub(super) fn confirm_octo_choice(&mut self) {
        let Some(asking) = self.octo_memory.asking.take() else {
            return;
        };
        let offers = self.octo_offers();
        if !self.still_asked(&asking, &offers) {
            self.problem(&stale_text());
            self.refresh_octo_memory();
            return;
        }
        if self.backend.is_some() {
            self.octo_memory.sent = true;
            self.send(
                Request::RememberOcto {
                    serial: asking.serial,
                    replacing: asking.replacing,
                    review: asking.review,
                    connection: asking.connection,
                    reset: asking.reset,
                },
                Awaiting::OctoChoice,
            );
        }
        self.refresh_octo_memory();
    }

    pub(super) fn cancel_octo_choice(&mut self) {
        if self.octo_memory.asking.take().is_some() {
            self.refresh_octo_memory();
        }
    }
}
