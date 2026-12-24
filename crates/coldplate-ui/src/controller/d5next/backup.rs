use std::path::Path;

use coldplate_ipc::D5_NEXT_EFFECTS_SINCE;
use coldplate_ipc::d5next::backup::{Backup, Kept, Page, Preview as Change, Retained, Target};
use coldplate_ipc::d5next::{Lighting, Snapshot, needs_factors};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::d5next::{Channel, FanField, Mode, Settings};
use slint::{ComponentHandle, Model};

use super::page::Group;
use super::profile::lighting_rows;
use super::{Controller, update_for_pages};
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
        DeviceView::Display => Some(Page::Display),
        DeviceView::Rgbpx => Some(Page::Rgbpx),
        _ => None,
    }
}

fn preview(file: &Backup, snapshot: &Snapshot, area: Page) -> Result<Option<Change>, String> {
    let mut change = file.preview(snapshot, area)?;
    if let (Page::Rgbpx, Some(change), Some(before)) = (area, &mut change, snapshot.current()) {
        change.count = lighting_rows(&before, &change.settings).len();
    }
    Ok(change)
}

fn needs_update(
    app: &App,
    protocol: u32,
    snapshot: &Snapshot,
    area: Page,
    after: &Settings,
) -> bool {
    let Some(before) = snapshot.current() else {
        return true;
    };
    let group = match area {
        Page::Alarms => Group::Alarms,
        Page::Display => Group::Display,
        Page::Pump => {
            let flow = |settings: &Settings| FanField::Flow.get_on(Channel::Pump, settings);
            let runs = |settings: &Settings| settings.control(Channel::Pump).mode == Mode::Flow;
            return needs_factors(protocol, Channel::Pump, &before, after)
                || !app.get_can_edit_d5_pages()
                    && (runs(&before) || runs(after) || flow(&before) != flow(after));
        }
        Page::Fan => return needs_factors(protocol, Channel::Fan, &before, after),
        Page::Rgbpx => {
            return protocol < D5_NEXT_EFFECTS_SINCE && Lighting::needs_record(&before, after);
        }
        _ => return false,
    };
    !group.editable(app) || group.needs_update(app, &before, after)
}

fn kept_note(retained: Retained) -> String {
    if retained == Retained::default() {
        return String::new();
    }
    let mut lines = vec![tr(
        "The D5 NEXT keeps these values. Coldplate cannot change them.",
    )];
    for value in retained.values {
        let (page, label) = match value.kept {
            Kept::HoldMinimum => (tr("Fan"), tr("Never go below the minimum (unconfirmed)")),
            Kept::StartBoost => (tr("Fan"), tr("Full power until it turns (unconfirmed)")),
            Kept::ChartMaximum(Channel::Pump) => (tr("Pump"), tr("Top of the speed scale")),
            Kept::ChartMaximum(Channel::Fan) => (tr("Fan"), tr("Top of the speed scale")),
        };
        let shown = |raw: u16| match value.kept {
            Kept::ChartMaximum(_) => trf("{0} rpm", &[&raw]),
            _ if raw != 0 => tr("On"),
            _ => tr("Off"),
        };
        // i18n: {0} is a D5 NEXT page, {1} a setting on it, {2} its value on the pump, {3} its value in the backup
        lines.push(trf(
            "{0}, {1}: D5 NEXT {2}, backup {3}",
            &[&page, &label, &shown(value.device), &shown(value.backup)],
        ));
    }
    if retained.unknown {
        lines.push(tr("Unknown settings differ."));
    }
    lines.join("\n")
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
                self.d5.backup = None;
            }
            self.show_d5_backup();
            let app = window.global::<App>();
            let mut setup = app.get_d5_setup();
            let mut note = trf("Settings saved to {0}.", &[&name]);
            if !setup.backup.note.is_empty() {
                note.push('\n');
                note.push_str(&setup.backup.note);
            }
            setup.backup.note = note.into();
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
            setup.backup.note = snapshot
                .current()
                .map(|current| kept_note(file.data.retained(&current)))
                .unwrap_or_default()
                .into();
            let pages = [
                (DeviceView::Sensors, tr("Sensors")),
                (DeviceView::Pump, tr("Pump")),
                (DeviceView::Fans, tr("Fan")),
                (DeviceView::Alarms, tr("Alarms")),
                (DeviceView::Display, tr("Display")),
                (DeviceView::Rgbpx, "RGBpx".into()),
            ]
            .map(|(view, label)| {
                let count = match page(view) {
                    Some(Page::Pump) if !app.get_can_edit_d5_pump() => Err(tr(
                        "Update the Coldplate service to restore the pump settings.",
                    )),
                    Some(area) => {
                        preview(&file.data, snapshot, area).and_then(|preview| match preview {
                            Some(change)
                                if needs_update(
                                    &app,
                                    self.protocol,
                                    snapshot,
                                    area,
                                    &change.settings,
                                ) =>
                            {
                                Err(update_for_pages())
                            }
                            preview => Ok(preview.map(|p| p.count)),
                        })
                    }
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
        if file.data.device != target || (area == Page::Pump && !app.get_can_edit_d5_pump()) {
            return;
        }
        let Ok(Some(change)) = preview(&file.data, snapshot, area) else {
            return;
        };
        if needs_update(&app, self.protocol, snapshot, area, &change.settings) {
            return;
        }
        self.d5.view = Some(view);
        app.set_other_view(view);
        match area {
            Page::Sensors => {
                self.draft_d5(change.settings.coolant_correction_centidegrees().into());
                self.review_d5(true);
            }
            Page::Alarms | Page::Display => {
                self.d5.draft = Some(change.settings);
                self.edit_d5_page("review", "");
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
