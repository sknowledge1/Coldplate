use std::fs::File;
use std::io::Read;
use std::path::Path;

use coldplate_engine::readings::Source;
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::checksum::crc16_usb;
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Model};

use super::{App, Change, Controller, DeviceView, fan_power_byte, fan_power_percent, power};

const FORMAT: &str = "coldplate-aquastream-xt-fan-1";
const LIMIT: u64 = 8192;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FanPower {
    format: String,
    serial: String,
    firmware: u16,
    demo: bool,
    length: usize,
    mode: u8,
    power: u8,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Backup {
    fan: FanPower,
    checksum: u16,
}

fn exact_percent(byte: u8) -> Result<u8, String> {
    let percent = fan_power_percent(byte);
    if fan_power_byte(percent) != Ok(byte) {
        return Err(trf(
            "Coldplate cannot restore {0} exactly with a whole percentage. Choose a power set in Coldplate.",
            &[&power(byte)],
        ));
    }
    Ok(percent)
}

impl FanPower {
    fn checksum(&self) -> Result<u16, String> {
        let bytes = serde_json::to_vec(self).map_err(|error| error.to_string())?;
        Ok(crc16_usb(&bytes))
    }

    fn encode(self) -> Result<Vec<u8>, String> {
        exact_percent(self.power)?;
        let checksum = self.checksum()?;
        serde_json::to_vec_pretty(&Backup {
            fan: self,
            checksum,
        })
        .map_err(|error| error.to_string())
    }

    fn read(path: &Path) -> Result<Self, String> {
        let invalid = || tr("Choose an intact Coldplate fan power file for the aquastream XT.");
        let info = path.metadata().map_err(|error| error.to_string())?;
        if !info.is_file() || info.len() > LIMIT {
            return Err(invalid());
        }
        let mut bytes = Vec::new();
        File::open(path)
            .and_then(|file| file.take(LIMIT + 1).read_to_end(&mut bytes))
            .map_err(|error| error.to_string())?;
        if bytes.len() as u64 > LIMIT {
            return Err(invalid());
        }
        let Backup { fan, checksum } = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        if fan.format != FORMAT || fan.checksum()? != checksum {
            return Err(invalid());
        }
        exact_percent(fan.power)?;
        Ok(fan)
    }
}

impl Controller {
    pub(super) fn xt_firmware(&self) -> Result<u16, String> {
        let serial = self.xt.serial.as_deref().unwrap_or_default();
        let source = Source::aquastream_xt(serial);
        self.reading_raw(&format!("host/{}firmware", source.prefix))
            .map(|value| value as u16)
            .filter(|version| *version >= 1000)
            .ok_or_else(|| tr("Wait for a firmware reading from the aquastream XT and try again."))
    }

    pub(super) fn xt_file_selected(&self) -> bool {
        let Some(window) = self.window.upgrade() else {
            return false;
        };
        let app = window.global::<App>();
        let Some(selected) = app
            .get_other_devices()
            .row_data(app.get_other_selected() as usize)
        else {
            return false;
        };
        window.get_page() == crate::Page::OtherDevice
            && app.get_other_view() == DeviceView::Fans
            && app.get_service_connected()
            && app.get_can_read_xt()
            && selected.xt
            && !selected.serial.is_empty()
            && self.xt.serial.as_deref() == Some(selected.serial.as_str())
    }

    pub fn xt_file_session(&self) -> Option<u32> {
        (self.xt_file_selected()
            && self.xt.read.as_ref()?.0.fan_manual()
            && !self.xt.saving
            && self.xt.review.is_none())
        .then_some(self.xt.query)
    }

    pub fn xt_backup(&self) -> Option<(u32, Result<Vec<u8>, String>)> {
        let session = self.xt_file_session()?;
        let settings = &self.xt.read.as_ref()?.0;
        let serial = self.xt.serial.clone()?;
        let demo = self.window.upgrade()?.global::<App>().get_demo();
        let file = self.xt_firmware().and_then(|firmware| {
            FanPower {
                format: FORMAT.into(),
                serial,
                firmware,
                demo,
                length: settings.report().len(),
                mode: settings.fan_mode_bits(),
                power: settings.fan_power_byte(),
            }
            .encode()
        });
        Some((session, file))
    }

    pub fn xt_backup_saved(&mut self, session: u32, name: &str) {
        if self.xt_file_session() == Some(session) {
            self.xt.file_saved = name.to_owned();
            self.show_xt();
        }
    }

    pub fn offer_xt_file(&mut self, session: u32, path: &Path) -> Result<(), String> {
        if self.xt_file_session() != Some(session) {
            return Err(tr(
                "Select the same aquastream XT and open the fan power file again.",
            ));
        }
        let fan = FanPower::read(path)?;
        self.read_xt_for(Some(fan));
        Ok(())
    }

    pub(super) fn xt_file_change(&self, fan: FanPower) -> Result<Change, String> {
        let Some((settings, _)) = &self.xt.read else {
            return Err(tr("Read the aquastream XT settings again."));
        };
        if self
            .window
            .upgrade()
            .is_none_or(|window| window.global::<App>().get_demo() != fan.demo)
        {
            return Err(tr(
                "Use a demo backup in the demo and a device backup on hardware.",
            ));
        }
        if !self.xt_file_selected() || self.xt.serial.as_ref() != Some(&fan.serial) {
            return Err(tr("This fan power file belongs to another aquastream XT."));
        }
        if self.xt_firmware()? != fan.firmware || settings.report().len() != fan.length {
            return Err(tr(
                "The firmware or settings report length differs from the fan power file.",
            ));
        }
        if !settings.fan_manual() || settings.fan_mode_bits() != fan.mode {
            return Err(tr(
                "The fan mode or hold minimum bit differs from the fan power file.",
            ));
        }
        settings
            .with_fan_power(fan.power)
            .map_err(|error| error.to_string())?;
        Ok(Change::File {
            percent: exact_percent(fan.power)?,
            firmware: fan.firmware,
        })
    }
}
