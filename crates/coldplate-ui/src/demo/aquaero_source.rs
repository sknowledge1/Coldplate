use coldplate_ipc::aquaero::{Snapshot as AquaeroSettings, SourceChange, SourceEdit};
use coldplate_ipc::i18n::tr;

use super::{Device, aquaero_software};

impl Device {
    pub(super) fn change_aquaero_source(
        &mut self,
        edit: SourceEdit,
    ) -> Result<AquaeroSettings, String> {
        if self.aquaero_read != Some(edit.review) {
            return Err(tr("Read the aquaero settings again."));
        }
        let mut settings = self.aquaero_setup.clone();
        settings.set_sources(self.aquaero_temperatures);
        settings.previous_source = self.previous_aquaero_source();
        let undo = settings.apply_source(edit)?;
        settings.previous_source = None;
        (settings.temperatures, settings.sources) = (None, None);
        settings.virtual_sources = None;
        aquaero_software::follow_sources(&mut settings);
        self.aquaero_setup = settings;
        self.aquaero_source = Some((self.aquaero_setup.clone(), undo));
        Ok(self.aquaero_snapshot())
    }

    pub(super) fn previous_aquaero_source(&self) -> Option<SourceChange> {
        self.aquaero_source
            .as_ref()
            .and_then(|(after, undo)| (after == &self.aquaero_setup).then_some(*undo))
    }
}
