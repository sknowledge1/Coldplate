use coldplate_ipc::aquaero::{Control, ControllerChange, Names, Snapshot, control_id};
use coldplate_ipc::i18n::{tr, trf};

use super::{control_info, degrees, percent, row, shared_fans, source_label};
use crate::AquaeroRow;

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

pub(super) fn undo(snapshot: &Snapshot) -> Option<ControllerChange> {
    snapshot
        .previous_controller
        .filter(|change| snapshot.check_controller_change(*change).is_ok())
}

pub(super) fn change(snapshot: &Snapshot, output: u8, to: u16) -> Option<ControllerChange> {
    let fan = snapshot.outputs.get(usize::from(output).checked_sub(1)?)?;
    let change = ControllerChange {
        output,
        from: control_id(fan.control),
        to,
    };
    snapshot.check_controller_change(change).ok()?;
    Some(change)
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
    let index = usize::from(change.output).checked_sub(1)?;
    snapshot.outputs.get(index)?;
    let (from, to) = (
        snapshot.control_for(change.from)?,
        snapshot.control_for(change.to)?,
    );
    let fans = |id: u16, moved: bool| {
        let (mut local, _) = snapshot.followers(id);
        local[index] = moved;
        let fans: Vec<String> = shared_fans(local).map(|n| names.fan(n)).collect();
        if fans.is_empty() {
            tr("None")
        } else {
            fans.join(", ")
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
        let reading = snapshot
            .source_reading(source)
            .map_or_else(|| tr("No reading"), |v| degrees(source, v, fahrenheit));
        details.push(trf(
            "{0} at last read: {1}",
            &[&source_label(source, names), &reading],
        ));
        note = snapshot
            .source_note(source, |v| degrees(source, v, fahrenheit))
            .unwrap_or_default();
    }
    if let Control::Curve { number, source, .. } = to
        && let Some(curve) = snapshot
            .controllers
            .as_deref()
            .and_then(|bank| bank.curves.get(usize::from(number).checked_sub(1)?))
    {
        let points: Vec<String> = curve
            .points
            .iter()
            .map(|p| {
                let at = p
                    .temperature
                    .map_or_else(|| "—".to_owned(), |v| degrees(source, v, fahrenheit));
                format!("{at} → {}", percent(p.power))
            })
            .collect();
        // i18n: {0} lists the curve's 16 points, each a temperature → output such as 20 °C → 30 %
        details.push(trf("Points: {0}", &[&points.join(", ")]));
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
