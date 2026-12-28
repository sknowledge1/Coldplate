mod backup;

use std::collections::HashMap;

use coldplate_engine::readings::Family;
use coldplate_ipc::aquastream_xt::Edit;
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{Request, hex};
use coldplate_proto::aquastream_xt::{Section, Settings, fan_power_byte, fan_power_percent};
use slint::ComponentHandle;

use super::settings::TemperatureUnit;
use super::{Awaiting, Controller};
use crate::{App, DeviceReading, DeviceView, OtherDevice, XtSetup};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    Power(u8),
    File { percent: u8, firmware: u16 },
    Undo,
    Original,
}

#[derive(Default)]
pub(super) struct State {
    serial: Option<String>,
    view: Option<DeviceView>,
    query: u32,
    read: Option<Settings>,
    undo: Option<u8>,
    original: Option<u8>,
    draft: Option<u8>,
    review: Option<Change>,
    saving: bool,
    saved: bool,
    pending_file: Option<backup::FanPower>,
    file_saved: String,
    saves: HashMap<u32, String>,
}

fn power(byte: u8) -> String {
    let percent = fan_power_percent(byte);
    if fan_power_byte(percent) == Ok(byte) {
        format!("{percent} %")
    } else {
        format!("{:.1} %", f64::from(byte) * 100.0 / 255.0)
    }
}

fn unconfirmed() -> String {
    tr(
        "The aquastream XT fan power change is unconfirmed. Read the settings again and check the fan before another change.",
    )
}

impl Controller {
    pub(super) fn clear_xt(&mut self) {
        self.xt.read = None;
        self.forget_xt_change();
        if self.xt.serial.take().is_some()
            && let Some(window) = self.window.upgrade()
        {
            window.global::<App>().set_xt_setup(XtSetup::default());
        }
    }

    pub(super) fn disconnect_xt(&mut self) {
        self.clear_xt();
        if !self.xt.saves.is_empty() {
            self.xt.saves.clear();
            self.problem(&unconfirmed());
        }
    }

    pub(super) fn follow_xt(&mut self, app: &App, selected: Option<&OtherDevice>) {
        let Some(device) = selected.filter(|d| {
            d.xt && app.get_service_connected()
                && app.get_can_read_xt()
                && matches!(
                    app.get_other_view(),
                    DeviceView::Pump | DeviceView::Fans | DeviceView::Alarms | DeviceView::Details
                )
        }) else {
            self.clear_xt();
            return;
        };
        let view = Some(app.get_other_view());
        if self.xt.serial.as_deref() != Some(device.serial.as_str()) {
            self.clear_xt();
            self.xt.serial = Some(device.serial.to_string());
            self.xt.view = view;
            self.read_xt();
        } else if self.xt.view != view {
            self.xt.view = view;
            let setup = app.get_xt_setup();
            if !setup.reading && !setup.saving && !setup.review && setup.draft == setup.power {
                self.read_xt();
            }
        }
    }

    pub(super) fn read_xt(&mut self) {
        self.read_xt_for(None);
    }

    pub(super) fn xt_changed(&mut self, serial: &str) {
        let xt = &self.xt;
        let edited = xt.draft.is_some() || xt.review.is_some() || xt.saving;
        if xt.serial.as_deref() == Some(serial) && xt.read.is_some() && !edited {
            self.read_xt();
        }
    }

    fn read_xt_for(&mut self, file: Option<backup::FanPower>) {
        let (Some(window), Some(serial)) = (self.window.upgrade(), self.xt.serial.clone()) else {
            return;
        };
        self.xt.read = None;
        self.forget_xt_change();
        self.xt.pending_file = file;
        self.xt.query = self.xt.query.wrapping_add(1);
        let query = self.xt.query;
        let saving = self.xt.saves.values().any(|saved| *saved == serial);
        window.global::<App>().set_xt_setup(XtSetup {
            reading: !saving,
            saving,
            ..Default::default()
        });
        if saving {
            return;
        }
        self.send(
            Request::AquastreamXtSettings {
                serial,
                query,
                edit: None,
            },
            Awaiting::XtSettings(query),
        );
    }

    fn forget_xt_change(&mut self) {
        self.xt.pending_file = None;
        self.xt.file_saved.clear();
        self.xt.undo = None;
        self.xt.original = None;
        self.xt.draft = None;
        self.xt.review = None;
        self.xt.saving = false;
        self.xt.saved = false;
    }

    pub(super) fn draft_xt_fan(&mut self, value: i32) {
        let saved = self
            .xt
            .read
            .as_ref()
            .map(|s| fan_power_percent(s.fan_power_byte()));
        self.xt.draft = u8::try_from(value.clamp(0, 100))
            .ok()
            .filter(|percent| Some(*percent) != saved);
        self.show_xt();
    }

    pub(super) fn review_xt_fan(&mut self, kind: i32) {
        let current = self
            .xt
            .read
            .as_ref()
            .map(|s| fan_power_percent(s.fan_power_byte()));
        self.xt.file_saved.clear();
        self.xt.review = match kind {
            1 => self.xt.draft.or(current).map(Change::Power),
            2 if self.xt.undo.is_some() => Some(Change::Undo),
            3 if self.xt.original.is_some() => Some(Change::Original),
            _ => None,
        };
        self.xt.saved = false;
        self.show_xt();
    }

    pub(super) fn save_xt_fan(&mut self) {
        let (Some(serial), Some(change)) = (self.xt.serial.clone(), self.xt.review) else {
            return;
        };
        if self.xt.saving {
            return;
        }
        if let Change::File { firmware, .. } = change
            && (!self.xt_file_selected() || self.xt_firmware() != Ok(firmware))
        {
            self.review_xt_fan(0);
            self.problem(&tr(
                "Read the aquastream XT settings again and reopen the fan power file.",
            ));
            return;
        }
        let read = self.xt.query;
        let edit = match change {
            Change::Power(percent) | Change::File { percent, .. } => {
                Edit::FanPower { read, percent }
            }
            Change::Undo => Edit::Undo { read },
            Change::Original => Edit::Original { read },
        };
        self.xt.query = self.xt.query.wrapping_add(1);
        let query = self.xt.query;
        self.xt.saving = true;
        self.xt.saves.insert(query, serial.clone());
        self.show_xt();
        self.send(
            Request::AquastreamXtSettings {
                serial,
                query,
                edit: Some(edit),
            },
            Awaiting::XtSettings(query),
        );
    }

    pub(super) fn xt_answer(
        &mut self,
        serial: &str,
        query: u32,
        report: Result<String, String>,
        (undo, original): (Option<u8>, Option<u8>),
    ) {
        if self.xt.serial.as_deref() != Some(serial) || self.xt.query != query {
            if self
                .xt
                .saves
                .get(&query)
                .is_some_and(|saved| saved == serial)
            {
                self.end_late_xt_save(query, report.err());
            }
            return;
        }
        let saving = self.xt.saving;
        let settings = report.and_then(|text| {
            let bytes = hex::decode(&text).unwrap_or_default();
            Settings::parse(&bytes).map_err(|error| error.to_string())
        });
        match settings {
            Ok(settings) => {
                self.xt.saves.remove(&query);
                let file = self.xt.pending_file.take();
                self.xt.read = Some(settings);
                self.forget_xt_change();
                self.xt.undo = undo;
                self.xt.original = original;
                self.xt.saved = saving;
                if let Some(file) = file {
                    match self.xt_file_change(file) {
                        Ok(change) => self.xt.review = Some(change),
                        Err(message) => self.problem(&message),
                    }
                }
                self.show_xt();
            }
            Err(message) => self.xt_failure(query, message),
        }
    }

    fn end_late_xt_save(&mut self, query: u32, problem: Option<String>) {
        let Some(serial) = self.xt.saves.remove(&query) else {
            return;
        };
        if let Some(message) = problem {
            let name = Family::AQUASTREAM_XT.source(&serial).name;
            self.problem(&trf("{0}: {1}", &[&name, &message]));
        }
        if self.xt.serial.as_ref() == Some(&serial) {
            let file = self.xt.pending_file.take();
            self.read_xt_for(file);
        }
    }

    pub(super) fn xt_failure(&mut self, query: u32, message: String) {
        if self.xt.query != query || self.xt.serial.is_none() {
            return self.end_late_xt_save(query, Some(message));
        }
        self.xt.saves.remove(&query);
        if self.xt.serial.is_some()
            && self.xt.query == query
            && let Some(window) = self.window.upgrade()
        {
            self.xt.read = None;
            self.forget_xt_change();
            window.global::<App>().set_xt_setup(XtSetup {
                problem: message.into(),
                ..Default::default()
            });
        }
    }

    pub(super) fn show_xt(&mut self) {
        let (Some(window), Some(settings)) = (self.window.upgrade(), &self.xt.read) else {
            return;
        };
        let fahrenheit = self.play.ui.temperature == TemperatureUnit::Fahrenheit;
        let rows = settings.rows(fahrenheit);
        let section = |wanted: Section| {
            let rows: Vec<_> = rows
                .iter()
                .filter(|row| row.section == wanted)
                .map(|row| DeviceReading {
                    name: row.name.as_str().into(),
                    value: row.value.as_str().into(),
                    ..Default::default()
                })
                .collect();
            slint::ModelRc::from(rows.as_slice())
        };
        // i18n: {0} is a byte of unknown meaning such as 0x04
        let mut raw = vec![trf(
            "Pump mode (unverified): {0}",
            &[&format!("{:#04x}", settings.pump_mode_bits())],
        )];
        raw.extend(settings.report().chunks(16).map(hex::encode));
        let byte = settings.fan_power_byte();
        let draft = self.xt.draft.unwrap_or_else(|| fan_power_percent(byte));
        let after = match self.xt.review {
            Some(Change::Power(percent) | Change::File { percent, .. }) => {
                fan_power_byte(percent).ok()
            }
            Some(Change::Undo) => self.xt.undo,
            Some(Change::Original) => self.xt.original,
            None => None,
        };
        window.global::<App>().set_xt_setup(XtSetup {
            pump: section(Section::Pump),
            mode: section(Section::FanMode),
            fan: section(Section::Fan),
            alarms: section(Section::Alarms),
            system: section(Section::System),
            raw: raw.join("\n").into(),
            manual: settings.fan_manual(),
            hold_minimum: settings.fan_hold_minimum(),
            power: i32::from(fan_power_percent(byte)),
            power_text: power(byte).into(),
            serial: self.xt.serial.as_deref().unwrap_or_default().into(),
            file_saved: self.xt.file_saved.as_str().into(),
            from_file: matches!(self.xt.review, Some(Change::File { .. })),
            draft: i32::from(draft),
            review: after.is_some(),
            undoing: self.xt.review == Some(Change::Undo),
            restoring: self.xt.review == Some(Change::Original),
            after_text: after.map(power).unwrap_or_default().into(),
            saving: self.xt.saving,
            saved: self.xt.saved,
            has_undo: self.xt.undo.is_some(),
            undo_text: self.xt.undo.map(power).unwrap_or_default().into(),
            has_original: self.xt.original.is_some(),
            original_text: self.xt.original.map(power).unwrap_or_default().into(),
            ..Default::default()
        });
    }
}
