use coldplate_ipc::highflow::names::{Change, Edit, Snapshot, renamed};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::highflow::{NameSlot, Names, SoftwareSensor};
use slint::{Model, ModelRc, VecModel};

use crate::{ChannelName, FlowSetup};

pub(super) struct Editor {
    pub(super) before: Names,
    previous: Option<Names>,
    pub(super) rows: ModelRc<ChannelName>,
}

fn label(slot: NameSlot) -> String {
    match slot {
        NameSlot::Internal => tr("Coolant temperature"),
        NameSlot::External => tr("External temperature"),
        NameSlot::Flow => tr("Flow"),
        NameSlot::Conductivity => tr("Conductivity"),
        NameSlot::WaterQuality => tr("Water quality"),
        NameSlot::Power => tr("Dissipated power"),
        NameSlot::Volume => tr("Volume"),
        NameSlot::LedController(led) => trf("Controller {0}", &[&led.number()]),
        NameSlot::SoftwareSensor(sensor) => trf("Software sensor {0}", &[&sensor.number()]),
    }
}

pub(super) fn own(names: &Names, slot: NameSlot) -> Option<String> {
    let name = names.get(slot);
    (!name.trim().is_empty() && !name.chars().any(char::is_control)).then(|| name.to_string())
}

pub(super) fn named(names: Option<&Names>, slot: NameSlot, fallback: &str) -> String {
    names
        .and_then(|names| own(names, slot))
        .filter(|name| name != fallback)
        .map_or_else(
            || fallback.to_string(),
            |name| format!("{fallback} ({name})"),
        )
}

pub(super) fn source(names: Option<&Names>, code: i32) -> String {
    let slot = match code {
        0 => NameSlot::Flow,
        1 => NameSlot::Internal,
        2 => NameSlot::External,
        3 => NameSlot::Conductivity,
        4 => NameSlot::WaterQuality,
        5 => NameSlot::Power,
        6..=13 => NameSlot::SoftwareSensor(
            SoftwareSensor::new((code - 6) as usize).expect("one of eight sources"),
        ),
        _ => return trf("Unknown value {0}", &[&code]),
    };
    named(names, slot, &label(slot))
}

fn change(row: &ChannelName) -> Change {
    Change {
        slot: row.key.to_string(),
        name: row.value.to_string(),
    }
}

impl Editor {
    pub(super) fn new(snapshot: Snapshot) -> Result<Self, String> {
        let before = snapshot
            .decode()
            .ok_or_else(|| tr("The service sent names this version does not understand."))?;
        let previous = snapshot.restore(&before);
        let mut editor = Self {
            before,
            previous,
            rows: ModelRc::default(),
        };
        editor.restore(false);
        Ok(editor)
    }

    pub(super) fn restore(&mut self, previous: bool) {
        let values = if previous {
            let Some(old) = &self.previous else { return };
            old
        } else {
            &self.before
        };
        let rows: Vec<_> = NameSlot::all()
            .into_iter()
            .map(|slot| ChannelName {
                group: match slot {
                    NameSlot::SoftwareSensor(_) => 1,
                    NameSlot::LedController(_) => 2,
                    _ => 0,
                },
                key: slot.to_string().into(),
                label: label(slot).into(),
                saved: self.before.get(slot).into(),
                value: values.get(slot).into(),
                ..Default::default()
            })
            .collect();
        self.rows = ModelRc::new(VecModel::from(rows));
    }

    pub(super) fn edit(&self, key: &str, raw: &str) {
        let Some((index, mut row)) = self.rows.iter().enumerate().find(|(_, r)| r.key == key)
        else {
            return;
        };
        row.value = raw.into();
        row.problem = if row.saved == row.value {
            Default::default()
        } else {
            renamed(&self.before, &[change(&row)])
                .err()
                .unwrap_or_default()
                .into()
        };
        self.rows.set_row_data(index, row);
    }

    pub(super) fn show(&self, setup: &mut FlowSetup) {
        setup.names = self.rows.clone();
        setup.previous = self.previous.is_some();
        let mut lines = Vec::new();
        for row in self.rows.iter().filter(|r| r.value != r.saved) {
            if !row.problem.is_empty() && setup.problem.is_empty() {
                setup.problem = trf("{0}: {1}", &[&row.label, &row.problem]).into();
            }
            lines.push(trf(
                "{0}  “{1}” → “{2}”",
                &[&row.label, &row.saved, &row.value],
            ));
        }
        setup.changes = lines.join("\n").into();
    }

    pub(super) fn approved(&self, read: u32) -> Option<(Edit, Names)> {
        let names: Vec<_> = self
            .rows
            .iter()
            .filter(|r| r.value != r.saved)
            .map(|r| change(&r))
            .collect();
        let after = renamed(&self.before, &names).ok()?;
        Some((Edit { read, names }, after))
    }
}
