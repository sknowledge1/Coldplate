use coldplate_ipc::aquaero::SoftwareChange;
use coldplate_proto::aquaero::{Settings, Status};

use super::History;

pub(super) const SOFTWARE: History<SoftwareChange> = History {
    pending: "software.pending",
    confirmed: "software.bin",
    reverse: reverse_software,
};

fn reverse_software(
    before: &Settings,
    current: &Settings,
    status: Status,
) -> Option<SoftwareChange> {
    let old = before.controls()?.software;
    let now = current.controls()?.software;
    let index = old.iter().zip(&now).position(|(a, b)| a != b)?;
    let (fallback, timeout) = (old[index].fallback?, old[index].timeout);
    let restored = current
        .with_software_sensor(status.model()?, index, fallback, timeout)
        .ok()?;
    (restored == *before).then_some(SoftwareChange {
        sensor: u8::try_from(index + 1).ok()?,
        fallback,
        timeout,
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::reports;
    use super::super::{MODES, folder, previous};
    use super::*;
    use coldplate_ipc::aquaero::{Snapshot, SoftwareChange};
    use coldplate_proto::aquaero::{OutputMode, SETTINGS_REPORT_LEN, Settings};

    #[test]
    fn a_software_sensor_undo_survives_a_restart_beside_the_other_histories() {
        for (hardware, output) in [(5600, 3), (6000, 1)] {
            let (status, blank, _) = reports(hardware, output);
            let mut bytes = blank.as_report().to_vec();
            for index in 0..8 {
                let at = 0x177 + 5 * index;
                bytes[at..at + 5].copy_from_slice(&[1, 0x13, 0x8b, 0x01, 0x2c]);
            }
            let original = Settings::from_report(&bytes).unwrap();
            let model = status.model().unwrap();
            let before = original
                .with_modes(&[(output, OutputMode::Pwm)], model)
                .unwrap();
            let after = before.with_software_sensor(model, 7, 4210, 90).unwrap();
            let root = tempfile::tempdir().unwrap();
            let dir = folder(root.path(), "demo", status);
            MODES.keep(&dir, &original, &before, status).unwrap();
            MODES.confirm(&dir).unwrap();
            SOFTWARE.keep(&dir, &before, &after, status).unwrap();
            let undo = SoftwareChange {
                sensor: 8,
                fallback: 5003,
                timeout: 300,
            };
            let shown = |settings: &Settings| {
                let mut shown = Snapshot::read(status.into(), settings).unwrap();
                previous(&dir, settings, status, &mut shown);
                shown
            };
            for confirmed in [false, true] {
                if confirmed {
                    SOFTWARE.confirm(&dir).unwrap();
                }
                assert_eq!(shown(&after).previous_software, Some(undo));
                assert_eq!(shown(&after).previous, None);
                assert_eq!(shown(&before).previous_software, None);
                assert!(shown(&before).previous.is_some());
            }
            let mut other = after.as_report().to_vec();
            other[SETTINGS_REPORT_LEN - 1] ^= 1;
            let other = Settings::from_report(&other).unwrap();
            assert_eq!(shown(&other).previous_software, None);
            let restored = after
                .with_software_sensor(model, 7, undo.fallback, undo.timeout)
                .unwrap();
            assert_eq!(restored, before);
            SOFTWARE.keep(&dir, &after, &restored, status).unwrap();
            SOFTWARE.confirm(&dir).unwrap();
            assert!(shown(&restored).previous.is_some());
            assert_eq!(
                shown(&restored).previous_software,
                Some(SoftwareChange {
                    fallback: 4210,
                    timeout: 90,
                    ..undo
                })
            );
        }
    }
}
