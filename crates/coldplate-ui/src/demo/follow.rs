use std::sync::LazyLock;

use coldplate_engine::readings::{Source, SpeedInput};
use coldplate_ipc::SeenDevice;
use coldplate_ipc::i18n::tr;

use super::{AQUAERO_5_SERIAL, AQUAERO_SERIAL, AquaeroSettings};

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
    if selected(followed) == AQUAERO_5_SERIAL {
        second
    } else {
        first
    }
}

pub(super) fn mark(devices: &mut [SeenDevice], followed: Option<&str>) {
    let Some(followed) = followed else {
        return;
    };
    let old = devices.iter().position(|d| d.aquaero.is_some());
    let new = devices
        .iter()
        .position(|d| d.serial == followed && d.aquaero_monitor.is_some());
    let (Some(old), Some(new)) = (old, new) else {
        return;
    };
    let status = devices[old].aquaero.take();
    let reading = std::mem::take(&mut devices[new].reading);
    devices[old].aquaero_source.clear();
    devices[old].aquaero_monitor = status;
    devices[old].aquaero_read_only = true;
    devices[old].reading = reading;
    let unit = &mut devices[new];
    unit.aquaero = unit.aquaero_monitor.take();
    unit.aquaero_read_only = false;
    unit.aquaero_source = Source::aquaero_usb(&unit.serial, "aquaero").prefix;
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
