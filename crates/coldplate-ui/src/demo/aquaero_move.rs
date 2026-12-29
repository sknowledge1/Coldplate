use coldplate_ipc::aquaero::{ControllerChange, ControllerEdit, Snapshot as AquaeroSettings};
use coldplate_ipc::i18n::tr;

use super::{Device, aquaero_software};

impl Device {
    pub(super) fn change_aquaero_controller(
        &mut self,
        edit: ControllerEdit,
    ) -> Result<AquaeroSettings, String> {
        if self.aquaero_read != Some(edit.review) {
            return Err(tr("Read the aquaero settings again."));
        }
        let mut settings = self.aquaero_setup.clone();
        settings.set_sources(self.aquaero_temperatures);
        settings.previous_controller = self.previous_aquaero_move();
        let undo = settings.apply_controller(edit)?;
        settings.previous_controller = None;
        (settings.temperatures, settings.sources) = (None, None);
        settings.virtual_sources = None;
        aquaero_software::follow_sources(&mut settings);
        self.aquaero_setup = settings;
        self.aquaero_move = Some((self.aquaero_setup.clone(), undo));
        Ok(self.aquaero_snapshot())
    }

    pub(super) fn previous_aquaero_move(&self) -> Option<ControllerChange> {
        self.aquaero_move
            .as_ref()
            .and_then(|(after, undo)| (after == &self.aquaero_setup).then_some(*undo))
    }
}
