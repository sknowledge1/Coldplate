use coldplate_ipc::aquaero::{Control, ControllerChange, Snapshot, control_id, source_name};
use coldplate_ipc::i18n::{tr, trf};

use super::{control_info, degrees, mode_name, percent, row, shared_fans};
use crate::AquaeroRow;

fn joined(parts: impl IntoIterator<Item = String>) -> String {
    parts
        .into_iter()
        .filter(|part| part != "—")
        .collect::<Vec<_>>()
        .join(" · ")
}

pub(super) fn label(control: Control, fahrenheit: bool) -> String {
    let (name, source, setting) = control_info(control, fahrenheit);
    joined([name, source, setting])
}

pub(super) fn name(control: Control) -> String {
    control_info(control, false).0
}

pub(super) fn destinations(
    snapshot: &Snapshot,
    output: u8,
    fahrenheit: bool,
) -> Vec<(u16, String)> {
    snapshot
        .controller_destinations(output)
        .into_iter()
        .map(|(id, control)| (id, label(control, fahrenheit)))
        .collect()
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
    pub(super) title: String,
    pub(super) groups: Vec<AquaeroRow>,
    pub(super) details: Vec<String>,
    pub(super) note: String,
}

pub(super) fn review(
    snapshot: &Snapshot,
    change: ControllerChange,
    fahrenheit: bool,
) -> Option<Review> {
    let index = usize::from(change.output).checked_sub(1)?;
    let fan = snapshot.outputs.get(index)?;
    let (from, to) = (
        snapshot.control_for(change.from)?,
        snapshot.control_for(change.to)?,
    );
    let fans = |id: u16, moved: bool| {
        let (mut local, _) = snapshot.followers(id);
        local[index] = moved;
        let names: Vec<String> = shared_fans(local).map(|n| trf("Fan {0}", &[&n])).collect();
        if names.is_empty() {
            tr("None")
        } else {
            names.join(", ")
        }
    };
    let group = |control: Control, id: u16, before: bool| {
        let (name, source, setting) = control_info(control, fahrenheit);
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
            "{0} at last read · {1}",
            &[&source_name(source), &reading],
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
        details.push(trf("Points · {0}", &[&points.join(", ")]));
    }
    let warning = match snapshot.destination_source(change.from) {
        Err(_) => trf(
            "Undo will be unavailable. Coldplate cannot move this fan back to {0}.",
            &[&name(from)],
        ),
        Ok(Some(source)) if snapshot.check_input(source).is_err() => trf(
            "Undo needs a fresh reading from {0}.",
            &[&source_name(source)],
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
        // i18n: {0} is the fan's number, {1} its mode, {2} and {3} the old and new controllers
        title: trf(
            "Fan {0} · {1}    {2} → {3}",
            &[&change.output, &mode_name(fan.mode), &name(from), &name(to)],
        ),
        groups: vec![group(from, change.from, true), group(to, change.to, false)],
        details,
        note,
    })
}
