use coldplate_ipc::i18n::tr;
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use super::{Controller, fan_rows, fans, output_row, stored_controllers};
use crate::{App, AquaeroBank, AquaeroSetup};

/// Puts `new` into the rows already on the page. New rows would lose the focus and a click.
pub(super) fn keep<T: Clone + 'static>(old: &ModelRc<T>, new: &mut ModelRc<T>) {
    let Some(rows) = old.as_any().downcast_ref::<VecModel<T>>() else {
        return;
    };
    if rows.row_count() != new.row_count() {
        return;
    }
    for (i, row) in new.iter().enumerate() {
        rows.set_row_data(i, row);
    }
    *new = old.clone();
}

fn keep_rows(old: &AquaeroSetup, new: &mut AquaeroSetup) {
    let mut curves: Vec<_> = new.curves.iter().collect();
    for (old, new) in old.curves.iter().zip(&mut curves) {
        keep(&old.points, &mut new.points);
    }
    new.curves = curves.as_slice().into();
    keep(&old.curves, &mut new.curves);
    keep(&old.in_use, &mut new.in_use);
    for (old, new) in [
        (&old.targets, &mut new.targets),
        (&old.two_point, &mut new.two_point),
        (&old.presets, &mut new.presets),
        (&old.software, &mut new.software),
        (&old.aquabus, &mut new.aquabus),
    ] {
        keep(&old.rows, &mut new.rows);
    }
}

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
                reading: state.opening.is_some() || state.stored.blocks(),
                problem: state.problem.as_str().into(),
                ..Default::default()
            });
            self.show_aquaero_alarms(&app);
            self.show_aquaero_alarm_list(&app);
            self.show_aquaero_timers(&app);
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
        let mut stored = stored_controllers(snapshot, editable, fahrenheit, names);
        keep_rows(&app.get_aquaero_setup(), &mut stored);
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
        self.show_aquaero_alarms(&app);
        self.show_aquaero_alarm_list(&app);
        self.show_aquaero_timers(&app);
        self.show_aquaero_sources(&app);
    }
}
