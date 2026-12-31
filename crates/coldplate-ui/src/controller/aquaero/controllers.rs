use coldplate_ipc::aquaero::{Control, Curve, Names, Snapshot, led_controller_name};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::aquaero::{Model as Generation, NO_SOURCE, SOURCE_COUNT};
use slint::SharedString;

use super::{
    assigned_slots, degrees, in_use, percent, row, shown_hundredths, slot_names, software,
    source_label, start, uses_fahrenheit,
};
use crate::{
    AquaeroBank, AquaeroChoices, AquaeroController, AquaeroCurve, AquaeroPointLimit, AquaeroSetup,
    PlotPoint,
};

/// The coldest and warmest a curve can start or have a point.
const CURVE_LIMITS: (i16, i16) = (-2000, 11_000);

/// The lines of a menu, with the stored value among them even if nothing else offers it.
pub(super) struct Choices {
    current: i32,
    lines: Vec<(i32, String, String)>,
}

impl Choices {
    pub(super) fn new(current: i32) -> Self {
        Self {
            current,
            lines: Vec::new(),
        }
    }

    pub(super) fn add(&mut self, value: i32, name: String, detail: String) {
        self.lines.push((value, name, detail));
    }

    pub(super) fn finish(mut self) -> AquaeroChoices {
        let current = self.current;
        if self.lines.iter().all(|line| line.0 != current) {
            let name = trf("Unknown ({0})", &[&format!("{current:#04x}")]);
            self.lines.insert(0, (current, name, String::new()));
        }
        let text = |pick: fn(&(i32, String, String)) -> &str| {
            let lines: Vec<SharedString> = self.lines.iter().map(|l| pick(l).into()).collect();
            lines.as_slice().into()
        };
        let place = self.lines.iter().position(|line| line.0 == current);
        AquaeroChoices {
            names: text(|line| &line.1),
            details: text(|line| &line.2),
            values: (self.lines.iter())
                .map(|line| line.0)
                .collect::<Vec<_>>()
                .as_slice()
                .into(),
            choice: place.unwrap_or_default() as i32,
        }
    }
}

/// The sensors a controller can follow. One without a reading is left out, because the service
/// refuses it.
pub(super) fn sources(
    snapshot: &Snapshot,
    current: u16,
    fahrenheit: bool,
    names: &Names,
) -> AquaeroChoices {
    let mut choices = Choices::new(i32::from(current));
    choices.add(
        i32::from(NO_SOURCE),
        source_label(NO_SOURCE, names),
        String::new(),
    );
    for raw in (0..SOURCE_COUNT as u16).filter(|&raw| snapshot.takes_source(raw)) {
        let reading = snapshot.source_reading(raw);
        if reading.is_some() || raw == current {
            let detail = reading.map(|v| degrees(raw, v, fahrenheit));
            let name = source_label(raw, names);
            choices.add(i32::from(raw), name, detail.unwrap_or_default());
        }
    }
    choices.finish()
}

fn limit(source: u16, value: i16, (low, high): (i16, i16), fahrenheit: bool) -> AquaeroPointLimit {
    AquaeroPointLimit {
        value: shown_hundredths(source, value, fahrenheit, f64::round),
        low: shown_hundredths(source, low, fahrenheit, f64::ceil),
        high: shown_hundredths(source, high, fahrenheit, f64::floor),
    }
}

/// The temperature of each point with how far it can go between its neighbours, or nothing if a
/// point has none.
fn temperatures(curve: &Curve, fahrenheit: bool) -> Option<Vec<AquaeroPointLimit>> {
    let points: Vec<i16> = (curve.points.iter())
        .map(|point| point.temperature)
        .collect::<Option<_>>()?;
    let (first, last) = CURVE_LIMITS;
    let limits = points.iter().enumerate().map(|(i, &value)| {
        let low = i.checked_sub(1).map_or(first, |below| points[below]);
        let high = points.get(i + 1).copied().unwrap_or(last);
        limit(curve.source, value, (low, high), fahrenheit)
    });
    Some(limits.collect())
}

pub(super) fn control_info(
    control: Control,
    fahrenheit: bool,
    names: &Names,
) -> (String, String, String) {
    let blank = || "—".to_owned();
    let (name, source, setting) = match control {
        Control::Curve {
            number,
            source,
            start,
        } => (
            trf("Curve {0}", &[&number]),
            source_label(source, names),
            start.map_or_else(blank, |v| {
                trf("Start at {0}", &[&degrees(source, v, fahrenheit)])
            }),
        ),
        Control::Pid {
            number,
            source,
            target,
        } => (
            trf("PID {0}", &[&number]),
            source_label(source, names),
            target.map_or_else(blank, |v| {
                trf("Target {0}", &[&degrees(source, v, fahrenheit)])
            }),
        ),
        Control::TwoPoint { number, source } => (
            trf("Two-point {0}", &[&number]),
            source_label(source, names),
            blank(),
        ),
        Control::Preset { number, hundredths } => {
            (trf("Preset {0}", &[&number]), blank(), percent(hundredths))
        }
        Control::None => (tr("No controller"), blank(), tr("100 % (reported)")),
        Control::Unknown(id) => (
            trf("Unknown ({0})", &[&format!("{id:#06x}")]),
            blank(),
            blank(),
        ),
    };
    (names.control(control, name), source, setting)
}

/// The name of a controller as the pages show it. Only an aquaero 6 has the codes of the LED
/// controller.
pub(super) fn controller_name(snapshot: &Snapshot, control: Control, names: &Names) -> String {
    match control {
        Control::Unknown(id) if snapshot.model() == Some(Generation::Aquaero6) => {
            led_controller_name(id)
        }
        _ => None,
    }
    .unwrap_or_else(|| control_info(control, false, names).0)
}

pub(super) fn controls(snapshot: &Snapshot) -> impl Iterator<Item = (u8, Control)> {
    let bus = snapshot.controllers.as_ref().and_then(|bank| bank.aquabus);
    (1..).zip(
        snapshot
            .outputs
            .each_ref()
            .map(|o| o.control)
            .into_iter()
            .chain(bus.into_iter().flatten()),
    )
}

pub(super) fn entry(
    name: String,
    values: &[String],
    slots: &[u8],
    names: &Names,
) -> AquaeroController {
    AquaeroController {
        name: name.into(),
        values: values
            .iter()
            .cloned()
            .chain([slot_names(slots, names)])
            .map(SharedString::from)
            .collect::<Vec<_>>()
            .as_slice()
            .into(),
        unused: slots.is_empty(),
        bus: slots.iter().any(|&slot| slot > 4),
        ..Default::default()
    }
}

fn bank_of(rows: &[AquaeroController]) -> AquaeroBank {
    AquaeroBank {
        rows: rows.into(),
        unused: rows.iter().filter(|row| row.unused).count() as i32,
        bus: rows.iter().any(|row| row.bus),
    }
}

/// What to say about a controller that drives these outputs without a source.
fn sourceless(snapshot: &Snapshot, source: u16, slots: &[u8]) -> SharedString {
    if source != NO_SOURCE || slots.is_empty() {
        return SharedString::default();
    }
    snapshot
        .source_note(source, |_| String::new())
        .unwrap_or_default()
        .into()
}

pub(super) fn preset_name(number: u16, names: &Names) -> String {
    names.reading(&format!("preset{number}"), trf("Preset {0}", &[&number]))
}

pub(super) fn stored_controllers(
    snapshot: &Snapshot,
    editable: bool,
    fahrenheit: bool,
    names: &Names,
) -> AquaeroSetup {
    let Some(bank) = snapshot.controllers.as_deref() else {
        return AquaeroSetup::default();
    };
    let temperature = |source, value: Option<i16>| {
        value.map_or_else(|| "—".to_owned(), |v| degrees(source, v, fahrenheit))
    };
    let curves = bank
        .curves
        .iter()
        .enumerate()
        .map(|(i, curve)| {
            let slots = assigned_slots(
                snapshot,
                |c| matches!(c, Control::Curve {number, ..} if usize::from(number) == i + 1),
            );
            let rows = curve
                .points
                .iter()
                .enumerate()
                .map(|(index, p)| {
                    row(
                        (index + 1).to_string(),
                        [temperature(curve.source, p.temperature), percent(p.power)],
                    )
                })
                .collect::<Vec<_>>();
            let high = curve.points[15].temperature;
            let note = (!slots.is_empty())
                .then(|| start::note(snapshot, curve))
                .flatten();
            AquaeroCurve {
                sources: sources(snapshot, curve.source, fahrenheit, names),
                start_limit: curve
                    .start
                    .map(|v| limit(curve.source, v, CURVE_LIMITS, fahrenheit))
                    .unwrap_or_default(),
                start_note: note.unwrap_or_default().into(),
                start_position: start::position(curve, curve.start, high).unwrap_or(-1.0),
                celsius: !uses_fahrenheit(curve.source, true),
                source: source_label(curve.source, names).into(),
                source_note: sourceless(snapshot, curve.source, &slots),
                start: temperature(curve.source, curve.start).into(),
                name: names
                    .own(&format!("curve{}", i + 1))
                    .unwrap_or_default()
                    .into(),
                outputs: slot_names(&slots, names).into(),
                bus: slots.iter().any(|&slot| slot > 4),
                axis_end: temperature(curve.source, high).into(),
                points: plot(curve, high).as_slice().into(),
                rows: rows.as_slice().into(),
                powers: (curve.points.iter())
                    .map(|p| i32::from(p.power))
                    .collect::<Vec<_>>()
                    .as_slice()
                    .into(),
                temperatures: temperatures(curve, fahrenheit)
                    .unwrap_or_default()
                    .as_slice()
                    .into(),
            }
        })
        .collect::<Vec<_>>();
    let first = (1..=bank.curves.len())
        .position(|n| {
            snapshot.outputs.iter().any(
                |o| matches!(o.control, Control::Curve {number, ..} if usize::from(number) == n),
            )
        })
        .or_else(|| {
            let slots = bank.aquabus.as_ref()?;
            (1..=bank.curves.len()).position(|n| {
                slots
                    .iter()
                    .any(|c| matches!(c, Control::Curve {number, ..} if usize::from(*number) == n))
            })
        })
        .or_else(|| bank.curves.iter().position(|c| c.source != u16::MAX))
        .unwrap_or(0);
    let targets = bank
        .targets
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let slots = assigned_slots(
                snapshot,
                |c| matches!(c, Control::Pid {number, ..} if usize::from(number) == i + 1),
            );
            let number = (i + 1) as u16;
            let mut target = entry(
                names.reading(&format!("pid{number}"), trf("PID {0}", &[&number])),
                &[
                    source_label(t.source, names),
                    temperature(t.source, t.target),
                ],
                &slots,
                names,
            );
            target.celsius = !uses_fahrenheit(t.source, true);
            target.note = sourceless(snapshot, t.source, &slots);
            target.editable = editable && t.target.is_some();
            target.alone = snapshot.target_output(number).is_ok();
            target.value = t
                .target
                .map_or(0, |v| shown_hundredths(t.source, v, fahrenheit, f64::round));
            target
        })
        .collect::<Vec<_>>();
    let two_point = bank
        .two_point
        .iter()
        .enumerate()
        .map(|(i, &source)| {
            let slots = assigned_slots(
                snapshot,
                |c| matches!(c, Control::TwoPoint {number, ..} if usize::from(number) == i + 1),
            );
            AquaeroController {
                note: sourceless(snapshot, source, &slots),
                ..entry(
                    names.reading(
                        &format!("two-point{}", i + 1),
                        trf("Two-point {0}", &[&(i + 1)]),
                    ),
                    &[source_label(source, names)],
                    &slots,
                    names,
                )
            }
        })
        .collect::<Vec<_>>();
    let presets = bank
        .presets
        .iter()
        .enumerate()
        .map(|(i, &power)| {
            let slots = assigned_slots(
                snapshot,
                |c| matches!(c, Control::Preset {number, ..} if usize::from(number) == i + 1),
            );
            let number = (i + 1) as u16;
            AquaeroController {
                editable,
                alone: snapshot.preset_output(number).is_ok(),
                value: i32::from(power),
                ..entry(preset_name(number, names), &[percent(power)], &slots, names)
            }
        })
        .collect::<Vec<_>>();
    let software = software::rows(
        snapshot,
        bank,
        editable,
        names,
    );
    let aquabus = bank
        .aquabus
        .iter()
        .flatten()
        .enumerate()
        .map(|(i, &control)| {
            let (_, source, setting) = control_info(control, fahrenheit, names);
            let name = controller_name(snapshot, control, names);
            let value = if control == Control::None {
                "—".to_owned()
            } else {
                setting
            };
            AquaeroController {
                name: names.fan(i + 5).into(),
                values: [name, source, value]
                    .map(SharedString::from)
                    .as_slice()
                    .into(),
                unused: control == Control::None,
                bus: true,
                ..Default::default()
            }
        })
        .collect::<Vec<_>>();
    AquaeroSetup {
        aquabus: bank_of(&aquabus),
        first_curve: first as i32,
        curves: curves.as_slice().into(),
        in_use: in_use::rows(snapshot, fahrenheit, names).as_slice().into(),
        targets: bank_of(&targets),
        two_point: bank_of(&two_point),
        presets: bank_of(&presets),
        software: bank_of(&software),
        software_users: bank.software_users.is_some(),
        software_unclear: bank
            .software_users
            .iter()
            .flatten()
            .any(|users| users.unclear),
        ..Default::default()
    }
}

fn plot(curve: &coldplate_ipc::aquaero::Curve, high: Option<i16>) -> Vec<PlotPoint> {
    let points = &curve.points;
    let (Some(low), Some(high)) = (points[0].temperature, high) else {
        return Vec::new();
    };
    if points
        .windows(2)
        .any(|pair| pair[0].temperature >= pair[1].temperature)
        || points.iter().any(|p| p.power > 10000)
    {
        return Vec::new();
    }
    let low = f32::from(low);
    let span = f32::from(high) - low;
    points
        .iter()
        .filter_map(|p| {
            Some(PlotPoint {
                x: (f32::from(p.temperature?) - low) / span,
                y: 1.0 - f32::from(p.power) / 10000.0,
            })
        })
        .collect()
}
