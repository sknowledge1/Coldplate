use std::path::Path;

use coldplate_ipc::D5_NEXT_EFFECTS_SINCE;
use coldplate_ipc::d5next::backup::{Backup, Page, Preview as Change, Target};
use coldplate_ipc::d5next::{Lighting, Snapshot, needs_newer, needs_newer_limit};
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
    if let (Some(change), Some(before)) = (&mut change, snapshot.current()) {
        match area {
            Page::Rgbpx => change.count = lighting_rows(&before, &change.settings).len(),
            Page::Sensors => {
                change.count = Group::Sensors.differences(&before, &change.settings).len();
            }
            _ => {}
        }
    }
    Ok(change)
}

fn kept_sensor(file: &Backup, snapshot: &Snapshot) -> Option<String> {
    let pulses = file.unsupported_pulses(&snapshot.current()?)?;
    // i18n: {0} is a number of impulses per liter that belongs to no flow sensor Coldplate knows
    Some(trf(
        "The flow sensor in this backup has {0} impulses per liter, which Coldplate does not know. The sensor type on the D5 NEXT stays.",
        &[&pulses],
    ))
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
        Page::Sensors => Group::Sensors,
        Page::Alarms if needs_newer_limit(protocol, &before, after) => return true,
        Page::Alarms => Group::Alarms,
        Page::Display => Group::Display,
        Page::Pump => {
            let flow = |settings: &Settings| FanField::Flow.get_on(Channel::Pump, settings);
            let runs = |settings: &Settings| settings.control(Channel::Pump).mode == Mode::Flow;
            return needs_newer(protocol, Channel::Pump, &before, after)
                || !app.get_can_edit_d5_pages()
                    && (runs(&before) || runs(after) || flow(&before) != flow(after));
        }
        Page::Fan => return needs_newer(protocol, Channel::Fan, &before, after),
        Page::Rgbpx => {
            return protocol < D5_NEXT_EFFECTS_SINCE && Lighting::needs_record(&before, after);
        }
    };
    !group.editable(app) || group.needs_update(app, &before, after)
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
            target.backup_with(
                &self.d5.snapshot.as_ref()?.current()?,
                self.d5.names.current().as_ref(),
            ),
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
            ready: !app.get_d5_names().reading,
            ..Default::default()
        };
        let missing = self.d5_names_missing(&app);
        if let Some(file) = self
            .d5
            .backup
            .as_ref()
            .filter(|file| file.data.device == target)
        {
            setup.backup.name = file.name.as_str().into();
            let unknown = snapshot
                .current()
                .filter(|current| file.data.keeps_unknown(current))
                .map(|_| tr("Unknown settings differ. Coldplate leaves them unchanged."));
            let notes: Vec<_> = missing
                .into_iter()
                .chain(unknown)
                .chain(kept_sensor(&file.data, snapshot))
                .chain(self.d5_names_kept(&file.data))
                .collect();
            setup.backup.note = notes.join("\n").into();
            let mut pages = [
                (DeviceView::Pump, tr("Pump")),
                (DeviceView::Fans, tr("Fan")),
                (DeviceView::Rgbpx, "RGBpx".into()),
                (DeviceView::Sensors, tr("Sensors")),
                (DeviceView::Alarms, tr("Alarms")),
                (DeviceView::Display, tr("Display")),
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
            })
            .to_vec();
            let names = self
                .d5_names_in(&app, &file.data)
                .map(|changes| Some(changes.len()).filter(|&count| count > 0));
            pages.push(crate::files::backup_page(
                DeviceView::Names,
                tr("Names"),
                names,
            ));
            setup.backup.pages = pages.as_slice().into();
        } else {
            self.d5.backup = None;
            setup.backup.note = missing.unwrap_or_default().into();
        }
        app.set_d5_setup(setup);
    }

    pub(in crate::controller) fn preview_d5_page(&mut self, view: DeviceView) {
        if view == DeviceView::Names {
            if let (Some(window), Some(target), Some(file)) =
                (self.window.upgrade(), self.d5_target(), &self.d5.backup)
                && file.data.device == target
                && let app = window.global::<App>()
                && let Ok(changes) = self.d5_names_in(&app, &file.data)
                && !changes.is_empty()
            {
                self.preview_d5_names(&app, &changes);
            }
            return;
        }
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
                let kept = kept_sensor(&file.data, snapshot);
                let before = snapshot.current();
                let flow = before.is_some_and(|before| {
                    before.coolant_correction_centidegrees()
                        == change.settings.coolant_correction_centidegrees()
                });
                app.set_d5_sensor(i32::from(flow));
                self.d5.draft = Some(change.settings);
                self.edit_d5_page("review", "");
                if let Some(kept) = kept {
                    let mut setup = app.get_d5_setup();
                    let caution = [setup.page_caution.as_str(), &kept].join(" ");
                    setup.page_caution = caution.trim_start().into();
                    app.set_d5_setup(setup);
                }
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
