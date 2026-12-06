use coldplate_engine::guard::lowered_power;
use coldplate_proto::octo::Backup;
use slint::ComponentHandle;

use super::alarms::risk_lines;
use super::{Controller, time_text};
use crate::{ImportOffer, Octo};

fn created_text(time: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(time.trim())
        .ok()
        .and_then(|time| u64::try_from(time.timestamp()).ok())
        .map_or_else(|| time.to_string(), time_text)
}

impl Controller {
    pub fn offer_import(&mut self, backup: Backup) {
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
        let alarms = self.confirmed.as_ref().map_or_else(String::new, |now| {
            risk_lines(&self.alarm_risks(now, &backup.settings))
        });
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
        self.import_offer = Some(backup);
        let octo = window.global::<Octo>();
        octo.set_import_offer(offer);
        octo.set_import_offered(true);
    }

    pub(super) fn refresh_import_offer(&mut self) {
        if let Some(backup) = self.import_offer.take() {
            self.offer_import(backup);
        }
    }

    pub(super) fn confirm_import(&mut self, alarms_shown: bool) {
        let Some(backup) = self.import_offer.take() else {
            self.close_import();
            return;
        };
        if !alarms_shown
            && let Some(now) = &self.confirmed
            && !self.alarm_risks(now, &backup.settings).is_empty()
        {
            self.offer_import(backup);
            if let Some(window) = self.window.upgrade() {
                window.global::<Octo>().set_import_asking(true);
            }
            return;
        }
        self.close_import();
        self.restore(&backup.settings, backup.names.as_ref());
    }

    pub(super) fn cancel_import(&mut self) {
        self.import_offer = None;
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
