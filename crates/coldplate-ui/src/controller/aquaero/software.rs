use coldplate_ipc::aquaero::{Controllers, Names, Snapshot, software_state_name};
use coldplate_ipc::i18n::trf;
use coldplate_proto::aquaero::Model;
use slint::SharedString;

use super::{celsius, controller_name, entry};
use crate::AquaeroController;

fn seconds(timeout: u16) -> String {
    trf("{0} s", &[&timeout])
}

fn name(sensor: u8, names: &Names) -> String {
    names.reading(
        &format!("soft{sensor}"),
        trf("Software sensor {0}", &[&sensor]),
    )
}

pub(super) fn rows(
    snapshot: &Snapshot,
    bank: &Controllers,
    editing: bool,
    names: &Names,
) -> Vec<AquaeroController> {
    let limits = snapshot.model().map(Model::software_limits);
    let (fallback, timeout) = limits.map_or_else(Default::default, |l| (l.fallback, l.timeout));
    (1..)
        .zip(&bank.software)
        .enumerate()
        .map(|(index, (number, sensor))| {
            let mut name = name(number, names);
            if sensor.state != 1 {
                name = format!(
                    "{name}, {}",
                    software_state_name(sensor.state, snapshot.model())
                );
            }
            let mut values = vec![
                sensor.fallback.map_or_else(|| "—".to_owned(), celsius),
                seconds(sensor.timeout),
            ];
            let row = if let Some(users) = bank.software_users.as_ref().map(|all| &all[index]) {
                let readers: Vec<_> = users
                    .virtual_sensors
                    .iter()
                    .map(|n| names.reading(&format!("virtual{n}"), trf("Virtual sensor {0}", &[n])))
                    .chain(
                        users
                            .controllers
                            .iter()
                            .map(|&c| controller_name(snapshot, c, names)),
                    )
                    .collect();
                values.push(if readers.is_empty() {
                    "—".to_owned()
                } else {
                    readers.join(", ")
                });
                AquaeroController {
                    unused: false,
                    ..entry(name, &values, &users.slots, names)
                }
            } else {
                AquaeroController {
                    name: name.into(),
                    values: values
                        .into_iter()
                        .map(SharedString::from)
                        .collect::<Vec<_>>()
                        .as_slice()
                        .into(),
                    ..Default::default()
                }
            };
            let allowed = snapshot.editable_software(number);
            AquaeroController {
                value: sensor.fallback.map_or(0, i32::from),
                timeout: i32::from(sensor.timeout),
                fallback_low: fallback.0.into(),
                fallback_high: fallback.1.into(),
                timeout_low: timeout.0.into(),
                timeout_high: timeout.1.into(),
                editable: editing && allowed.is_ok(),
                locked: allowed.err().filter(|_| editing).unwrap_or_default().into(),
                ..row
            }
        })
        .collect()
}
