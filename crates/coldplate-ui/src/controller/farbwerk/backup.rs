use std::path::Path;

use coldplate_ipc::farbwerk::backup::{self, Backup, Page, Target};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::farbwerk360::Settings;
use slint::{ComponentHandle, Model, ModelRc};

use super::{Controller, available};
use crate::{App, BackupPage, BackupSetup, DeviceView};

pub(super) struct Preview {
    pub(super) data: Backup,
    name: String,
}

fn page(view: DeviceView) -> Option<Page> {
    match view {
        DeviceView::Sensors => Some(Page::Sensors),
        DeviceView::Rgbpx => Some(Page::Rgbpx),
        _ => None,
    }
}

pub(super) fn show(setup: &mut BackupSetup, current: &Settings, preview: Option<&Preview>) {
    setup.ready = true;
    let Some(file) = preview else { return };
    setup.name = file.name.as_str().into();
    if file.data.keeps_other_values(current) {
        setup.note = tr("Some other settings differ. The device keeps its unknown fields and unused LED controllers.").into();
    }
    let pages = [
        (DeviceView::Sensors, tr("Sensors")),
        (DeviceView::Rgbpx, "RGBpx".into()),
    ]
    .map(|(view, label)| {
        let count = match page(view) {
            Some(area) => file
                .data
                .settings(current, area)
                .map(|after| after.map(|s| current.differences(&s).len())),
            None => Ok(None),
        };
        BackupPage::review(view, label, count)
    });
    setup.pages = ModelRc::from(pages.as_slice());
}

impl Controller {
    fn farbwerk_target(&self) -> Option<Target> {
        let window = self.window.upgrade()?;
        let app = window.global::<App>();
        let serial = self.farbwerk.serial.as_ref()?;
        let selected = app
            .get_other_devices()
            .row_data(app.get_other_selected() as usize)?;
        if window.get_page() != crate::Page::OtherDevice
            || self.farbwerk.view != DeviceView::Details
            || !available(&app, DeviceView::Details)
            || !selected.farbwerk
            || selected.serial.as_str() != serial
        {
            return None;
        }
        Some(Target {
            serial: serial.clone(),
            firmware: self.farbwerk.draft.as_ref()?.firmware,
            demo: app.get_demo(),
        })
    }

    pub fn farbwerk_file_session(&self) -> Option<u32> {
        self.farbwerk_target().map(|_| self.farbwerk.query)
    }

    pub fn farbwerk_backup(&self) -> Option<(u32, Result<Vec<u8>, String>)> {
        let target = self.farbwerk_target()?;
        Some((
            self.farbwerk.query,
            target.backup(&self.farbwerk.draft.as_ref()?.before),
        ))
    }

    pub fn farbwerk_backup_saved(&mut self, session: u32, name: &str) {
        if self.farbwerk_file_session() == Some(session)
            && let Some(window) = self.window.upgrade()
        {
            if self
                .farbwerk
                .backup
                .as_ref()
                .is_some_and(|preview| preview.name == name)
            {
                self.farbwerk.backup = None;
            }
            self.show_farbwerk(false);
            let app = window.global::<App>();
            let mut setup = app.get_farbwerk();
            let saved = trf("Settings saved to {0}.", &[&name]);
            setup.backup.note = if setup.backup.note.is_empty() {
                saved.into()
            } else {
                format!("{saved}\n{}", setup.backup.note).into()
            };
            app.set_farbwerk(setup);
        }
    }

    pub fn offer_farbwerk_file(&mut self, session: u32, path: &Path) -> Result<(), String> {
        let Some(target) = self
            .farbwerk_target()
            .filter(|_| self.farbwerk.query == session)
        else {
            return Err(tr(
                "Select the same farbwerk 360 and open the backup again.",
            ));
        };
        self.close_farbwerk_backup();
        let data = target.open(&backup::read_file(path)?)?;
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        self.farbwerk.backup = Some(Preview { data, name });
        self.show_farbwerk(false);
        Ok(())
    }

    pub(in crate::controller) fn close_farbwerk_backup(&mut self) {
        self.farbwerk.backup = None;
        self.show_farbwerk(false);
    }

    pub(in crate::controller) fn preview_farbwerk_page(&mut self, view: DeviceView) {
        let (Some(window), Some(target), Some(area)) =
            (self.window.upgrade(), self.farbwerk_target(), page(view))
        else {
            return;
        };
        let (Some(file), Some(draft)) = (&self.farbwerk.backup, &mut self.farbwerk.draft) else {
            return;
        };
        if file.data.device != target {
            return;
        }
        let Ok(Some(after)) = file.data.settings(&draft.before, area) else {
            return;
        };
        draft.after = after;
        self.farbwerk.view = view;
        self.farbwerk.session = self.farbwerk.session.wrapping_add(1);
        window.global::<App>().set_other_view(view);
        self.show_farbwerk(false);
        self.refresh_other_readings();
    }
}
