use coldplate_ipc::aquaero::{
    ALARM_LEVEL_COUNT, AlarmKind, Names, Snapshot, next_alarm, stored_alarms,
};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::aquaero::Settings;
use slint::{Model, SharedString};

use super::alarms::model;
use super::controllers::{Choices, limit, sources};
use super::show::keep;
use super::{Controller, Source, uses_fahrenheit};
use crate::controller::settings::TemperatureUnit;
use crate::{App, AquaeroAlarm, AquaeroAlarmPage, AquaeroAlarmStep, AquaeroChoices};

pub(super) type Place = (AlarmKind, u8);

/// The source of a pump alarm that watches pump 1. No other is known.
const PUMP_1: i32 = 0xDE;

const FLOW_MOST: i32 = 32_767;

struct Units {
    fahrenheit: bool,
    flow: &'static str,
    /// From stored tenths of l/h to hundredths of the shown unit.
    flow_factor: f64,
    flow_decimals: i32,
}

/// Adds the stored alarms to those on the page, which keep their order.
fn extend(alarms: &mut Vec<Place>, settings: &Settings) {
    for alarm in stored_alarms(settings) {
        if !alarms.contains(&alarm) {
            alarms.push(alarm);
        }
    }
}

fn keep_rows(old: &AquaeroAlarmPage, new: &mut AquaeroAlarmPage) {
    let mut alarms: Vec<_> = new.alarms.iter().collect();
    for (old, new) in old.alarms.iter().zip(&mut alarms) {
        let mut steps: Vec<_> = new.steps.iter().collect();
        for (old, new) in old.steps.iter().zip(&mut steps) {
            keep(&old.choices, &mut new.choices);
        }
        new.steps = model(steps);
        keep(&old.steps, &mut new.steps);
        keep(&old.modes, &mut new.modes);
        keep(&old.sources.names, &mut new.sources.names);
    }
    new.alarms = model(alarms);
    keep(&old.alarms, &mut new.alarms);
    keep(&old.levels, &mut new.levels);
    keep(&old.kinds, &mut new.kinds);
    keep(&old.fans, &mut new.fans);
}

fn kind_at(index: i32) -> Option<AlarmKind> {
    AlarmKind::ALL.get(usize::try_from(index).ok()?).copied()
}

impl Controller {
    pub(super) fn show_aquaero_alarm_list(&self, app: &App) {
        let (Some(settings), Some(snapshot), Some(unit)) = (
            self.aquaero_alarm_settings(),
            self.aquaero.shown(),
            &self.aquaero.selected,
        ) else {
            app.set_aquaero_alarms(AquaeroAlarmPage::default());
            return;
        };
        let fahrenheit = self.play.ui.temperature == TemperatureUnit::Fahrenheit;
        let (factor, _, unit_name, decimals) = self.shown_as("l/h", 1);
        let units = Units {
            fahrenheit,
            flow: unit_name,
            flow_factor: 10.0 * factor,
            flow_decimals: decimals as i32,
        };
        let names = self.aquaero_names(&unit.serial);
        let mut alarms = self.aquaero.alarms.borrow_mut();
        extend(&mut alarms, settings);
        let mut page = alarm_page(snapshot, settings, &alarms, &units, &names);
        keep_rows(&app.get_aquaero_alarms(), &mut page);
        app.set_aquaero_alarms(page);
        drop(alarms);
        self.show_aquaero_alarm_readings(app);
    }

    /// Follows the live readings, not the settings.
    pub(super) fn show_aquaero_alarm_readings(&self, app: &App) {
        let Some(settings) = self.aquaero_alarm_settings() else {
            return;
        };
        let readings: Vec<SharedString> = (self.aquaero.alarms.borrow().iter())
            .map(|&alarm| {
                (self.aquaero_alarm_reading(settings, alarm))
                    .unwrap_or_default()
                    .into()
            })
            .collect();
        if !app
            .get_aquaero_alarm_readings()
            .iter()
            .eq(readings.iter().cloned())
        {
            app.set_aquaero_alarm_readings(model(readings));
        }
    }

    fn aquaero_alarm_reading(&self, settings: &Settings, (kind, number): Place) -> Option<String> {
        let serial = &self.aquaero.selected.as_ref()?.serial;
        let device = Source::aquaero_usb(serial, "aquaero");
        let read = |slot: String| self.reading_raw(&format!("host/{}{slot}", device.prefix));
        let source = || settings.get(kind.field(number, "source"));
        match kind {
            AlarmKind::Temperature => {
                let source = source() as u16;
                let value = self.aquaero_source_value(source)?;
                let fahrenheit = self.play.ui.temperature == TemperatureUnit::Fahrenheit;
                Some(if uses_fahrenheit(source, fahrenheit) {
                    format!("{:.1} °F", value * 1.8 + 32.0)
                } else {
                    format!("{value:.1} °C")
                })
            }
            AlarmKind::Flow => {
                let sensor = source().checked_sub(0x87).filter(|n| (1..=3).contains(n))?;
                let litres = read(format!("flow{sensor}"))?;
                Some(self.device_flow_text((litres * 10.0).round() as u16))
            }
            AlarmKind::Fan => {
                let output = read(format!("fan{number}/output"))?;
                let speed = read(format!("fan{number}/speed"))?;
                Some(format!("{output:.0} %   {speed:.0} rpm"))
            }
            AlarmKind::Pump if source() == PUMP_1 => {
                Some(format!("{:.0} rpm", read("pump1/speed".into())?))
            }
            AlarmKind::Pump | AlarmKind::FillLevel => None,
        }
    }

    /// Puts an alarm on the page. The aquaero gets it with the first setting changed there.
    pub(in crate::controller) fn add_aquaero_alarm(&mut self, kind: i32, number: i32) {
        let Some(kind) = kind_at(kind) else {
            return;
        };
        let mut alarms = self.aquaero.alarms.borrow_mut();
        let number = match kind {
            AlarmKind::Fan => u8::try_from(number)
                .ok()
                .filter(|fan| (1..=kind.count()).contains(fan) && !alarms.contains(&(kind, *fan))),
            _ => next_alarm(&alarms, kind),
        };
        alarms.extend(number.map(|number| (kind, number)));
        drop(alarms);
        self.show_aquaero();
    }

    /// Takes an alarm off the page and switches it off in one step.
    pub(in crate::controller) fn remove_aquaero_alarm(&mut self, kind: i32, number: i32) {
        let (Some(kind), Ok(number)) = (kind_at(kind), u8::try_from(number)) else {
            return;
        };
        if !(1..=kind.count()).contains(&number) {
            return;
        }
        // One that is refused is still stored and comes back.
        (self.aquaero.alarms.borrow_mut()).retain(|alarm| *alarm != (kind, number));
        let _ = self.change_aquaero(&kind.removal(number));
    }
}

fn words<const N: usize>(texts: [String; N]) -> slint::ModelRc<SharedString> {
    model(texts.map(SharedString::from))
}

/// The modes of an alarm as the page lists them, each with the value behind it.
fn modes(kind: AlarmKind) -> (Vec<(i32, String)>, &'static str) {
    let off = tr("Alarm disabled");
    match kind {
        AlarmKind::Flow => (
            vec![
                (2, off),
                (0, tr("Flow drops below limits")),
                (1, tr("Flow exceeds limits")),
            ],
            "type",
        ),
        AlarmKind::Temperature => (
            vec![
                (2, off),
                (0, tr("Temperature exceeds limits")),
                (1, tr("Temperature drops below limits")),
            ],
            "type",
        ),
        AlarmKind::Pump | AlarmKind::FillLevel => {
            (vec![(0, off), (1, tr("Alarm enabled"))], "enabled")
        }
        AlarmKind::Fan => (Vec::new(), ""),
    }
}

fn source_choices(
    snapshot: &Snapshot,
    kind: AlarmKind,
    current: i32,
    fahrenheit: bool,
    names: &Names,
) -> AquaeroChoices {
    if kind == AlarmKind::Temperature {
        return sources(snapshot, current as u16, fahrenheit, names);
    }
    let mut choices = Choices::new(current);
    choices.add(0xFFFF, tr("No source"), String::new());
    match kind {
        AlarmKind::Flow => {
            for number in 1..=3 {
                let name = trf("Flow sensor {0}", &[&number]);
                let name = names.reading(&format!("flow{number}"), name);
                choices.add(0x87 + number, name, String::new());
            }
        }
        AlarmKind::Pump => choices.add(PUMP_1, trf("Pump {0}", &[&1]), String::new()),
        _ => {}
    }
    choices.finish()
}

fn alarm(
    snapshot: &Snapshot,
    settings: &Settings,
    (kind, number): Place,
    units: &Units,
    names: &Names,
) -> AquaeroAlarm {
    let fahrenheit = units.fahrenheit;
    let field = |name: &str| kind.field(number, name);
    let title = match kind {
        AlarmKind::Fan => format!("{}: {}", kind.title(), names.fan(number)),
        _ => format!("{} {number}", kind.title()),
    };
    let source = (kind != AlarmKind::Fan).then(|| settings.get(field("source")));
    let step = |title: String, name: &str| {
        let level = match name {
            "" => field("level"),
            _ => field(&format!("{name}-level")),
        };
        let mut step = AquaeroAlarmStep {
            title: title.into(),
            level: settings.get(level),
            level_name: level.to_string().into(),
            ..Default::default()
        };
        if name.is_empty() {
            return step;
        }
        let value = settings.get(field(name));
        step.limit_name = field(name).to_string().into();
        match kind {
            AlarmKind::Fan => {
                step.choices = words([
                    tr("Disabled"),
                    trf("No rpm signal for {0} s", &[&6]),
                    trf("No rpm signal for {0} s", &[&12]),
                    trf("No rpm signal for {0} s", &[&24]),
                ]);
                // Stored as 3 for off and from 0 for the times.
                step.choice = if value <= 3 { (value + 1) % 4 } else { -1 };
            }
            AlarmKind::Temperature => {
                let source = source.unwrap_or_default() as u16;
                let shown = limit(source, value as i16, (-4000, 12_000), fahrenheit);
                (step.value, step.low, step.high) = (shown.value, shown.low, shown.high);
                step.decimals = if shown.value % 10 == 0 { 1 } else { 2 };
                step.temperature = true;
                step.fahrenheit = uses_fahrenheit(source, fahrenheit);
                step.unit = if step.fahrenheit { "°F" } else { "°C" }.into();
            }
            AlarmKind::Flow => {
                // Rounded once, to the digits that are shown.
                let digit = if units.flow_decimals == 2 { 1.0 } else { 10.0 };
                let shown = |tenths: i32| {
                    ((f64::from(tenths) * units.flow_factor / digit).round() * digit) as i32
                };
                (step.value, step.high) = (shown(value), shown(FLOW_MOST));
                step.decimals = units.flow_decimals;
                step.flow_factor = units.flow_factor as f32;
                step.unit = units.flow.into();
            }
            _ => {
                (step.value, step.high) = (value, 10_000);
                step.decimals = if value % 100 == 0 { 0 } else { 2 };
                step.unit = "%".into();
            }
        }
        step
    };
    let steps = match kind {
        AlarmKind::Pump => vec![step(tr("Alarm"), "")],
        _ => vec![
            step(tr("Warning limit"), "warning"),
            step(tr("Alarm limit"), "alarm"),
        ],
    };
    let (modes, mode_field) = modes(kind);
    let mode = (!mode_field.is_empty()).then(|| field(mode_field));
    let sources = source.map(|raw| source_choices(snapshot, kind, raw, fahrenheit, names));
    AquaeroAlarm {
        kind: AlarmKind::ALL
            .iter()
            .position(|k| *k == kind)
            .unwrap_or_default() as i32,
        number: number.into(),
        title: title.into(),
        source_name: match source {
            Some(_) => field("source").to_string().into(),
            None => SharedString::new(),
        },
        sources: sources.unwrap_or_default(),
        mode_name: mode.map_or_else(SharedString::new, |mode| mode.to_string().into()),
        mode: mode.map_or(-1, |mode| {
            let stored = settings.get(mode);
            // An unclear byte is no known mode.
            let at = modes.iter().position(|(value, _)| *value == stored);
            at.filter(|_| settings.is_known(mode))
                .map_or(-1, |at| at as i32)
        }),
        mode_values: model(modes.iter().map(|(value, _)| *value)),
        modes: model(modes.into_iter().map(|(_, text)| text.into())),
        steps: model(steps),
    }
}

/// The Alarm Configuration page.
fn alarm_page(
    snapshot: &Snapshot,
    settings: &Settings,
    alarms: &[Place],
    units: &Units,
    names: &Names,
) -> AquaeroAlarmPage {
    let free = |kind: AlarmKind| {
        (1..=kind.count()).filter(move |&number| !alarms.contains(&(kind, number)))
    };
    AquaeroAlarmPage {
        kinds: model(AlarmKind::ALL.map(|kind| kind.title().into())),
        room: model(AlarmKind::ALL.map(|kind| free(kind).next().is_some())),
        fans: model(free(AlarmKind::Fan).map(|fan| names.fan(fan).into())),
        fan_numbers: model(free(AlarmKind::Fan).map(i32::from)),
        levels: model((0..ALARM_LEVEL_COUNT).map(|n| trf("Level {0}", &[&n]).into())),
        alarms: model(
            alarms
                .iter()
                .map(|&place| alarm(snapshot, settings, place, units, names)),
        ),
    }
}
