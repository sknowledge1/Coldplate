mod alarms;
mod backup;
mod display;
mod lighting;
mod names;
mod standby;
mod volume;

use std::collections::HashMap;

use coldplate_ipc::highflow::{
    self, AlarmReview, AquabusReview, Change, Edit, Section, Snapshot, UsbLimits, UsbReview,
};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{Request, hex};
use coldplate_proto::highflow::{
    CalibrationPoint, Kind, NameSlot, Names, Setting, Settings, USB_SPEC_LIMIT,
};
use slint::{ComponentHandle, Model, ModelRc};

use super::props::{choice_row, refusing, value_row};
use super::{Awaiting, Controller};
use crate::{
    App, DeviceView, FlowAddress, FlowConfirmation, FlowPoint, FlowSetup, FlowUsb, OtherDevice,
    PropRow,
};

struct Draft {
    lights: lighting::Editor,
    names: Result<names::Editor, String>,
    firmware: u16,
    alarms: Option<[highflow::AlarmSample; 4]>,
    before: Settings,
    after: Settings,
    previous: Option<Settings>,
}

impl Draft {
    fn saved_names(&self) -> Option<&Names> {
        self.names.as_ref().ok().map(|editor| &editor.before)
    }

    fn usb(&self, session: i32) -> FlowUsb {
        FlowUsb {
            session,
            from_permission: self.before.get(Setting::UsbOverLimit),
            from_limit: self.before.get(Setting::UsbCurrent),
            to_permission: self.after.get(Setting::UsbOverLimit),
            to_limit: self.after.get(Setting::UsbCurrent),
        }
    }

    fn edit_usb(&self, key: &str, raw: &str) -> Option<Settings> {
        UsbLimits::read(&self.before)?;
        let setting = key.parse().ok()?;
        if highflow::section(setting) != Some(Section::UsbCurrent) {
            return None;
        }
        let value = raw.parse().ok()?;
        let mut after = self.after.clone();
        after.set(setting, value).ok()?;
        if setting == Setting::UsbOverLimit && value == 0 {
            after.set(Setting::UsbCurrent, USB_SPEC_LIMIT).ok()?;
        }
        UsbLimits::read(&after)?;
        Some(after)
    }

    fn edit(
        &self,
        read: u32,
        alarm_review: Option<AlarmReview>,
        aquabus_review: Option<AquabusReview>,
        usb_review: Option<UsbReview>,
    ) -> Edit {
        Edit {
            read,
            changes: highflow::changes(&self.before, &self.after),
            alarm_review,
            aquabus_review,
            usb_review,
        }
    }
}

enum Expected {
    Settings(Settings),
    Names(Names),
}

struct Pending {
    serial: String,
    section: Section,
    expected: Expected,
    draft: Option<Draft>,
}

#[derive(Default)]
pub(super) struct State {
    volume: volume::Counter,
    serial: Option<String>,
    labels: Option<(String, Names)>,
    section: Option<Section>,
    query: u32,
    draft: Option<Draft>,
    backup: Option<backup::Preview>,
    pending: HashMap<u32, Pending>,
    display: display::Lists,
}

impl State {
    fn saving(&self, serial: &str) -> bool {
        self.pending.values().any(|p| p.serial == serial)
    }
}

fn section(view: DeviceView) -> Option<Section> {
    match view {
        DeviceView::Details => Some(Section::Backup),
        DeviceView::Sensors => Some(Section::Calibration),
        DeviceView::UsbCurrent => Some(Section::UsbCurrent),
        DeviceView::Aquabus => Some(Section::Aquabus),
        DeviceView::Standby => Some(Section::Standby),
        DeviceView::Display => Some(Section::Display),
        DeviceView::Rgbpx => Some(Section::Lighting),
        DeviceView::Names => Some(Section::Names),
        DeviceView::Alarms => Some(Section::Alarms),
        _ => None,
    }
}

fn belongs(before: &Settings, after: &Settings, area: Section) -> bool {
    before
        .differences(after)
        .iter()
        .all(|d| highflow::section(d.setting) == Some(area))
}

fn label(setting: Setting, names: Option<&Names>) -> String {
    match setting {
        Setting::AquabusAddress => tr("Aquabus address"),
        Setting::InternalOffset => tr("Coolant temperature offset (°C)"),
        Setting::ExternalOffset => tr("External temperature offset (°C)"),
        Setting::WaterQualityFullAt => tr("Conductivity at 100% quality (µS/cm)"),
        Setting::WaterQualityZeroAt => tr("Conductivity at 0% quality (µS/cm)"),
        Setting::Coolant => tr("Coolant"),
        Setting::Connector => tr("Connector bore"),
        Setting::CalibrationRate(p) => trf("Flow rate at point {0} (l/h)", &[&p.number()]),
        Setting::CalibrationCorrection(p) => trf("Correction at point {0} (%)", &[&p.number()]),
        _ if highflow::section(setting) == Some(Section::Standby) => standby::label(setting),
        _ if highflow::section(setting) == Some(Section::Alarms) => alarms::label(setting, names),
        _ => display::label(setting, names),
    }
}

fn value(setting: Setting, raw: i32, names: Option<&Names>) -> String {
    match (setting, raw) {
        (Setting::Coolant, 0) => "DP Ultra".into(),
        (Setting::Coolant, 1) => tr("Distilled water"),
        (Setting::Connector, 0) => tr("Over 7 mm"),
        (Setting::Connector, 1) => tr("Under 7 mm"),
        _ if highflow::section(setting) == Some(Section::Display) => {
            display::value(setting, raw, names)
        }
        _ if highflow::section(setting) == Some(Section::Alarms) => alarms::value(setting, raw),
        _ if highflow::section(setting) == Some(Section::Standby) => {
            if raw == 0 {
                tr("No")
            } else {
                tr("Yes")
            }
        }
        _ => setting.format(raw),
    }
}

fn field(settings: &Settings, setting: Setting) -> PropRow {
    let raw = settings.get(setting);
    let name = label(setting, None);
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
        &[&value(setting, 0, None), &value(setting, 1, None)],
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
        lights: lighting::Editor::default(),
        names: snapshot
            .names
            .unwrap_or_else(|| {
                Err(tr(
                    "Update the Coldplate service to edit names on this high flow NEXT.",
                ))
            })
            .and_then(names::Editor::new),
        firmware: snapshot.firmware,
        alarms: snapshot.alarms.map(|samples| *samples),
        after: before.clone(),
        before,
        previous,
    })
}

impl Controller {
    pub(super) fn flow_reading_label(&self, key: &str, label: &str) -> String {
        let slot = match key {
            "flow1" | "flow" | "flow2" => NameSlot::Flow,
            "quality2" | "quality" => NameSlot::WaterQuality,
            "conductivity3" | "conductivity" => NameSlot::Conductivity,
            "temp1" | "internal" => NameSlot::Internal,
            "temp2" | "external" => NameSlot::External,
            "power1" | "power" => NameSlot::Power,
            _ => return label.to_string(),
        };
        let names = self
            .highflow
            .labels
            .as_ref()
            .filter(|(serial, _)| self.highflow.serial.as_ref() == Some(serial))
            .map(|(_, names)| names);
        names::named(names, slot, label)
    }

    pub(super) fn flow_firmware(&self) -> Option<u16> {
        self.highflow.draft.as_ref().map(|draft| draft.firmware)
    }

    pub(super) fn clear_flow(&mut self) {
        self.clear_volume();
        if self.highflow.serial.take().is_some() {
            self.highflow.draft = None;
            self.highflow.backup = None;
            self.highflow.section = None;
            if let Some(window) = self.window.upgrade() {
                window.global::<App>().set_flow_setup(FlowSetup::default());
            }
        }
    }

    pub(super) fn disconnect_flow(&mut self) {
        self.clear_flow();
        self.disconnect_volume();
        if !self.highflow.pending.is_empty() {
            self.highflow.pending.clear();
            self.problem(&tr("The save is unconfirmed. Read the high flow NEXT again before making another change."));
        }
    }

    pub(super) fn follow_flow(&mut self, app: &App, selected: Option<&OtherDevice>) {
        let (Some(device), Some(area)) = (
            selected.filter(|d| {
                d.highflow
                    && app.get_can_calibrate_flow()
                    && app.get_service_connected()
                    && (app.get_other_view() != DeviceView::Details || app.get_can_name_flow())
            }),
            section(app.get_other_view()),
        ) else {
            self.clear_flow();
            return;
        };
        let serial = device.serial.to_string();
        if self.highflow.serial.as_ref() == Some(&serial) {
            if self.highflow.section != Some(area) {
                self.highflow.section = Some(area);
                if self.highflow.saving(&serial) {
                    self.highflow.draft = None;
                    app.set_flow_setup(FlowSetup {
                        saving: true,
                        ..Default::default()
                    });
                }
                self.restore_flow(false);
            }
            return;
        }
        self.clear_flow();
        self.highflow.section = Some(area);
        self.highflow.serial = Some(serial.clone());
        if self.highflow.saving(&serial) {
            app.set_flow_setup(FlowSetup {
                saving: true,
                ..Default::default()
            });
            return;
        }
        self.request_flow(app, serial);
    }

    fn request_flow(&mut self, app: &App, serial: String) {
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
                with_names: app.get_can_name_flow(),
                edit: None,
            },
            Awaiting::HighFlow(query),
        );
    }

    pub(super) fn read_flow(&mut self) {
        self.clear_flow();
        self.refresh_other_readings();
    }

    pub(super) fn flow_failure(&mut self, query: u32, mut message: String) {
        let saved = self.highflow.pending.remove(&query);
        let target = self.highflow.serial.as_ref();
        let current = match &saved {
            Some(p) => target == Some(&p.serial),
            None => {
                self.highflow.query == query
                    && target.is_some_and(|serial| !self.highflow.saving(serial))
            }
        };
        if current && let Some(window) = self.window.upgrade() {
            self.highflow.draft = None;
            let app = window.global::<App>();
            if saved.is_some() && !app.get_flow_setup().changes.is_empty() {
                super::quadro::add_unsent(&mut message);
            }
            app.set_flow_setup(FlowSetup {
                problem: message.into(),
                ..Default::default()
            });
        } else if saved.is_some() {
            self.problem(&message);
        }
    }

    pub(super) fn flow_written(&mut self, serial: &str, query: u32) {
        let state = &mut self.highflow;
        if state.serial.as_deref() == Some(serial)
            && state.query == query
            && let Some(saving) = state.pending.get_mut(&query)
            && saving.serial == serial
            && state.section == Some(saving.section)
            && let Some(mut draft) = saving.draft.take()
        {
            draft.previous = None;
            match &saving.expected {
                Expected::Settings(settings) => draft.before.clone_from(settings),
                Expected::Names(names) => {
                    let written = highflow::names::Snapshot::new(names, None);
                    draft.names = names::Editor::new(written);
                }
            }
            state.draft = Some(draft);
            self.show_flow(false);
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
            Some(p) => p.serial == serial,
            None => current && self.highflow.query == query && self.highflow.draft.is_none(),
        } {
            return;
        }
        let mut draft = match result.and_then(parse) {
            Ok(draft) => draft,
            Err(message) => return self.flow_failure(query, message),
        };
        if pending.is_some_and(|p| match &p.expected {
            Expected::Settings(expected) => draft.before != *expected,
            Expected::Names(expected) => draft.saved_names() != Some(expected),
        }) {
            return self.flow_failure(query, tr("The high flow NEXT read-back differs from the settings you approved. Read the device again."));
        }
        let saved = self
            .highflow
            .pending
            .remove(&query)
            .is_some_and(|p| Some(p.section) == self.highflow.section);
        if !current {
            return;
        }
        if query != self.highflow.query {
            return self.read_flow();
        }
        if self
            .highflow
            .backup
            .as_ref()
            .is_some_and(|file| file.data.device.firmware != draft.firmware)
        {
            self.highflow.backup = None;
        }
        self.highflow.labels = draft
            .saved_names()
            .map(|names| (serial.to_owned(), names.clone()));
        if let Some(prepared) = self.highflow.draft.take() {
            draft.after = prepared.after;
            draft.lights = prepared.lights;
            if let (Ok(names), Ok(editor)) = (&mut draft.names, prepared.names) {
                names.rows = editor.rows;
            }
        }
        self.highflow.draft = Some(draft);
        self.show_flow(saved);
        self.refresh_other_readings();
    }

    pub(super) fn show_flow(&self, saved: bool) {
        let (Some(window), Some(serial), Some(draft), Some(area)) = (
            self.window.upgrade(),
            &self.highflow.serial,
            &self.highflow.draft,
            self.highflow.section,
        ) else {
            return;
        };
        let usb = highflow::usb_review(&draft.before, &draft.after);
        let changes = if let Some(UsbReview { from, to }) = usb {
            let permission = |limits: UsbLimits| {
                if limits.over_limit {
                    tr("On")
                } else {
                    tr("Off")
                }
            };
            trf(
                "Allow more than 500 mA  {0} → {1}\nLED current limit  {2} mA → {3} mA",
                &[
                    &permission(from),
                    &permission(to),
                    &from.milliamps,
                    &to.milliamps,
                ],
            )
        } else if area == Section::Lighting {
            lighting::summary(&draft.before, &draft.after, draft.saved_names())
        } else {
            draft
                .before
                .differences(&draft.after)
                .iter()
                .map(|d| {
                    trf(
                        "{0}  {1} → {2}",
                        &[
                            &label(d.setting, draft.saved_names()),
                            &value(d.setting, d.from, draft.saved_names()),
                            &value(d.setting, d.to, draft.saved_names()),
                        ],
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        let address = highflow::aquabus_review(&draft.before, &draft.after);
        let review = highflow::alarm_review(&draft.before, &draft.after);
        let error = if changes.is_empty() {
            String::new()
        } else {
            draft
                .edit(self.highflow.query, review, address, usb)
                .approved(&draft.before, draft.alarms.as_ref())
                .err()
                .unwrap_or_default()
        };
        let mut setup = FlowSetup {
            device: trf("high flow NEXT {0}", &[serial]).into(),
            firmware_note: super::settings::unknown_firmware(
                &coldplate_proto::versions::HIGH_FLOW_NEXT,
                draft.firmware,
            )
            .into(),
            changes: changes.into(),
            problem: error.into(),
            confirmation: match review {
                None if usb.is_some() => FlowConfirmation::UsbChecked,
                None if address.is_some() => FlowConfirmation::AquabusChecked,
                None => FlowConfirmation::None,
                Some(AlarmReview::OutputChecked) => FlowConfirmation::OutputChecked,
                Some(AlarmReview::SignalDisconnected) => FlowConfirmation::SignalDisconnected,
            },
            previous: draft
                .previous
                .as_ref()
                .is_some_and(|old| belongs(&draft.before, old, area)),
            session: self.highflow.query as i32,
            saving: self.highflow.pending.contains_key(&self.highflow.query),
            saved,
            ..Default::default()
        };
        match area {
            Section::Backup => backup::show(
                &mut setup,
                draft,
                self.highflow.backup.as_ref(),
                window.global::<App>().get_can_edit_flow_standby(),
            ),
            Section::UsbCurrent => {
                setup.usb = draft.usb(setup.session);
                setup.usb_known = UsbLimits::read(&draft.before).is_some();
            }
            Section::Aquabus => {
                let setting = Setting::AquabusAddress;
                setup.address = FlowAddress {
                    session: setup.session,
                    from: draft.before.get(setting),
                    to: draft.after.get(setting),
                };
                setup.address_known = setting.accepts(setup.address.from);
                if draft.before.get(Setting::StandbyWithoutAquabus) != 0 {
                    setup.standby_warning = tr("“Allow standby without aquabus” is on. Check the Standby page before changing the address.").into();
                }
            }
            Section::Standby => standby::show(&mut setup, draft),
            Section::Alarms => alarms::show(&mut setup, draft),
            Section::Names => match &draft.names {
                Ok(names) => names.show(&mut setup),
                Err(message) => setup.problem = message.as_str().into(),
            },
            Section::Lighting => draft.lights.show(
                &mut setup,
                &draft.before,
                &draft.after,
                draft.saved_names(),
                window.global::<App>().get_can_edit_flow_rgbpx(),
            ),
            Section::Display => display::show(
                &mut setup,
                &self.highflow.display,
                &draft.before,
                &draft.after,
                draft.saved_names(),
            ),
            Section::Calibration => {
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
                setup.fields = ModelRc::from(fields.as_slice());
                setup.points = ModelRc::from(points.as_slice());
            }
        }
        let app = window.global::<App>();
        if matches!(area, Section::Alarms | Section::Calibration) {
            setup = setup.fill_rows_of(&app.get_flow_setup());
        }
        app.set_flow_setup(setup);
    }

    pub(super) fn edit_flow(&mut self, key: &str, raw: &str) {
        let (Some(draft), Some(area), Some(window)) = (
            &mut self.highflow.draft,
            self.highflow.section,
            self.window.upgrade(),
        ) else {
            return;
        };
        let app = window.global::<App>();
        let change = match area {
            Section::Names => {
                if app.get_can_name_flow()
                    && let Ok(editor) = &draft.names
                {
                    editor.edit(key, raw);
                    self.show_flow(false);
                }
                return;
            }
            Section::Lighting => {
                if key == "select" || app.get_can_edit_flow_rgbpx() {
                    draft.lights.edit(
                        &draft.before,
                        &mut draft.after,
                        self.highflow.query as i32,
                        key,
                        raw,
                    );
                    self.show_flow(false);
                }
                return;
            }
            Section::Alarms => {
                if !app.get_can_edit_flow_alarms() {
                    return;
                }
                raw.parse().ok().and_then(|value| alarms::edit(key, value))
            }
            Section::Display => {
                if !app.get_can_edit_flow_display() {
                    return;
                }
                raw.parse().ok().and_then(|value| display::edit(key, value))
            }
            Section::UsbCurrent => {
                if app.get_can_edit_flow_usb()
                    && let Some(after) = draft.edit_usb(key, raw)
                {
                    draft.after = after;
                    self.show_flow(false);
                }
                return;
            }
            Section::Aquabus
                if !app.get_can_edit_flow_aquabus()
                    || !Setting::AquabusAddress
                        .accepts(draft.before.get(Setting::AquabusAddress)) =>
            {
                return;
            }
            Section::Standby if !app.get_can_edit_flow_standby() => return,
            Section::Standby | Section::Calibration | Section::Aquabus => {
                key.parse::<Setting>().ok().zip(raw.parse().ok())
            }
            Section::Backup => return,
        };
        if let Some((setting, raw)) = change
            && highflow::section(setting) == Some(area)
            && draft.after.set(setting, raw).is_ok()
        {
            self.show_flow(false);
        }
    }

    pub(super) fn restore_flow(&mut self, previous: bool) {
        let (Some(draft), Some(area)) = (&mut self.highflow.draft, self.highflow.section) else {
            return;
        };
        if previous {
            let Some(window) = self.window.upgrade() else {
                return;
            };
            let app = window.global::<App>();
            if (area == Section::Standby && !app.get_can_edit_flow_standby())
                || (area == Section::Aquabus && !app.get_can_edit_flow_aquabus())
                || (area == Section::UsbCurrent && !app.get_can_edit_flow_usb())
            {
                return;
            }
        }
        if let Ok(editor) = &mut draft.names
            && (area == Section::Names || !previous)
        {
            editor.restore(previous);
        }
        draft.after = if previous && area != Section::Names {
            let Some(old) = draft
                .previous
                .as_ref()
                .filter(|old| belongs(&draft.before, old, area))
            else {
                return;
            };
            old.clone()
        } else {
            draft.before.clone()
        };
        self.show_flow(false);
    }

    pub(super) fn apply_flow(
        &mut self,
        confirmation: FlowConfirmation,
        address: FlowAddress,
        usb: FlowUsb,
    ) {
        let (Some(window), Some(serial), Some(draft), Some(area)) = (
            self.window.upgrade(),
            &self.highflow.serial,
            &self.highflow.draft,
            self.highflow.section,
        ) else {
            return;
        };
        let app = window.global::<App>();
        if !app.get_service_connected()
            || !app.get_can_calibrate_flow()
            || window.get_page() != crate::Page::OtherDevice
            || section(app.get_other_view()) != Some(area)
            || area == Section::Backup
            || self.highflow.pending.contains_key(&self.highflow.query)
            || (area == Section::Display && !app.get_can_edit_flow_display())
            || (area == Section::Standby && !app.get_can_edit_flow_standby())
            || (area == Section::Aquabus && !app.get_can_edit_flow_aquabus())
            || (area == Section::UsbCurrent && !app.get_can_edit_flow_usb())
            || (area == Section::Lighting && !app.get_can_edit_flow_rgbpx())
            || (area == Section::Names && !app.get_can_name_flow())
            || (area == Section::Alarms && !app.get_can_edit_flow_alarms())
            || !belongs(&draft.before, &draft.after, area)
            || app
                .get_other_devices()
                .row_data(app.get_other_selected() as usize)
                .is_none_or(|d| !d.highflow || d.serial.as_str() != serial)
        {
            return;
        }
        let (edit, expected) = if area == Section::Names {
            let Some((edit, after)) = draft
                .names
                .as_ref()
                .ok()
                .and_then(|n| n.approved(self.highflow.query))
            else {
                return;
            };
            (Change::Names(edit), Expected::Names(after))
        } else {
            let (review, aquabus, current) = match confirmation {
                FlowConfirmation::UsbChecked => {
                    if area != Section::UsbCurrent || usb != draft.usb(self.highflow.query as i32) {
                        return;
                    }
                    (
                        None,
                        None,
                        highflow::usb_review(&draft.before, &draft.after),
                    )
                }
                FlowConfirmation::None => (None, None, None),
                FlowConfirmation::OutputChecked => (Some(AlarmReview::OutputChecked), None, None),
                FlowConfirmation::SignalDisconnected => {
                    (Some(AlarmReview::SignalDisconnected), None, None)
                }
                FlowConfirmation::AquabusChecked => {
                    let (Ok(from), Ok(to)) = (u8::try_from(address.from), u8::try_from(address.to))
                    else {
                        return;
                    };
                    if area != Section::Aquabus || address.session != self.highflow.query as i32 {
                        return;
                    }
                    (None, Some(AquabusReview { from, to }), None)
                }
            };
            let edit = draft.edit(self.highflow.query, review, aquabus, current);
            if edit.approved(&draft.before, draft.alarms.as_ref()).as_ref() != Ok(&draft.after) {
                return;
            }
            (
                Change::Settings(edit),
                Expected::Settings(draft.after.clone()),
            )
        };
        let query = self.highflow.query.wrapping_add(1);
        let serial = serial.clone();
        let early = matches!(area, Section::Display | Section::Lighting | Section::Names);
        self.highflow.pending.insert(
            query,
            Pending {
                serial: serial.clone(),
                section: area,
                expected,
                draft: self.highflow.draft.take().filter(|_| early),
            },
        );
        self.highflow.query = query;
        app.set_flow_setup(FlowSetup {
            saving: true,
            ..Default::default()
        });
        self.send(
            Request::HighFlowSettings {
                serial,
                query,
                with_names: app.get_can_name_flow(),
                edit: Some(edit),
            },
            Awaiting::HighFlow(query),
        );
    }
}
