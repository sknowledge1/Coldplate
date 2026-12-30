use coldplate_engine::guard::{import_floors, lowered_power, unseen_floor};
use coldplate_engine::profiles::moves_to;
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::octo::{Alarm, Change, Review};
use coldplate_ipc::{PumpFloor, Request, hex};
use coldplate_proto::octo::{Backup, OVERRIDE_CHANNELS, Override, Settings, Status};
use slint::ComponentHandle;

use super::alarms::risk_lines;
use super::{Awaiting, Controller, time_text};
use crate::{ImportOffer, Octo};

pub(super) struct ImportReview {
    current: Review,
    alarms: Vec<Alarm>,
    floors: Vec<PumpFloor>,
    unexplained: bool,
}

fn created_text(time: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(time.trim())
        .ok()
        .and_then(|time| u64::try_from(time.timestamp()).ok())
        .map_or_else(|| time.to_string(), time_text)
}

impl Controller {
    pub(super) fn reviewed(&self) -> Option<Review> {
        if !self.pending.is_empty() || self.settings_in_flight != 0 || self.names_in_flight != 0 {
            return None;
        }
        Some(Review::new(
            self.device.as_ref()?,
            self.confirmed.as_ref()?,
            self.names_confirmed.as_ref()?,
        ))
    }

    pub fn offer_import(&mut self, backup: Backup) {
        self.offer(backup, None);
    }

    fn offer(&mut self, backup: Backup, undoes: Option<Settings>) {
        if self.awaiting.iter().any(|a| matches!(a, Awaiting::Import)) {
            return;
        }
        if !self.can_import {
            self.problem(&tr("This service cannot check settings and names together. Update and restart the Coldplate service before importing."));
            return;
        }
        self.import_offer = Some(backup);
        self.undoes_switch = undoes;
        self.send_pending();
        self.refresh_import_offer();
    }

    pub(super) fn refresh_import_offer(&mut self) {
        if self.awaiting.iter().any(|a| matches!(a, Awaiting::Import)) {
            return;
        }
        if self.undoes_switch.is_some() && self.undoes_switch != self.confirmed {
            self.cancel_import();
            self.problem(&tr(
                "These settings can no longer be put back: the OCTO's settings have changed since.",
            ));
            return;
        }
        let Some(backup) = &self.import_offer else {
            return;
        };
        self.close_import();
        self.import_review = None;
        let (Some(current), Some(now), Some(names)) =
            (self.reviewed(), &self.confirmed, &self.names_confirmed)
        else {
            return;
        };
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let other_device = current.device.serial != backup.serial;
        let other_firmware = current.device.firmware != backup.firmware
            && matches!(
                coldplate_proto::versions::of_firmware(backup.firmware),
                coldplate_proto::versions::Look::Running(_)
            );
        let floors = import_floors(now, &backup.settings, &self.held_overrides());
        let lowers = lowered_power(&floors, names);
        let risks = self.alarm_risks(now, &backup.settings);
        let unexplained = now
            .unexplained_differences(&backup.settings)
            .into_iter()
            .map(|offset| {
                format!(
                    "{offset:#05X}   {:02X} → {:02X}",
                    now.as_report()[offset],
                    backup.settings.as_report()[offset]
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let offer = ImportOffer {
            title: backup.title.as_str().into(),
            comment: backup.comment.as_str().into(),
            created: created_text(&backup.time).into(),
            serial: backup.serial.as_str().into(),
            firmware: backup.firmware.to_string().into(),
            made_with: backup.made_with_text().into(),
            other_device,
            other_firmware,
            keeps_names: backup.names.is_none(),
            moves_to: moves_to(now, &backup.settings).unwrap_or(0).into(),
            lowers: lowers.join("\n").into(),
            alarms: risk_lines(&risks).into(),
            target: current.device.serial.as_str().into(),
            unexplained: unexplained.as_str().into(),
        };
        self.import_review = Some(ImportReview {
            current,
            alarms: risks.iter().map(Alarm::from).collect(),
            floors,
            unexplained: !unexplained.is_empty(),
        });
        let octo = window.global::<Octo>();
        octo.set_import_offer(offer);
        octo.set_import_offered(true);
    }

    fn held_overrides(&self) -> [Override; OVERRIDE_CHANNELS] {
        self.latest().map(Status::overrides).unwrap_or_default()
    }

    pub(super) fn confirm_import(&mut self, risks_shown: bool) {
        let Some(review) = self.reviewed() else {
            self.send_pending();
            self.refresh_import_offer();
            return;
        };
        let (Some(backup), Some(now), Some(shown)) =
            (&self.import_offer, &self.confirmed, &self.import_review)
        else {
            return;
        };
        if review != shown.current {
            self.refresh_import_offer();
            return;
        }
        let risks = self.alarm_risks(now, &backup.settings);
        let floors = import_floors(now, &backup.settings, &self.held_overrides());
        let unseen = unseen_floor(&shown.floors, &floors);
        let lower = unseen || !shown.floors.is_empty();
        let needs_confirmation = lower || shown.unexplained || !risks.is_empty();
        if unseen
            || risks
                .iter()
                .map(Alarm::from)
                .ne(shown.alarms.iter().cloned())
            || (!risks_shown && needs_confirmation)
        {
            self.refresh_import_offer();
            if let Some(window) = self.window.upgrade() {
                window
                    .global::<Octo>()
                    .set_import_asking(needs_confirmation);
            }
            return;
        }
        let change = Change::Import {
            settings: hex::encode(backup.settings.as_report()),
            names: backup
                .names
                .as_ref()
                .map(|names| hex::encode(names.as_report())),
            lower,
            floors: shown.floors.clone(),
            alarms: shown.alarms.clone(),
        };
        self.close_import();
        self.send(
            Request::ApplyOcto {
                review: Box::new(review),
                change,
            },
            Awaiting::Import,
        );
    }

    pub(super) fn undo_switch(&mut self) {
        let (Some(replaced), Some(device)) = (&self.replaced, &self.device) else {
            return;
        };
        let Some(settings) = hex::decode(&replaced.report)
            .and_then(|report| coldplate_proto::octo::Settings::from_report(&report).ok())
        else {
            return;
        };
        let backup = Backup {
            serial: device.serial.clone(),
            firmware: device.firmware,
            time: String::new(),
            // i18n: the title of settings that a profile switch replaced; {0} is the number of a device profile
            title: trf(
                "Settings that were not saved in profile {0}",
                &[&replaced.profile],
            ),
            comment: String::new(),
            made_with: String::new(),
            settings,
            names: None,
        };
        self.offer(backup, self.confirmed.clone());
        self.confirm_import(false);
    }

    pub(super) fn retry_save(&mut self) {
        let Some(review) = self.reviewed() else {
            self.problem(&tr(
                "Wait for the OCTO's settings and names before retrying the save.",
            ));
            return;
        };
        self.send(
            Request::ApplyOcto {
                review: Box::new(review),
                change: Change::RetrySave,
            },
            Awaiting::Other,
        );
    }

    pub(super) fn cancel_import(&mut self) {
        self.import_offer = None;
        self.undoes_switch = None;
        self.import_review = None;
        self.close_import();
    }

    fn close_import(&self) {
        if let Some(window) = self.window.upgrade() {
            let octo = window.global::<Octo>();
            octo.set_import_offered(false);
            octo.set_import_asking(false);
        }
    }
}
