use coldplate_ipc::i18n::tr;
use slint::{ComponentHandle, Model};

use super::{Controller, fan_rows, fans, output_row, stored_controllers};
use crate::{App, AquaeroBank, AquaeroSetup};

/// The number of the first controller that drives a fan.
fn first_used(bank: &AquaeroBank) -> i32 {
    let used = bank.rows.iter().position(|row| !row.unused);
    used.unwrap_or_default() as i32 + 1
}

impl Controller {
    pub(in crate::controller) fn show_aquaero(&self) {
        let (Some(window), Some(unit)) = (self.window.upgrade(), &self.aquaero.selected) else {
            return;
        };
        let app = window.global::<App>();
        let state = &self.aquaero;
        let Some(page) = &state.page else {
            app.set_aquaero_setup(AquaeroSetup {
                reading: state.opening.is_some(),
                problem: state.problem.as_str().into(),
                ..Default::default()
            });
            self.show_aquaero_sources(&app);
            return;
        };
        let snapshot = page.shown();
        let editable = page.editable();
        let names = &self.aquaero_names(&unit.serial);
        let fahrenheit =
            self.play.ui.temperature == super::super::settings::TemperatureUnit::Fahrenheit;
        let outputs: Vec<_> = snapshot
            .outputs
            .iter()
            .enumerate()
            .map(|(i, o)| output_row(names.fan(i + 1), *o))
            .collect();
        let fan_setups = match state.settings().filter(|_| editable) {
            Some(settings) => fans::setups(snapshot, settings, fahrenheit, names),
            None => Vec::new(),
        };
        let hurdle = if editable || unit.read_only {
            String::new()
        } else if state.settings().is_none() {
            tr("Update the Coldplate service to change the aquaero settings.")
        } else {
            tr("Coldplate can only read these aquaero settings.")
        };
        let [file_title, file_before, file_after] = (state.offered.as_ref())
            .map(|offer| offer.lines(fahrenheit))
            .unwrap_or_default()
            .map(Into::into);
        let stored = stored_controllers(snapshot, editable, fahrenheit, names);
        if app.get_aquaero_preset() == 0 {
            app.set_aquaero_preset(first_used(&stored.presets));
        }
        if app.get_aquaero_target() == 0 {
            app.set_aquaero_target(first_used(&stored.targets));
        }
        app.set_aquaero_setup(AquaeroSetup {
            ready: true,
            reading: page.reading.is_some(),
            editable,
            saving: page.busy(),
            applied: page.applied,
            can_undo: page.can_undo(),
            hurdle: hurdle.into(),
            problem: state.problem.as_str().into(),
            file_title,
            file_before,
            file_after,
            firmware_note: coldplate_proto::versions::AQUAERO
                .note(snapshot.status.firmware)
                .unwrap_or_default()
                .into(),
            outputs: outputs.as_slice().into(),
            fans: fan_rows(snapshot, fahrenheit, names).as_slice().into(),
            fan_setups: fan_setups.as_slice().into(),
            ..stored
        });
        self.show_aquaero_sources(&app);
    }
}
