use std::io::Read;
use std::path::Path;

use aws_lc_rs::digest::{SHA256, digest};
use coldplate_ipc::aquaero::{PresetChange, TargetChange};
use coldplate_ipc::hex;
use coldplate_ipc::i18n::{tr, trf};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Model};

use super::{Control, Controller, Mode, NOTICE_AQUAERO, Page, Setting, degrees, percent};
use crate::files::AquaeroFile;
use crate::{App, DeviceView};

type FileSession = (u32, AquaeroFile);

const PRESET: &str = "coldplate-aquaero-preset-1";
const TARGET: &str = "coldplate-aquaero-target-1";
const MAX_SIZE: usize = 8192;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    format: String,
    serial: String,
    firmware: u16,
    hardware: u16,
    demo: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    preset: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pid: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<u16>,
    fan: u8,
    mode: Mode,
    hundredths: u16,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Backup {
    settings: Settings,
    sha256: String,
}

/// A value from a file, shown before it is applied.
pub(super) struct Offer {
    kind: AquaeroFile,
    setting: Setting,
    file: Settings,
    before: u16,
}

impl Offer {
    /// What changes, the value now and the value in the file.
    pub(super) fn lines(&self, fahrenheit: bool) -> [String; 3] {
        let (title, value): (_, &dyn Fn(u16) -> String) = match self.kind {
            AquaeroFile::Preset(preset) => (trf("Preset {0} power", &[&preset]), &percent),
            AquaeroFile::Target(pid) => (trf("PID {0} target", &[&pid]), &|value: u16| {
                degrees(
                    self.file.source.unwrap_or_default(),
                    value.cast_signed(),
                    fahrenheit,
                )
            }),
        };
        [title, value(self.before), value(self.file.hundredths)]
    }
}

impl Settings {
    fn kind(&self) -> Option<AquaeroFile> {
        match (self.format.as_str(), self.preset, self.pid, self.source) {
            (PRESET, Some(n), None, None) => Some(AquaeroFile::Preset(n)),
            (TARGET, None, Some(n), Some(_)) => Some(AquaeroFile::Target(n)),
            _ => None,
        }
    }

    fn checksum(&self) -> Result<String, String> {
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        Ok(hex::encode(digest(&SHA256, &bytes).as_ref()))
    }

    fn encode(self) -> Result<Vec<u8>, String> {
        serde_json::to_vec_pretty(&Backup {
            sha256: self.checksum()?,
            settings: self,
        })
        .map_err(|e| e.to_string())
    }

    fn read(path: &Path, kind: AquaeroFile) -> Result<Self, String> {
        let invalid = || match kind {
            AquaeroFile::Preset(_) => tr("Choose an intact Coldplate aquaero preset file."),
            AquaeroFile::Target(_) => tr("Choose an intact Coldplate aquaero PID target file."),
        };
        if !path.is_file() {
            return Err(invalid());
        }
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .and_then(|f| f.take(MAX_SIZE as u64 + 1).read_to_end(&mut bytes))
            .map_err(|e| e.to_string())?;
        if bytes.len() > MAX_SIZE {
            return Err(invalid());
        }
        let file: Backup = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        if file.sha256 != file.settings.checksum()? {
            return Err(invalid());
        }
        match (file.settings.kind(), kind) {
            (Some(AquaeroFile::Preset(n)), AquaeroFile::Preset(current)) if n != current => {
                Err(trf("Select preset {0} and open the file again.", &[&n]))
            }
            (Some(AquaeroFile::Target(n)), AquaeroFile::Target(current)) if n != current => {
                Err(trf("Select PID {0} and open the file again.", &[&n]))
            }
            (Some(saved), _) if saved == kind => Ok(file.settings),
            _ => Err(invalid()),
        }
    }

    fn check_target(&self, kind: AquaeroFile, target: &Self) -> Result<(), String> {
        if self.demo != target.demo {
            return Err(tr(
                "Use a demo backup in the demo and a device backup on hardware.",
            ));
        }
        if self.serial != target.serial
            || self.hardware != target.hardware
            || self.firmware != target.firmware
        {
            return Err(if self.pid.is_some() {
                tr("Use a target from this aquaero with the same firmware.")
            } else {
                tr("Use a preset from this aquaero with the same firmware.")
            });
        }
        if self.source != target.source {
            return Err(tr(
                "This PID controller uses a different temperature source.",
            ));
        }
        if self.fan != target.fan || self.mode != target.mode {
            return Err(match kind {
                AquaeroFile::Target(pid) => trf(
                    "PID {0} must still control fan {1} alone in the same mode.",
                    &[&pid, &self.fan],
                ),
                AquaeroFile::Preset(preset) => trf(
                    "Preset {0} must still control fan {1} alone in the same mode.",
                    &[&preset, &self.fan],
                ),
            });
        }
        Ok(())
    }
}

impl Controller {
    fn current_aquaero_setting(&self, kind: AquaeroFile) -> Option<Settings> {
        let window = self.window.upgrade()?;
        let app = window.global::<App>();
        let unit = self.aquaero.selected.as_ref()?;
        let selected = app
            .get_other_devices()
            .row_data(app.get_other_selected() as usize)?;
        if window.get_page() != crate::Page::OtherDevice
            || !app.get_service_connected()
            || app.get_other_view() != DeviceView::Controllers
            || !selected.aquaero
            || selected.serial.as_str() != unit.serial
            || !self.aquaero.page.as_ref().is_some_and(Page::editable)
            || self.aquaero.offered.is_some()
        {
            return None;
        }
        let snapshot = self.aquaero.shown()?;
        let fan = match kind {
            AquaeroFile::Preset(n) if app.get_aquaero_group() == 3 => {
                snapshot.preset_output(n).ok()?
            }
            AquaeroFile::Target(n) if app.get_aquaero_group() == 1 => {
                snapshot.target_output(n).ok()?
            }
            _ => return None,
        };
        let output = snapshot.outputs[usize::from(fan - 1)];
        let (format, preset, pid, source, hundredths) = match output.control {
            Control::Preset { number, hundredths } => {
                (PRESET, Some(number), None, None, hundredths)
            }
            Control::Pid {
                number,
                source,
                target: Some(value),
            } => (
                TARGET,
                None,
                Some(number),
                Some(source),
                u16::try_from(value).ok()?,
            ),
            _ => return None,
        };
        Some(Settings {
            format: format.into(),
            serial: unit.serial.clone(),
            firmware: unit.status.firmware,
            hardware: unit.status.hardware,
            demo: app.get_demo(),
            preset,
            pid,
            source,
            fan,
            mode: output.mode,
            hundredths,
        })
    }

    fn selected_aquaero_setting(&self) -> Option<Settings> {
        let window = self.window.upgrade()?;
        let app = window.global::<App>();
        let (preset, pid) = (app.get_aquaero_preset(), app.get_aquaero_target());
        let kind = match app.get_aquaero_group() {
            1 if pid > 0 => AquaeroFile::Target(u16::try_from(pid).ok()?),
            3 if preset > 0 => AquaeroFile::Preset(u16::try_from(preset).ok()?),
            _ => return None,
        };
        self.current_aquaero_setting(kind)
    }

    pub fn aquaero_file_session(&self) -> Option<FileSession> {
        Some((
            self.aquaero.session,
            self.selected_aquaero_setting()?.kind()?,
        ))
    }

    pub fn aquaero_backup(&self) -> Option<(FileSession, Result<Vec<u8>, String>)> {
        let settings = self.selected_aquaero_setting()?;
        Some(((self.aquaero.session, settings.kind()?), settings.encode()))
    }

    pub fn aquaero_saved(&mut self, session: u32, kind: AquaeroFile, name: &str) {
        if self.aquaero.session == session {
            let message = match kind {
                AquaeroFile::Preset(_) => trf("Preset saved to {0}.", &[&name]),
                AquaeroFile::Target(_) => trf("PID target saved to {0}.", &[&name]),
            };
            self.show_notice_text(NOTICE_AQUAERO, &message);
        }
    }

    pub fn offer_aquaero_file(
        &mut self,
        session: u32,
        kind: AquaeroFile,
        path: &Path,
    ) -> Result<(), String> {
        let Some(target) = self
            .selected_aquaero_setting()
            .filter(|t| session == self.aquaero.session && t.kind() == Some(kind))
        else {
            return Err(match kind {
                AquaeroFile::Preset(_) => {
                    tr("Select the same aquaero preset and open the file again.")
                }
                AquaeroFile::Target(_) => {
                    tr("Select the same aquaero PID controller and open the file again.")
                }
            });
        };
        let file = Settings::read(path, kind)?;
        file.check_target(kind, &target)?;
        self.settle_aquaero();
        self.aquaero.pending_file = Some(file);
        self.read_aquaero();
        Ok(())
    }

    pub(super) fn preview_aquaero_file(&mut self, file: Settings) -> Result<(), String> {
        let kind = file
            .kind()
            .ok_or_else(|| tr("Read the aquaero settings again."))?;
        let Some(target) = self.current_aquaero_setting(kind) else {
            return Err(match kind {
                AquaeroFile::Preset(_) => {
                    tr("This preset is no longer available for a single local fan.")
                }
                AquaeroFile::Target(_) => {
                    tr("This target needs one local fan and a live temperature reading.")
                }
            });
        };
        file.check_target(kind, &target)?;
        let Some(snapshot) = self.aquaero.shown() else {
            return Err(tr("Read the aquaero settings again."));
        };
        let same = file.hundredths == target.hundredths;
        let setting = match kind {
            AquaeroFile::Preset(preset) => {
                if same {
                    self.show_notice_text(
                        NOTICE_AQUAERO,
                        &trf(
                            "Preset {0} already matches the file at {1}.",
                            &[&preset, &percent(file.hundredths)],
                        ),
                    );
                    return Ok(());
                }
                snapshot.check_preset_change(PresetChange {
                    output: file.fan,
                    preset,
                    hundredths: file.hundredths,
                })?;
                format!("preset{preset}.power")
            }
            AquaeroFile::Target(pid) => {
                let hundredths = i16::try_from(file.hundredths)
                    .map_err(|_| tr("Choose an intact Coldplate aquaero PID target file."))?;
                if same {
                    let fahrenheit = self.play.ui.temperature
                        == super::super::settings::TemperatureUnit::Fahrenheit;
                    let value = degrees(file.source.unwrap_or_default(), hundredths, fahrenheit);
                    self.show_notice_text(
                        NOTICE_AQUAERO,
                        &trf("PID {0} already matches the file at {1}.", &[&pid, &value]),
                    );
                    return Ok(());
                }
                snapshot.check_target_change(TargetChange {
                    output: file.fan,
                    pid,
                    hundredths,
                })?;
                format!("target{pid}.temperature")
            }
        };
        self.aquaero.offered = Some(Offer {
            kind,
            setting: setting.parse().map_err(|e| format!("{e}"))?,
            before: target.hundredths,
            file,
        });
        Ok(())
    }

    /// Takes back the value from a file if the page no longer shows what it was compared with.
    pub(super) fn check_aquaero_offer(&mut self) {
        let Some(offer) = self.aquaero.offered.take() else {
            return;
        };
        let current = self.current_aquaero_setting(offer.kind);
        if current.is_some_and(|current| {
            current.hundredths == offer.before
                && offer.file.check_target(offer.kind, &current).is_ok()
        }) {
            self.aquaero.offered = Some(offer);
        } else if self.aquaero.problem.is_empty() {
            self.aquaero.problem = tr("The settings changed. Open the file again.");
        }
    }

    pub(in crate::controller) fn accept_aquaero_file(&mut self, accepted: bool) {
        self.check_aquaero_offer();
        match self.aquaero.offered.take().filter(|_| accepted) {
            Some(offer) => {
                // Shown on the page if it is refused.
                let _ = self.change_aquaero(&[(offer.setting, i32::from(offer.file.hundredths))]);
            }
            None => self.show_aquaero(),
        }
    }
}
