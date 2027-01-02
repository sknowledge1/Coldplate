use coldplate_ipc::aquaero::{Curve, Names, Snapshot, StartChange, StartEdit, idle, parse_start};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::aquaero::NO_SOURCE;
use slint::{ComponentHandle, SharedString};

use super::{Controller, Edit, aquabus, celsius, degrees, shown_hundredths, uses_fahrenheit};
use crate::{App, AquaeroPointLimit, DeviceView};

pub(super) struct Shown {
    pub limit: AquaeroPointLimit,
    pub note: String,
}

pub(super) fn shown(
    snapshot: &Snapshot,
    number: u16,
    curve: &Curve,
    driving: bool,
    editing: bool,
    fahrenheit: bool,
) -> Shown {
    let group = snapshot.start_group(number);
    let limit = match (curve.start, curve.start_range()) {
        (Some(start), Some(range)) if editing && group.is_ok() => {
            let shown = |raw| shown_hundredths(curve.source, raw, fahrenheit, f64::round);
            AquaeroPointLimit {
                editable: true,
                value: shown(start),
                low: shown(*range.start()),
                high: shown(*range.end()),
            }
        }
        _ => AquaeroPointLimit::default(),
    };
    let note = curve
        .start
        .filter(|_| driving)
        .and_then(|start| fallback(snapshot, curve, start));
    let locked = driving.then(|| curve.start_locked()).flatten();
    let note = [locked, note]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ");
    Shown { limit, note }
}

pub(super) fn position(curve: &Curve, start: Option<i16>, high: Option<i16>) -> Option<f32> {
    let (start, low, high) = (start?, curve.points[0].temperature?, high?);
    (low < high && (low..=high).contains(&start))
        .then(|| (f32::from(start) - f32::from(low)) / (f32::from(high) - f32::from(low)))
}

fn waiting(curve: &Curve) -> String {
    if curve.points[0].power == 0 {
        tr(
            "After a restart, and each time the curve falls to 0 %, its fans can stand still until the temperature has passed Start.",
        )
    } else {
        tr(
            "After a restart, fans on this curve can stand still until the temperature has passed Start.",
        )
    }
}

fn fallback(snapshot: &Snapshot, curve: &Curve, start: i16) -> Option<String> {
    let (sensor, fallback) = snapshot.fallback_not_above(curve.source, start)?;
    // i18n: {0} is a software sensor's number, {1} a temperature. Start is the start temperature of a fan curve
    let problem = trf(
        "Software sensor {0} falls back to {1}, which is not above Start.",
        &[&sensor, &celsius(fallback)],
    );
    Some(format!("{problem} {}", waiting(curve)))
}

pub(super) fn move_note(snapshot: &Snapshot, curve: &Curve) -> Option<String> {
    let start = curve.start.filter(|_| curve.source != NO_SOURCE)?;
    let below = snapshot
        .source_reading(curve.source)
        .is_none_or(|v| v <= start);
    fallback(snapshot, curve, start).or_else(|| below.then(|| waiting(curve)))
}

pub(super) fn review_note(snapshot: &Snapshot, change: StartChange, curve: &Curve) -> String {
    fallback(snapshot, curve, change.hundredths).unwrap_or_else(|| waiting(curve))
}

pub(super) fn undo(snapshot: &Snapshot) -> Option<StartChange> {
    snapshot
        .previous_start
        .filter(|change| snapshot.check_start_change(*change).is_ok())
}

pub(super) fn result(change: StartChange, source: u16, fahrenheit: bool, names: &Names) -> String {
    if idle((change.outputs, change.aquabus)) {
        // i18n: {0} is a curve's number, {1} a temperature
        return trf(
            "Curve {0} reads back with a start temperature of {1}. No fan uses this curve yet. The settings may change after a restart.",
            &[
                &change.curve,
                &degrees(source, change.hundredths, fahrenheit),
            ],
        );
    }
    // i18n: {0} is a curve's number, {1} a temperature, {2} lists fans
    trf(
        "Curve {0} reads back with a start temperature of {1}. Check {2} under Outputs. The settings may change after a restart.",
        &[
            &change.curve,
            &degrees(source, change.hundredths, fahrenheit),
            &aquabus::group_names(change.outputs, change.aquabus, names),
        ],
    )
}

pub(super) fn available(app: &App) -> bool {
    app.get_other_view() == DeviceView::Controllers
        && app.get_aquaero_group() == 0
        && app.get_can_edit_aquaero_start()
}

fn change(
    snapshot: &Snapshot,
    curve: u16,
    value: &str,
    fahrenheit: bool,
) -> Result<StartChange, String> {
    let (outputs, aquabus) = snapshot.start_group(curve)?;
    let change = StartChange {
        outputs,
        aquabus,
        curve,
        hundredths: parse_start(value, fahrenheit)?,
    };
    snapshot.check_start_change(change)?;
    Ok(change)
}

impl Controller {
    pub(in crate::controller) fn review_aquaero_start(
        &mut self,
        curve: i32,
        value: &str,
    ) -> SharedString {
        let (Some(window), Some(snapshot), Ok(curve)) = (
            self.window.upgrade(),
            &self.aquaero.snapshot,
            u16::try_from(curve),
        ) else {
            return SharedString::default();
        };
        if self.aquaero.review.is_some() || !available(&window.global::<App>()) {
            return SharedString::default();
        }
        let source = |curve: u16| {
            let bank = snapshot.controllers.as_deref()?;
            Some(bank.curves.get(usize::from(curve).checked_sub(1)?)?.source)
        };
        let change = if curve == 0 {
            let Some(undo) = undo(snapshot) else {
                return SharedString::default();
            };
            Ok(undo)
        } else {
            let fahrenheit = self.play.ui.temperature
                == crate::controller::settings::TemperatureUnit::Fahrenheit;
            let fahrenheit = source(curve).is_some_and(|raw| uses_fahrenheit(raw, fahrenheit));
            change(snapshot, curve, value, fahrenheit)
        };
        match change {
            Ok(change) => {
                let Some(source) = source(change.curve) else {
                    return SharedString::default();
                };
                self.aquaero.review = Some(Edit::Start {
                    edit: StartEdit {
                        review: self.aquaero.query,
                        change,
                        fans_only: false,
                        slots_checked: false,
                    },
                    source,
                });
                self.show_aquaero();
                SharedString::default()
            }
            Err(reason) => {
                self.note(&reason);
                reason.into()
            }
        }
    }
}
