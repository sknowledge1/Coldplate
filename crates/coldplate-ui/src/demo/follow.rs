use std::sync::LazyLock;

use coldplate_engine::readings::{Source, SpeedInput};
use coldplate_ipc::SeenDevice;
use coldplate_ipc::i18n::tr;

use super::{AQUAERO_5_SERIAL, AQUAERO_SERIAL, AquaeroSettings, State};

pub(super) fn selected(followed: Option<&str>) -> &str {
    followed.unwrap_or(AQUAERO_SERIAL)
}

pub(super) fn speed(followed: &str, id: &str, rpm: Option<u32>) -> SpeedInput {
    static SOURCES: LazyLock<[(&str, String); 2]> = LazyLock::new(|| {
        [AQUAERO_SERIAL, AQUAERO_5_SERIAL]
            .map(|serial| (serial, Source::aquaero_usb(serial, "aquaero").prefix))
    });
    for (serial, prefix) in SOURCES.iter() {
        if let Some(slot) = id.strip_prefix(prefix) {
            return SpeedInput::aquaero(serial, slot, rpm, followed == *serial);
        }
    }
    SpeedInput::new(format!("host/{id}"), rpm)
}

pub(super) fn shared<'a, T>(followed: Option<&str>, first: &'a [T], second: &'a [T]) -> &'a [T] {
    match selected(followed) {
        AQUAERO_SERIAL => first,
        AQUAERO_5_SERIAL => second,
        _ => &[],
    }
}

pub(super) fn mark(devices: &mut [SeenDevice], followed: Option<&str>) {
    let followed = selected(followed);
    for unit in devices {
        if unit.serial != followed && unit.aquaero.is_some() {
            unit.aquaero_monitor = unit.aquaero.take();
            unit.aquaero_source.clear();
            unit.aquaero_read_only = true;
            unit.reading = State::Monitor.text();
        } else if unit.serial == followed && unit.aquaero_monitor.is_some() {
            unit.aquaero = unit.aquaero_monitor.take();
            unit.aquaero_source = Source::aquaero_usb(&unit.serial, "aquaero").prefix;
            unit.aquaero_read_only = false;
            unit.reading.clear();
        }
    }
}

pub(super) fn refused(followed: Option<&str>, serial: &str, read: bool) -> Option<String> {
    (!read && followed.is_some_and(|followed| followed != serial))
        .then(|| tr("Coldplate can only read these aquaero settings."))
}

pub(super) fn shown(
    followed: Option<&str>,
    serial: &str,
    result: Result<AquaeroSettings, String>,
) -> Result<AquaeroSettings, String> {
    if followed.is_none_or(|followed| followed == serial) {
        return result;
    }
    result.map(|mut snapshot| {
        snapshot.writable = false;
        snapshot
    })
}
