use coldplate_engine::guard::lowered;
use coldplate_ipc::i18n::trf;
use coldplate_proto::octo::{Backup, Fan, NameSlot, Names, Settings};
use slint::ComponentHandle;

use super::alarms::risk_lines;
use super::{Controller, time_text};
use crate::{ImportOffer, Octo};

pub fn lowered_power(now: &Settings, backup: &Settings, names: &Names) -> Vec<String> {
    let percent = |raw: i32| format!("{:.0} %", f64::from(raw) / 100.0);
    Fan::all()
        .filter_map(|fan| {
            let (after, before) = lowered(backup, now, fan)?;
            // i18n: {0} is the name of a fan or the pump; {1} and {2} are powers in percent: the least the backup lets it get, and the least it gets now
            Some(trf(
                "{0}: can go down to {1} (now at least {2})",
                &[
                    &names.get(NameSlot::Fan(fan)),
                    &percent(after),
                    &percent(before),
                ],
            ))
        })
        .collect()
}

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

#[cfg(test)]
mod tests {
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::octo::{
        CurvePoint, FanMode, NAMES_REPORT_ID, NAMES_REPORT_LEN, SETTINGS_REPORT_ID,
        SETTINGS_REPORT_LEN, Setting,
    };

    use super::*;

    #[test]
    fn a_backup_that_puts_a_preset_pump_on_a_low_curve_is_named() {
        let mut report = vec![0u8; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[2] = 2;
        seal_report(&mut report);
        let mut now = Settings::from_report(&report).unwrap();
        let pump = Fan::from_number(7).unwrap();
        for settings in [&mut now] {
            settings.set(Setting::MinimumPower(pump), 300).unwrap();
            settings.set(Setting::MaximumPower(pump), 10_000).unwrap();
            settings.set(Setting::FallbackPower(pump), 10_000).unwrap();
            settings.set(Setting::PowerPreset(pump), 3000).unwrap();
            for point in CurvePoint::all() {
                settings.set(Setting::CurvePower(pump, point), 500).unwrap();
            }
        }
        let mut backup = now.clone();
        backup.set_mode(pump, FanMode::Curve).unwrap();
        let mut names = vec![0u8; NAMES_REPORT_LEN];
        names[0] = NAMES_REPORT_ID;
        seal_report(&mut names);
        let names = Names::from_report(&names).unwrap();

        assert!(lowered_power(&now, &now, &names).is_empty());
        let lines = lowered_power(&now, &backup, &names);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(
            lines[0].ends_with("can go down to 0 % (now at least 30 %)"),
            "{lines:?}"
        );
    }
}
