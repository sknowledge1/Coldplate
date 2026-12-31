use coldplate_ipc::aquaero::{
    Controllers, Names, Snapshot, SoftwareChange, SoftwareEdit, software_state_name,
};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::aquaero::Model;
use slint::{ComponentHandle, SharedString};

use super::{Controller, Edit, celsius, controller_name, entry, slot_names};
use crate::{App, AquaeroController, AquaeroRow, DeviceView};

fn seconds(timeout: u16) -> String {
    trf("{0} s", &[&timeout])
}

pub(super) fn name(sensor: u8, names: &Names) -> String {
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

pub(super) fn undo(snapshot: &Snapshot) -> Option<SoftwareChange> {
    snapshot
        .previous_software
        .filter(|change| snapshot.check_software_change(*change).is_ok())
}

pub(super) fn matches(snapshot: &Snapshot, change: SoftwareChange) -> bool {
    snapshot
        .software_sensor(change.sensor)
        .is_some_and(|sensor| {
            sensor.fallback == Some(change.fallback) && sensor.timeout == change.timeout
        })
}

pub(super) fn review(snapshot: &Snapshot, change: SoftwareChange) -> Option<Vec<AquaeroRow>> {
    let stored = snapshot.software_sensor(change.sensor)?;
    let line = |name: String, before: String, after: String| {
        let mut values = vec![SharedString::from(before)];
        if after != values[0].as_str() {
            values.push(after.into());
        }
        AquaeroRow {
            name: name.into(),
            values: values.as_slice().into(),
        }
    };
    Some(vec![
        line(
            tr("Timeout"),
            seconds(stored.timeout),
            seconds(change.timeout),
        ),
        line(
            tr("Fallback temperature"),
            celsius(stored.fallback?),
            celsius(change.fallback),
        ),
    ])
}

pub(super) fn result(snapshot: &Snapshot, change: SoftwareChange, names: &Names) -> String {
    let slots = snapshot
        .controllers
        .as_ref()
        .and_then(|bank| {
            let users = bank.software_users.as_ref()?;
            Some(users[usize::from(change.sensor) - 1].slots.as_slice())
        })
        .unwrap_or_default();
    let (seconds, degrees) = (seconds(change.timeout), celsius(change.fallback));
    if slots.is_empty() {
        // i18n: {0} is a software sensor's number, {1} a time such as "300 s", {2} a temperature
        return trf(
            "Software sensor {0} reads back with a timeout of {1} and a fallback of {2}. The settings may change after a restart.",
            &[&change.sensor, &seconds, &degrees],
        );
    }
    // i18n: {0} is a software sensor's number, {1} a time such as "300 s", {2} a temperature, {3} lists fans
    trf(
        "Software sensor {0} reads back with a timeout of {1} and a fallback of {2}. Check {3} under Outputs. The settings may change after a restart.",
        &[
            &change.sensor,
            &seconds,
            &degrees,
            &slot_names(slots, names),
        ],
    )
}

pub(super) fn unconfirmed() -> String {
    tr("The aquaero change is unconfirmed. Check cooling and read the settings again.")
}

pub(super) fn available(app: &App) -> bool {
    app.get_other_view() == DeviceView::Controllers
        && app.get_aquaero_group() == 4
        && app.get_can_edit_aquaero_software()
}

impl Controller {
    pub(in crate::controller) fn review_aquaero_software(
        &mut self,
        sensor: i32,
        fallback: i32,
        timeout: i32,
    ) {
        let (Some(window), Some(snapshot)) = (self.window.upgrade(), &self.aquaero.snapshot) else {
            return;
        };
        let app = window.global::<App>();
        if self.aquaero.review.is_some() || !available(&app) || app.get_aquaero_feed().dirty {
            return;
        }
        let restoring = sensor == 0;
        let change = if restoring {
            undo(snapshot)
        } else if let (Ok(sensor), Ok(fallback), Ok(timeout)) = (
            u8::try_from(sensor),
            i16::try_from(fallback),
            u16::try_from(timeout),
        ) {
            Some(SoftwareChange {
                sensor,
                fallback,
                timeout,
            })
        } else {
            None
        };
        let Some(change) = change else {
            return;
        };
        if let Err(reason) = snapshot.check_software_change(change) {
            self.note(&reason);
            return;
        }
        self.aquaero.review = Some(Edit::Software(SoftwareEdit {
            review: self.aquaero.query,
            change,
            outputs_checked: false,
        }));
        if restoring {
            self.edit_aquaero_feed("slot", i32::from(change.sensor) - 1);
        }
        self.show_aquaero();
    }
}
