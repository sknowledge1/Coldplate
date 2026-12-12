use std::path::PathBuf;
use std::sync::Weak;
use std::thread;

use coldplate_device::hidraw::{self, Found};
use coldplate_device::quadro::{Quadro, SAVE_DELAY};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::quadro::{Settings, Status, USB_PRODUCT_ID, USB_VENDOR_ID};

pub(super) fn changed() -> String {
    tr(
        "The QUADRO, its profile or its settings changed. Read the settings again and review the change.",
    )
}

pub(super) fn uncertain() -> String {
    tr(
        "The QUADRO may have changed. The save is unconfirmed. Read the settings again before making another change.",
    )
}

trait Port {
    fn check(&mut self) -> Result<(), String>;
    fn read(&self) -> Result<Settings, String>;
    fn keep(&mut self, settings: &Settings) -> Result<(), String>;
    fn write_and_check(&mut self, settings: &Settings) -> Result<(), String>;
    fn wait(&self);
    fn save(&mut self) -> Result<(), String>;
}

fn apply(port: &mut impl Port, before: &Settings, after: Settings) -> Result<Settings, String> {
    port.check()?;
    if port.read()? != *before {
        return Err(changed());
    }
    port.keep(before)?;
    port.check()?;
    if port.read()? != *before {
        return Err(changed());
    }
    port.write_and_check(&after)?;
    port.wait();
    port.check().map_err(|_| uncertain())?;
    if port.read().map_err(|_| uncertain())? != after {
        return Err(uncertain());
    }
    port.save()?;
    if port.read().map_err(|_| uncertain())? != after {
        return Err(uncertain());
    }
    Ok(after)
}

struct Hardware {
    found: Found,
    expected: Status,
    connection: Weak<()>,
    folder: PathBuf,
    device: Quadro,
}

impl Hardware {
    fn current(&self) -> Result<(), String> {
        if self.connection.strong_count() == 0 {
            return Err(changed());
        }
        let nodes = hidraw::nodes(USB_VENDOR_ID).map_err(|e| e.to_string())?;
        let mut matching = nodes
            .iter()
            .filter(|f| f.product_id == USB_PRODUCT_ID && f.serial == self.found.serial);
        if matching.next() != Some(&self.found) || matching.next().is_some() {
            return Err(changed());
        }
        Ok(())
    }
}

impl Port for Hardware {
    fn check(&mut self) -> Result<(), String> {
        self.current()?;
        if !self
            .device
            .still_connected(&self.expected)
            .map_err(|e| e.to_string())?
        {
            return Err(changed());
        }
        self.current()
    }

    fn read(&self) -> Result<Settings, String> {
        self.device.read_settings().map_err(|e| e.to_string())
    }

    fn keep(&mut self, settings: &Settings) -> Result<(), String> {
        let target = coldplate_ipc::quadro::Target::from_status(&self.expected);
        let backup = target.backup(settings)?;
        crate::profiles::keep_found(&self.folder, &target.folder(), settings.as_report())
            .and_then(|_| crate::profiles::write_whole(&target.last_copy(&self.folder), &backup))
            .map_err(|e| {
                trf(
                    "Could not keep the original QUADRO settings. Nothing was written. {0}",
                    &[&e],
                )
            })
    }

    fn write_and_check(&mut self, settings: &Settings) -> Result<(), String> {
        self.current()?;
        self.device
            .write_settings(settings)
            .map_err(|e| format!("{} {e}", uncertain()))
    }

    fn wait(&self) {
        thread::sleep(SAVE_DELAY);
    }

    fn save(&mut self) -> Result<(), String> {
        self.current().map_err(|_| uncertain())?;
        self.device
            .save()
            .map_err(|e| format!("{} {e}", uncertain()))
    }
}

pub(super) fn run(
    found: Found,
    expected: Status,
    connection: Weak<()>,
    folder: PathBuf,
    before: Settings,
    after: Settings,
) -> Result<Settings, String> {
    let node = found.node.as_ref().ok_or_else(changed)?;
    let device = Quadro::open_read_write(node)
        .map_err(|e| hidraw::open_refused(node, &e, coldplate_ipc::udev::how_to_install_briefly))?;
    let mut port = Hardware {
        found,
        expected,
        connection,
        folder,
        device,
    };
    apply(&mut port, &before, after)
}

#[cfg(test)]
mod tests {
    use super::*;
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::quadro::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, Setting};

    #[derive(PartialEq, Clone, Copy)]
    enum Failure {
        None,
        Backup,
        Restart,
        ReadBack,
        Interference,
        Save,
    }

    struct StandIn {
        live: Settings,
        kept: Option<Settings>,
        writes: usize,
        saves: usize,
        failure: Failure,
    }

    impl StandIn {
        fn new(failure: Failure) -> Self {
            let mut bytes = [0; SETTINGS_REPORT_LEN];
            bytes[0] = SETTINGS_REPORT_ID;
            bytes[2] = 3;
            seal_report(&mut bytes);
            Self {
                live: Settings::from_report(&bytes).unwrap(),
                kept: None,
                writes: 0,
                saves: 0,
                failure,
            }
        }
    }

    impl Port for StandIn {
        fn check(&mut self) -> Result<(), String> {
            if self.writes > 0 {
                match self.failure {
                    Failure::Restart => return Err(changed()),
                    Failure::Interference => self.live = self.kept.clone().unwrap(),
                    _ => {}
                }
            }
            Ok(())
        }
        fn read(&self) -> Result<Settings, String> {
            Ok(self.live.clone())
        }
        fn keep(&mut self, settings: &Settings) -> Result<(), String> {
            if self.failure == Failure::Backup {
                return Err(changed());
            }
            self.kept = Some(settings.clone());
            Ok(())
        }
        fn write_and_check(&mut self, settings: &Settings) -> Result<(), String> {
            assert_eq!(self.kept.as_ref(), Some(&self.live));
            self.writes += 1;
            self.live = settings.clone();
            if self.failure == Failure::ReadBack {
                return Err(uncertain());
            }
            Ok(())
        }
        fn wait(&self) {}
        fn save(&mut self) -> Result<(), String> {
            self.saves += 1;
            if self.failure == Failure::Save {
                return Err(uncertain());
            }
            Ok(())
        }
    }

    #[test]
    fn a_newer_report_or_a_failed_backup_stops_a_write_and_only_the_reviewed_report_is_saved() {
        for (failure, writes, saves, success) in [
            (Failure::None, 1, 1, true),
            (Failure::Backup, 0, 0, false),
            (Failure::Restart, 1, 0, false),
            (Failure::ReadBack, 1, 0, false),
            (Failure::Interference, 1, 0, false),
            (Failure::Save, 1, 1, false),
        ] {
            let mut port = StandIn::new(failure);
            let before = port.live.clone();
            let mut after = before.clone();
            after
                .set(
                    Setting::PowerPreset(coldplate_proto::quadro::Fan::new(0).unwrap()),
                    5600,
                )
                .unwrap();
            assert!(apply(&mut port, &after, before.clone()).is_err());
            assert_eq!((port.writes, port.saves), (0, 0));
            let result = apply(&mut port, &before, after.clone());
            assert_eq!(
                (port.writes, port.saves, result.is_ok()),
                (writes, saves, success)
            );
            if success {
                assert_eq!(result.unwrap(), after);
                assert_eq!(port.live, after);
                assert_eq!(port.kept, Some(before));
            }
        }
    }
}
