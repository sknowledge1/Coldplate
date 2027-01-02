use coldplate_ipc::aquaero::{Curve, Snapshot};
use coldplate_ipc::i18n::{tr, trf};

use super::celsius;

/// What a curve's fans may do because of its start temperature.
pub(super) fn note(snapshot: &Snapshot, curve: &Curve) -> Option<String> {
    let start = curve.start?;
    let (sensor, fallback) = snapshot.fallback_not_above(curve.source, start)?;
    // i18n: {0} is a software sensor's number, {1} a temperature. Start is the start temperature of a fan curve
    let problem = trf(
        "Software sensor {0} falls back to {1}, which is not above Start.",
        &[&sensor, &celsius(fallback)],
    );
    Some(format!("{problem} {}", waiting(curve)))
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
