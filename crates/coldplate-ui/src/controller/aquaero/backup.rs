use std::io::Read;
use std::path::Path;

use aws_lc_rs::digest::{SHA256, digest};
use coldplate_ipc::aquaero::PresetChange;
use coldplate_ipc::hex;
use coldplate_ipc::i18n::{tr, trf};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Model};

use super::{Control, Controller, Edit, Mode, NOTICE_AQUAERO, PresetEdit};
use crate::{App, DeviceView};

const FORMAT: &str = "coldplate-aquaero-preset-1";
const MAX_SIZE: usize = 8192;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Preset {
    format: String,
    serial: String,
    firmware: u16,
    hardware: u16,
    demo: bool,
    preset: u16,
    fan: u8,
    mode: Mode,
    hundredths: u16,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Backup {
    settings: Preset,
    sha256: String,
}

impl Preset {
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

    fn read(path: &Path) -> Result<Self, String> {
        let invalid = || tr("Choose an intact Coldplate aquaero preset file.");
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
        if file.sha256 != file.settings.checksum()? || file.settings.format != FORMAT {
            return Err(invalid());
        }
        Ok(file.settings)
    }

    fn check_target(&self, target: &Self) -> Result<(), String> {
        if self.demo != target.demo {
            return Err(tr(
                "Use a demo backup in the demo and a device backup on hardware.",
            ));
        }
        if self.serial != target.serial
            || self.hardware != target.hardware
            || self.firmware != target.firmware
        {
            return Err(tr("Use a preset from this aquaero with the same firmware."));
        }
        if self.preset != target.preset {
            return Err(trf(
                "Select preset {0} and open the file again.",
                &[&self.preset],
            ));
        }
        if self.fan != target.fan || self.mode != target.mode {
            return Err(trf(
                "Preset {0} must still control fan {1} alone in the same mode.",
                &[&self.preset, &self.fan],
            ));
        }
        Ok(())
    }
}

impl Controller {
    fn current_preset(&self, preset: u16) -> Option<Preset> {
        let window = self.window.upgrade()?;
        let app = window.global::<App>();
        let unit = self.aquaero.selected.as_ref()?;
        let selected = app
            .get_other_devices()
            .row_data(app.get_other_selected() as usize)?;
        if window.get_page() != crate::Page::OtherDevice
            || !app.get_service_connected()
            || !app.get_can_edit_aquaero_preset()
            || app.get_other_view() != DeviceView::Controllers
            || app.get_aquaero_group() != 3
            || !selected.aquaero
            || selected.serial.as_str() != unit.serial
            || unit.read_only
            || self.aquaero.review.is_some()
        {
            return None;
        }
        let (snapshot, _) = self.aquaero.snapshot.as_ref()?;
        let fan = snapshot.preset_output(preset).ok()?;
        let output = snapshot.outputs[usize::from(fan - 1)];
        let Control::Preset { hundredths, .. } = output.control else {
            return None;
        };
        Some(Preset {
            format: FORMAT.into(),
            serial: unit.serial.clone(),
            firmware: unit.status.firmware,
            hardware: unit.status.hardware,
            demo: app.get_demo(),
            preset,
            fan,
            mode: output.mode,
            hundredths,
        })
    }

    pub(super) fn preset_number(&self) -> Option<i32> {
        let window = self.window.upgrade()?;
        let app = window.global::<App>();
        let index = usize::try_from(app.get_aquaero_preset_index()).ok()?;
        app.get_aquaero_setup().preset_numbers.row_data(index)
    }

    fn selected_preset(&self) -> Option<Preset> {
        self.current_preset(u16::try_from(self.preset_number()?).ok()?)
    }

    pub(super) fn reselect_preset(&self, number: i32) {
        if let Some(window) = self.window.upgrade() {
            let app = window.global::<App>();
            let index = app
                .get_aquaero_setup()
                .preset_numbers
                .iter()
                .position(|n| n == number);
            app.set_aquaero_preset_index(index.unwrap_or_default() as i32);
        }
    }

    pub fn aquaero_file_session(&self) -> Option<u32> {
        self.selected_preset().map(|_| self.aquaero.query)
    }

    pub fn aquaero_preset_backup(&self) -> Option<(u32, Result<Vec<u8>, String>)> {
        Some((self.aquaero.query, self.selected_preset()?.encode()))
    }

    pub fn aquaero_preset_saved(&mut self, query: u32, name: &str) {
        if self.aquaero.query == query {
            self.show_notice_text(NOTICE_AQUAERO, &trf("Preset saved to {0}.", &[&name]));
        }
    }

    pub fn offer_aquaero_preset(&mut self, query: u32, path: &Path) -> Result<(), String> {
        let Some(target) = self
            .selected_preset()
            .filter(|_| query == self.aquaero.query)
        else {
            return Err(tr(
                "Select the same aquaero preset and open the file again.",
            ));
        };
        let file = Preset::read(path)?;
        file.check_target(&target)?;
        self.read_aquaero();
        self.aquaero.pending_preset = Some(file);
        Ok(())
    }

    pub(super) fn preview_aquaero_preset(&mut self, file: Preset) -> Result<(), String> {
        let Some(target) = self.current_preset(file.preset) else {
            return Err(tr(
                "This preset is no longer available for a single local fan.",
            ));
        };
        file.check_target(&target)?;
        if file.hundredths == target.hundredths {
            self.show_notice_text(
                NOTICE_AQUAERO,
                &trf(
                    "Preset {0} already matches the file at {1}.",
                    &[&file.preset, &super::percent(file.hundredths)],
                ),
            );
            return Ok(());
        }
        let change = PresetChange {
            output: file.fan,
            preset: file.preset,
            hundredths: file.hundredths,
        };
        let Some((snapshot, _)) = self.aquaero.snapshot.as_ref() else {
            return Err(tr("Read the aquaero settings again."));
        };
        snapshot.check_preset_change(change)?;
        self.aquaero.review = Some(Edit::Preset(PresetEdit {
            review: self.aquaero.query,
            change,
            fan_only: false,
        }));
        Ok(())
    }
}
