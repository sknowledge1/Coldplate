use coldplate_ipc::aquaero::{
    Control, Snapshot as AquaeroSettings, SoftwareChange, SoftwareEdit, SoftwareUsers,
};
use coldplate_ipc::i18n::tr;
use coldplate_proto::aquaero::SoftwareValues;

use super::Device;

const UNFED: usize = 1;

pub(super) fn users(on_slot_8: Control) -> [SoftwareUsers; 8] {
    let mut users: [SoftwareUsers; 8] = Default::default();
    users[0] = SoftwareUsers {
        controllers: vec![on_slot_8],
        slots: vec![8],
        ..SoftwareUsers::default()
    };
    users
}

pub(super) fn follow_sources(setup: &mut AquaeroSettings) {
    let Some(bank) = &mut setup.controllers else {
        return;
    };
    let curves = (1..)
        .zip(&bank.curves)
        .map(|(number, curve)| Control::Curve {
            number,
            source: curve.source,
            start: curve.start,
        });
    let pids = (1..).zip(&bank.targets).map(|(number, pid)| Control::Pid {
        number,
        source: pid.source,
        target: pid.target,
    });
    let readers: Vec<Control> = pids.chain(curves).collect();
    let fans = setup.outputs.iter().map(|output| output.control);
    let fans: Vec<Control> = fans.chain(bank.aquabus.into_iter().flatten()).collect();
    for (raw, users) in (0x10..).zip(bank.software_users.iter_mut().flatten()) {
        let reads = |control: &Control| matches!(*control, Control::Pid { source, .. } | Control::Curve { source, .. } if source == raw);
        users.controllers = readers.iter().copied().filter(reads).collect();
        users.slots = (1..)
            .zip(&fans)
            .filter(|(_, control)| reads(control))
            .map(|(slot, _)| slot)
            .collect();
    }
}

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
