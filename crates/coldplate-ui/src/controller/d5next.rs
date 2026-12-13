use coldplate_engine::readings::Source;
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::d5next::{SOFTWARE_SENSOR_COUNT, alarm_flags};
use slint::SharedString;

use super::Controller;
use crate::{D5Output, D5Readings};

impl Controller {
    pub(super) fn d5_readings(&self, serial: &str) -> Option<D5Readings> {
        let source = Source::d5next(serial);
        let id = |key: &str| format!("host/{}{key}", source.prefix);
        let raw = |key: &str| self.reading_raw(&id(key));
        raw("firmware")?;
        let value = |key: &str| -> SharedString {
            let id = id(key);
            match (self.info(&id), self.reading(&id)) {
                (Some(info), Some(number)) => self.value_text(info, Some(number)),
                _ => tr("No reading"),
            }
            .into()
        };
        let channel = |name: &str| {
            let output = format!("{name}/output");
            D5Output {
                speed: value(&format!("{name}/speed")),
                output: value(&output),
                fraction: raw(&output)
                    .filter(|p| (0.0..=100.0).contains(p))
                    .map_or(-1.0, |p| (p / 100.0) as f32),
                power: value(&format!("{name}/power")),
                voltage: value(&format!("{name}/voltage")),
                current: value(&format!("{name}/current")),
            }
        };
        let software: Vec<_> = (1..=SOFTWARE_SENSOR_COUNT)
            .map(|i| value(&format!("soft{i}")))
            .collect();
        let alarms = raw("alarms").map(|word| word as u32);
        Some(D5Readings {
            ready: true,
            pump: channel("pump"),
            fan: channel("fan"),
            coolant: value("coolant"),
            flow: value("flow"),
            software: software.as_slice().into(),
            supply12: value("supply12"),
            supply5: value("supply5"),
            firmware: value("firmware"),
            starts: value("starts"),
            alarms: alarms.map_or_else(|| tr("No reading"), |word| format!("{word:#010x}")).into(),
            possible: alarms.filter(|&word| word != 0).map(alarm_flags).unwrap_or_default().into(),
            // i18n: {0} is a folder of readings in the list of values.
            location: trf("Find these USB readings under “{0}” to add them to a page, a log or an automation.", &[&format!("{} › {}", tr("This computer"), source.folder)]).into(),
        })
    }
}
