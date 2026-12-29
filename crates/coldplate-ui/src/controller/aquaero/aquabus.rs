use coldplate_ipc::aquaero::{Control, Names, Snapshot};
use coldplate_ipc::i18n::trf;
use coldplate_proto::aquaero::{AQUABUS_FAN_COUNT, OUTPUT_COUNT};
use slint::SharedString;

use super::{Edit, percent, shared_preset, slot_names};

fn on_bus(snapshot: &Snapshot, control: Control) -> bool {
    snapshot.aquabus_followers(control).contains(&true)
}

pub(super) fn preset_on_bus(snapshot: &Snapshot, preset: u16) -> bool {
    shared_preset(snapshot, preset)
        || (preset != 0
            && on_bus(
                snapshot,
                Control::Preset {
                    number: preset,
                    hundredths: 0,
                },
            ))
}

pub(super) fn target_on_bus(snapshot: &Snapshot, pid: u16) -> bool {
    pid != 0
        && on_bus(
            snapshot,
            Control::Pid {
                number: pid,
                source: 0,
                target: None,
            },
        )
}

pub(super) fn curve_on_bus(snapshot: &Snapshot, curve: u16) -> bool {
    on_bus(
        snapshot,
        Control::Curve {
            number: curve,
            source: 0,
            start: None,
        },
    )
}

pub(super) fn group_names(
    outputs: [bool; OUTPUT_COUNT],
    aquabus: [bool; AQUABUS_FAN_COUNT],
    names: &Names,
) -> String {
    let slots: Vec<u8> = outputs
        .iter()
        .chain(&aquabus)
        .zip(1..)
        .filter_map(|(&used, slot)| used.then_some(slot))
        .collect();
    slot_names(&slots, names)
}

pub(super) fn edit_slots(edit: Edit) -> [bool; AQUABUS_FAN_COUNT] {
    match edit {
        Edit::SharedPreset(edit) => edit.change.aquabus,
        Edit::SharedTarget { edit, .. } => edit.change.aquabus,
        Edit::SharedPoint { edit, .. } => edit.change.aquabus,
        Edit::Start { edit, .. } => edit.change.aquabus,
        Edit::Source(edit) => edit.change.aquabus,
        Edit::Controller { edit, .. } => {
            std::array::from_fn(|i| i + OUTPUT_COUNT + 1 == usize::from(edit.change.output))
        }
        _ => [false; AQUABUS_FAN_COUNT],
    }
}

pub(super) fn review_slots(
    edit: Option<Edit>,
    snapshot: &Snapshot,
) -> (Vec<i32>, Vec<SharedString>) {
    let Some(edit) = edit else {
        return (Vec::new(), Vec::new());
    };
    let fans = snapshot
        .controllers
        .as_ref()
        .and_then(|bank| bank.aquabus_fans);
    let mut slots = Vec::new();
    let mut details = Vec::new();
    for (index, used) in edit_slots(edit).into_iter().enumerate() {
        if !used {
            continue;
        }
        let slot = (OUTPUT_COUNT + index + 1) as i32;
        slots.push(slot);
        let text = fans.map(|fans| fans[index]).map_or_else(
            // i18n: {0} is an aquabus fan slot from 5 to 12
            || trf("Aquabus slot {0}", &[&slot]),
            |fan| {
                let (low, high) = (percent(fan.min_power), percent(fan.max_power));
                // i18n: {0} is an aquabus fan slot from 5 to 12
                trf(
                    "Aquabus slot {0}, power limits {1} to {2}",
                    &[&slot, &low, &high],
                )
            },
        );
        details.push(text.into());
    }
    (slots, details)
}
