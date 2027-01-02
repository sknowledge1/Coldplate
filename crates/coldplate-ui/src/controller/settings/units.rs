use coldplate_ipc::play::from_fine;
use coldplate_ipc::values::{Source, ValueInfo};
use slint::ComponentHandle;

use super::super::Controller;
use super::{FlowUnit, TemperatureUnit};

const GALLONS_PER_LITRE: f64 = 0.264_172;

fn in_base_unit(unit: &str) -> Option<(f64, f64, bool)> {
    Some(match unit {
        "°C" => (1.0, 0.0, true),
        "°F" => (5.0 / 9.0, -32.0 * 5.0 / 9.0, true),
        "K" => (1.0, -273.15, true),
        "l/h" => (1.0, 0.0, false),
        "l/m" | "l/min" => (60.0, 0.0, false),
        "g/h" | "gal/h" => (1.0 / GALLONS_PER_LITRE, 0.0, false),
        "g/m" | "gal/min" => (60.0 / GALLONS_PER_LITRE, 0.0, false),
        _ => return None,
    })
}

pub(in crate::controller) fn shown_in(
    unit: &'static str,
    decimals: usize,
    temperature: TemperatureUnit,
    flow: FlowUnit,
) -> (f64, f64, &'static str, usize) {
    let Some((to_base, base_offset, is_temperature)) = in_base_unit(unit) else {
        return (1.0, 0.0, unit, decimals);
    };
    let (factor, offset, shown, places) = if is_temperature {
        match temperature {
            TemperatureUnit::Celsius => (1.0, 0.0, "°C", 1),
            TemperatureUnit::Fahrenheit => (1.8, 32.0, "°F", 1),
        }
    } else {
        match flow {
            FlowUnit::LitrePerHour => (1.0, 0.0, "l/h", 1),
            FlowUnit::LitrePerMinute => (1.0 / 60.0, 0.0, "l/min", 2),
            FlowUnit::GallonPerHour => (GALLONS_PER_LITRE, 0.0, "gal/h", 1),
            FlowUnit::GallonPerMinute => (GALLONS_PER_LITRE / 60.0, 0.0, "gal/min", 2),
        }
    };
    if in_base_unit(shown) == Some((to_base, base_offset, is_temperature)) {
        return (1.0, 0.0, shown, decimals);
    }
    (
        to_base * factor,
        base_offset * factor + offset,
        shown,
        places,
    )
}

impl Controller {
    pub(in crate::controller) fn shown_as(
        &self,
        unit: &'static str,
        decimals: usize,
    ) -> (f64, f64, &'static str, usize) {
        shown_in(unit, decimals, self.play.ui.temperature, self.play.ui.flow)
    }

    pub(in crate::controller) fn device_temperature_text(&self, hundredths: Option<i32>) -> String {
        let (factor, offset, unit, decimals) = self.shown_as("°C", 1);
        match hundredths {
            Some(value) => format!(
                "{:.decimals$} {unit}",
                f64::from(value) / 100.0 * factor + offset
            ),
            None => format!("{} {unit}", super::super::NO_VALUE),
        }
    }

    pub(in crate::controller) fn device_flow_text(&self, tenths: u16) -> String {
        let (factor, offset, unit, decimals) = self.shown_as("l/h", 1);
        format!(
            "{:.decimals$} {unit}",
            f64::from(tenths) / 10.0 * factor + offset
        )
    }

    pub(in crate::controller) fn apply_units(&mut self) {
        if let Some(window) = self.window.upgrade() {
            let units = window.global::<crate::Units>();
            units.set_fahrenheit(self.play.ui.temperature == TemperatureUnit::Fahrenheit);
            units.set_flow(match self.play.ui.flow {
                FlowUnit::LitrePerHour => 0,
                FlowUnit::LitrePerMinute => 1,
                FlowUnit::GallonPerHour => 2,
                FlowUnit::GallonPerMinute => 3,
            });
        }
        self.conversions.clear();
        for index in 0..self.catalogue.len() {
            let info = &self.catalogue[index];
            let may_be_temperature_difference = super::super::aquaero::slot(&info.id)
                .is_some_and(|slot| slot.starts_with("virtual") || slot.starts_with("soft"));
            if may_be_temperature_difference {
                continue;
            }
            let (factor, offset, unit, decimals) = self.shown_as(info.unit, info.decimals);
            if unit != info.unit {
                let id = info.id.clone();
                let info = &mut self.catalogue[index];
                info.unit = unit;
                info.decimals = decimals;
                info.scale = info.scale * factor + offset;
                if (factor, offset) != (1.0, 0.0) {
                    self.conversions.insert(id, (factor, offset));
                }
            }
        }
    }

    pub(in crate::controller) fn reading_raw(&self, id: &str) -> Option<f64> {
        if let Some(value) = self.accepted.get(id) {
            return Some(value);
        }
        let moment = self.history.back()?;
        let fine = |id| moment.fine.get(id).copied().map(from_fine);
        if let Some(value) = id.strip_prefix("host/input/").and_then(fine) {
            return Some(value);
        }
        Source::parse(id, &self.host_sensors, &self.host_sources)?
            .read(moment.status.as_ref(), &moment.host)
    }

    pub(in crate::controller) fn converted(&self, id: &str, value: f64) -> f64 {
        match self.conversions.get(id) {
            Some((factor, offset)) => value * factor + offset,
            None => value,
        }
    }

    pub(in crate::controller) fn value_text(&self, info: &ValueInfo, value: Option<f64>) -> String {
        info.text(value)
    }
}
