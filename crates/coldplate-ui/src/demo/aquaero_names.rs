use std::collections::BTreeMap;

use coldplate_ipc::aquaero::{DeviceNames, Snapshot as AquaeroSettings, placed};
use coldplate_ipc::i18n::tr;
use coldplate_proto::aquaero::StoredNames;

use super::Device;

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
    fn write(&mut self, names: &BTreeMap<String, String>) -> Result<(), String> {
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

impl Device {
    /// `names` are the ones to write, with the answer they were chosen on.
    pub(super) fn aquaero_names(
        &mut self,
        names: Option<(u32, BTreeMap<String, String>)>,
    ) -> Result<AquaeroSettings, String> {
        if let Some((read, names)) = names {
            if self.aquaero_read != Some(read) {
                return Err(tr("Read the aquaero settings again."));
            }
            self.aquaero_names.write(&names)?;
        }
        let mut snapshot = self.aquaero_snapshot();
        let mut shown = DeviceNames::new(&self.aquaero_names.stored);
        shown.previous.clone_from(&self.aquaero_names.previous);
        snapshot.names = Some(Box::new(shown));
        Ok(snapshot)
    }
}
