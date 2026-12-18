use coldplate_engine::guard::lowered_power;
use coldplate_ipc::i18n::tr;
use coldplate_ipc::octo::{Alarm, Change, Review};
use coldplate_ipc::{Request, hex};
use coldplate_proto::octo::Backup;
use slint::ComponentHandle;

use super::alarms::risk_lines;
use super::{Awaiting, Controller, time_text};
use crate::{ImportOffer, Octo};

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
        if self.awaiting.iter().any(|a| matches!(a, Awaiting::Import)) {
            return;
        }
        if !self.can_import {
            self.problem(&tr("This service cannot check settings and names together. Update and restart the Coldplate service before importing."));
            return;
        }
        self.import_offer = Some(backup);
        self.send_pending();
        self.refresh_import_offer();
    }

    pub(super) fn refresh_import_offer(&mut self) {
        if self.awaiting.iter().any(|a| matches!(a, Awaiting::Import)) {
            return;
        }
        let Some(backup) = &self.import_offer else {
            return;
        };
        self.close_import();
        if self.reviewed().is_none() {
            return;
        }
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let other_device = self
            .device
            .as_ref()
            .is_some_and(|device| device.serial != backup.serial);
        let other_firmware = self.device.as_ref().is_some_and(|device| {
            device.firmware != backup.firmware
                && matches!(
                    coldplate_proto::versions::of_firmware(backup.firmware),
                    coldplate_proto::versions::Look::Running(_)
                )
        });
        let lowers = match (&self.confirmed, &self.names) {
            (Some(now), Some(names)) => lowered_power(now, &backup.settings, names),
            _ => Vec::new(),
        };
        let risks = self
            .confirmed
            .as_ref()
            .map_or_else(Vec::new, |now| self.alarm_risks(now, &backup.settings));
        self.import_alarms = risks.iter().map(Alarm::from).collect();
        let alarms = risk_lines(&risks);
        let offer = ImportOffer {
            title: backup.title.as_str().into(),
            comment: backup.comment.as_str().into(),
            created: created_text(&backup.time).into(),
            serial: backup.serial.as_str().into(),
            firmware: backup.firmware.to_string().into(),
            made_with: backup.made_with_text().into(),
            other_device,
            other_firmware,
            lowers: lowers.join("\n").into(),
            alarms: alarms.into(),
        };
        let octo = window.global::<Octo>();
        octo.set_import_offer(offer);
        octo.set_import_offered(true);
    }

    pub(super) fn confirm_import(&mut self, risks_shown: bool) {
        let Some(review) = self.reviewed() else {
            self.send_pending();
            self.refresh_import_offer();
            return;
        };
        let (Some(backup), Some(now)) = (&self.import_offer, &self.confirmed) else {
            return;
        };
        let risks = self.alarm_risks(now, &backup.settings);
        if risks
            .iter()
            .map(Alarm::from)
            .ne(self.import_alarms.iter().cloned())
            || (!risks_shown && !risks.is_empty())
        {
            self.refresh_import_offer();
            if let Some(window) = self.window.upgrade() {
                window.global::<Octo>().set_import_asking(true);
            }
            return;
        }
        let change = Change::Import {
            settings: hex::encode(backup.settings.as_report()),
            names: backup
                .names
                .as_ref()
                .map(|names| hex::encode(names.as_report())),
            lower: risks_shown,
            alarms: self.import_alarms.clone(),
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
        self.import_alarms.clear();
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
