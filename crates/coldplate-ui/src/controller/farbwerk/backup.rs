use std::path::Path;

use coldplate_ipc::farbwerk::backup::{self, Backup, Page, ReturnPreview, Target};
use coldplate_ipc::farbwerk::{Edit, put_back_edit};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::farbwerk360::Settings;
use slint::{ComponentHandle, Model, ModelRc};

use super::{Controller, available, editor};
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

fn update_for_put_back() -> String {
    tr("Update the Coldplate service to put back LED controllers from a backup.")
}

pub(super) fn put_back(
    before: &Settings,
    after: &Settings,
    backup: &Settings,
    read: u32,
    returns: bool,
) -> Result<Edit, String> {
    if !returns {
        return Err(update_for_put_back());
    }
    let (expected, edit) = put_back_edit(before, backup, read)?;
    (expected == *after)
        .then_some(edit)
        .ok_or_else(|| tr("Read the farbwerk 360 again and open the backup again."))
}

fn preview_return(
    file: &Backup,
    current: &Settings,
    returns: bool,
) -> Result<Option<ReturnPreview>, String> {
    if !file.puts_back(current) {
        return Ok(None);
    }
    if !returns {
        return Err(update_for_put_back());
    }
    file.preview_put_back(current).map(Some)
}

pub(super) fn show(
    setup: &mut BackupSetup,
    current: &Settings,
    preview: Option<&Preview>,
    returns: bool,
) {
    setup.ready = true;
    let Some(file) = preview else { return };
    setup.name = file.name.as_str().into();
    let ordinary = |view, label, area| {
        let count = file
            .data
            .settings(current, area)
            .map(|after| after.map(|s| current.differences(&s).len()));
        crate::files::backup_page(view, label, count)
    };
    let preview = preview_return(&file.data, current, returns);
    if let Ok(Some(change)) = &preview {
        if change.keeps_other_values {
            setup.note = tr("Other settings differ. Outside the controller shown below, unused LED controllers and unknown fields stay unchanged.").into();
        }
    } else if file.data.keeps_other_values(current) {
        setup.note = tr("Some other settings differ. The device keeps its unknown fields and unused LED controllers.").into();
    }
    let lighting = match preview {
        Ok(Some(ReturnPreview { route, .. })) => BackupPage {
            view: DeviceView::Rgbpx,
            label: "RGBpx".into(),
            // i18n: {0} is an LED controller number, {1} an RGBpx output, {2} the first LED it lights
            summary: trf(
                "Put back controller {0} on RGBpx {1}, starting at LED {2}.",
                &[
                    &route.controller.number(),
                    &(route.strip + 1),
                    &(route.first_led + 1),
                ],
            )
            .into(),
            available: true,
        },
        Ok(None) => ordinary(DeviceView::Rgbpx, "RGBpx".into(), Page::Rgbpx),
        Err(error) => crate::files::backup_page(DeviceView::Rgbpx, "RGBpx".into(), Err(error)),
    };
    let pages = [
        ordinary(DeviceView::Sensors, tr("Sensors"), Page::Sensors),
        lighting,
    ];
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
        if area == Page::Rgbpx && file.data.puts_back(&draft.before) {
            let Ok((after, edit)) = file.data.put_back(&draft.before, 0) else {
                return;
            };
            draft.chosen = self.farbwerk.selected;
            self.farbwerk.selected = editor::slot_selection(&draft.before, &after);
            draft.after = after;
            draft.slot = edit.slot;
            draft.returning = Some(file.data.saved().clone());
        } else {
            let Ok(Some(after)) = file.data.settings(&draft.before, area) else {
                return;
            };
            draft.after = after;
        }
        self.farbwerk.view = view;
        self.farbwerk.session = self.farbwerk.session.wrapping_add(1);
        window.global::<App>().set_other_view(view);
        self.show_farbwerk(false);
        self.refresh_other_readings();
    }
}
