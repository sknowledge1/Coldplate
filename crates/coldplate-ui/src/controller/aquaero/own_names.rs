use std::collections::BTreeMap;

use coldplate_engine::readings::Source;
use coldplate_ipc::aquaero::{Control, Names, control_key};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{AQUAERO_NAMES_SINCE, Request};
use slint::{Model, ModelRc, VecModel};

use super::{control_info, controls};
use crate::controller::{Awaiting, Controller};
use crate::{App, AquaeroName};

const CURVES: u16 = 4;
const PIDS: u16 = 8;

pub(in crate::controller) fn offered(protocol: u32) -> bool {
    protocol >= AQUAERO_NAMES_SINCE
}

fn group(key: &str) -> String {
    match key.trim_end_matches(|c: char| c.is_ascii_digit()) {
        "temp" => tr("Temperature Inputs"),
        "soft" => tr("Software Sensors"),
        "virtual" => tr("Virtual Sensors"),
        "aquabus" => "aquabus".to_owned(),
        "flow" => tr("Flow"),
        "fan" => tr("Fans"),
        "pump" => tr("Aquabus Pumps"),
        _ => tr("Controllers"),
    }
}

fn original(key: &str) -> Option<String> {
    let number = |kind: &str| key.strip_prefix(kind)?.parse::<u8>().ok();
    if let Some(fan) = number("fan") {
        return Some(trf("Fan {0}", &[&fan]));
    }
    if let Some(pump) = number("pump") {
        return Some(trf("Pump {0}", &[&pump]));
    }
    coldplate_engine::aquaero::label(key)
}

/// What a key stands for, such as "Fan 3".
pub(super) fn label(key: &str) -> Option<String> {
    let number = |kind: &str| key.strip_prefix(kind)?.parse().ok();
    let control = number("curve")
        .map(|number| Control::Curve {
            number,
            source: u16::MAX,
            start: None,
        })
        .or_else(|| {
            number("pid").map(|number| Control::Pid {
                number,
                source: u16::MAX,
                target: None,
            })
        });
    match control {
        Some(control) => Some(control_info(control, false, &Names::default()).0),
        None => original(key).or_else(|| stored_label(key)),
    }
}

impl Controller {
    pub(in crate::controller) fn aquaero_names(&self, serial: &str) -> Names {
        self.aquaero.names.get(serial).cloned().unwrap_or_default()
    }

    pub(in crate::controller) fn own_reading(&self, id: &str, original: String) -> String {
        let found = self.aquaero.names.iter().find_map(|(serial, names)| {
            let source = Source::aquaero_usb(serial, "");
            let slot = id.strip_prefix("host/")?.strip_prefix(&source.prefix)?;
            Some((names, slot))
        });
        match found {
            Some((names, slot)) => names.reading(slot, original),
            None => original,
        }
    }

    pub(in crate::controller) fn set_aquaero_names(&mut self, names: BTreeMap<String, Names>) {
        self.aquaero.names = names;
        self.show_aquaero();
        self.show_stored_names();
        self.refresh_other_readings();
    }

    pub(in crate::controller) fn name_aquaero(&mut self, serial: &str, key: &str, name: &str) {
        self.send(
            Request::SetAquaeroName {
                serial: serial.to_owned(),
                key: key.to_owned(),
                name: name.to_owned(),
            },
            Awaiting::AquaeroName,
        );
    }

    pub(in crate::controller) fn show_aquaero_names(
        &self,
        app: &App,
        device: Option<&crate::OtherDevice>,
    ) {
        let Some(device) =
            device.filter(|d| d.aquaero && !d.serial.is_empty() && app.get_can_name_aquaero())
        else {
            app.set_aquaero_names(ModelRc::default());
            return;
        };
        let names = self.aquaero_names(&device.serial);
        let mut items: Vec<(String, String)> = Vec::new();
        for (slot, _) in self.aquaero_readings(&device.serial, &device.prefix) {
            let key = slot.split_once('/').map_or(slot, |(part, _)| part);
            if !items.iter().any(|(known, _)| known == key)
                && Names::takes(key)
                && let Some(label) = original(key)
            {
                items.push((key.to_owned(), label));
            }
        }
        let curves = (1..=CURVES).map(|number| Control::Curve {
            number,
            source: u16::MAX,
            start: None,
        });
        let pids = (1..=PIDS).map(|number| Control::Pid {
            number,
            source: u16::MAX,
            target: None,
        });
        let used = self.aquaero.shown().into_iter().flat_map(controls);
        for control in curves.chain(pids).chain(used.map(|(_, control)| control)) {
            if let Some(key) = control_key(control)
                && !items.iter().any(|(known, _)| *known == key)
            {
                items.push((key, control_info(control, false, &Names::default()).0));
            }
        }
        for key in names.keys() {
            if !items.iter().any(|(known, _)| known == key)
                && let Some(label) = original(key).or_else(|| stored_label(key))
            {
                items.push((key.to_owned(), label));
            }
        }
        let mut last = String::new();
        let mut rows: Vec<AquaeroName> = Vec::new();
        items.sort_by_key(|(key, _)| Names::place(key));
        for (key, label) in items {
            let heading = group(&key);
            rows.push(AquaeroName {
                serial: device.serial.clone(),
                heading: if heading == last {
                    Default::default()
                } else {
                    heading.as_str().into()
                },
                name: names.own(&key).unwrap_or_default().into(),
                label: label.into(),
                key: key.into(),
            });
            last = heading;
        }
        let shown = app.get_aquaero_names();
        match shown.as_any().downcast_ref::<VecModel<AquaeroName>>() {
            Some(model) if shown.iter().all(|row| row.serial == device.serial) => {
                keep_fields(model, rows);
            }
            _ => app.set_aquaero_names(ModelRc::new(VecModel::from(rows))),
        }
    }
}

fn keep_fields(model: &VecModel<AquaeroName>, rows: Vec<AquaeroName>) {
    let count = rows.len();
    for (index, row) in rows.into_iter().enumerate() {
        while model
            .row_data(index)
            .is_some_and(|old| Names::place(&old.key) < Names::place(&row.key))
        {
            model.remove(index);
        }
        match model.row_data(index) {
            Some(old) if old == row => {}
            Some(old) if old.key == row.key => model.set_row_data(index, row),
            _ => model.insert(index, row),
        }
    }
    while model.row_count() > count {
        model.remove(count);
    }
}

fn stored_label(key: &str) -> Option<String> {
    let two_point = key.strip_prefix("two-point").and_then(|n| n.parse().ok());
    let preset = key.strip_prefix("preset").and_then(|n| n.parse().ok());
    let control = match (two_point, preset) {
        (Some(number), _) => Control::TwoPoint { number, source: 0 },
        (_, Some(number)) => Control::Preset {
            number,
            hundredths: 0,
        },
        _ => return None,
    };
    Some(control_info(control, false, &Names::default()).0)
}
