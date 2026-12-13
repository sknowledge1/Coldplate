use std::path::Path;

use coldplate_ipc::highflow::backup::{self, Backup, Target};
use coldplate_ipc::highflow::{Section, names};
use coldplate_ipc::i18n::{tr, trf};
use slint::{ComponentHandle, Model, ModelRc};

use super::{Controller, Draft, section};
use crate::{App, BackupPage, DeviceView, FlowSetup};

pub(super) struct Preview {
    pub(super) data: Backup,
    name: String,
}

pub(super) fn show(
    setup: &mut FlowSetup,
    draft: &Draft,
    preview: Option<&Preview>,
    can_standby: bool,
) {
    let labels = match &draft.names {
        Ok(editor) => &editor.before,
        Err(message) => {
            setup.problem = message.as_str().into();
            return;
        }
    };
    setup.backup.ready = true;
    let Some(file) = preview else { return };
    setup.backup.name = file.name.as_str().into();
    if file.data.keeps_other_values(&draft.before, labels) {
        setup.backup.note = tr("Some values outside these pages differ. The meter keeps its USB current settings, aquabus address, protected names and unknown fields.").into();
    }
    let pages = [
        (DeviceView::Sensors, tr("Sensors")),
        (DeviceView::Alarms, tr("Alarms")),
        (DeviceView::Display, tr("Display")),
        (DeviceView::Standby, tr("Standby")),
        (DeviceView::Rgbpx, "RGBpx".into()),
        (DeviceView::Names, tr("Names")),
    ]
    .map(|(view, label)| {
        let count = match section(view) {
            Some(Section::Standby) if !can_standby => Err(tr(
                "Update the Coldplate service to change standby on this high flow NEXT.",
            )),
            Some(Section::Names) => file
                .data
                .names(labels)
                .map(|after| after.map(|n| names::changes(labels, &n).len())),
            Some(area) => file
                .data
                .settings(&draft.before, area)
                .map(|after| after.map(|s| draft.before.differences(&s).len())),
            None => Ok(None),
        };
        BackupPage::review(view, label, count)
    });
    setup.backup.pages = ModelRc::from(pages.as_slice());
}

impl Controller {
    fn flow_target(&self) -> Option<Target> {
        let window = self.window.upgrade()?;
        let app = window.global::<App>();
        let serial = self.highflow.serial.as_ref()?;
        let draft = self.highflow.draft.as_ref()?;
        let selected = app
            .get_other_devices()
            .row_data(app.get_other_selected() as usize)?;
        if !app.get_service_connected()
            || !app.get_can_name_flow()
            || window.get_page() != crate::Page::OtherDevice
            || app.get_other_view() != DeviceView::Details
            || self.highflow.section != Some(Section::Backup)
            || !selected.highflow
            || selected.serial.as_str() != serial
            || draft.names.is_err()
        {
            return None;
        }
        Some(Target {
            serial: serial.clone(),
            firmware: draft.firmware,
            demo: app.get_demo(),
        })
    }

    pub fn flow_file_session(&self) -> Option<u32> {
        self.flow_target().map(|_| self.highflow.query)
    }

    pub fn flow_backup(&self) -> Option<(u32, Result<Vec<u8>, String>)> {
        let target = self.flow_target()?;
        let draft = self.highflow.draft.as_ref()?;
        Some((
            self.highflow.query,
            target.backup(&draft.before, draft.saved_names()?),
        ))
    }

    pub fn flow_backup_saved(&self, session: u32, name: &str) {
        if self.flow_file_session() == Some(session)
            && let Some(window) = self.window.upgrade()
        {
            let app = window.global::<App>();
            let mut setup = app.get_flow_setup();
            setup.backup.note = trf("Settings and names saved to {0}.", &[&name]).into();
            app.set_flow_setup(setup);
        }
    }

    pub fn offer_flow_file(&mut self, session: u32, path: &Path) -> Result<(), String> {
        let Some(target) = self
            .flow_target()
            .filter(|_| self.highflow.query == session)
        else {
            return Err(tr(
                "Select the same high flow NEXT and open the backup again.",
            ));
        };
        self.close_flow_backup();
        let data = target.open(&backup::read_file(path)?)?;
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        self.highflow.backup = Some(Preview { data, name });
        self.show_flow(false);
        Ok(())
    }

    pub(in crate::controller) fn close_flow_backup(&mut self) {
        self.highflow.backup = None;
        self.show_flow(false);
    }

    pub(in crate::controller) fn preview_flow_page(&mut self, view: DeviceView) {
        let (Some(window), Some(target), Some(area)) =
            (self.window.upgrade(), self.flow_target(), section(view))
        else {
            return;
        };
        let (Some(file), Some(draft)) = (&self.highflow.backup, &mut self.highflow.draft) else {
            return;
        };
        if file.data.device != target
            || matches!(
                area,
                Section::Backup | Section::Aquabus | Section::UsbCurrent
            )
            || (area == Section::Standby && !window.global::<App>().get_can_edit_flow_standby())
        {
            return;
        }
        if area == Section::Names {
            let Ok(editor) = &mut draft.names else { return };
            let Ok(Some(after)) = file.data.names(&editor.before) else {
                return;
            };
            for change in names::changes(&editor.before, &after) {
                editor.edit(&change.slot, &change.name);
            }
        } else {
            let Ok(Some(after)) = file.data.settings(&draft.before, area) else {
                return;
            };
            draft.after = after;
        }
        self.highflow.section = Some(area);
        window.global::<App>().set_other_view(view);
        self.show_flow(false);
        self.refresh_other_readings();
    }
}
