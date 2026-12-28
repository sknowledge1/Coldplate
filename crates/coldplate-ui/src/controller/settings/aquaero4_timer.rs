use coldplate_proto::aquaero4::timer;

use crate::{Aquaero4Switch, Aquaero4Timer};

pub(super) fn page(timer: &coldplate_ipc::Aquaero4Timer) -> Aquaero4Timer {
    let rows: Vec<_> = timer::rows(timer.times)
        .into_iter()
        .map(|row| Aquaero4Switch {
            name: row.name.into(),
            when: row.when.into(),
            duration: row.duration.into(),
        })
        .collect();
    Aquaero4Timer {
        ready: true,
        clock: timer::clock(timer.weekday, timer.hour, timer.minute).into(),
        comparison: timer::comparison(timer.difference_minutes).into(),
        different: timer.difference_minutes != 0,
        relay_on: timer.relay_on,
        rows: rows.as_slice().into(),
        keys: timer::keys(timer.device_control).into(),
    }
}
