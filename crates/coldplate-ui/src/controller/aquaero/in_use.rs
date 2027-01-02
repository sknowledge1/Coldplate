use std::collections::BTreeMap;

use coldplate_ipc::aquaero::{Control, Names, Snapshot};
use coldplate_ipc::i18n::tr;
use coldplate_proto::aquaero::TemperatureSource;
use slint::{ModelRc, SharedString};

use super::{
    controller_name, controls, degrees, percent, slot_names, source_label, uses_fahrenheit,
};
use crate::controller::{Controller, sync};
use crate::{App, AquaeroInUse};

const UNKNOWN: u8 = 4;

fn used(snapshot: &Snapshot) -> BTreeMap<(u8, u16), (Control, Vec<u8>)> {
    let mut used = BTreeMap::new();
    for (slot, control) in controls(snapshot) {
        let place = match control {
            Control::Curve { number, .. } => (0, number),
            Control::Pid { number, .. } => (1, number),
            Control::TwoPoint { number, .. } => (2, number),
            Control::Preset { number, .. } => (3, number),
            Control::Unknown(id) => (UNKNOWN, id),
            Control::None => continue,
        };
        used.entry(place)
            .or_insert_with(|| (control, Vec::new()))
            .1
            .push(slot);
    }
    used
}

fn source(control: Control) -> Option<u16> {
    match control {
        Control::Curve { source, .. }
        | Control::Pid { source, .. }
        | Control::TwoPoint { source, .. } => Some(source),
        Control::Preset { .. } | Control::None | Control::Unknown(_) => None,
    }
}

pub(super) fn rows(snapshot: &Snapshot, fahrenheit: bool, names: &Names) -> Vec<AquaeroInUse> {
    used(snapshot)
        .into_iter()
        .map(|((group, number), (control, slots))| {
            let setting = match control {
                Control::Curve {
                    source,
                    start: value,
                    ..
                }
                | Control::Pid {
                    source,
                    target: value,
                    ..
                } => value.map_or_else(|| "—".to_owned(), |v| degrees(source, v, fahrenheit)),
                Control::Preset { hundredths, .. } => percent(hundredths),
                _ => String::new(),
            };
            AquaeroInUse {
                name: controller_name(snapshot, control, names).into(),
                group: if group == UNKNOWN {
                    -1
                } else {
                    i32::from(group)
                },
                number: i32::from(number),
                source: source(control)
                    .map(|raw| source_label(raw, names))
                    .unwrap_or_default()
                    .into(),
                setting: setting.into(),
                slots: slots
                    .iter()
                    .map(|&slot| i32::from(slot))
                    .collect::<Vec<_>>()
                    .as_slice()
                    .into(),
                fans: slots
                    .iter()
                    .map(|&slot| slot_names(&[slot], names).into())
                    .collect::<Vec<SharedString>>()
                    .as_slice()
                    .into(),
            }
        })
        .collect()
}

impl Controller {
    pub(super) fn show_aquaero_sources(&self, app: &App) {
        let fahrenheit =
            self.play.ui.temperature == crate::controller::settings::TemperatureUnit::Fahrenheit;
        let readings = self
            .aquaero
            .shown()
            .into_iter()
            .flat_map(used)
            .map(|(_, (control, _))| {
                let Some(source) =
                    source(control).filter(|&source| TemperatureSource::from_raw(source).is_some())
                else {
                    return SharedString::default();
                };
                match self.aquaero_source_value(source) {
                    Some(value) if uses_fahrenheit(source, fahrenheit) => {
                        format!("{:.1} °F", value * 1.8 + 32.0).into()
                    }
                    Some(value) => format!("{value:.1} °C").into(),
                    None => tr("No reading").into(),
                }
            })
            .collect();
        sync(&self.aquaero.source_readings, readings);
        app.set_aquaero_source_readings(ModelRc::from(self.aquaero.source_readings.clone()));
    }
}
