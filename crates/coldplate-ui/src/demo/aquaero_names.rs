use std::collections::BTreeMap;

use coldplate_ipc::aquaero::{DeviceNames, placed};
use coldplate_proto::aquaero::StoredNames;

/// Made-up names on the simulated aquaero 6.
pub(super) struct Names {
    stored: StoredNames,
    previous: BTreeMap<String, String>,
}

impl Default for Names {
    fn default() -> Self {
        let mut names = Self {
            stored: StoredNames::sample("Curve"),
            previous: BTreeMap::new(),
        };
        let given = [
            ("fan1", "Radiator fans"),
            ("curve1", "Quiet"),
            ("curve2", "Curve 2"),
            ("curve3", "Curve 3"),
            ("curve4", "Curve 4"),
        ];
        // These names all fit.
        let _ = names.write(&given.map(|(key, name)| (key.into(), name.into())).into());
        names.previous.clear();
        names
    }
}

impl Names {
    pub(super) fn shown(&self) -> DeviceNames {
        let mut shown = DeviceNames::new(&self.stored);
        shown.previous.clone_from(&self.previous);
        shown
    }

    pub(super) fn write(&mut self, names: &BTreeMap<String, String>) -> Result<(), String> {
        let placed = placed(names, &self.stored)?;
        self.previous = placed
            .iter()
            .map(|(place, _)| (place.key(), self.stored.name(*place).text()))
            .collect();
        for (place, name) in placed {
            self.stored.take_report(&place.report(&name));
        }
        Ok(())
    }
}
