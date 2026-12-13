use coldplate_engine::readings::Source;
use coldplate_ipc::i18n::{tr, trf};

use super::Controller;
use crate::LeakReadings;

impl Controller {
    pub(super) fn leak_readings(&self, serial: &str) -> Option<LeakReadings> {
        let source = Source::leakshield(serial);
        let id = |key: &str| format!("host/{}{key}", source.prefix);
        let raw = |key| self.reading_raw(&id(key));
        let text = |key| {
            let id = id(key);
            match (self.info(&id), self.reading(&id)) {
                (Some(info), Some(value)) => self.value_text(info, Some(value)),
                _ => tr("No reading"),
            }
        };
        let min = raw("minimum")?;
        let max = raw("maximum")?;
        let position = |value: f64| {
            if min < max && (min..=max).contains(&value) {
                ((value - min) / (max - min)) as f32
            } else {
                -1.0
            }
        };
        Some(LeakReadings {
            ready: true,
            pressure: text("pressure").into(),
            minimum: text("minimum").into(),
            target: text("target").into(),
            maximum: text("maximum").into(),
            pressure_change: text("pressure-change").into(),
            position: position(raw("pressure")?),
            target_position: position(raw("target")?),
            level: text("level").into(),
            fraction: raw("level").map_or(-1.0, |level| (level / 100.0) as f32),
            capacity: text("capacity").into(),
            filled: text("filled").into(),
            volume_change: text("volume-change").into(),
            pump: text("rpm").into(),
            flow: text("flow").into(),
            temp1: text("temp1").into(),
            temp2: text("temp2").into(),
            // i18n: {0} is a folder of readings in the list of values.
            location: trf("Find these USB readings under “{0}” to add them to a page, a log or an automation.", &[&format!("{} › {}", tr("This computer"), source.folder)]).into(),
        })
    }
}
