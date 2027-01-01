use coldplate_ipc::aquaero::{Curve, Names, Snapshot, SourceChange, SourceEdit, idle};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::aquaero::NO_SOURCE;
use slint::{ComponentHandle, SharedString};

use super::{Controller, Edit, aquabus, degrees, moves, source_label, start};
use crate::{App, AquaeroDestinations, DeviceView};

pub(super) fn available(app: &App) -> bool {
    app.get_other_view() == DeviceView::Controllers
        && app.get_aquaero_group() == 0
        && app.get_can_edit_aquaero_source()
}

fn reading(snapshot: &Snapshot, source: u16, fahrenheit: bool) -> String {
    snapshot
        .source_reading(source)
        .map_or_else(String::new, |v| degrees(source, v, fahrenheit))
}

fn offered(snapshot: &Snapshot, curve: u16, can_remove: bool) -> Result<Vec<SourceChange>, String> {
    let mut found = snapshot.curve_sources(curve)?;
    found.retain(|change| can_remove || change.to != NO_SOURCE);
    Ok(found)
}

pub(super) fn choices(
    snapshot: &Snapshot,
    number: u16,
    current: u16,
    can_remove: bool,
    fahrenheit: bool,
    names: &Names,
) -> AquaeroDestinations {
    let found = match offered(snapshot, number, can_remove) {
        Ok(found) => found,
        Err(reason) => {
            return AquaeroDestinations {
                // i18n: {0} is a complete sentence that says why
                problem: trf(
                    "Coldplate cannot choose the source of this curve. {0} You can change it on the aquaero.",
                    &[&reason],
                )
                .into(),
                ..Default::default()
            };
        }
    };
    let sources = || std::iter::once(current).chain(found.iter().map(|change| change.to));
    let text = |line: &dyn Fn(u16) -> String| {
        let lines: Vec<SharedString> = sources().map(|raw| line(raw).into()).collect();
        lines.as_slice().into()
    };
    AquaeroDestinations {
        names: text(&|raw| source_label(raw, names)),
        details: text(&|raw| reading(snapshot, raw, fahrenheit)),
        numbers: sources()
            .map(i32::from)
            .collect::<Vec<_>>()
            .as_slice()
            .into(),
        problem: if found.iter().all(|change| change.to == NO_SOURCE) {
            tr("No other sensor has a reading now.").into()
        } else {
            SharedString::default()
        },
        ..Default::default()
    }
}

pub(super) fn undo(snapshot: &Snapshot) -> Option<SourceChange> {
    snapshot
        .previous_source
        .filter(|change| snapshot.check_source_change(*change).is_ok())
}

pub(super) struct Review {
    pub change: [String; 3],
    pub details: Vec<String>,
    pub note: String,
}

pub(super) fn review(
    snapshot: &Snapshot,
    change: SourceChange,
    fahrenheit: bool,
    names: &Names,
) -> Option<Review> {
    let bank = snapshot.controllers.as_deref()?;
    let stored = bank.curves.get(usize::from(change.curve).checked_sub(1)?)?;
    let curve = Curve {
        source: change.to,
        ..*stored
    };
    let idle = idle(change.group());
    let mut details: Vec<String> = [change.from, change.to]
        .into_iter()
        .filter(|&raw| idle || raw == change.from)
        .map(|raw| (raw, reading(snapshot, raw, fahrenheit)))
        .filter(|(_, value)| !value.is_empty())
        .map(|(raw, value)| {
            trf(
                "{0} at last read: {1}",
                &[&source_label(raw, names), &value],
            )
        })
        .collect();
    let mut notes = Vec::new();
    if !idle {
        details.push(moves::points(&curve, fahrenheit));
        if snapshot.check_input(change.from).is_err() {
            notes.push(trf(
                "Undo needs a fresh reading from {0}.",
                &[&source_label(change.from, names)],
            ));
        }
        notes.extend(start::move_note(snapshot, &curve));
    }
    if !idle || change.to != NO_SOURCE {
        notes.extend(snapshot.source_note(change.to, |v| degrees(change.to, v, fahrenheit)));
    }
    Some(Review {
        change: [
            // i18n: {0} is a curve's number. The source is the sensor that the curve follows
            trf("Curve {0} source", &[&change.curve]),
            source_label(change.from, names),
            source_label(change.to, names),
        ],
        details,
        note: notes.join("\n"),
    })
}

pub(super) fn result(change: SourceChange, names: &Names) -> String {
    let source = source_label(change.to, names);
    if idle(change.group()) {
        // i18n: {0} is a curve's number, {1} a sensor
        return trf(
            "Curve {0} reads back with this source: {1}. No fan uses this curve yet. The settings may change after a restart.",
            &[&change.curve, &source],
        );
    }
    // i18n: {0} is a curve's number, {1} a sensor, {2} lists fans
    trf(
        "Curve {0} reads back with this source: {1}. Check {2} under Outputs. The settings may change after a restart.",
        &[
            &change.curve,
            &source,
            &aquabus::group_names(change.outputs, change.aquabus, names),
        ],
    )
}

impl Controller {
    pub(in crate::controller) fn review_aquaero_source(&mut self, curve: i32, source: i32) {
        let (Some(window), Some(snapshot), Ok(curve), Ok(source)) = (
            self.window.upgrade(),
            &self.aquaero.snapshot,
            u16::try_from(curve),
            u16::try_from(source),
        ) else {
            return;
        };
        if self.aquaero.review.is_some() || !available(&window.global::<App>()) {
            return;
        }
        let change = if curve == 0 {
            undo(snapshot)
        } else {
            let app = window.global::<App>();
            let found =
                offered(snapshot, curve, app.get_can_remove_aquaero_source()).unwrap_or_default();
            found.into_iter().find(|change| change.to == source)
        };
        let Some(change) = change else {
            return;
        };
        self.aquaero.review = Some(Edit::Source(SourceEdit {
            review: self.aquaero.query,
            change,
            fans_only: false,
            slots_checked: false,
        }));
        self.show_aquaero();
    }
}
