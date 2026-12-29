use coldplate_ipc::aquaero::{Snapshot as AquaeroSettings, StartChange, StartEdit};
use coldplate_ipc::i18n::tr;

use super::Device;

impl Device {
    pub(super) fn change_aquaero_start(
        &mut self,
        edit: StartEdit,
    ) -> Result<AquaeroSettings, String> {
        if self.aquaero_read != Some(edit.review) {
            return Err(tr("Read the aquaero settings again."));
        }
        let mut settings = self.aquaero_setup.clone();
        settings.set_sources(self.aquaero_temperatures);
        let undo = settings.apply_start(edit)?;
        (settings.temperatures, settings.sources) = (None, None);
        settings.virtual_sources = None;
        self.aquaero_setup = settings;
        self.aquaero_start = Some((self.aquaero_setup.clone(), undo));
        Ok(self.aquaero_snapshot())
    }

    pub(super) fn previous_aquaero_start(&self) -> Option<StartChange> {
        self.aquaero_start
            .as_ref()
            .and_then(|(after, undo)| (after == &self.aquaero_setup).then_some(*undo))
    }
}
