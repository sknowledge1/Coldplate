use coldplate_ipc::{Request, hex};
use coldplate_proto::aquastream_xt::{Section, Settings};
use slint::{ComponentHandle, SharedString};

use super::settings::TemperatureUnit;
use super::{Awaiting, Controller};
use crate::{App, DeviceReading, DeviceView, OtherDevice, XtSetup};

#[derive(Default)]
pub(super) struct State {
    serial: Option<String>,
    query: u32,
    read: Option<(Settings, String)>,
}

impl Controller {
    pub(super) fn clear_xt(&mut self) {
        self.xt.read = None;
        if self.xt.serial.take().is_some()
            && let Some(window) = self.window.upgrade()
        {
            window.global::<App>().set_xt_setup(XtSetup::default());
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
        if self.xt.serial.as_deref() != Some(device.serial.as_str()) {
            self.clear_xt();
            self.xt.serial = Some(device.serial.to_string());
            self.read_xt();
        }
    }

    pub(super) fn read_xt(&mut self) {
        let (Some(window), Some(serial)) = (self.window.upgrade(), self.xt.serial.clone()) else {
            return;
        };
        self.xt.read = None;
        self.xt.query = self.xt.query.wrapping_add(1);
        let query = self.xt.query;
        window.global::<App>().set_xt_setup(XtSetup {
            reading: true,
            ..Default::default()
        });
        self.send(
            Request::ReadAquastreamXtSettings { serial, query },
            Awaiting::XtSettings(query),
        );
    }

    pub(super) fn xt_answer(&mut self, serial: &str, query: u32, report: Result<String, String>) {
        if self.xt.serial.as_deref() != Some(serial) || self.xt.query != query {
            return;
        }
        let settings = report.and_then(|text| {
            let bytes = hex::decode(&text).unwrap_or_default();
            Settings::parse(&bytes).map_err(|error| error.to_string())
        });
        match settings {
            Ok(settings) => {
                let time = chrono::Local::now().format("%H:%M:%S").to_string();
                self.xt.read = Some((settings, time));
                self.show_xt();
            }
            Err(message) => self.xt_failure(query, message),
        }
    }

    pub(super) fn xt_failure(&mut self, query: u32, message: String) {
        if self.xt.serial.is_some()
            && self.xt.query == query
            && let Some(window) = self.window.upgrade()
        {
            self.xt.read = None;
            window.global::<App>().set_xt_setup(XtSetup {
                problem: message.into(),
                ..Default::default()
            });
        }
    }

    pub(super) fn show_xt(&mut self) {
        let (Some(window), Some((settings, time))) = (self.window.upgrade(), &self.xt.read) else {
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
        let raw: Vec<_> = settings.report().chunks(16).map(hex::encode).collect();
        window.global::<App>().set_xt_setup(XtSetup {
            read_at: SharedString::from(time.as_str()),
            pump: section(Section::Pump),
            fan: section(Section::Fan),
            alarms: section(Section::Alarms),
            system: section(Section::System),
            raw: raw.join("\n").into(),
            ..Default::default()
        });
    }
}
