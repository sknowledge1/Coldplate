use std::collections::HashMap;

use coldplate_ipc::highflow::{self, Edit, Snapshot};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{Request, hex};
use coldplate_proto::highflow::{CalibrationPoint, Kind, Setting, Settings};
use slint::{ComponentHandle, Model, ModelRc};

use super::props::{choice_row, refusing, value_row};
use super::{Awaiting, Controller};
use crate::{App, DeviceView, FlowPoint, FlowSetup, OtherDevice, PropRow};

struct Draft {
    firmware: u16,
    before: Settings,
    after: Settings,
    previous: Option<Settings>,
}

#[derive(Default)]
pub(super) struct State {
    serial: Option<String>,
    query: u32,
    draft: Option<Draft>,
    pending: HashMap<u32, (String, Settings)>,
}

fn label(setting: Setting) -> String {
    match setting {
        Setting::InternalOffset => tr("Coolant temperature offset (°C)"),
        Setting::ExternalOffset => tr("External temperature offset (°C)"),
        Setting::WaterQualityFullAt => tr("Conductivity at 100% quality (µS/cm)"),
        Setting::WaterQualityZeroAt => tr("Conductivity at 0% quality (µS/cm)"),
        Setting::Coolant => tr("Coolant"),
        Setting::Connector => tr("Connector bore"),
        Setting::CalibrationRate(p) => trf("Flow rate at point {0} (l/h)", &[&p.number()]),
        Setting::CalibrationCorrection(p) => trf("Correction at point {0}", &[&p.number()]),
        _ => setting.to_string(),
    }
}

fn value(setting: Setting, raw: i32) -> String {
    match (setting, raw) {
        (Setting::Coolant, 0) => "DP Ultra".into(),
        (Setting::Coolant, 1) => tr("Distilled water"),
        (Setting::Connector, 0) => tr("Over 7 mm"),
        (Setting::Connector, 1) => tr("Under 7 mm"),
        _ => setting.format(raw),
    }
}

fn field(settings: &Settings, setting: Setting) -> PropRow {
    let raw = settings.get(setting);
    let name = label(setting);
    let key = setting.to_string();
    if let Kind::Number {
        decimals, min, max, ..
    } = setting.kind()
    {
        return refusing(PropRow {
            key: key.into(),
            label: name.into(),
            kind: 1,
            number: raw,
            minimum: min,
            maximum: max,
            scale: 10i32.pow(decimals),
            decimals: decimals as i32,
            ..PropRow::default()
        });
    }
    if raw > 1 {
        return value_row(&key, &name, &trf("Unknown value {0}", &[&raw]));
    }
    choice_row(
        &key,
        &name,
        &[&value(setting, 0), &value(setting, 1)],
        raw as usize,
    )
}

fn parse(snapshot: Snapshot) -> Result<Draft, String> {
    let decode =
        |text: &str| hex::decode(text).and_then(|bytes| Settings::from_report(&bytes).ok());
    let before = decode(&snapshot.settings)
        .ok_or_else(|| tr("The service sent settings this version does not understand."))?;
    let previous = snapshot.previous.as_deref().and_then(decode).filter(|old| {
        highflow::apply(&before, &highflow::changes(&before, old)).as_ref() == Ok(old)
    });
    Ok(Draft {
        firmware: snapshot.firmware,
        after: before.clone(),
        before,
        previous,
    })
}

impl Controller {
    pub(super) fn clear_flow(&mut self) {
        if self.highflow.serial.take().is_some() {
            self.highflow.draft = None;
            if let Some(window) = self.window.upgrade() {
                window.global::<App>().set_flow_setup(FlowSetup::default());
            }
        }
    }

    pub(super) fn disconnect_flow(&mut self) {
        self.clear_flow();
        if !self.highflow.pending.is_empty() {
            self.highflow.pending.clear();
            self.problem(&tr("The save is unconfirmed. Read the high flow NEXT again before making another change."));
        }
    }

    pub(super) fn follow_flow(&mut self, app: &App, selected: Option<&OtherDevice>) {
        let Some(device) = selected.filter(|d| {
            d.highflow
                && app.get_can_calibrate_flow()
                && app.get_service_connected()
                && app.get_other_view() == DeviceView::Sensors
        }) else {
            self.clear_flow();
            return;
        };
        let serial = device.serial.to_string();
        if self.highflow.serial.as_ref() == Some(&serial) {
            return;
        }
        self.clear_flow();
        self.highflow.serial = Some(serial.clone());
        if self.highflow.pending.values().any(|(s, _)| *s == serial) {
            app.set_flow_setup(FlowSetup {
                saving: true,
                ..Default::default()
            });
            return;
        }
        self.highflow.query = self.highflow.query.wrapping_add(1);
        let query = self.highflow.query;
        app.set_flow_setup(FlowSetup {
            reading: true,
            ..Default::default()
        });
        self.send(
            Request::HighFlowSettings {
                serial,
                query,
                edit: None,
            },
            Awaiting::HighFlow(query),
        );
    }

    pub(super) fn read_flow(&mut self) {
        self.clear_flow();
        self.refresh_other_readings();
    }

    pub(super) fn flow_failure(&mut self, query: u32, message: String) {
        let saved = self.highflow.pending.remove(&query);
        let target = self.highflow.serial.as_ref();
        let current = match &saved {
            Some((serial, _)) => target == Some(serial),
            None => target.is_some() && self.highflow.query == query,
        };
        if current && let Some(window) = self.window.upgrade() {
            self.highflow.draft = None;
            window.global::<App>().set_flow_setup(FlowSetup {
                problem: message.into(),
                ..Default::default()
            });
        } else if saved.is_some() {
            self.problem(&message);
        }
    }

    pub(super) fn flow_answer(
        &mut self,
        serial: &str,
        query: u32,
        result: Result<Snapshot, String>,
    ) {
        let pending = self.highflow.pending.get(&query);
        let current = self.highflow.serial.as_deref() == Some(serial);
        if !match pending {
            Some((s, _)) => s == serial,
            None => current && self.highflow.query == query && self.highflow.draft.is_none(),
        } {
            return;
        }
        let draft = match result.and_then(parse) {
            Ok(draft) => draft,
            Err(message) => return self.flow_failure(query, message),
        };
        if pending.is_some_and(|(_, after)| draft.before != *after) {
            return self.flow_failure(query, tr("The high flow NEXT read-back differs from the settings you approved. Read the device again."));
        }
        let saved = self.highflow.pending.remove(&query).is_some();
        if !current {
            return;
        }
        if query != self.highflow.query {
            return self.read_flow();
        }
        self.highflow.draft = Some(draft);
        self.show_flow(saved);
    }

    fn show_flow(&self, saved: bool) {
        let (Some(window), Some(serial), Some(draft)) = (
            self.window.upgrade(),
            &self.highflow.serial,
            &self.highflow.draft,
        ) else {
            return;
        };
        let mut device = trf(
            "high flow NEXT {0}, firmware {1}",
            &[serial, &draft.firmware],
        );
        if let Some(note) = coldplate_proto::versions::HIGH_FLOW_NEXT.note(draft.firmware) {
            device.push(' ');
            device.push_str(&note);
        }
        let fields = [
            Setting::InternalOffset,
            Setting::ExternalOffset,
            Setting::WaterQualityFullAt,
            Setting::WaterQualityZeroAt,
            Setting::Coolant,
            Setting::Connector,
        ]
        .map(|setting| field(&draft.after, setting));
        let points: Vec<_> = CalibrationPoint::all()
            .map(|p| FlowPoint {
                rate: draft.after.get(Setting::CalibrationRate(p)),
                correction: draft.after.get(Setting::CalibrationCorrection(p)),
            })
            .collect();
        let changes = draft
            .before
            .differences(&draft.after)
            .iter()
            .map(|d| {
                trf(
                    "{0}  {1} → {2}",
                    &[
                        &label(d.setting),
                        &value(d.setting, d.from),
                        &value(d.setting, d.to),
                    ],
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let error = if changes.is_empty() {
            String::new()
        } else {
            highflow::apply(
                &draft.before,
                &highflow::changes(&draft.before, &draft.after),
            )
            .err()
            .unwrap_or_default()
        };
        window.global::<App>().set_flow_setup(FlowSetup {
            device: device.into(),
            fields: ModelRc::from(fields.as_slice()),
            points: ModelRc::from(points.as_slice()),
            changes: changes.into(),
            problem: error.into(),
            previous: draft.previous.is_some(),
            session: self.highflow.query as i32,
            saved,
            ..Default::default()
        });
    }

    pub(super) fn edit_flow(&mut self, key: &str, raw: &str) {
        let (Some(draft), Ok(setting), Ok(value)) = (
            &mut self.highflow.draft,
            key.parse::<Setting>(),
            raw.parse::<i32>(),
        ) else {
            return;
        };
        if highflow::calibration(setting) && draft.after.set(setting, value).is_ok() {
            self.show_flow(false);
        }
    }

    pub(super) fn restore_flow(&mut self, previous: bool) {
        let Some(draft) = &mut self.highflow.draft else {
            return;
        };
        draft.after = if previous {
            let Some(old) = &draft.previous else { return };
            old.clone()
        } else {
            draft.before.clone()
        };
        self.show_flow(false);
    }

    pub(super) fn apply_flow(&mut self) {
        let (Some(window), Some(serial), Some(draft)) = (
            self.window.upgrade(),
            &self.highflow.serial,
            &self.highflow.draft,
        ) else {
            return;
        };
        let app = window.global::<App>();
        if !app.get_service_connected()
            || !app.get_can_calibrate_flow()
            || window.get_page() != crate::Page::OtherDevice
            || app.get_other_view() != DeviceView::Sensors
            || app
                .get_other_devices()
                .row_data(app.get_other_selected() as usize)
                .is_none_or(|d| !d.highflow || d.serial.as_str() != serial)
        {
            return;
        }
        let changes = highflow::changes(&draft.before, &draft.after);
        if highflow::apply(&draft.before, &changes).as_ref() != Ok(&draft.after) {
            return;
        }
        let read = self.highflow.query;
        let query = read.wrapping_add(1);
        let serial = serial.clone();
        self.highflow
            .pending
            .insert(query, (serial.clone(), draft.after.clone()));
        self.highflow.query = query;
        self.highflow.draft = None;
        app.set_flow_setup(FlowSetup {
            saving: true,
            ..Default::default()
        });
        self.send(
            Request::HighFlowSettings {
                serial,
                query,
                edit: Some(Edit { read, changes }),
            },
            Awaiting::HighFlow(query),
        );
    }
}
