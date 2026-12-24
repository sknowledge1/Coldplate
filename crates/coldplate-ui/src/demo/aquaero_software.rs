use coldplate_ipc::aquaero::{Snapshot as AquaeroSettings, SoftwareChange, SoftwareEdit};
use coldplate_ipc::i18n::tr;
use coldplate_proto::aquaero::SoftwareValues;

use super::Device;

const UNFED: usize = 1;

pub(super) fn rest(setup: &AquaeroSettings, shown: &mut SoftwareValues) {
    if let Some(stored) = &setup.controllers {
        shown[UNFED] = stored.software[UNFED].fallback;
    }
}

impl Device {
    pub(super) fn change_aquaero_software(
        &mut self,
        edit: SoftwareEdit,
    ) -> Result<AquaeroSettings, String> {
        if self.aquaero_read != Some(edit.review) {
            return Err(tr("Read the aquaero settings again."));
        }
        let undo = self.aquaero_setup.apply_software(edit)?;
        self.aquaero_software = Some((self.aquaero_setup.clone(), undo));
        Ok(self.aquaero_snapshot())
    }

    pub(super) fn previous_aquaero_software(&self) -> Option<SoftwareChange> {
        self.aquaero_software
            .as_ref()
            .and_then(|(after, undo)| (after == &self.aquaero_setup).then_some(*undo))
    }
}
