use coldplate_ipc::AQUAERO_FAN_MOVE_SINCE;
use coldplate_ipc::aquaero::{Control, ControllerChange, Curve, Names, Snapshot, control_id};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::aquaero::{NO_SOURCE, movable};
use slint::SharedString;

use super::{control_info, degrees, percent, row, slot_names, source_label, start};
use crate::{AquaeroDestinations, AquaeroRow};

fn joined(parts: impl IntoIterator<Item = String>) -> String {
    parts
        .into_iter()
        .filter(|part| part != "—")
        .collect::<Vec<_>>()
        .join(", ")
}

pub(super) fn label(control: Control, fahrenheit: bool, names: &Names) -> String {
    let (name, source, setting) = control_info(control, fahrenheit, names);
    joined([name, source, setting])
}

pub(super) fn name(control: Control, names: &Names) -> String {
    control_info(control, false, names).0
}

pub(super) fn choice(control: Control, fahrenheit: bool, names: &Names) -> (String, String) {
    let (name, source, setting) = control_info(control, fahrenheit, names);
    (name, joined([source, setting]))
}

pub(super) fn immovable() -> String {
    tr("Coldplate cannot move this fan. Choose its controller on the aquaero.")
}

pub(super) fn destinations(snapshot: &Snapshot, fan: u8, protocol: u32) -> Vec<(u16, Control)> {
    let Some(from) = snapshot.fan_control(fan).map(control_id) else {
        return Vec::new();
    };
    let mut found = snapshot.controller_destinations(fan);
    found.retain(|&(to, _)| {
        let change = ControllerChange {
            output: fan,
            from,
            to,
        };
        snapshot.move_since(change) <= protocol
    });
    found
}

pub(super) fn slot_choices(
    snapshot: &Snapshot,
    slot: u8,
    control: Control,
    protocol: u32,
    fahrenheit: bool,
    own: &Names,
) -> AquaeroDestinations {
    let found = destinations(snapshot, slot, protocol);
    let problem = if protocol < AQUAERO_FAN_MOVE_SINCE {
        tr("Update the Coldplate service to move this fan to another curve.")
    } else if !movable(control_id(control)) {
        immovable()
    } else if found.is_empty() {
        tr(
            "No other curve is ready for this fan. The sensor of a curve needs a reading. See Controllers.",
        )
    } else {
        String::new()
    };
    let (mut names, mut details, mut numbers) =
        (vec![name(control, own)], vec![String::new()], vec![0]);
    for (to, control) in found {
        let (name, detail) = choice(control, fahrenheit, own);
        names.push(name);
        details.push(detail);
        numbers.push(i32::from(to));
    }
    let text = |rows: Vec<String>| {
        let rows: Vec<SharedString> = rows.into_iter().map(SharedString::from).collect();
        rows.as_slice().into()
    };
    AquaeroDestinations {
        shared: vec![false; numbers.len()].as_slice().into(),
        names: text(names),
        details: text(details),
        numbers: numbers.as_slice().into(),
        problem: problem.into(),
    }
}

pub(super) fn undo(snapshot: &Snapshot) -> Option<ControllerChange> {
    snapshot
        .previous_controller
        .filter(|change| snapshot.check_controller_change(*change).is_ok())
}

pub(super) fn change(snapshot: &Snapshot, output: u8, to: u16) -> Option<ControllerChange> {
    let change = ControllerChange {
        output,
        from: control_id(snapshot.fan_control(output)?),
        to,
    };
    snapshot.check_controller_change(change).ok()?;
    Some(change)
}

pub(super) fn points(curve: &Curve, fahrenheit: bool) -> String {
    let points: Vec<String> = curve
        .points
        .iter()
        .map(|p| {
            let at = p
                .temperature
                .map_or_else(|| "—".to_owned(), |v| degrees(curve.source, v, fahrenheit));
            format!("{at} → {}", percent(p.power))
        })
        .collect();
    // i18n: {0} lists the curve's 16 points, each a temperature → output such as 20 °C → 30 %
    trf("Points: {0}", &[&points.join(", ")])
}

pub(super) struct Review {
    pub(super) change: [String; 3],
    pub(super) groups: Vec<AquaeroRow>,
    pub(super) details: Vec<String>,
    pub(super) note: String,
}

pub(super) fn review(
    snapshot: &Snapshot,
    change: ControllerChange,
    fahrenheit: bool,
    names: &Names,
) -> Option<Review> {
    let (from, to) = (
        snapshot.control_for(change.from)?,
        snapshot.control_for(change.to)?,
    );
    let fans = |id: u16, moved: bool| {
        let (local, bus) = snapshot.followers(id);
        let local = (1..).zip(local).filter_map(|(n, used)| used.then_some(n));
        let mut fans: Vec<u8> = local.chain(bus).filter(|&n| n != change.output).collect();
        if moved {
            fans.push(change.output);
            fans.sort_unstable();
        }
        if fans.is_empty() {
            tr("None")
        } else {
            slot_names(&fans, names)
        }
    };
    let group = |control: Control, id: u16, before: bool| {
        let (name, source, setting) = control_info(control, fahrenheit, names);
        row(
            name,
            [
                joined([source, setting]),
                fans(id, before),
                fans(id, !before),
            ],
        )
    };
    let mut details = Vec::new();
    let mut note = String::new();
    if let Control::Pid { source, .. } | Control::Curve { source, .. } = to {
        if source != NO_SOURCE {
            let reading = snapshot
                .source_reading(source)
                .map_or_else(|| tr("No reading"), |v| degrees(source, v, fahrenheit));
            details.push(trf(
                "{0} at last read: {1}",
                &[&source_label(source, names), &reading],
            ));
        }
        note = snapshot
            .source_note(source, |v| degrees(source, v, fahrenheit))
            .unwrap_or_default();
    }
    if let Control::Curve { number, .. } = to
        && let Some(curve) = snapshot
            .controllers
            .as_deref()
            .and_then(|bank| bank.curves.get(usize::from(number).checked_sub(1)?))
    {
        details.push(points(curve, fahrenheit));
        if let Some(waiting) = start::move_note(snapshot, curve) {
            note = [waiting, note].join("\n").trim_end().to_owned();
        }
    }
    let warning = match snapshot.destination_source(change.from) {
        Err(_) => trf(
            "Undo will be unavailable. Coldplate cannot move this fan back to {0}.",
            &[&name(from, names)],
        ),
        Ok(Some(source)) if snapshot.check_input(source).is_err() => trf(
            "Undo needs a fresh reading from {0}.",
            &[&source_label(source, names)],
        ),
        _ => String::new(),
    };
    if !warning.is_empty() {
        note = if note.is_empty() {
            warning
        } else {
            format!("{warning}\n{note}")
        };
    }
    Some(Review {
        change: [names.fan(change.output), name(from, names), name(to, names)],
        groups: vec![group(from, change.from, true), group(to, change.to, false)],
        details,
        note,
    })
}
