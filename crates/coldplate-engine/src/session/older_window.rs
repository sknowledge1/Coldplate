use coldplate_ipc::graph::{Graph, Kind};
use coldplate_ipc::i18n::tr;
use coldplate_ipc::{
    AUTOMATION_VALUES_SINCE, Action, ExportSet, InputValue, OutputAction, Unit, VirtualSensor,
};

/// An older window sends whole lists back without the values it does not know.
pub(super) fn too_old(protocol: u32) -> bool {
    protocol < AUTOMATION_VALUES_SINCE
}

pub(super) fn refusal() -> String {
    // i18n: shown by an older window that is still open after an update, or after going back to an older version
    tr(
        "This window is older than the running Coldplate service and would delete settings \
        it does not know. Nothing was changed. Quit Coldplate and start it again.",
    )
}

pub(super) fn inputs_lose(stored: &[InputValue], sent: &[InputValue]) -> bool {
    stored.iter().any(|kept| {
        sent.iter()
            .any(|new| new.id == kept.id && unit_loses(kept.unit, new.unit))
    })
}

/// An older window sees a unit it does not know as a plain number.
fn unit_loses(kept: Unit, new: Unit) -> bool {
    kept.newer_name().is_some() && new == Unit::Rational
}

pub(super) fn sensors_lose(stored: &[VirtualSensor], sent: &[VirtualSensor]) -> bool {
    stored.iter().any(|kept| {
        sent.iter().any(|new| {
            new.id == kept.id
                && (unit_loses(kept.unit, new.unit) || graph_loses(&kept.graph, &new.graph))
        })
    })
}

/// An older window sends no IDs of actions. Those the window did not touch come back equal but for
/// what it does not know. Of two that look the same to it, the one with more to
/// lose counts as still there. The others keep their order.
pub(super) fn actions_lose(stored: &[OutputAction], sent: &[OutputAction]) -> bool {
    let mut open: Vec<&OutputAction> = sent.iter().collect();
    let mut kept: Vec<_> = stored.iter().map(|kept| (kept, as_seen(kept))).collect();
    for holds_more in [true, false] {
        let mut lost = false;
        kept.retain(|(kept, seen)| {
            if (without_id(kept) != *seen) != holds_more {
                return true;
            }
            let Some(at) = open.iter().position(|new| as_seen(new) == *seen) else {
                return true;
            };
            lost |= action_loses(kept, open.remove(at));
            false
        });
        if lost {
            return true;
        }
    }
    kept.iter()
        .zip(open)
        .any(|((kept, _), new)| action_loses(kept, new))
}

fn without_id(action: &OutputAction) -> OutputAction {
    OutputAction {
        id: String::new(),
        ..action.clone()
    }
}

fn action_loses(kept: &OutputAction, new: &OutputAction) -> bool {
    let sources = !knows_sources(&kept.action) && !kept.action.data().is_empty();
    let emptied = new
        .action
        .clone()
        .data_mut()
        .is_some_and(|data| data.is_empty());
    let silent = new.message.is_empty() && untold(&new.action);
    (sources && emptied)
        || (silent && !kept.message.is_empty())
        || graph_loses(&kept.graph, &new.graph)
}

fn graph_loses(kept: &Graph, new: &Graph) -> bool {
    kept.blocks.iter().any(|block| {
        let Kind::Process { name } = &block.kind else {
            return false;
        };
        new.block(block.id).is_some_and(|other| {
            matches!(&other.kind, Kind::Process { name: sent }
                if (sent.is_empty() && !name.is_empty())
                    || (other.name.is_empty() && !block.name.is_empty()))
        })
    })
}

/// The older window saves a newly chosen kind at once, before anyone types a text.
fn untold(action: &Action) -> bool {
    text_of(action) == text_of(&Action::of_kind(action.kind()))
}

fn text_of(action: &Action) -> Option<&str> {
    match action {
        Action::Popup { text, .. }
        | Action::Notification { text, .. }
        | Action::Log { text, .. }
        | Action::Journal { text, .. }
        | Action::Email { text, .. }
        | Action::Mqtt { payload: text, .. } => Some(text.trim()),
        _ => None,
    }
}

fn knows_sources(action: &Action) -> bool {
    matches!(action, Action::Email { .. } | Action::Mqtt { .. })
}

pub(crate) fn as_seen(action: &OutputAction) -> OutputAction {
    let mut seen = action.clone();
    seen.id.clear();
    seen.message.clear();
    if !knows_sources(&seen.action)
        && let Some(data) = seen.action.data_mut()
    {
        data.clear();
    }
    for block in &mut seen.graph.blocks {
        if let Kind::Process { name } = &mut block.kind {
            name.clear();
            block.name.clear();
        }
    }
    seen
}

pub(super) fn exports_lose(stored: &[ExportSet], sent: &[ExportSet]) -> bool {
    stored.iter().any(|kept| {
        !kept.layout.is_own()
            && sent
                .iter()
                .any(|new| new.id == kept.id && new.layout.is_own())
    })
}
