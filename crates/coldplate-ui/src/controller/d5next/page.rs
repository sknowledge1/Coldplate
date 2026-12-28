use coldplate_ipc::SettingChange;
use coldplate_ipc::d5next::{
    Calibration, Edit, PageEdit, PumpEdit, Snapshot, alarm_changes, changes_flow_sensor,
    changes_pump_flow, display_changes, sensor_changes,
};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::d5next::{
    AlarmField, Channel, DisplayField, FLOW_PULSES, Mode, SensorField, Settings,
};
use coldplate_proto::octo::{Coolant, FlowSensorChoice, FlowSensorType};
use slint::ComponentHandle;

use super::super::Controller;
use super::{display, reviews, update_for_pages};
use crate::{App, D5Alarms, D5PageChange, D5Sensors, D5Setup, DeviceView};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Group {
    Sensors,
    Alarms,
    Display,
}

fn known_sensor(pulses: u16) -> Option<FlowSensorChoice> {
    FLOW_PULSES
        .contains(&pulses)
        .then(|| FlowSensorChoice::from_pulses(pulses, false))
        .flatten()
}

fn unknown_pulses(before: &Settings, draft: &Settings) -> Vec<u16> {
    let mut found: Vec<_> = [before, draft]
        .map(Settings::flow_pulses)
        .into_iter()
        .filter(|pulses| !FLOW_PULSES.contains(pulses))
        .collect();
    found.dedup();
    found
}

fn sensor_name(pulses: u16) -> String {
    match known_sensor(pulses) {
        Some(choice) => choice.sensor.name().to_owned(),
        // i18n: a pump works out this flow itself, no flow sensor is connected
        None if pulses == 0 => tr("Virtual flow sensor"),
        // i18n: a flow sensor Coldplate does not know; {0} is its number of impulses per liter
        None => trf("Unknown ({0} impulses per liter)", &[&pulses]),
    }
}

fn choose_sensor(before: &Settings, draft: &Settings, index: usize) -> Option<Settings> {
    let unknown = FlowSensorType::ALL.len() + 1;
    let pulses = if index == 0 {
        0
    } else if index < unknown {
        let sensor = FlowSensorType::ALL[index - 1];
        std::iter::once(before.flow_pulses())
            .chain(FLOW_PULSES)
            .find(|&pulses| known_sensor(pulses).is_some_and(|choice| choice.sensor == sensor))?
    } else {
        *unknown_pulses(before, draft).get(index - unknown)?
    };
    draft
        .restoring_sensor(SensorField::FlowPulses, pulses.into())
        .ok()
}

fn combine(draft: &Settings, key: &str, index: usize) -> Option<Settings> {
    let mut choice = known_sensor(draft.flow_pulses())?;
    match key {
        "coolant" => choice.coolant = *Coolant::ALL.get(index)?,
        _ => choice.small_fittings = index == 1,
    }
    draft
        .with_sensor(SensorField::FlowPulses, choice.pulses().into())
        .ok()
}

fn unavailable(draft: &Settings, key: &str, value: &str) -> bool {
    matches!(key, "coolant" | "fittings")
        && value
            .parse()
            .is_ok_and(|index| combine(draft, key, index).is_none())
}

fn hundredths(raw: i32, unit: &str) -> String {
    format!("{:.2} {unit}", f64::from(raw) / 100.0)
}

fn sensor_rows(before: &Settings, after: &Settings) -> Vec<D5PageChange> {
    let coolant = |settings: &Settings| match known_sensor(settings.flow_pulses()) {
        Some(choice) if choice.coolant == Coolant::Water => tr("Water"),
        Some(_) => "DP Ultra".to_owned(),
        None => "–".to_owned(),
    };
    let fittings = |settings: &Settings| match known_sensor(settings.flow_pulses()) {
        Some(choice) if choice.sensor.minds_fittings() && choice.small_fittings => {
            tr("Inner diameter of 7 mm or less")
        }
        Some(choice) if choice.sensor.minds_fittings() => tr("Inner diameter over 7 mm"),
        _ => "–".to_owned(),
    };
    let name = |settings: &Settings| sensor_name(settings.flow_pulses());
    let number = |field: SensorField, unit: &'static str| {
        move |settings: &Settings| hundredths(field.get(settings), unit)
    };
    let row = |label: String, value: &dyn Fn(&Settings) -> String| {
        let (from, to) = (value(before), value(after));
        (from != to).then(|| D5PageChange {
            label: label.into(),
            before: from.into(),
            after: to.into(),
            ..Default::default()
        })
    };
    [
        row(tr("Coolant offset"), &number(SensorField::Offset, "K")),
        row(tr("Sensor type"), &name),
        row(tr("Coolant"), &coolant),
        row(tr("Fittings"), &fittings),
        row(
            tr("Flow correction"),
            &number(SensorField::FlowCorrection, "%"),
        ),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn flow_uses(settings: &Settings) -> String {
    let mut uses = Vec::new();
    if settings.alarm_on(AlarmField::Flow) {
        uses.push(tr(
            "The flow alarm uses this reading. A wrong sensor or correction can delay the alarm or set it off.",
        ));
    }
    if settings.alarm_on(AlarmField::FullPump) {
        uses.push(tr("During a flow alarm the pump runs at 100 %."));
    }
    if settings.control(Channel::Pump).mode == Mode::Flow {
        uses.push(tr(
            "The pump follows this flow. A wrong sensor or correction changes its speed.",
        ));
    }
    uses.join(" ")
}

fn sensor_caution(before: &Settings, after: &Settings) -> String {
    let mut caution = Vec::new();
    if before.coolant_correction_centidegrees() != after.coolant_correction_centidegrees() {
        caution.push(tr(
            "This can slow the pump or fan and change when alarms sound. Check cooling after saving.",
        ));
    }
    let flow = flow_caution(before, after);
    if !flow.is_empty() {
        caution.push(flow);
    }
    caution.join(" ")
}

pub(super) fn flow_caution(before: &Settings, after: &Settings) -> String {
    if !changes_flow_sensor(before, after) {
        return String::new();
    }
    let mut caution = flow_uses(after);
    if after.flow_pulses() != 0 && after.flow_pulses() != before.flow_pulses() {
        if !caution.is_empty() {
            caution.push(' ');
        }
        caution.push_str(&shared_connector());
    }
    caution
}

fn shared_connector() -> String {
    tr(
        "A flow sensor uses the fan connector in place of a fan. Do not save fan settings while it is connected.",
    )
}

fn sensors(before: &Settings, draft: &Settings) -> D5Sensors {
    let pulses = draft.flow_pulses();
    let choice = known_sensor(pulses);
    let unknown = unknown_pulses(before, draft);
    let mut names: Vec<slint::SharedString> = vec![sensor_name(0).into()];
    names.extend(FlowSensorType::ALL.map(|sensor| sensor.name().into()));
    let sensor = match choice {
        Some(choice) => FlowSensorType::ALL
            .iter()
            .position(|sensor| *sensor == choice.sensor)
            .map_or(0, |at| at + 1),
        None => unknown
            .iter()
            .position(|&count| count == pulses)
            .map_or(0, |at| at + names.len()),
    };
    names.extend(unknown.into_iter().map(|count| sensor_name(count).into()));
    D5Sensors {
        offset: SensorField::Offset.get(draft),
        saved_offset: SensorField::Offset.get(before),
        correction: SensorField::FlowCorrection.get(draft),
        names: names.as_slice().into(),
        sensor: sensor as i32,
        known: choice.is_some(),
        coolant: i32::from(choice.is_some_and(|choice| choice.coolant == Coolant::Water)),
        fittings: i32::from(choice.is_some_and(|choice| choice.small_fittings)),
        minds_fittings: choice.is_some_and(|choice| choice.sensor.minds_fittings()),
        uses: flow_uses(draft).into(),
        changes_flow: changes_flow_sensor(before, draft),
        steers_pump: changes_pump_flow(before, draft),
        connector: if pulses == 0 {
            String::new()
        } else {
            shared_connector()
        }
        .into(),
        ..Default::default()
    }
}

fn alarm_label(field: AlarmField) -> String {
    match field {
        AlarmField::Buzzer => tr("Sound the buzzer during an alarm"),
        AlarmField::Blink => tr("Flash red during an alarm"),
        AlarmField::Flow => tr("Flow alarm"),
        AlarmField::FlowLimit => tr("Flow alarm limit"),
        AlarmField::FullPump => tr("Run the pump at 100 % during a flow alarm"),
        AlarmField::Coolant => tr("Coolant alarm"),
        AlarmField::CoolantLimit => tr("Coolant alarm limit"),
        AlarmField::Fan => tr("Fan alarm"),
    }
}

fn alarm_row(field: AlarmField, from: i32, to: i32) -> D5PageChange {
    let shown = |raw: i32| if raw != 0 { tr("On") } else { tr("Off") };
    D5PageChange {
        label: alarm_label(field).into(),
        before: shown(from).into(),
        after: shown(to).into(),
        from,
        to,
        temperature: field == AlarmField::CoolantLimit,
        flow: field == AlarmField::FlowLimit,
    }
}

fn weaker_alarms(before: &Settings, after: &Settings) -> bool {
    AlarmField::ALL
        .into_iter()
        .filter(|field| *field != AlarmField::CoolantLimit)
        .any(|field| field.get(after) < field.get(before))
}

pub(super) fn limit_caution(before: &Settings, after: &Settings) -> String {
    if after.alarm_coolant_limit_centidegrees() <= before.alarm_coolant_limit_centidegrees() {
        return String::new();
    }
    if !after.alarm_on(AlarmField::Coolant) {
        return tr(
            "The coolant alarm is off, so the pump gives no coolant warning. Check cooling after saving.",
        );
    }
    tr(
        "The pump will warn later. The coolant can get hotter before the alarm goes off. Check cooling after saving.",
    )
}

fn alarm_caution(before: &Settings, after: &Settings) -> String {
    let mut caution = limit_caution(before, after);
    if weaker_alarms(before, after) {
        if !caution.is_empty() {
            caution.push(' ');
        }
        caution.push_str(&tr(
            "This can delay an alarm or silence it. Check cooling after saving.",
        ));
    }
    caution
}

impl Group {
    pub(super) fn of(view: DeviceView) -> Option<Self> {
        match view {
            DeviceView::Sensors => Some(Self::Sensors),
            DeviceView::Alarms => Some(Self::Alarms),
            DeviceView::Display => Some(Self::Display),
            _ => None,
        }
    }

    pub(super) fn editable(self, app: &App) -> bool {
        match self {
            Self::Sensors => app.get_can_calibrate_d5(),
            Self::Alarms => app.get_can_edit_d5_pages() || app.get_can_limit_d5(),
            Self::Display => app.get_can_edit_d5_pages(),
        }
    }

    pub(super) fn needs_update(self, app: &App, before: &Settings, after: &Settings) -> bool {
        if self == Self::Sensors {
            return !app.get_can_edit_d5_flow() && changes_flow_sensor(before, after);
        }
        !app.get_can_edit_d5_pages()
            && self
                .changes(before, after)
                .iter()
                .any(|change| change.name != AlarmField::CoolantLimit.name())
    }

    fn changes(self, before: &Settings, after: &Settings) -> Vec<SettingChange> {
        match self {
            Self::Sensors => sensor_changes(before, after),
            Self::Alarms => alarm_changes(before, after),
            Self::Display => display_changes(before, after),
        }
    }

    pub(super) fn edit(
        self,
        read: u32,
        before: &Settings,
        after: &Settings,
        confirm_pump: bool,
    ) -> Edit {
        if self == Self::Sensors && !changes_flow_sensor(before, after) {
            return Edit::Calibration(Calibration {
                read,
                offset: after.coolant_correction_centidegrees(),
            });
        }
        let changes = self.changes(before, after);
        match self {
            Self::Sensors => Edit::Sensors(PumpEdit {
                read,
                changes,
                confirm_pump,
            }),
            Self::Alarms => Edit::Alarms(PageEdit { read, changes }),
            Self::Display => Edit::Display(PageEdit { read, changes }),
        }
    }

    fn apply(self, snapshot: &Snapshot, changes: &[SettingChange]) -> Result<Settings, String> {
        match self {
            Self::Sensors => snapshot.sensors(changes),
            Self::Alarms => snapshot.alarms(changes),
            Self::Display => snapshot.display(changes),
        }
    }

    fn change(
        self,
        before: &Settings,
        draft: &Settings,
        key: &str,
        entered: &str,
    ) -> Result<Settings, String> {
        if self == Self::Display {
            return display::change(draft, key, entered);
        }
        let invalid = || tr("Read the D5 NEXT settings again.");
        if self == Self::Sensors && matches!(key, "sensor" | "coolant" | "fittings") {
            let index = entered.parse().map_err(|_| invalid())?;
            return if key == "sensor" {
                choose_sensor(before, draft, index)
            } else {
                combine(draft, key, index)
            }
            .ok_or_else(invalid);
        }
        let value = entered.parse().map_err(|_| invalid())?;
        if self == Self::Sensors {
            return draft.with_sensor(SensorField::named(key)?, value);
        }
        draft.with_alarm(AlarmField::named(key)?, value)
    }

    fn undo(self, snapshot: &Snapshot, previous: bool) -> &[SettingChange] {
        match (self, previous) {
            (Self::Sensors, true) => &snapshot.previous_sensors,
            (Self::Sensors, false) => &snapshot.original_sensors,
            (Self::Alarms, true) => &snapshot.previous_alarms,
            (Self::Alarms, false) => &snapshot.original_alarms,
            (Self::Display, true) => &snapshot.previous_display,
            (Self::Display, false) => &snapshot.original_display,
        }
    }

    fn restores(self, snapshot: &Snapshot, draft: &Settings, previous: bool) -> bool {
        let undo = self.undo(snapshot, previous);
        !undo.is_empty()
            && (self != Self::Sensors || self.apply(snapshot, undo).as_ref() != Ok(draft))
    }

    pub(super) fn differences(self, before: &Settings, after: &Settings) -> Vec<D5PageChange> {
        match self {
            Self::Sensors => sensor_rows(before, after),
            Self::Alarms => AlarmField::ALL
                .into_iter()
                .map(|field| (field, field.get(before), field.get(after)))
                .filter(|(_, from, to)| from != to)
                .map(|(field, from, to)| alarm_row(field, from, to))
                .collect(),
            Self::Display => DisplayField::all()
                .map(|field| (field, field.get(before), field.get(after)))
                .filter(|(_, from, to)| from != to)
                .map(|(field, from, to)| D5PageChange {
                    label: display::label(field).into(),
                    before: display::value(field, from).into(),
                    after: display::value(field, to).into(),
                    ..Default::default()
                })
                .collect(),
        }
    }

    fn caution(self, before: &Settings, after: &Settings) -> String {
        match self {
            Self::Sensors => sensor_caution(before, after),
            Self::Alarms => alarm_caution(before, after),
            Self::Display => display::caution(before, after),
        }
    }

    pub(super) fn show(self, setup: &mut D5Setup, before: &Settings, draft: &Settings) {
        setup.page_changes = self.differences(before, draft).as_slice().into();
        setup.page_caution = self.caution(before, draft).into();
        match self {
            Self::Sensors => setup.sensors = sensors(before, draft),
            Self::Alarms => {
                setup.alarms = D5Alarms {
                    buzzer: draft.alarm_on(AlarmField::Buzzer),
                    blink: draft.alarm_on(AlarmField::Blink),
                    flow: draft.alarm_on(AlarmField::Flow),
                    flow_limit: AlarmField::FlowLimit.get(draft),
                    full_pump: draft.alarm_on(AlarmField::FullPump),
                    coolant: draft.alarm_on(AlarmField::Coolant),
                    coolant_limit: AlarmField::CoolantLimit.get(draft),
                    fan: draft.alarm_on(AlarmField::Fan),
                };
            }
            Self::Display => {
                setup.display = display::rows(draft).fill_rows_of(&setup.display);
            }
        }
    }

    pub(super) fn open(self, setup: &mut D5Setup, snapshot: &Snapshot, settings: &Settings) {
        self.show(setup, settings, settings);
        self.offer(setup, snapshot, settings);
    }
}

impl Group {
    fn offer(self, setup: &mut D5Setup, snapshot: &Snapshot, draft: &Settings) {
        let value = |previous| match self.undo(snapshot, previous) {
            [only] if only.name == SensorField::Offset.name() => hundredths(only.value, "K"),
            _ => String::new(),
        };
        setup.page_previous = self.restores(snapshot, draft, true);
        setup.page_original = self.restores(snapshot, draft, false);
        setup.sensors.previous = value(true).into();
        setup.sensors.original = value(false).into();
    }
}

impl Controller {
    pub(in crate::controller) fn edit_d5_page(&mut self, field: &str, value: &str) {
        let (Some(window), Some(snapshot), Some(draft), Some(group)) = (
            self.window.upgrade(),
            &self.d5.snapshot,
            &mut self.d5.draft,
            self.d5.view.and_then(Group::of),
        ) else {
            return;
        };
        let app = window.global::<App>();
        let mut setup = app.get_d5_setup();
        if (setup.reading && (!setup.written || reviews(field)))
            || !group.editable(&app)
            || self.d5.view != Some(app.get_other_view())
            || (setup.review && field != "back")
        {
            return;
        }
        let Some(before) = snapshot.current() else {
            return;
        };
        let refused = group == Group::Sensors && unavailable(draft, field, value);
        let update = match field {
            _ if refused => Ok(draft.clone()),
            "discard" => Ok(before.clone()),
            "previous" | "original" => {
                group.apply(snapshot, group.undo(snapshot, field == "previous"))
            }
            "review" | "back" => Ok(draft.clone()),
            _ => group.change(&before, draft, field, value),
        };
        let checked = update.and_then(|next| {
            *draft = next;
            if *draft != before {
                if group.needs_update(&app, &before, draft) {
                    return Err(update_for_pages());
                }
                group.apply(snapshot, &group.changes(&before, draft))?;
            }
            Ok(())
        });
        setup.saved = false;
        setup.warning = checked.err().unwrap_or_default().into();
        setup.review = reviews(field) && setup.warning.is_empty() && *draft != before;
        group.show(&mut setup, &before, draft);
        group.offer(&mut setup, snapshot, draft);
        if refused {
            setup.sensors.note = tr(
                "Coldplate does not know the pulse rate for this combination of sensor, coolant and fittings. Your previous choice stays.",
            )
            .into();
        }
        app.set_d5_setup(setup);
        if group == Group::Sensors {
            self.refresh_other_readings();
        }
    }
}
