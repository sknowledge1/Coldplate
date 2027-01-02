use coldplate_ipc::i18n::{tr, trf, trn};
use coldplate_ipc::quadro::{AquabusReview, Restore};
use slint::{ComponentHandle, ModelRc};

use super::super::Controller;
use super::super::settings::TemperatureUnit;
use super::{Edit, difference_rows, lighting};
use crate::{App, DeviceView};

impl Controller {
    pub(super) fn setup_copy(&self) -> Option<std::path::PathBuf> {
        let target = self.quadro.target.as_ref()?;
        if target.demo || self.quadro.view != Some(DeviceView::Details) {
            return None;
        }
        Some(target.last_copy(&self.data_folder.as_ref()?.join("before-write")))
    }

    pub fn setup_file_session(&self) -> Option<u32> {
        let edit = self.quadro.edit.as_ref()?;
        (self.quadro.view == Some(DeviceView::Details)
            && edit.before == edit.after
            && self.quadro.comparison.is_none()
            && self.quadro_writes().is_none())
        .then_some(self.quadro.query)
    }

    pub fn setup_backup(&self) -> Option<(u32, Result<Vec<u8>, String>)> {
        Some((
            self.setup_file_session()?,
            self.quadro
                .target
                .as_ref()?
                .backup(&self.quadro.edit.as_ref()?.before),
        ))
    }

    pub fn setup_backup_saved(&self, session: u32, name: &str) {
        if self.setup_file_session() == Some(session)
            && let Some(window) = self.window.upgrade()
        {
            window
                .global::<App>()
                .set_setup_file(trf("Settings saved to {0}.", &[&name]).into());
        }
    }

    pub(in crate::controller) fn open_setup_copy(&mut self) {
        if let (Some(session), Some(path)) = (self.setup_file_session(), self.setup_copy())
            && let Err(message) = coldplate_ipc::quadro::read_file(&path)
                .and_then(|bytes| self.offer_setup_json(session, &bytes))
        {
            self.problem(&message);
        }
    }

    pub fn offer_setup_file(&mut self, session: u32, path: &std::path::Path) -> Result<(), String> {
        let bytes = coldplate_ipc::quadro::read_file(path)?;
        if !coldplate_ipc::quadro::is_windows_xml(&bytes) {
            return self.offer_setup_json(session, &bytes);
        }
        let changed = || tr("The selected QUADRO or its settings changed. Open the backup again.");
        if self.setup_file_session() != Some(session) {
            return Err(changed());
        }
        let target = self.quadro.target.clone().ok_or_else(changed)?;
        let backup = target.windows_backup(&bytes)?;
        self.read_quadro();
        if self.quadro.target.as_ref() != Some(&target)
            || self.quadro.view != Some(DeviceView::Details)
        {
            return Err(changed());
        }
        self.quadro.comparison = Some(backup);
        self.show_quadro_comparison();
        Ok(())
    }

    pub(in crate::controller) fn show_quadro_comparison(&self) {
        let (Some(window), Some(backup), Some(edit)) = (
            self.window.upgrade(),
            &self.quadro.comparison,
            &self.quadro.edit,
        ) else {
            return;
        };
        let app = window.global::<App>();
        let current = &edit.before;
        let summary = match backup.summary(current) {
            Ok(text) => text,
            Err(error) => {
                app.set_setup_comparison(
                    trf("Cannot compare these settings. {0}", &[&error]).into(),
                );
                app.set_setup_differences(ModelRc::default());
                return;
            }
        };
        let list = current.differences(&backup.settings);
        let fahrenheit = self.play.ui.temperature == TemperatureUnit::Fahrenheit;
        let names = self.quadro.names.as_ref();
        let rows = difference_rows(&list, current, &backup.settings, names, fahrenheit);
        app.set_setup_comparison(summary.into());
        app.set_setup_differences(rows.as_slice().into());
    }

    fn offer_setup_json(&mut self, session: u32, bytes: &[u8]) -> Result<(), String> {
        let Some(window) = self.window.upgrade() else {
            return Ok(());
        };
        let app = window.global::<App>();
        if !app.get_can_edit_setup() {
            return Err(tr(
                "Update the Coldplate service to restore QUADRO JSON backups.",
            ));
        }
        if self.setup_file_session() != Some(session) {
            return Err(tr(
                "The selected QUADRO or its settings changed. Open the backup again.",
            ));
        }
        let (Some(edit), Some(target)) = (&self.quadro.edit, &self.quadro.target) else {
            return Ok(());
        };
        let restored = target.restore(bytes, &edit.before).map_err(|error| {
            match (target.backup_profile(bytes), target.profile) {
                (Some(saved), Some(active)) if saved != active => {
                    // i18n: {0} is the profile in the backup and {1} the active profile reported by the QUADRO
                    trf(
                        "This backup is for profile {0}. Profile {1} is active. Coldplate cannot switch QUADRO profiles. Read the settings again when profile {0} is active.",
                        &[&saved, &active],
                    )
                }
                _ => error,
            }
        })?;
        let same = restored.settings == edit.before;
        let kept = kept_note(&restored);
        let edit = Edit {
            before: edit.before.clone(),
            after: restored.settings,
        };
        if !same {
            self.quadro_step(&app, &edit)?;
        }
        self.show_setup(&app);
        self.offer_quadro_copy(&app, (!same).then_some(edit));
        let mut notice = if same {
            tr("All supported settings already match. Nothing will be written.")
        } else {
            tr("Check the changes before you restore them.")
        };
        if restored.unknown != 0 {
            notice.push(' ');
            notice.push_str(&trn(
                "The device keeps {n} differing byte that Coldplate does not recognise.",
                "The device keeps {n} differing bytes that Coldplate does not recognise.",
                restored.unknown,
                &[],
            ));
        }
        notice.push_str(&kept);
        app.set_setup_file(notice.into());
        Ok(())
    }

    pub(super) fn offer_quadro_copy(&mut self, app: &App, edit: Option<Edit>) {
        let rows = edit.as_ref().map_or_else(Vec::new, |edit| {
            let list = edit.before.differences(&edit.after);
            let fahrenheit = self.play.ui.temperature == TemperatureUnit::Fahrenheit;
            let names = self.quadro.names.as_ref();
            difference_rows(&list, &edit.before, &edit.after, names, fahrenheit)
        });
        app.set_setup_changes(rows.as_slice().into());
        app.set_offering_setup(edit.is_some());
        self.quadro.copy = edit.map(|edit| edit.after);
    }

    pub(in crate::controller) fn restore_setup_copy(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        let (Some(copy), Some(edit)) = (self.quadro.copy.take(), &mut self.quadro.edit) else {
            return;
        };
        edit.after = copy;
        self.offer_quadro_copy(&app, None);
        self.write_now(&app);
    }

    pub(in crate::controller) fn edit_quadro_address(&mut self, value: i32) {
        let (Some(window), Some(edit), Ok(to)) = (
            self.window.upgrade(),
            &mut self.quadro.edit,
            u8::try_from(value),
        ) else {
            return;
        };
        let app = window.global::<App>();
        let from = edit.after.aquabus_address();
        if !app.get_can_edit_quadro_aquabus()
            || self.quadro.view != Some(DeviceView::Details)
            || self.quadro.copy.is_some()
            || from == to
        {
            return;
        }
        match (AquabusReview { from, to }).apply(&edit.after) {
            Ok(after) => edit.after = after,
            Err(problem) => return app.set_setup_error(problem.into()),
        }
        self.write_now(&app);
    }
}

fn kept_note(restored: &Restore) -> String {
    let mut lines = Vec::new();
    if let Some((device, backup)) = restored.address {
        // i18n: {0} is the aquabus address of the QUADRO, {1} the address in the backup
        lines.push(trf(
            "Aquabus address {0}, in the backup {1}. Change it under Aquabus Address.",
            &[&device, &backup],
        ));
    }
    for (led, device, backup) in &restored.lighting {
        lines.push(lighting::kept_line(*led, device, backup));
    }
    if lines.is_empty() {
        return String::new();
    }
    lines.insert(0, tr("The QUADRO keeps these values."));
    lines.iter().map(|line| format!("\n{line}")).collect()
}
