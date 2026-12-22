use super::{
    Backup, EffectCopy, EffectSlot, FORMAT, Restore, Settings, SlotChange, Target, changes,
    preview, tr, trf,
};

impl Target {
    pub fn backup(&self, settings: &Settings) -> Result<Vec<u8>, String> {
        serde_json::to_vec_pretty(&Backup {
            format: FORMAT.into(),
            device: self.clone(),
            settings: crate::hex::encode(settings.as_report()),
        })
        .map_err(|e| e.to_string())
    }

    pub fn backup_profile(&self, bytes: &[u8]) -> Option<u8> {
        self.checked_backup(bytes).ok()?.device.profile
    }

    fn checked_backup(&self, bytes: &[u8]) -> Result<Backup, String> {
        let invalid = || tr("Choose a Coldplate QUADRO settings backup with a valid checksum.");
        let backup: Backup = serde_json::from_slice(bytes).map_err(|_| invalid())?;
        if backup.format != FORMAT {
            return Err(invalid());
        }
        if self.demo != backup.device.demo {
            return Err(tr(
                "Use a demo backup in the demo and a device backup on hardware.",
            ));
        }
        if self.serial.is_empty() || self.serial != backup.device.serial {
            return Err(tr(
                "This backup belongs to another QUADRO. Select that controller and try again.",
            ));
        }
        if self.firmware != backup.device.firmware {
            return Err(trf(
                "The backup is for firmware {0}. This QUADRO reports firmware {1}.",
                &[&backup.device.firmware, &self.firmware],
            ));
        }
        Ok(backup)
    }

    fn saved_settings(&self, bytes: &[u8]) -> Result<Settings, String> {
        let backup = self.checked_backup(bytes)?;
        if self.profile != backup.device.profile {
            return Err(tr(
                "The active profile does not match this QUADRO backup. Check the active profile and read the settings again.",
            ));
        }
        let invalid = || tr("Choose a Coldplate QUADRO settings backup with a valid checksum.");
        let report = crate::hex::decode(&backup.settings).ok_or_else(invalid)?;
        Settings::from_report(&report).map_err(|_| invalid())
    }

    pub fn previous_address(&self, bytes: &[u8], current: &Settings) -> Option<Settings> {
        let saved = self.saved_settings(bytes).ok()?;
        let previous = current.with_aquabus_address(saved.aquabus_address())?;
        (previous == saved).then_some(previous)
    }

    pub fn previous_slot(&self, bytes: &[u8], current: &Settings) -> Option<Settings> {
        let saved = self.saved_settings(bytes).ok()?;
        let known = SlotChange::between(current, &saved).is_some()
            || EffectCopy::between(current, &saved).is_some()
            || EffectSlot::between(current, &saved).is_some();
        known.then_some(saved)
    }

    pub fn restore(&self, bytes: &[u8], current: &Settings) -> Result<Restore, String> {
        let saved = self.saved_settings(bytes)?;
        let known = changes(current, &saved);
        let (from, to) = (current.aquabus_address(), saved.aquabus_address());
        let record = |l| (l, current.led(l), saved.led(l));
        Ok(Restore {
            settings: preview(current, &known)?.settings,
            skipped: current.unexplained_differences(&saved).len(),
            address: (from != to).then_some((from, to)),
            lighting: current.kept_lighting(&saved).map(record).collect(),
            unknown: current.unexplained_outside_lighting(&saved),
        })
    }
}
