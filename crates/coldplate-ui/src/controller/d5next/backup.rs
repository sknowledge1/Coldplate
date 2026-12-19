use std::path::Path;

use coldplate_ipc::d5next::backup::{Backup, Page, Target};
use coldplate_ipc::i18n::{tr, trf};
use slint::{ComponentHandle, Model};

use super::Controller;
use crate::{App, BackupSetup, DeviceView};

pub(super) struct Preview {
    data: Backup,
    name: String,
}

fn page(view: DeviceView) -> Option<Page> {
    match view {
        DeviceView::Sensors => Some(Page::Sensors),
        DeviceView::Fans => Some(Page::Fan),
        DeviceView::Pump => Some(Page::Pump),
        DeviceView::Alarms => Some(Page::Alarms),
        DeviceView::Rgbpx => Some(Page::Rgbpx),
        _ => None,
    }
}

impl Controller {
    fn d5_target(&self) -> Option<Target> {
        let window = self.window.upgrade()?;
        let app = window.global::<App>();
        let serial = self.d5.serial.as_ref()?;
        let selected = app
            .get_other_devices()
            .row_data(app.get_other_selected() as usize)?;
        if window.get_page() != crate::Page::OtherDevice
            || self.d5.view != Some(DeviceView::Details)
            || app.get_other_view() != DeviceView::Details
            || !app.get_service_connected()
            || !app.get_can_light_d5()
            || !selected.d5next
            || selected.serial.as_str() != serial
        {
            return None;
        }
        Some(Target {
            serial: serial.clone(),
            firmware: self.d5.snapshot.as_ref()?.firmware,
            demo: app.get_demo(),
        })
    }

    pub fn d5_file_session(&self) -> Option<u32> {
        self.d5_target().map(|_| self.d5.query)
    }

    pub fn d5_backup(&self) -> Option<(u32, Result<Vec<u8>, String>)> {
        let target = self.d5_target()?;
        Some((
            self.d5.query,
            target.backup(&self.d5.snapshot.as_ref()?.current()?),
        ))
    }

    pub fn d5_backup_saved(&mut self, session: u32, name: &str) {
        if self.d5_file_session() == Some(session)
            && let Some(window) = self.window.upgrade()
        {
            if self
                .d5
                .backup
                .as_ref()
                .is_some_and(|file| file.name == name)
            {
                self.close_d5_backup();
            }
            let app = window.global::<App>();
            let mut setup = app.get_d5_setup();
            setup.backup.note = trf("Settings saved to {0}.", &[&name]).into();
            app.set_d5_setup(setup);
        }
    }

    pub fn offer_d5_file(&mut self, session: u32, path: &Path) -> Result<(), String> {
        let Some(target) = self.d5_target().filter(|_| self.d5.query == session) else {
            return Err(tr("Select the same D5 NEXT and open the backup again."));
        };
        self.close_d5_backup();
        let data = target.read(path)?;
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        self.d5.backup = Some(Preview { data, name });
        self.show_d5_backup();
        Ok(())
    }

    pub(in crate::controller) fn close_d5_backup(&mut self) {
        self.d5.backup = None;
        self.show_d5_backup();
    }

    pub(super) fn show_d5_backup(&mut self) {
        let (Some(window), Some(target), Some(snapshot)) =
            (self.window.upgrade(), self.d5_target(), &self.d5.snapshot)
        else {
            return;
        };
        let app = window.global::<App>();
        let mut setup = app.get_d5_setup();
        setup.backup = BackupSetup {
            ready: true,
            ..Default::default()
        };
        if let Some(file) = self
            .d5
            .backup
            .as_ref()
            .filter(|file| file.data.device == target)
        {
            setup.backup.name = file.name.as_str().into();
            setup.backup.note = tr("Only editable fields can change. The pump keeps its temperature sources, timing and flags.").into();
            let pages = [
                (DeviceView::Sensors, tr("Sensors")),
                (DeviceView::Pump, tr("Pump")),
                (DeviceView::Fans, tr("Fan")),
                (DeviceView::Alarms, tr("Alarms")),
                (DeviceView::Rgbpx, "RGBpx".into()),
            ]
            .map(|(view, label)| {
                let count = match page(view) {
                    Some(Page::Pump) if !app.get_can_edit_d5_pump() => Err(tr(
                        "Update the Coldplate service to restore the pump settings.",
                    )),
                    Some(Page::Alarms) if !app.get_can_limit_d5() => Err(tr(
                        "Update the Coldplate service to change the coolant alarm limit.",
                    )),
                    Some(area) => file
                        .data
                        .preview(snapshot, area)
                        .map(|preview| preview.map(|p| p.count)),
                    None => Ok(None),
                };
                crate::files::backup_page(view, label, count)
            });
            setup.backup.pages = pages.as_slice().into();
        } else {
            self.d5.backup = None;
        }
        app.set_d5_setup(setup);
    }

    pub(in crate::controller) fn preview_d5_page(&mut self, view: DeviceView) {
        let (Some(window), Some(target), Some(area), Some(snapshot), Some(file)) = (
            self.window.upgrade(),
            self.d5_target(),
            page(view),
            &self.d5.snapshot,
            &self.d5.backup,
        ) else {
            return;
        };
        let app = window.global::<App>();
        if file.data.device != target
            || (area == Page::Pump && !app.get_can_edit_d5_pump())
            || (area == Page::Alarms && !app.get_can_limit_d5())
        {
            return;
        }
        let Ok(Some(change)) = file.data.preview(snapshot, area) else {
            return;
        };
        self.d5.view = Some(view);
        app.set_other_view(view);
        match area {
            Page::Sensors => {
                self.draft_d5(change.settings.coolant_correction_centidegrees().into());
                self.review_d5(true);
            }
            Page::Alarms => {
                self.draft_d5_limit(change.settings.alarm_coolant_limit_centidegrees().into());
                self.review_d5_limit(true);
            }
            Page::Fan => {
                self.d5.draft = Some(change.settings);
                self.edit_d5_fan("review", 0);
            }
            Page::Pump => {
                self.d5.draft = Some(change.settings);
                self.edit_d5_pump("review", 0);
            }
            Page::Rgbpx => {
                self.d5.draft = Some(change.settings);
                self.edit_d5_light("review", "");
            }
        }
        self.refresh_other_readings();
    }
}
